# Directory guide

| Path | Contents |
|---|---|
| `README.md` | What the app does, how to install it and what each agent may do |
| `TODO.md`, `AGENT_HANDOFF.md`, `AGENT_SWITCH_PROMPT.md` | Project state for the next session |
| `apps/desktop/CHANGELOG.md` | Changes in each version |
| `apps/desktop/src/` | Interface (React and TypeScript) |
| `apps/desktop/src/lib/agent-accounts.ts` | Tells agent logins apart from API providers |
| `apps/desktop/src/lib/latex-compiler.ts` | Chooses the LaTeX engine and falls back when one fails |
| `apps/desktop/src-tauri/src/` | Backend (Rust) |
| `apps/desktop/src-tauri/src/agents.rs` | Runs an agent and translates its output |
| `apps/desktop/src-tauri/src/agents/codex.rs` | Codex accounts, options and events |
| `apps/desktop/src-tauri/src/agents/antigravity.rs` | Antigravity options and events |
| `apps/desktop/src-tauri/src/agents/changes.rs` | Finds files an agent changed |
| `apps/desktop/src-tauri/src/agents/sessions.rs` | Saves agent chats |
| `.github/workflows/build-windows.yml` | Builds the Windows installer |
