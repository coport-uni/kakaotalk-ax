@external/commonclaude/CLAUDE.md

# kakaotalk-ax (coport-uni fork)

Project rules for this fork. By CommonClaude `CLAUDE.md` §1, the rules
below win over the imported common rules wherever the two disagree.

## Overview

This repository is a fork of `HyunSeob/kakaotalk-ax`: a single native
binary (`kax`) that reads, searches and sends KakaoTalk messages
through the official desktop app, as a CLI and as an MCP server. The
project README in [`README.md`](README.md) belongs to the original
project and describes the tool itself.

## Environment

| Item       | Detail                                                    |
|------------|-----------------------------------------------------------|
| Host       | Windows 11, Git Bash and Windows PowerShell 5.1           |
| Toolchain  | Rust stable, `x86_64-pc-windows-msvc`, edition 2021       |
| Linker     | Visual Studio 2022 Build Tools, C++ workload (`link.exe`) |
| App        | Official KakaoTalk PC, logged in, same desktop session    |
| Hook tools | bash, jq, gh (see RepoSetup.md §6 Prerequisites)          |

`cargo` works from both PowerShell and Git Bash once the Build Tools
are installed: `rustc` locates the Visual Studio linker itself, so
`where.exe link` finding nothing is normal. Without the Build Tools,
`rustc` falls back to whatever `link.exe` is on `PATH`, which in Git
Bash is the GNU coreutils `link`, and every link step fails with the
misleading `link: extra operand`. That message means the Build Tools
are missing.

## Fork-Only Rule

Work happens only in `coport-uni/kakaotalk-ax`.

1. **Never create issues, commits, pull requests, comments or releases
   in `HyunSeob/kakaotalk-ax`.**
2. The only git remote is `origin`, the fork. Do not add the original
   repository as a remote, and do not sync from it.
3. Pass `-R coport-uni/kakaotalk-ax` to every `gh issue` and `gh pr`
   command. On a fork, `gh` otherwise defaults to the parent
   repository.
4. The fork's `Release` workflow is disabled. It bumps the version,
   creates a GitHub release and publishes to crates.io on every push to
   `main` that touches `src/`, `Cargo.toml` or the install scripts. Do
   not re-enable it.

## Rust Conventions

The MIT CommLab style of CommonClaude §2 applies to Rust as follows.

| Element             | Style                   | Example                  |
|---------------------|-------------------------|--------------------------|
| Variable, function  | `snake_case`            | `clean_view`             |
| Module, file        | `snake_case`            | `win32_attachment.rs`    |
| Type, trait, enum   | `UpperCamelCase`        | `PhotoLocator`           |
| Constant, static    | `SCREAMING_SNAKE_CASE`  | `SELECTION_CLEAR_SECS`   |

- **Line width** follows the project's `rustfmt` default of 100
  columns. This overrides the 80-column limit of CommonClaude §2. The
  original code is formatted at 100 columns, and reformatting it would
  turn every change into a whole-file diff.
- **Doc comments** (`///`) on every public item state what it does and
  why, in complete English sentences. Add `# Errors` for a function
  that returns `Result`, and `# Panics` if it can panic.
- **Comments** explain context or a non-obvious choice. Pixel offsets,
  colour ratios and timeouts get a named constant with a comment that
  says where the value comes from (CommonClaude §5.2, no magic
  numbers).
- **Errors** keep the existing `KaxError::blocked("<reason>")` codes.
  A new reason code is also documented in
  `skills/kakaotalk-ax/references/ax-api.md`.

## Linting and Tests

Before any commit that touches Rust code, run these and keep the output
for the PR (CommonClaude §5.1):

```powershell
cargo test --locked
cargo clippy --all-targets --locked
rustfmt --check --edition 2021 <each new or changed .rs file>
```

These replace the `ruff` steps of CommonClaude §6 for Rust files.

- `cargo test --locked` must pass. Baseline on 2026-12-17: 293 passed,
  1 ignored.
- `cargo clippy` must not report more warnings than before the change,
  and none in the lines the change touches. Baseline on 2026-12-17 with
  clippy 0.1.88: 30 distinct warnings, 19 in the library and 11 in
  `tests/`. The original CI does not run clippy, so
  `-- -D warnings` fails before any change and is not a gate yet.

The original code was never run through `rustfmt`: on 2026-12-17, 37 of
the 39 files in `src/` and `tests/` differed from `rustfmt` 1.8.0
output, so `cargo fmt --check` fails before any change. Do not run
`cargo fmt` on the whole crate as a side effect of another task.
Reformatting it is a separate task with its own issue. Until then, a new
file must be `rustfmt`-clean, and an edit must not break a file that
was clean before it.

The `post-write-lint.sh` hook from CommonClaude only checks Python
files.
[`utils/scripts/rust_lint_hook.sh`](utils/scripts/rust_lint_hook.sh)
applies the rule above to each written `.rs` file when it is registered
in `.claude/settings.local.json`.

## Live App Testing

Changes to the Windows backend are verified against the real KakaoTalk
app, which counts as hardware under CommonClaude §5.1.

1. Send only to the user's own chat ("나와의 채팅"). Reads may use
   any room (operator, 2026-12-21). Prefer rooms with no unread
   messages, because opening a room marks its messages as read.
   Records that leave this PC (docs, issues, PRs) show only the shape
   of what was read: no names, room titles or message text.
2. The user must not touch the keyboard or mouse during a run. Input
   during a call returns `user_input_active`.
3. Leave at least 3 seconds between calls. Synthetic input from a
   failed call can trip `user_input_active` in the next one.
4. Restore the app afterwards: close the windows the test opened and
   minimize the main window again if it was minimized before.

## Repository Layout

| Path                     | Purpose                                              |
|--------------------------|------------------------------------------------------|
| `src/`, `tests/`         | Original project code and its CI tests               |
| `skills/`                | Original agent skill and AX API reference            |
| `external/commonclaude/` | Rules and hooks, submodule tracking `main`           |
| `utils/scripts/`         | Helper scripts, see `utils/README.md`                |
| `docs/`                  | Design notes and verification records, see `docs/README.md` |
| `claude_test/`           | One-off diagnostics, see `claude_test/README.md`     |
| `ToDo.md`                | Append-only task log (CommonClaude §4)               |
