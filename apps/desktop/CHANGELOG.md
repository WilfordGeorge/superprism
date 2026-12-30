# Changelog

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [0.1.0] - 2026-12-30

First version, based on ClaudePrism 1.3.1.

### Added

- Codex and Antigravity in the chat, through their own command-line tools and existing logins.
- A choice of Codex account, with the earlier conversation passed on when the account changes.
- Review of every text file an agent changes, including changes made by shell commands.
- Saved Codex and Antigravity chats in the history list.
- A second attempt with MiKTeX or TeX Live when the built-in LaTeX engine fails.

### Changed

- The name, icon, app ID and settings folder, so SuperPrism installs beside ClaudePrism.
- The installer no longer needs administrator rights.
- Open files are no longer reloaded while an agent is working, which kept some edits out of the review screen.

### Removed

- ClaudePrism's update check, which would have replaced SuperPrism with the original.
- The macOS and Linux builds.
