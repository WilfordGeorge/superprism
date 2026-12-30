//! Finds text files that an agent changed, whatever method it used to change them.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const MAX_FILES: usize = 2_000;
const MAX_FILE_SIZE: u64 = 2 * 1024 * 1024;
const MAX_DEPTH: usize = 8;
const TEXT_EXTENSIONS: &[&str] = &[
    "tex", "bib", "sty", "cls", "bst", "dtx", "txt", "md", "csv", "py", "r", "json", "yaml", "yml",
];
const SKIPPED_FOLDERS: &[&str] = &["node_modules", "__pycache__", "target", "build", "dist"];

#[derive(Clone, PartialEq)]
struct FileState {
    modified: Option<SystemTime>,
    size: u64,
    text: String,
}

pub(super) struct FileChange {
    pub path: PathBuf,
    /// The replaced lines, or `None` when the file is new.
    pub old_text: Option<String>,
    pub new_text: String,
}

pub(super) struct ProjectSnapshot {
    root: PathBuf,
    files: HashMap<PathBuf, FileState>,
}

impl ProjectSnapshot {
    pub(super) fn take(root: &Path) -> Self {
        let mut snapshot = Self {
            root: root.to_path_buf(),
            files: HashMap::new(),
        };
        for path in text_files(&snapshot.root) {
            if let Some(state) = read_state(&path, None) {
                snapshot.files.insert(path, state);
            }
        }
        snapshot
    }

    /// Returns the files changed since the last check and remembers their new contents.
    pub(super) fn changes(&mut self) -> Vec<FileChange> {
        let mut changes = Vec::new();
        for path in text_files(&self.root) {
            let previous = self.files.get(&path);
            let Some(state) = read_state(&path, previous) else {
                continue;
            };
            let change = match previous {
                Some(previous) if previous.text == state.text => None,
                Some(previous) => {
                    let (old_text, new_text) = changed_lines(&previous.text, &state.text);
                    Some(FileChange {
                        path: path.clone(),
                        old_text: Some(old_text),
                        new_text,
                    })
                }
                None => Some(FileChange {
                    path: path.clone(),
                    old_text: None,
                    new_text: String::new(),
                }),
            };
            self.files.insert(path, state);
            changes.extend(change);
        }
        changes
    }
}

fn read_state(path: &Path, previous: Option<&FileState>) -> Option<FileState> {
    let metadata = std::fs::metadata(path).ok()?;
    let modified = metadata.modified().ok();
    let size = metadata.len();
    if size > MAX_FILE_SIZE {
        return None;
    }
    if let Some(previous) = previous {
        if modified.is_some() && previous.modified == modified && previous.size == size {
            return Some(previous.clone());
        }
    }
    let bytes = std::fs::read(path).ok()?;
    Some(FileState {
        modified,
        size,
        text: String::from_utf8_lossy(&bytes).into_owned(),
    })
}

fn text_files(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut folders = vec![(root.to_path_buf(), 0)];
    while let Some((folder, depth)) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            // Links are skipped so that a check never leaves the project folder.
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if name.starts_with('.') || kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                if depth < MAX_DEPTH && !SKIPPED_FOLDERS.contains(&name.as_str()) {
                    folders.push((entry.path(), depth + 1));
                }
                continue;
            }
            let extension = entry
                .path()
                .extension()
                .map(|extension| extension.to_string_lossy().to_lowercase());
            if extension.is_some_and(|extension| TEXT_EXTENSIONS.contains(&extension.as_str())) {
                files.push(entry.path());
                if files.len() >= MAX_FILES {
                    return files;
                }
            }
        }
    }
    files.sort();
    files
}

/// Drops the unchanged lines at the start and end, leaving the part that differs.
fn changed_lines(old: &str, new: &str) -> (String, String) {
    let old_lines: Vec<&str> = old.lines().collect();
    let new_lines: Vec<&str> = new.lines().collect();
    let shared = old_lines.len().min(new_lines.len());
    let start = (0..shared)
        .take_while(|&index| old_lines[index] == new_lines[index])
        .count();
    let end = (0..shared - start)
        .take_while(|&index| {
            old_lines[old_lines.len() - 1 - index] == new_lines[new_lines.len() - 1 - index]
        })
        .count();
    (
        old_lines[start..old_lines.len() - end].join("\n"),
        new_lines[start..new_lines.len() - end].join("\n"),
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn finds_edits_and_new_files_once() {
        let project = tempfile::tempdir().unwrap();
        let paper = project.path().join("main.tex");
        std::fs::write(&paper, "one\ntwo\nthree\n").unwrap();
        let mut snapshot = ProjectSnapshot::take(project.path());
        assert!(snapshot.changes().is_empty());

        std::fs::write(&paper, "one\nchanged\nthree\n").unwrap();
        std::fs::write(project.path().join("refs.bib"), "@book{a}").unwrap();
        let changes = snapshot.changes();
        assert_eq!(changes.len(), 2);
        assert_eq!(changes[0].old_text.as_deref(), Some("two"));
        assert_eq!(changes[0].new_text, "changed");
        assert!(changes[1].old_text.is_none());
        assert!(snapshot.changes().is_empty());
    }

    #[test]
    fn ignores_hidden_folders_and_build_files() {
        let project = tempfile::tempdir().unwrap();
        let mut snapshot = ProjectSnapshot::take(project.path());
        std::fs::create_dir(project.path().join(".venv")).unwrap();
        std::fs::write(project.path().join(".venv/lib.py"), "x").unwrap();
        std::fs::write(project.path().join("main.aux"), "x").unwrap();
        assert!(snapshot.changes().is_empty());
    }

    #[test]
    fn isolates_the_changed_lines() {
        assert_eq!(
            changed_lines("a\nb\nc", "a\nb\nx\nc"),
            (String::new(), "x".to_string())
        );
        assert_eq!(changed_lines("a", "a"), (String::new(), String::new()));
    }
}
