//! Antigravity: builds `agy` print-mode runs and reads their stream-json events.
//!
//! Google permits the unmodified tool to run in headless mode. The app must not use its
//! sign-in directly, so everything here goes through the `agy` program itself.

use super::{
    base_command, number_field, text_field, AgentAccount, AgentEvent, AgentKind, Translator,
};
use crate::claude;
use serde_json::{json, Value};
use tokio::process::Command;

/// Windows limits a whole command line to 32,767 characters.
const MAX_PROMPT_LENGTH: usize = 28_000;

fn find_program() -> Option<String> {
    let installed = dirs::home_dir().map(|home| {
        #[cfg(target_os = "windows")]
        let path = home
            .join("AppData")
            .join("Local")
            .join("agy")
            .join("bin")
            .join("agy.exe");
        #[cfg(not(target_os = "windows"))]
        let path = home.join(".local").join("bin").join("agy");
        path
    });
    installed
        .filter(|path| path.exists())
        .or_else(|| which::which("agy").ok())
        .map(|path| path.to_string_lossy().to_string())
}

/// Antigravity keeps one login for each computer user, so there is at most one account.
pub(super) fn account() -> Option<AgentAccount> {
    find_program().map(|program| AgentAccount {
        id: "agent:antigravity".to_string(),
        label: "Antigravity".to_string(),
        kind: AgentKind::Antigravity,
        program,
        home: None,
    })
}

pub(super) fn models(account: &AgentAccount) -> Vec<String> {
    let mut cmd = std::process::Command::new(&account.program);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(claude::CREATE_NO_WINDOW);
    }
    cmd.arg("models");
    claude::output_with_timeout(cmd, std::time::Duration::from_secs(45))
        .map(|output| listed_models(&String::from_utf8_lossy(&output.stdout)))
        .unwrap_or_default()
}

fn listed_models(output: &str) -> Vec<String> {
    output
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .map(|(id, _)| id.trim().to_string())
        .filter(|id| !id.is_empty())
        .collect()
}

fn arguments(
    session_id: Option<&str>,
    model: Option<&str>,
    effort: Option<&str>,
    prompt: String,
) -> Vec<String> {
    // Auto mode approves edits and safe commands; anything else is refused, not asked.
    let mut args: Vec<String> = ["--output-format", "stream-json", "--mode", "auto"]
        .map(String::from)
        .to_vec();
    // A model name already includes its level, and the tool rejects a second one.
    match (model, effort) {
        (Some(model), _) => args.extend(["--model".to_string(), model.to_string()]),
        (None, Some(effort)) => args.extend(["--effort".to_string(), effort.to_string()]),
        (None, None) => {}
    }
    if let Some(session_id) = session_id {
        args.extend(["--conversation".to_string(), session_id.to_string()]);
    }
    args.extend(["--print".to_string(), prompt]);
    args
}

pub(super) fn command(
    account: &AgentAccount,
    project_path: &str,
    session_id: Option<&str>,
    model: Option<&str>,
    effort: Option<&str>,
    prompt: String,
) -> Result<(Command, Option<String>), String> {
    if prompt.chars().count() > MAX_PROMPT_LENGTH {
        return Err(
            "This message is too long for Antigravity. Select less text, or ask it to read the file instead."
                .to_string(),
        );
    }
    let mut cmd = base_command(&account.program, &[], project_path);
    cmd.args(arguments(session_id, model, effort, prompt));
    Ok((cmd, None))
}

#[derive(Default)]
pub(super) struct AntigravityTranslator {
    chat: String,
    started: std::collections::HashSet<String>,
    reply: String,
    replied: bool,
}

impl AntigravityTranslator {
    fn step(&mut self, step: &Value) -> Vec<AgentEvent> {
        let finished = matches!(step["state"].as_str(), Some("DONE") | Some("ERROR"));
        match step["step_type"].as_str().unwrap_or_default() {
            // The reply arrives in pieces and is shown once it is complete.
            "agent_response" => {
                self.reply.push_str(&text_field(step, "text_delta"));
                if !finished {
                    return Vec::new();
                }
                let text = std::mem::take(&mut self.reply).trim().to_string();
                if text.is_empty() {
                    return Vec::new();
                }
                self.replied = true;
                vec![AgentEvent::Text(text)]
            }
            "tool" => self.tool(step, finished),
            _ => Vec::new(),
        }
    }

    fn tool(&mut self, step: &Value, finished: bool) -> Vec<AgentEvent> {
        let info = &step["tool_info"];
        let parameters = &info["parameters"];
        let path = json!({ "file_path": parameters["Path"] });
        let (name, input) = match step["tool_name"].as_str().unwrap_or_default() {
            "read_file" | "view_file" => ("Read".to_string(), path),
            "run_command" => (
                "Bash".to_string(),
                json!({ "command": parameters["CommandLine"] }),
            ),
            // The project check reports these edits, so showing them here would repeat them.
            "edit_file" | "write_file" => {
                return match (finished, info["error"]["message"].as_str()) {
                    (true, None) => vec![AgentEvent::FilesTouched],
                    (true, Some(error)) => vec![AgentEvent::Thinking(format!(
                        "A file edit was refused: {}",
                        error
                    ))],
                    _ => Vec::new(),
                };
            }
            other => (other.to_string(), parameters.clone()),
        };
        let id = format!("{}-{}", self.chat, step["step_index"]);
        let mut events = Vec::new();
        if self.started.insert(id.clone()) {
            events.push(AgentEvent::ToolStarted {
                id: id.clone(),
                name,
                input,
            });
        }
        if finished {
            let error = info["error"]["message"].as_str();
            events.push(AgentEvent::ToolFinished {
                id,
                output: error
                    .map(String::from)
                    .unwrap_or_else(|| text_field(info, "output")),
                is_error: error.is_some(),
            });
        }
        events
    }

    fn result(&mut self, result: &Value) -> Vec<AgentEvent> {
        if result["status"] != "SUCCESS" {
            let message = text_field(result, "error");
            return vec![AgentEvent::Failed(if message.is_empty() {
                "Antigravity could not finish this request.".to_string()
            } else {
                message
            })];
        }
        let mut events = Vec::new();
        let response = text_field(result, "response");
        let refused = result["denied_actions"]
            .as_array()
            .is_some_and(|actions| !actions.is_empty());
        if !self.replied && !response.trim().is_empty() {
            events.push(AgentEvent::Text(response));
        } else if !self.replied && refused {
            events.push(AgentEvent::Text(
                "Antigravity stopped because a step needed your approval, which it cannot ask for here. Any file changes it had already made are shown above."
                    .to_string(),
            ));
        }
        events.push(AgentEvent::Finished {
            input_tokens: number_field(&result["usage"], "input_tokens"),
            output_tokens: number_field(&result["usage"], "output_tokens"),
        });
        events
    }
}

impl Translator for AntigravityTranslator {
    fn translate(&mut self, line: &Value) -> Vec<AgentEvent> {
        match line["event"].as_str().unwrap_or_default() {
            "init" => {
                self.chat = text_field(line, "conversation_id");
                vec![AgentEvent::Started {
                    session_id: self.chat.clone(),
                }]
            }
            "step_update" => self.step(&line["step_update"]),
            "result" => self.result(&line["result"]),
            _ => Vec::new(),
        }
    }

    fn last_error(&self) -> Option<&str> {
        None
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn translate(translator: &mut AntigravityTranslator, line: &str) -> Vec<AgentEvent> {
        translator.translate(&serde_json::from_str(line).unwrap())
    }

    #[test]
    fn a_model_level_is_never_combined_with_an_effort_level() {
        let args = arguments(None, Some("gemini-4-carbon-low"), Some("high"), "Hi".into());
        assert!(!args.contains(&"--effort".to_string()));
        let args = arguments(Some("chat-1"), None, Some("high"), "Hi".into());
        assert!(args.contains(&"--effort".to_string()));
        assert_eq!(
            args[args.len() - 4..],
            ["--conversation", "chat-1", "--print", "Hi"]
        );
        assert!(!args.iter().any(|arg| arg.contains("skip-permissions")));
    }

    #[test]
    fn joins_a_reply_sent_in_pieces() {
        let mut translator = AntigravityTranslator::default();
        let piece = |state: &str, text: &str| {
            json!({ "event": "step_update", "step_update": {
                "step_index": 8, "state": state, "step_type": "agent_response", "text_delta": text,
            }})
        };
        assert!(translator
            .translate(&piece("ACTIVE", "This folder "))
            .is_empty());
        assert!(translator
            .translate(&piece("ACTIVE", "has one file."))
            .is_empty());
        assert_eq!(
            translator.translate(&piece("DONE", "\n")),
            vec![AgentEvent::Text("This folder has one file.".to_string())]
        );
        let result = translator.translate(&json!({ "event": "result", "result": {
            "status": "SUCCESS", "response": "This folder has one file.\n", "usage": {},
        }}));
        assert_eq!(result.len(), 1);
    }

    #[test]
    fn a_refused_command_is_explained() {
        let mut translator = AntigravityTranslator::default();
        let step = translate(
            &mut translator,
            r#"{"event":"step_update","step_update":{"step_index":10,"state":"ERROR","step_type":"tool","tool_name":"run_command","tool_info":{"name":"run_command","parameters":{"CommandLine":"dir"},"error":{"type":"TOOL_ERROR","message":"permission check failed"}}}}"#,
        );
        assert!(matches!(
            &step[1],
            AgentEvent::ToolFinished { is_error: true, .. }
        ));
        let result = translate(
            &mut translator,
            r#"{"event":"result","result":{"status":"SUCCESS","response":"","usage":{"input_tokens":5,"output_tokens":1},"denied_actions":[{"action":"command"}]}}"#,
        );
        assert!(matches!(&result[0], AgentEvent::Text(text) if text.contains("approval")));
        assert_eq!(
            result[1],
            AgentEvent::Finished {
                input_tokens: 5,
                output_tokens: 1
            }
        );
    }

    #[test]
    fn a_failed_run_shows_the_error() {
        let events = translate(
            &mut AntigravityTranslator::default(),
            r#"{"event":"result","result":{"status":"ERROR","error":"invalid model selection"}}"#,
        );
        assert_eq!(
            events,
            vec![AgentEvent::Failed("invalid model selection".to_string())]
        );
    }

    #[test]
    fn reads_the_model_list() {
        let output = "gemini-4-neon-high\tGemini Neon (High)\nFetching...\n";
        assert_eq!(listed_models(output), ["gemini-4-neon-high"]);
    }
}
