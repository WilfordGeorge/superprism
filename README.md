# SuperPrism

SuperPrism is a LaTeX writing app for Windows with an AI chat beside the editor. The chat can run Claude Code, Codex or Antigravity, using the logins already on your computer.

It is based on [ClaudePrism](https://github.com/delibae/claude-prism) 1.3.1 by delibae, under the MIT License. The editor, PDF preview, templates, Zotero link and scientific skills are their work. SuperPrism installs as a separate app, so both can stay on the same computer.

## What SuperPrism adds

- Codex and Antigravity appear in the chat's model menu when their command-line tools are installed and signed in. No API key is needed.
- Extra Codex logins kept by [Facade](https://facadecode.com) in `~/.facade-accounts/codex-*` are listed as separate accounts.
- When you switch account in the middle of a chat, the earlier conversation is passed to the new one.
- File edits are detected by comparing the project before and after each step. They reach the review screen even when an agent changes a file with a shell command.
- If the built-in LaTeX engine fails and MiKTeX or TeX Live is installed, the app tries that and keeps it when it works.

## Install

1. Download `SuperPrism-setup.exe` from the [latest release](https://github.com/WilfordGeorge/superprism/releases/latest).
2. Run it. The installer is not signed, so Windows may show an "unknown publisher" warning.
3. Open or create a project, then pick an account in the model menu under the chat box.

Claude Code and Git for Windows are still needed, because the setup screen comes from ClaudePrism and checks for them.

## Permissions

| Agent | What it may do without asking |
|---|---|
| Claude Code | Everything. ClaudePrism starts it with approval prompts off, and SuperPrism has not changed that. |
| Codex | Edit files and run commands, with writing limited to the project folder by Codex's own sandbox. |
| Antigravity | Edit files and run commands it considers safe. Other steps are refused, since it cannot ask inside the app. |

Keep each paper in its own folder, away from private files, and keep a backup.

## Logins and privacy

SuperPrism starts the official command-line tools and reads what they print. It checks that a login file exists but never opens one. Papers stay on your computer, although the text you ask about goes to the company behind the agent you chose. Saved Codex and Antigravity chats are in `%APPDATA%\SuperPrism\agent-sessions`.

## Build

GitHub builds the installer. Run the "Build Windows installer" workflow, or push a tag such as `v0.1.0` to publish a release. To work on the code, see [CONTRIBUTING.md](./CONTRIBUTING.md); [DIRECTORY_GUIDE.md](./DIRECTORY_GUIDE.md) shows where things are.

The Zotero link needs its own keys, saved as the repository secrets `ZOTERO_CONSUMER_KEY` and `ZOTERO_CONSUMER_SECRET`. Without them the rest of the app works normally.

## Licence

MIT. The original copyright notice is kept in [LICENSE](./LICENSE).
