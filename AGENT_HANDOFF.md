# Agent handoff

## State on 30 December 2026

The code for version 0.1.0 is written. On Linux, all 241 interface tests pass, and 260 of 261 backend tests pass (one more is skipped). The failing one, `test_try_create_dirs_fails_for_invalid_path`, is an original test that cannot pass for the root user. The Windows build and the installed app have not been tested yet.

## Next step

Run the "Build Windows installer" workflow, install the result on a Windows computer and work through the test list in `TODO.md`.

## Useful context

- GitHub holds the only permanent copy. Work in a temporary clone and push; the owner does not want a copy on their computer.
- `apps/desktop/src-tauri/src/agents.rs` turns each tool's JSON into the Claude Code stream format, so the original chat and review screens needed few changes.
- An agent account has an id such as `agent:codex-2` and is passed around as a provider credential. Its stored provider key is `openai-compatible:agent:codex-2`.
- Codex often edits files with PowerShell and does not report a file change. That is why the project is compared after every step.
- `codex exec resume` accepts its options only before the word `resume`. The prompt goes in through standard input.
- `agy` rejects `--effort` together with a model name that already includes a level. It takes the prompt as an argument, so very long prompts are refused with a clear message.
- Antigravity sends its reply in `text_delta` pieces.
- Google allows the unmodified Antigravity tool to run in headless mode but forbids using its login directly in other software ([Antigravity FAQ](https://antigravity.google/docs/faq/)). Keep every call going through `agy`.
- Internal names such as `@claude-prism/desktop` were left alone to make later merges from ClaudePrism easier.
