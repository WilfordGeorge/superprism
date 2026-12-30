//! Codex: finds signed-in accounts, builds `codex exec` runs and reads their JSON events.

use super::{
    base_command, number_field, text_field, AgentAccount, AgentEvent, AgentKind, Translator,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use tokio::process::Command;

fn find_program() -> Option<String> {
    if let Ok(path) = which::which("codex") {
        return Some(path.to_string_lossy().to_string());
    }
    let home = dirs::home_dir()?;
    #[cfg(target_os = "windows")]
    let candidates = [home
        .join("AppData")
        .join("Roaming")
        .join("npm")
        .join("codex.cmd")];
    #[cfg(not(target_os = "windows"))]
    let candidates = [
        home.join(".local").join("bin").join("codex"),
        PathBuf::from("/opt/homebrew/bin/codex"),
        PathBuf::from("/usr/local/bin/codex"),
    ];
    candidates
        .into_iter()
        .find(|path| path.exists())
        .map(|path| path.to_string_lossy().to_string())
}

/// Lists the normal Codex login and any extra Facade account folders that are signed in.
pub(super) fn accounts() -> Vec<AgentAccount> {
    let (Some(program), Some(home)) = (find_program(), dirs::home_dir()) else {
        return Vec::new();
    };
    accounts_in(&program, &home)
}

fn accounts_in(program: &str, home: &Path) -> Vec<AgentAccount> {
    let account = |id: String, label: String, folder: Option<PathBuf>| AgentAccount {
        id,
        label,
        kind: AgentKind::Codex,
        program: program.to_string(),
        home: folder,
    };
    let mut accounts = Vec::new();
    if home.join(".codex").join("auth.json").is_file() {
        accounts.push(account("agent:codex".into(), "Codex".into(), None));
    }
    let mut slots: Vec<PathBuf> = std::fs::read_dir(home.join(".facade-accounts"))
        .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
        .unwrap_or_default();
    slots.sort();
    for slot in slots {
        let name = slot
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default();
        if name.starts_with("codex-") && slot.join("auth.json").is_file() {
            accounts.push(account(
                format!("agent:{}", name),
                format!("Codex ({})", name),
                Some(slot),
            ));
        }
    }
    accounts
}

pub(super) fn models(account: &AgentAccount) -> Vec<String> {
    let folder = account
        .home
        .clone()
        .or_else(|| dirs::home_dir().map(|home| home.join(".codex")));
    folder
        .and_then(|folder| std::fs::read_to_string(folder.join("models_cache.json")).ok())
        .map(|text| listed_models(&text))
        .unwrap_or_default()
}

fn listed_models(cache: &str) -> Vec<String> {
    let cache: Value = serde_json::from_str(cache).unwrap_or_default();
    cache["models"]
        .as_array()
        .map(|models| {
            models
                .iter()
                .filter(|model| model["visibility"] == "list")
                .map(|model| text_field(model, "slug"))
                .filter(|slug| !slug.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn arguments(
    project_path: &str,
    session_id: Option<&str>,
    model: Option<&str>,
    effort: Option<&str>,
) -> Vec<String> {
    let mut args: Vec<String> = [
        "exec",
        "--json",
        "--skip-git-repo-check",
        // Commands may write inside the project only.
        "--sandbox",
        "workspace-write",
        "-C",
        project_path,
    ]
    .map(String::from)
    .to_vec();
    if let Some(model) = model {
        args.extend(["--model".to_string(), model.to_string()]);
    }
    if let Some(effort) = effort {
        args.extend(["--effort".to_string(), effort.to_string()]);
    }
    if let Some(session_id) = session_id {
        args.extend(["resume".to_string(), session_id.to_string()]);
    }
    // The prompt is read from standard input, which avoids shell quoting and length limits.
    args.push("-".to_string());
    args
}

pub(super) fn command(
    account: &AgentAccount,
    project_path: &str,
    session_id: Option<&str>,
    model: Option<&str>,
    effort: Option<&str>,
    prompt: String,
) -> (Command, Option<String>) {
    let (program, prefix) = resolve_program(&account.program);
    let mut cmd = base_command(&program, &prefix, project_path);
    cmd.args(arguments(project_path, session_id, model, effort));
    // A stray API key would otherwise replace the ChatGPT login and be billed separately.
    cmd.env_remove("CODEX_API_KEY");
    match &account.home {
        Some(home) => cmd.env("CODEX_HOME", home),
        None => cmd.env_remove("CODEX_HOME"),
    };
    (cmd, Some(prompt))
}

/// Runs the npm package's script with Node directly, since `codex.cmd` cannot be started safely.
fn resolve_program(program: &str) -> (String, Vec<String>) {
    let lower = program.to_lowercase();
    if !lower.ends_with(".cmd") && !lower.ends_with(".bat") {
        return (program.to_string(), Vec::new());
    }
    let folder = Path::new(program).parent().unwrap_or(Path::new("."));
    let script = ["node_modules", "@openai", "codex", "bin", "codex.js"]
        .iter()
        .fold(folder.to_path_buf(), |path, part| path.join(part));
    if !script.exists() {
        return (
            "cmd.exe".to_string(),
            vec!["/C".to_string(), program.to_string()],
        );
    }
    let node = folder.join("node.exe");
    let node = if node.exists() {
        node.to_string_lossy().to_string()
    } else {
        which::which("node")
            .map(|path| path.to_string_lossy().to_string())
            .unwrap_or_else(|_| "node".to_string())
    };
    (node, vec![script.to_string_lossy().to_string()])
}

#[derive(Default)]
pub(super) struct CodexTranslator {
    started: std::collections::HashSet<String>,
    last_error: Option<String>,
    run: Option<String>,
    plan_updates: usize,
}

impl CodexTranslator {
    /// Codex restarts its item numbers on every run, so each id also carries a run prefix.
    fn step_id(&mut self, item: &Value) -> String {
        let run = self
            .run
            .get_or_insert_with(|| uuid::Uuid::new_v4().simple().to_string());
        format!("{}-{}", run, text_field(item, "id"))
    }

    /// Shows each update of the plan as its own finished step.
    fn plan(&mut self, item: &Value) -> Vec<AgentEvent> {
        self.plan_updates += 1;
        let id = format!("{}-{}", self.step_id(item), self.plan_updates);
        vec![
            AgentEvent::ToolStarted {
                id: id.clone(),
                name: "TodoWrite".to_string(),
                input: json!({ "todos": todos(item) }),
            },
            AgentEvent::ToolFinished {
                id,
                output: String::new(),
                is_error: false,
            },
        ]
    }

    fn tool(&mut self, item: &Value, done: bool) -> Vec<AgentEvent> {
        if item["type"] == "todo_list" {
            return self.plan(item);
        }
        let (name, input) = match item["type"].as_str().unwrap_or_default() {
            "command_execution" => ("Bash".to_string(), json!({ "command": item["command"] })),
            "mcp_tool_call" => (
                format!(
                    "mcp__{}__{}",
                    text_field(item, "server"),
                    text_field(item, "tool")
                ),
                item["arguments"].clone(),
            ),
            "web_search" => ("WebSearch".to_string(), json!({ "query": item["query"] })),
            _ => return Vec::new(),
        };
        let id = self.step_id(item);
        let mut events = Vec::new();
        if self.started.insert(id.clone()) {
            events.push(AgentEvent::ToolStarted {
                id: id.clone(),
                name,
                input,
            });
        }
        if done {
            let failed = item["status"] == "failed"
                || item["status"] == "declined"
                || item["exit_code"].as_i64().is_some_and(|code| code != 0);
            events.push(AgentEvent::ToolFinished {
                id,
                output: tool_output(item),
                is_error: failed,
            });
        }
        events
    }
}

fn todos(item: &Value) -> Vec<Value> {
    item["items"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .map(|todo| {
                    let done = todo["completed"].as_bool().unwrap_or(false);
                    json!({
                        "content": todo["text"],
                        "status": if done { "completed" } else { "pending" },
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn tool_output(item: &Value) -> String {
    if let Some(output) = item["aggregated_output"].as_str() {
        return output.to_string();
    }
    if let Some(message) = item["error"]["message"].as_str() {
        return message.to_string();
    }
    item["result"]["content"]
        .as_array()
        .map(|blocks| {
            blocks
                .iter()
                .filter_map(|block| block["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

impl Translator for CodexTranslator {
    fn translate(&mut self, line: &Value) -> Vec<AgentEvent> {
        let item = &line["item"];
        match line["type"].as_str().unwrap_or_default() {
            "thread.started" => vec![AgentEvent::Started {
                session_id: text_field(line, "thread_id"),
            }],
            "item.started" | "item.updated" => self.tool(item, false),
            "item.completed" => match item["type"].as_str().unwrap_or_default() {
                "agent_message" => vec![AgentEvent::Text(text_field(item, "text"))],
                "reasoning" => vec![AgentEvent::Thinking(text_field(item, "text"))],
                // The project check that follows reports the files themselves.
                "file_change" => vec![AgentEvent::FilesTouched],
                "error" if item["severity"] != "warning" => {
                    self.last_error = Some(text_field(item, "message"));
                    Vec::new()
                }
                _ => self.tool(item, true),
            },
            "turn.completed" => vec![AgentEvent::Finished {
                input_tokens: number_field(&line["usage"], "input_tokens"),
                output_tokens: number_field(&line["usage"], "output_tokens"),
            }],
            "turn.failed" => {
                let message = text_field(&line["error"], "message");
                vec![AgentEvent::Failed(if message.is_empty() {
                    self.last_error
                        .take()
                        .unwrap_or_else(|| "Codex could not finish this request.".to_string())
                } else {
                    message
                })]
            }
            // Codex also reports brief reconnects here, so the text is kept for a later failure.
            "error" => {
                self.last_error = Some(text_field(line, "message"));
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn translate(translator: &mut CodexTranslator, line: &str) -> Vec<AgentEvent> {
        translator.translate(&serde_json::from_str(line).unwrap())
    }

    #[test]
    fn a_command_starts_and_finishes_once() {
        let mut translator = CodexTranslator::default();
        let started = translate(
            &mut translator,
            r#"{"type":"item.started","item":{"id":"item_4","type":"command_execution","command":"ls","aggregated_output":"","exit_code":null,"status":"in_progress"}}"#,
        );
        let finished = translate(
            &mut translator,
            r#"{"type":"item.completed","item":{"id":"item_4","type":"command_execution","command":"ls","aggregated_output":"main.tex","exit_code":1,"status":"failed"}}"#,
        );
        assert!(matches!(&started[..], [AgentEvent::ToolStarted { name, .. }] if name == "Bash"));
        assert!(matches!(
            &finished[..],
            [AgentEvent::ToolFinished { output, is_error: true, .. }] if output == "main.tex"
        ));
    }

    #[test]
    fn warnings_and_internal_steps_are_hidden() {
        let mut translator = CodexTranslator::default();
        for line in [
            r#"{"type":"item.completed","item":{"id":"item_0","type":"error","message":"deprecated","severity":"warning"}}"#,
            r#"{"type":"item.started","item":{"id":"item_3","type":"tool_call","tool":"exec"}}"#,
            r#"{"type":"turn.started"}"#,
        ] {
            assert!(translate(&mut translator, line).is_empty());
        }
        assert!(translator.last_error().is_none());
    }

    #[test]
    fn a_failed_turn_explains_why() {
        let mut translator = CodexTranslator::default();
        let events = translate(
            &mut translator,
            r#"{"type":"turn.failed","error":{"message":"You've hit your usage limit."}}"#,
        );
        assert_eq!(
            events,
            vec![AgentEvent::Failed(
                "You've hit your usage limit.".to_string()
            )]
        );
    }

    #[test]
    fn continuing_a_chat_keeps_the_options_before_resume() {
        let args = arguments(
            "/paper",
            Some("thread-1"),
            Some("gpt-6-sol"),
            Some("medium"),
        );
        let resume = args.iter().position(|arg| arg == "resume").unwrap();
        assert_eq!(args[resume + 1..], ["thread-1", "-"]);
        assert!(args[..resume].contains(&"workspace-write".to_string()));
        assert!(!args.iter().any(|arg| arg.contains("bypass")));
    }

    #[test]
    fn only_signed_in_accounts_are_listed() {
        let home = tempfile::tempdir().unwrap();
        for folder in [
            ".codex",
            ".facade-accounts/codex-2",
            ".facade-accounts/codex-3",
        ] {
            std::fs::create_dir_all(home.path().join(folder)).unwrap();
        }
        for folder in [".codex", ".facade-accounts/codex-2"] {
            std::fs::write(home.path().join(folder).join("auth.json"), "{}").unwrap();
        }
        let ids: Vec<String> = accounts_in("codex", home.path())
            .into_iter()
            .map(|account| account.id)
            .collect();
        assert_eq!(ids, ["agent:codex", "agent:codex-2"]);
    }

    #[test]
    fn hidden_models_are_left_out() {
        let cache = r#"{"models":[{"slug":"gpt-6-sol","visibility":"list"},{"slug":"gpt-reserve","visibility":"hide"}]}"#;
        assert_eq!(listed_models(cache), ["gpt-6-sol"]);
        assert!(listed_models("not json").is_empty());
    }
}
