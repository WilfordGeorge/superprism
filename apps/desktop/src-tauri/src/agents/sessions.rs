//! Keeps a local record of agent chats so they appear in the app's chat history.

use serde_json::{json, Value};
use std::io::Write;
use std::path::PathBuf;

/// Folder that holds the saved agent chats for one project.
pub(crate) fn agent_sessions_dir(project_path: &str) -> Option<PathBuf> {
    let encoded: String = project_path
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    Some(
        dirs::config_dir()?
            .join("SuperPrism")
            .join("agent-sessions")
            .join(encoded),
    )
}

/// Appends one run to the saved chat once the tool has given the chat's id.
pub(super) struct Transcript {
    folder: Option<PathBuf>,
    prompt: Option<String>,
    file: Option<std::fs::File>,
    run_id: String,
}

impl Transcript {
    pub(super) fn new(project_path: &str, prompt: &str) -> Self {
        Self::with_folder(agent_sessions_dir(project_path), prompt)
    }

    #[cfg(test)]
    pub(super) fn in_dir(folder: PathBuf, prompt: &str) -> Self {
        Self::with_folder(Some(folder), prompt)
    }

    fn with_folder(folder: Option<PathBuf>, prompt: &str) -> Self {
        Self {
            folder,
            prompt: Some(prompt.to_string()),
            file: None,
            run_id: uuid::Uuid::new_v4().simple().to_string(),
        }
    }

    /// Identifies this run, so that step ids stay unique within a continued chat.
    pub(super) fn run_id(&self) -> &str {
        &self.run_id
    }

    pub(super) fn open(&mut self, session_id: &str) {
        let valid = !session_id.is_empty()
            && session_id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        let (true, Some(folder), None) = (valid, &self.folder, &self.file) else {
            return;
        };
        if let Err(err) = std::fs::create_dir_all(folder) {
            eprintln!("[agent-session] could not create {:?}: {}", folder, err);
            return;
        }
        let path = folder.join(format!("{}.jsonl", session_id));
        match std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            Ok(file) => self.file = Some(file),
            Err(err) => eprintln!("[agent-session] could not open {:?}: {}", path, err),
        }
        if let Some(prompt) = self.prompt.take() {
            self.append(&json!({
                "type": "user",
                "timestamp": chrono::Utc::now().to_rfc3339(),
                "message": { "role": "user", "content": [{ "type": "text", "text": prompt }] },
            }));
        }
    }

    pub(super) fn append(&mut self, message: &Value) {
        if let Some(file) = &mut self.file {
            if let Err(err) = writeln!(file, "{}", message) {
                eprintln!("[agent-session] could not save a message: {}", err);
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_continued_chat_is_added_to_the_same_file() {
        let folder = tempfile::tempdir().unwrap();
        for prompt in ["first", "second"] {
            let mut transcript = Transcript::in_dir(folder.path().to_path_buf(), prompt);
            transcript.open("chat-1");
            transcript.append(&json!({ "type": "result" }));
        }
        let saved = std::fs::read_to_string(folder.path().join("chat-1.jsonl")).unwrap();
        assert_eq!(saved.lines().count(), 4);
        assert!(saved.contains("first") && saved.contains("second"));
    }

    #[test]
    fn rejects_an_id_that_could_leave_the_folder() {
        let folder = tempfile::tempdir().unwrap();
        let mut transcript = Transcript::in_dir(folder.path().join("chats"), "x");
        transcript.open("../escape");
        assert!(!folder.path().join("escape.jsonl").exists());
    }
}
