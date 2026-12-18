# ToDo

Append-only task log (CommonClaude `CLAUDE.md` §4).

## 2026-12-17 | Fork setup with CommonClaude and photo-read analysis

Target: the `coport-uni/kakaotalk-ax` fork of `HyunSeob/kakaotalk-ax`.
Method: CommonClaude `RepoSetup.md`. Purpose: work on the Windows
`read_attachment` failure found in a live test, under the CommonClaude
workflow. The operator decided: work in the fork only, no upstream
sync, no issues, commits or PRs in the original repository; MIT
conventions for Rust names, comments and docs, with the project's
100-column `rustfmt` width.

- [x] Fork to `coport-uni`, `origin` = fork, issues enabled, `gh` default repository = fork
- [x] Remove the `upstream` remote
- [x] Folders `external/`, `utils/`, `docs/`, `claude_test/`
- [x] `external/commonclaude` submodule tracking `main`
- [x] `utils/scripts/sync_commonclaude.sh`, generated `.claude/settings.json`
- [x] Root `CLAUDE.md`: import line plus fork, Rust, lint and live-test rules
- [x] `utils/scripts/rust_lint_hook.sh`, registered in `.claude/settings.local.json`
- [x] Folder READMEs, `.gitignore` additions
- [x] `docs/verification/2026_12_17_windows_live_test.md`
- [x] `docs/design/read_attachment_selection_not_cleared.md`
- [x] RepoSetup §7 checks 1 to 6 — all as expected, output in PR #3
- [ ] Disable the `Release` workflow in the fork
- [x] Visual Studio Build Tools, then `cargo test --locked` from PowerShell — installed by the operator; 293 passed, 1 ignored; clippy baseline 30 warnings recorded in CLAUDE.md
- [x] Issue for the `read_attachment` failure in the fork — #2 (setup: #1)
- [x] Commit, push and PR in the fork — de31131, PR #3 (not merged: open items below)

Operator decision (2026-12-17): no releases for now. Keep Actions inactive in the fork; if Actions are enabled later, disable the `Release` workflow first.
