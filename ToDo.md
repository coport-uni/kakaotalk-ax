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

## 2026-12-17 | Diagnose the read_attachment selection failure (#2)

Target: issue #2, experiments of `docs/design/read_attachment_selection_not_cleared.md` §5. Method: `claude_test/diag_selection`, a one-off program on the `kax` library, run on the self chat only with the operator hands off. Purpose: find which of H1 to H4 holds and pick a fix. The operator approved in chat. Implementing the fix is not part of this entry.

- [x] Branch `diag/read-attachment-selection` from `chore/commonclaude-setup`
- [x] `claude_test/diag_selection` with `probe`, D1 to D5 and D7 to D9, listed in `claude_test/README.md`
- [x] Run each experiment in a freshly reopened chat window — every clearing path clicks at x = 5, where no row is drawn; a click inside a highlighted row clears it within 100 ms, real or posted; Escape closes the chat window
- [ ] D6 at 100 % scaling — not run, needs the display setting changed; low priority now that the cause is known
- [x] Results in the design note §5 and on issue #2, fix F6 chosen — 7028149
- [x] Restore KakaoTalk: windows closed, main window minimized again
- [x] `cargo test --locked` after adding the package: 293 passed, unchanged

## 2026-12-17 | Fix the read_attachment clearing point (#2) — plan

Target: issue #2, fix F6 with F4. Method and checks: `docs/design/read_attachment_selection_not_cleared.md` §7. Operator decisions: real-environment verification only, no new tests on the mock `Win32Api`; stage 3 in the operator's one-to-one room with one friend (named in chat, not recorded here). Waiting for the operator's approval of this plan.

- [ ] Branch `fix/read-attachment-clear-point` from `diag/read-attachment-selection`
- [ ] `selection_clear_point` in `src/win32_attachment.rs`
- [ ] `after_copy` clicks that point with posted messages, falls back to `clear_selection`, reports a skip
- [ ] `clean_view` clicks that point with real input, falls back to `(5, height - 8)`
- [ ] `D10_clear_point` in `claude_test/diag_selection`, README row
- [ ] Stage 1: release build, existing `cargo test --locked` 293 passed, clippy at or under 30 warnings
- [ ] Stage 2, self chat: D10 point checked, D1 0 lines, `read_attachment` on both image rows with PNGs checked, `ocr=true` once, 0 lines after, regression set unchanged
- [ ] Stage 3, the one-to-one room, read only: D10 point avoids the avatar before any click, `read_messages` and `read_attachment`, no new window, 0 lines after
- [ ] Stage 4: KakaoTalk restored, verification record, PR in the fork with `Closes #2`

Plan update (2026-12-17, operator): keep `cargo test --locked` as a record even though it runs on the mock. Stage 2 also checks saving the photo: `output_path` set, omitted and already existing; PNG signature and size against the response; what each PNG shows (single photo or one cell of a multi-photo row); MCP image content. PNGs stay in the scratch directory.
