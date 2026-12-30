//! Runs Codex and Antigravity through their own command-line tools and existing logins.
//!
//! Each tool's JSON output is translated into the Claude Code stream format that the
//! frontend already understands. Sign-in files are never opened: the tools handle their
//! own authentication, and only the presence of a login file is checked.

mod antigravity;
mod changes;
mod codex;
mod sessions;

use crate::claude::{self, OpenAiCompatibleModelInfo};
use crate::claude_process::{spawn_claude_process, SpawnProviderMetadata};
use changes::ProjectSnapshot;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use tauri::WebviewWindow;
use tokio::process::Command;

pub(crate) use sessions::agent_sessions_dir;

const AGENT_ID_PREFIX: &str = "agent:";
const DEFAULT_MODEL: &str = "default";
const PROVIDER_LABEL: &str = "openai-compatible";
const MAX_TOOL_OUTPUT: usize = 20_000;

const EDITOR_INSTRUCTIONS: &str = "[Editor instructions]\n\
You are working inside SuperPrism, a LaTeX editor. Edit the project's files directly and make small, targeted changes. \
Read a file before changing it, and keep its preamble, packages and structure unless the request needs them changed. \
The app compiles the PDF itself, so do not run LaTeX. Stay inside the project folder.\n\
[End editor instructions]\n\n";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AgentKind {
    Codex,
    Antigravity,
}

/// One signed-in tool the user can pick in the chat.
#[derive(Clone, Debug)]
pub(crate) struct AgentAccount {
    id: String,
    label: String,
    kind: AgentKind,
    program: String,
    /// Separate settings folder for an extra account; `None` means the tool's normal login.
    home: Option<PathBuf>,
}

#[derive(serde::Serialize)]
pub struct AgentAccountInfo {
    id: String,
    label: String,
    base_url: String,
    model: String,
}

pub(crate) struct AgentRequest {
    pub project_path: String,
    pub prompt: String,
    pub tab_id: String,
    pub session_id: Option<String>,
    pub model: Option<String>,
    pub effort_level: Option<String>,
}

pub(crate) fn is_agent_id(id: Option<&str>) -> bool {
    id.is_some_and(|id| id.starts_with(AGENT_ID_PREFIX))
}

fn accounts() -> Vec<AgentAccount> {
    let mut accounts = codex::accounts();
    accounts.extend(antigravity::account());
    accounts
}

fn account_by_id(id: &str) -> Result<AgentAccount, String> {
    accounts()
        .into_iter()
        .find(|account| account.id == id)
        .ok_or_else(|| {
            "This account is no longer signed in, or its command-line tool was removed. Choose another one in the model menu."
                .to_string()
        })
}

#[tauri::command]
pub async fn list_agent_accounts() -> Result<Vec<AgentAccountInfo>, String> {
    Ok(accounts()
        .into_iter()
        .map(|account| AgentAccountInfo {
            base_url: account.id.clone(),
            id: account.id,
            label: account.label,
            model: DEFAULT_MODEL.to_string(),
        })
        .collect())
}

/// Lists the models an account can use, starting with the tool's own default.
pub(crate) async fn list_models(id: &str) -> Result<Vec<OpenAiCompatibleModelInfo>, String> {
    let account = account_by_id(id)?;
    let mut models = vec![DEFAULT_MODEL.to_string()];
    let found = tokio::task::spawn_blocking(move || match account.kind {
        AgentKind::Codex => codex::models(&account),
        AgentKind::Antigravity => antigravity::models(&account),
    })
    .await
    .map_err(|err| format!("Failed to list models: {}", err))?;
    models.extend(found);
    Ok(models
        .into_iter()
        .map(|id| OpenAiCompatibleModelInfo::new(id.clone(), json!({ "id": id })))
        .collect())
}

/// Starts or continues a chat with the chosen account.
pub(crate) async fn run(
    window: WebviewWindow,
    account_id: &str,
    request: AgentRequest,
) -> Result<(), String> {
    let account = account_by_id(account_id)?;
    let model = request
        .model
        .as_deref()
        .map(str::trim)
        .filter(|model| !model.is_empty() && *model != DEFAULT_MODEL);
    let prompt = if request.session_id.is_some() {
        request.prompt.clone()
    } else {
        format!("{}{}", EDITOR_INSTRUCTIONS, request.prompt)
    };

    let (cmd, stdin_payload) = match account.kind {
        AgentKind::Codex => codex::command(
            &account,
            &request.project_path,
            request.session_id.as_deref(),
            model,
            request.effort_level.as_deref(),
            prompt,
        ),
        AgentKind::Antigravity => antigravity::command(
            &account,
            &request.project_path,
            request.session_id.as_deref(),
            model,
            request.effort_level.as_deref(),
            prompt,
        )?,
    };

    let model_label = model.unwrap_or(DEFAULT_MODEL).to_string();
    let stream = AgentStream::new(
        account.kind,
        SpawnProviderMetadata {
            provider: PROVIDER_LABEL,
            provider_credential_id: account.id,
            model: model_label,
        },
        &request.project_path,
        &request.prompt,
    );
    spawn_claude_process(
        window,
        cmd,
        request.tab_id,
        stdin_payload,
        None,
        Some(stream),
    )
    .await
}

/// Builds a command in the project folder without passing on Claude's own settings.
fn base_command(program: &str, prefix: &[String], project_path: &str) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(claude::CREATE_NO_WINDOW);
    #[cfg(target_os = "linux")]
    claude::sanitize_appimage_env(cmd.as_std_mut());
    cmd.args(prefix);
    cmd.current_dir(project_path);
    cmd.stdin(std::process::Stdio::null());
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());
    for (key, _) in std::env::vars() {
        if key.starts_with("CLAUDE") || key.starts_with("ANTHROPIC_") {
            cmd.env_remove(&key);
        }
    }
    cmd.env("PATH", claude::tool_augmented_path(program));
    cmd
}

/// A translated step, before it is written out in the Claude Code stream format.
#[derive(Clone, Debug, PartialEq)]
enum AgentEvent {
    Started {
        session_id: String,
    },
    Text(String),
    Thinking(String),
    ToolStarted {
        id: String,
        name: String,
        input: Value,
    },
    ToolFinished {
        id: String,
        output: String,
        is_error: bool,
    },
    /// A tool reported an edit of its own.
    FilesTouched,
    Finished {
        input_tokens: u64,
        output_tokens: u64,
    },
    Failed(String),
}

trait Translator: Send {
    fn translate(&mut self, line: &Value) -> Vec<AgentEvent>;

    /// The latest problem the tool reported, used when a run ends without a result.
    fn last_error(&self) -> Option<&str>;
}

/// Translates one run's output and records it so the chat can be reopened later.
pub(crate) struct AgentStream {
    translator: Box<dyn Translator>,
    metadata: SpawnProviderMetadata,
    project_path: String,
    snapshot: ProjectSnapshot,
    transcript: sessions::Transcript,
    change_count: usize,
    finished: bool,
}

impl AgentStream {
    fn new(
        kind: AgentKind,
        metadata: SpawnProviderMetadata,
        project_path: &str,
        prompt: &str,
    ) -> Self {
        let translator: Box<dyn Translator> = match kind {
            AgentKind::Codex => Box::new(codex::CodexTranslator::default()),
            AgentKind::Antigravity => Box::new(antigravity::AntigravityTranslator::default()),
        };
        Self {
            translator,
            metadata,
            project_path: project_path.to_string(),
            snapshot: ProjectSnapshot::take(Path::new(project_path)),
            transcript: sessions::Transcript::new(project_path, prompt),
            change_count: 0,
            finished: false,
        }
    }

    /// Converts one line of tool output into zero or more frontend messages.
    pub(crate) fn on_line(&mut self, line: &str) -> Vec<String> {
        let Ok(value) = serde_json::from_str::<Value>(line.trim()) else {
            return Vec::new();
        };
        let events = self.translator.translate(&value);
        self.emit(events)
    }

    /// Reports a run that ended without a final result, using the tool's own error text.
    pub(crate) fn on_exit(&mut self, exit_success: bool, stderr_tail: &[String]) -> Vec<String> {
        if self.finished {
            return Vec::new();
        }
        let event = if exit_success {
            AgentEvent::Finished {
                input_tokens: 0,
                output_tokens: 0,
            }
        } else {
            let detail = match self.translator.last_error() {
                Some(error) => error.to_string(),
                None => stderr_tail.join("\n"),
            };
            let detail = detail.trim();
            AgentEvent::Failed(if detail.is_empty() {
                "The agent stopped before it finished.".to_string()
            } else {
                format!("The agent stopped before it finished.\n{}", detail)
            })
        };
        self.emit(vec![event])
    }

    fn emit(&mut self, events: Vec<AgentEvent>) -> Vec<String> {
        let mut messages = Vec::new();
        for event in events {
            // Agents often edit files with shell commands and do not report it, so the
            // project is compared with its last known state after every step.
            match &event {
                AgentEvent::Started { session_id } => {
                    self.transcript.open(session_id);
                    messages.push(self.message(&event));
                }
                AgentEvent::FilesTouched => messages.extend(self.file_changes()),
                AgentEvent::ToolFinished { .. } => {
                    messages.push(self.message(&event));
                    messages.extend(self.file_changes());
                }
                AgentEvent::Finished { .. } | AgentEvent::Failed(_) => {
                    if !self.finished {
                        self.finished = true;
                        messages.extend(self.file_changes());
                        messages.push(self.message(&event));
                    }
                }
                _ => messages.push(self.message(&event)),
            }
        }
        messages
            .into_iter()
            .map(|message| {
                self.transcript.append(&message);
                message.to_string()
            })
            .collect()
    }

    fn file_changes(&mut self) -> Vec<Value> {
        let mut messages = Vec::new();
        for change in self.snapshot.changes() {
            self.change_count += 1;
            let id = format!(
                "file-change-{}-{}",
                self.transcript.run_id(),
                self.change_count
            );
            let path = change.path.to_string_lossy().to_string();
            let (name, input) = match change.old_text {
                Some(old_text) => (
                    "Edit",
                    json!({ "file_path": path, "old_string": old_text, "new_string": change.new_text }),
                ),
                None => ("Write", json!({ "file_path": path })),
            };
            messages.push(tool_started(&id, name, &input));
            messages.push(tool_finished(&id, "File changed.", false));
        }
        messages
    }

    fn message(&self, event: &AgentEvent) -> Value {
        match event {
            AgentEvent::Started { session_id } => json!({
                "type": "system",
                "subtype": "init",
                "session_id": session_id,
                "cwd": self.project_path,
                "provider": self.metadata.provider,
                "provider_credential_id": self.metadata.provider_credential_id,
                "model": self.metadata.model,
            }),
            AgentEvent::Text(text) => assistant(json!({ "type": "text", "text": text })),
            AgentEvent::Thinking(text) => {
                assistant(json!({ "type": "thinking", "thinking": text }))
            }
            AgentEvent::ToolStarted { id, name, input } => tool_started(id, name, input),
            AgentEvent::ToolFinished {
                id,
                output,
                is_error,
            } => tool_finished(id, output, *is_error),
            AgentEvent::FilesTouched => Value::Null,
            AgentEvent::Finished {
                input_tokens,
                output_tokens,
            } => json!({
                "type": "result",
                "subtype": "success",
                "is_error": false,
                "usage": { "input_tokens": input_tokens, "output_tokens": output_tokens },
            }),
            AgentEvent::Failed(message) => json!({
                "type": "result",
                "subtype": "error_during_execution",
                "is_error": true,
                "result": message,
            }),
        }
    }
}

fn assistant(block: Value) -> Value {
    json!({ "type": "assistant", "message": { "role": "assistant", "content": [block] } })
}

fn tool_started(id: &str, name: &str, input: &Value) -> Value {
    assistant(json!({ "type": "tool_use", "id": id, "name": name, "input": input }))
}

fn tool_finished(id: &str, output: &str, is_error: bool) -> Value {
    json!({
        "type": "user",
        "message": {
            "role": "user",
            "content": [{
                "type": "tool_result",
                "tool_use_id": id,
                "content": shorten(output),
                "is_error": is_error,
            }],
        },
    })
}

fn shorten(text: &str) -> String {
    if text.chars().count() <= MAX_TOOL_OUTPUT {
        return text.to_string();
    }
    let kept: String = text.chars().take(MAX_TOOL_OUTPUT).collect();
    format!("{}\n[Output shortened]", kept)
}

fn text_field(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn number_field(value: &Value, key: &str) -> u64 {
    value.get(key).and_then(Value::as_u64).unwrap_or(0)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn stream(kind: AgentKind, project: &Path) -> AgentStream {
        let mut stream = AgentStream::new(
            kind,
            SpawnProviderMetadata {
                provider: PROVIDER_LABEL,
                provider_credential_id: "agent:codex".to_string(),
                model: DEFAULT_MODEL.to_string(),
            },
            &project.to_string_lossy(),
            "Change the title",
        );
        stream.transcript =
            sessions::Transcript::in_dir(project.join(".sessions"), "Change the title");
        stream
    }

    fn parse(messages: Vec<String>) -> Vec<Value> {
        messages
            .iter()
            .map(|message| serde_json::from_str(message).unwrap())
            .collect()
    }

    #[test]
    fn reports_an_edit_made_by_a_shell_command() {
        let project = tempfile::tempdir().unwrap();
        let paper = project.path().join("main.tex");
        std::fs::write(&paper, "\\title{First}\nBody\n").unwrap();
        let mut stream = stream(AgentKind::Codex, project.path());

        stream.on_line(r#"{"type":"thread.started","thread_id":"thread-1"}"#);
        std::fs::write(&paper, "\\title{Second}\nBody\n").unwrap();
        let messages = parse(stream.on_line(
            r#"{"type":"item.completed","item":{"id":"item_1","type":"command_execution","command":"sed","aggregated_output":"","exit_code":0,"status":"completed"}}"#,
        ));

        let edit = messages
            .iter()
            .find(|message| message["message"]["content"][0]["name"] == "Edit")
            .expect("the edit is reported");
        let input = &edit["message"]["content"][0]["input"];
        assert_eq!(input["file_path"], paper.to_string_lossy().as_ref());
        assert_eq!(input["old_string"], "\\title{First}");
        assert_eq!(input["new_string"], "\\title{Second}");
        assert_eq!(
            messages.last().unwrap()["message"]["content"][0]["type"],
            "tool_result"
        );
    }

    #[test]
    fn a_run_reports_one_result_only() {
        let project = tempfile::tempdir().unwrap();
        let mut stream = stream(AgentKind::Codex, project.path());
        let done =
            parse(stream.on_line(
                r#"{"type":"turn.completed","usage":{"input_tokens":10,"output_tokens":2}}"#,
            ));
        assert_eq!(done[0]["subtype"], "success");
        assert_eq!(done[0]["usage"]["input_tokens"], 10);
        assert!(stream.on_exit(true, &[]).is_empty());
    }

    #[test]
    fn an_early_exit_shows_the_tools_own_error() {
        let project = tempfile::tempdir().unwrap();
        let mut stream = stream(AgentKind::Codex, project.path());
        let failed = parse(stream.on_exit(false, &["Not logged in".to_string()]));
        assert_eq!(failed[0]["is_error"], true);
        assert!(failed[0]["result"]
            .as_str()
            .unwrap()
            .contains("Not logged in"));
    }

    #[test]
    fn the_first_message_names_the_account() {
        let project = tempfile::tempdir().unwrap();
        let mut stream = stream(AgentKind::Codex, project.path());
        let init = parse(stream.on_line(r#"{"type":"thread.started","thread_id":"thread-1"}"#));
        assert_eq!(init[0]["subtype"], "init");
        assert_eq!(init[0]["session_id"], "thread-1");
        assert_eq!(init[0]["provider_credential_id"], "agent:codex");
    }

    #[test]
    fn recognises_agent_ids() {
        assert!(is_agent_id(Some("agent:codex")));
        assert!(!is_agent_id(Some("qwen")));
        assert!(!is_agent_id(None));
    }
}
