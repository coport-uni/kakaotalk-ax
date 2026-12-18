# Fork Work Log

What this fork of `HyunSeob/kakaotalk-ax` has changed so far, why, and how each change was
checked. The detailed evidence is in the records under [`verification/`](verification/) and
[`design/`](design/). This page is the summary. All work happened on 2026-12-17 and
2026-12-18 on one Windows host. Rooms and people are written as `<self>` (the operator's own chat) and
`<friend>`. No names, room titles or message text are recorded.

## At a Glance

| Area | State on 2026-12-18 |
|---|---|
| Fork setup with CommonClaude | PR #3 merged; RepoSetup checks 7 to 10 still open |
| `read_attachment` could not clear the selection (#2) | Fixed and checked live; PR #5 merged |
| Photos could not be read or saved on Windows (#4) | Fixed and checked live; PR #8 merged |
| Sending to the self chat with the fixed binary (#6) | Checked live; one message sent; issue closed |
| Connecting `kax` to Claude, Quick Start in the README (#9) | Checked with Claude Code, its VS Code extension and Claude Desktop; PR #10 |
| Scrolling the room list on Windows (#7) | Not started; waiting for the operator |

The pull requests were stacked and merged into `main` in order: #3, #5, #8, then #10. The original repository received no issue, commit, pull request or comment.

## Host

| Item | Value |
|---|---|
| OS | Windows 11 Education 10.0.26100, 150 % scaling (144 DPI), two monitors |
| App | Official KakaoTalk PC, logged in, main window minimized between runs |
| Toolchain | Rust stable `x86_64-pc-windows-msvc`, Visual Studio 2022 Build Tools |
| Baseline | `kax` 1.0.11, the original release, commit `a5e1079` |

## 1. Live Test of the Original Release

The release binary of `kax` 1.0.11 was run against the live app before any change. Reading,
paging, searching, sending with `require_self`, deduplication by `operation_id`, the 13 error
paths and the MCP server all behaved as documented. Two faults were found:

- `read_attachment` failed on every photo row with `attachment_selection_not_cleared`.
- `rooms` marked two group rooms as `isSelf: true` next to the real self row.

Record: [`verification/2026_12_17_windows_live_test.md`](verification/2026_12_17_windows_live_test.md).

## 2. Fork Setup (#1, PR #3)

- The fork is the only remote (`origin`). There is no upstream remote and no sync, by the
  operator's decision.
- `external/commonclaude` is a submodule that tracks CommonClaude `main`. The fork's
  [`CLAUDE.md`](../CLAUDE.md) adds the fork-only rule, the Rust conventions (MIT names and
  comments, 100-column `rustfmt` width), the lint baselines and the live-test rules.
- `utils/scripts/rust_lint_hook.sh` checks each written `.rs` file. It checks only new files
  and files that were `rustfmt`-clean before, because 37 of the 39 original files are not.
- Baselines: `cargo test --locked` 293 passed and 1 ignored; `cargo clippy` 30 warnings.
- The `Release` workflow, which would publish to crates.io, stays off. Actions are not
  enabled in the fork, and the operator decided to make no releases for now.
- Three Windows toolchain traps found during setup were recorded in CommonClaude
  `LearnedPatterns.md` (CommonClaude PR #44, merged). The traps are: Git Bash's `link`
  hiding the MSVC linker, PowerShell variable names ignoring case, and `rustfmt --check`
  on standard input always exiting 0.

Not yet verified: RepoSetup §7 checks 7 to 10 need a new Claude Code session. The operator
approved merging with them open.

## 3. Selection Left Behind by `read_attachment` (#2, PR #5)

**Cause.** `read_attachment` selects the history with Ctrl+A to find rows, then clears the
selection with clicks at `x = 5`. Nothing is drawn there, so KakaoTalk ignores them and 906
highlighted lines stayed on screen. Diagnostics D1 to D9 in `claude_test/diag_selection`
showed that a click on the tinted part of a selected row clears it within 100 ms, whether
the click is real input or a posted message.

**Fix.** `selection_clear_point` finds a plain tinted patch left of a bubble in a selected
row. The copy path clicks there with posted messages, and `clean_view` clicks there with real
input. A clear that cannot run is reported instead of being skipped silently.

**Checked.** Zero highlighted lines after every call in `<self>` and in a one-to-one room with
`<friend>` (read only). The 13 error paths matched 1.0.11, and the tests and clippy matched
the baseline.

Records: [`design/read_attachment_selection_not_cleared.md`](design/read_attachment_selection_not_cleared.md),
[`verification/2026_12_17_read_attachment_clear_point.md`](verification/2026_12_17_read_attachment_clear_point.md).

## 4. Photo Reading on Windows (#4, PR #8)

With the selection cleared, photo reading still failed. Five faults were on the same path:

| Fault | Effect | Fix |
|---|---|---|
| The fallback drag ended 20 px from the right edge, a fixed offset that was not scaled for DPI. At 144 DPI that point is on the scroll bar | `click_target_obscured` | The drag was removed (next row) |
| A drag never selects a row on this KakaoTalk build, only text inside one bubble (diagnostics D12, D13, D15) | `attachment_position_not_verified` | Rows out of view are matched by OCR of their time labels (`time_label_offsets`), with no drag |
| `photo_boxes` split a photo wherever pale areas broke a pixel row into fragments | A two-photo row came back as a 354 x 64 strip, reported as success | Fragments inside a track join it, and a run that spans earlier fragments merges them |
| Windows recorded `kax`'s own Ctrl+A at a later tick than the one the input guard allowed | `user_input_active` with the operator's hands off | `ForegroundGuard::accept_recorded_input` accepts a recorded time from the stamp to now |
| A stopped call skipped its cleanup | Every row left selected and the history left scrolled away | `after_copy` and the scroll restore no longer stop on the guard check; both send posted messages only |

**Checked.**

- `cargo test --locked`: 305 passed and 1 ignored. That is the baseline 293 plus 12 new
  tests. The three cleanup and guard tests fail on the code before the fix.
- clippy is at the baseline of 30 warnings, none on a changed line.
- All four photo rows of `<self>` returned `ok`, and each PNG showed the whole photo set. One
  of the rows was out of view, so the call had to scroll and use the time labels.
- The MCP server returned the photo as image content.
- A mouse move injected during a call stopped it with `user_input_active`. The view was left
  with zero highlighted lines and the scroll position restored.

Record: [`verification/2026_12_17_photo_read_fix.md`](verification/2026_12_17_photo_read_fix.md).

## 5. Sending with the Fixed Binary (#6)

At the operator's request, one message was sent to `<self>` with `send_message` and
`require_self=true`, using the build of PR #5. The result was `observed_in_ax` with
`nativeSendCalls: 1`, and `send_result` returned the same. The text appeared 0 times before
the call and once after it.

## 6. Connecting `kax` to Claude (#9)

The README now opens with a Quick Start for this fork on Windows. It covers building from
source, registering the MCP server with Claude Code (`claude mcp add`) or Claude Desktop
(`claude_desktop_config.json`), installing the skill, and safety notes. It also explains why a
claude.ai browser connector does not fit a local desktop program.

**Checked.** The commands ran from a fresh clone in a scratch folder, with a scratch user
folder so that the operator's own Claude settings were not touched:

- `cargo install --path . --locked` installed `kax.exe` into `.cargo\bin`.
- `kax build` returned `"status": "built"`, and `kax status` returned `"status": "ok"`.
- `claude mcp add --scope user --transport stdio ...` registered the server.
- `claude mcp list` reported `√ Connected`.
- The skill folder copied as written.

The README image is that output, with the user folder masked.

On 2026-12-18 the same steps were done for real on the host:

- **Claude Code:** `claude mcp get` reported `√ Connected`, and a running session listed the
  skill right after the copy.
- **VS Code extension:** `/mcp` showed the server as Connected.
- **Claude Desktop (Microsoft Store build):** it read the server from
  `%APPDATA%\Claude\claude_desktop_config.json`, and its log shows "Server started and
  connected successfully" and a `tools/list` reply. The operator handled the skill upload and
  reported that it works.
- **A send through MCP:** at the operator's request, one message went to `<self>` from Claude
  Code. The result was `observed_in_ax` with `nativeSendCalls: 1`.

The whole README is now in English, by the operator's decision.

## Open Items

- **#7:** read the whole room list on Windows (`rooms(scroll=true)` is unsupported there).
  The plan is to diagnose first, without opening any room.
- **PR #3:** RepoSetup checks 7 to 10 in a new session.
- **Diagnostic D6:** the selection diagnostics at 100 % scaling. Not run, because it needs
  the display setting changed.
- **Other hosts:** photo reading is verified on this host only. Rows that share one minute,
  and so one time label, are not guessed: such a row that is out of view returns
  `attachment_position_not_verified`.
- **`isSelf` in `rooms`:** the extra `isSelf: true` rows from the live test are recorded but
  not fixed.
