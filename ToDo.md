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

- [x] Branch `fix/read-attachment-clear-point` from `diag/read-attachment-selection`
- [x] `selection_clear_point` in `src/win32_attachment.rs` — tint constants named, lines tried from the band middle outwards; not committed until verified
- [x] `after_copy` clicks that point with posted messages, falls back to `clear_selection`, reports a skip — returns `SelectionClear`; `clean_view` turns `Skipped` into `foreground_changed`
- [x] `clean_view` clicks that point with real input, falls back to `(5, height - 8)`
- [x] `D10_clear_point` in `claude_test/diag_selection`, README row
- [x] Stage 1: release build, existing `cargo test --locked` 293 passed, clippy at or under 30 warnings — 293 passed, 0 failed, 1 ignored; library 19 warnings and 27 distinct locations, same as before the change; changed lines match rustfmt
- [ ] Stage 2, self chat (in progress): D10 point checked, D1 0 lines, `read_attachment` on both image rows with PNGs checked, `ocr=true` once, 0 lines after, regression set unchanged
- [x] Stage 3, the one-to-one room, read only: D10 point avoids the avatar before any click, `read_messages` and `read_attachment`, no new window, 0 lines after — D10 (547, 788) on plain tint left of the operator's bubble, avatar and name outside every band; `read_messages` ok twice, 0 lines after (it also cleared the selection D10 left); the one attachment row is an emoticon, so `read_attachment` returned `attachment_row_required` before any input (correct); room closed, room search cleared
- [x] Stage 4: KakaoTalk restored, verification record, PR in the fork with `Closes #2` — docs/verification/2026_12_17_read_attachment_clear_point.md, commits 3f80c72, 5226df5, 6a199e2, PR #5 (base `chore/commonclaude-setup`), comments on #2 and #4; not to be merged while photo saving is NOT VERIFIED

Plan update (2026-12-17, operator): keep `cargo test --locked` as a record even though it runs on the mock. Stage 2 also checks saving the photo: `output_path` set, omitted and already existing; PNG signature and size against the response; what each PNG shows (single photo or one cell of a multi-photo row); MCP image content. PNGs stay in the scratch directory.

Stage 2 progress (2026-12-17): D10 marked (475, 453), on plain tint left of the bubble; D1 with the fixed library 0 highlighted lines (906 before); fixed `read_messages` then a capture with no input, 0 lines; `load_more` brought image rows 10 and 11 into the snapshot. The four `read_attachment` runs stopped with `user_input_active` twice and `click_target_obscured` twice, because the Windows Start menu, not opened by Claude, covered the chat window; not yet judged. Separate finding: `load_more` returned `user_input_active` after 61 s with no input, although it had loaded 31 more rows.

Stage 2 progress, continued (2026-12-17): the Start menu was closed with Escape after checking that the foreground was `SearchHost`, so the chat window got the key's focus back unchanged. `read_attachment` on row 10 then still returned `click_target_obscured`. Cause found: `PhotoLocator::selected` ends its drag at `(frame.width - 20, bottom)`; at 144 DPI that is client x 878, and `WindowFromPoint` there returns the history's scroll bar child `_EVA_CustomScrollCtrl` (client x 859 is still the list). The fixed offset of 20 px is not scaled by DPI. This is a second, pre-existing fault on the same path, reached now that `clean_view` succeeds. Then the self chat window was found closed with no `kax` call in between; testing paused to ask the operator.

Stage 2 progress, continued (2026-12-17): the operator closed the self chat window. Operator decision: record the scroll bar fault only (issue #4, design note §8), so the photo saving checks stay NOT VERIFIED on this host. Checked with the fixed binary: `output_path` naming an existing file is rejected ("output_path already exists") and the file is unchanged; `read_messages` paging 5 + 5 with the same `snapshotId`; `close_search` ok; `read_many` 1 of 1, `parallel: false`; a capture after these calls shows 0 highlighted lines. `search_messages` returned `partial` / `search_result_not_observed` (5 matches in 11 rows), unlike `ok` / `result_limit` on 41 rows in the live test; the comparison runs against v1.0.11 were all stopped by `user_input_active` (operator input 16 ms before a check), so it is not yet known whether this differs from v1.0.11. Paused.

Stage 2 progress, continued (2026-12-17): at the operator's request, tried `read_attachment` with `output_path` in an operator folder outside the repository. It did not reach the photo: `load_more` and `read_messages` stopped with `clipboard_backup_failed` because the clipboard held an `EnterpriseDataProtectionId` format next to the text, which `kax` cannot back up and restore. This is `kax` protecting the clipboard, unrelated to the fix. No file was written to the folder. Waiting for the operator to replace or clear the clipboard. Expected even then: the stop at the drag end of issue #4, which comes before the file is written.

Stage 2 progress, continued (2026-12-17): the operator cleared the clipboard. The retry into the operator folder still did not reach the photo: the self chat window was closed again, so `load_more` and `read_messages` returned `target_room_window_not_open`; reopening it with `open_room` returned `user_input_active` (operator input 31 ms before the next check). No file was written to the folder. Waiting for the operator to keep hands off for one run.

Stage 2 progress, continued (2026-12-17): retry with the operator's hands off. `open_room` ok; `load_more` returned `user_input_active` (no operator input known; idle read 93 ms right after the call, which may be `kax`'s own synthetic input), so the snapshot had 11 rows; `read_messages` ok, image row 10. `read_attachment` on row 10 with `output_path` in the operator folder returned `attachment_position_not_verified`: the locator scrolled the history and matched row 10 to no photo. No file was written. A capture with no input afterwards shows the view back at the bottom and 0 highlighted bands, so `clean_view` cleared the selection on every scroll step and the `attachment_selection_not_cleared` stop of #2 did not occur. Likely the same drag end on the scroll bar as #4 (a drag that ends there selects nothing), but not confirmed: this run did not report `click_target_obscured`.

Stage 2 progress, continued (2026-12-17): regression set with the fixed binary. The 13 error paths give the same status and reason as v1.0.11 in the live test (e1 `room_not_in_exposed_list`, e2 and e5 `target_room_window_not_open`, e3 and e4 the `outcome_unknown` validation messages, e6 and e7 `failed` validation, e8 to e13 the five `*_unsupported` reasons, e14 rejected by the CLI); no message was sent. `search_messages` alternated fixed, v1.0.11, fixed, v1.0.11: fixed #1 `ok` 20 matches; v1.0.11 #1 `modal_dialog_present` (no modal left afterwards, `windows` lists only the self chat); fixed #2 `user_input_active` (operator idle 12 s before the call); v1.0.11 #2 `ok` 20 matches. Both binaries return `ok` with 20 matches, so the earlier `partial` was not caused by the fix. The response files were not saved (PowerShell `` overwrote ``, LP Q3); the console output is the record. Stage 2 is done except the photo saving checks, NOT VERIFIED (#4).

Stage 3 notes (2026-12-17): `open_room` opened the room but returned `modal_dialog_present` because a KakaoTalk promotion balloon (an untitled window owned by the main window) was showing; Claude did not open or touch it, the operator closed it and the self chat window. A first `read_attachment` stopped with `user_input_active` while the operator did so. No window was left open; the main window was minimized again as before the tests. No message was sent and no message text is recorded here.

## 2026-12-17 | Send one test message to the self chat (operator request)

No code change. Text given by the operator, sent once with `require_self=true`; not recorded here.

- [x] Restore the main window, open the self chat
- [x] `send_message` once, check `send_result` and exactly one new row
- [x] Close the window, minimize the main window again
Result: `observed_in_ax` (`new_text_occurrence_and_empty_composer`), `nativeSendCalls: 1`, `send_result` the same; the text occurs 0 times before and once after. Window closed, main window minimized.
GitHub issue: #6 (closed after the check).

## 2026-12-17 | Fix the photo drag end (#4), then check room list scrolling on Windows

Operator decisions: fix #4 first and verify a real photo save in the self chat only; then test room list scrolling with a diagnostic, without changing `kax`, and decide on implementing it afterwards. Waiting for the operator's approval of this plan.

Part A, issue #4 (see LP R1, W4):
- [x] Branch `fix/photo-drag-dpi` from `fix/read-attachment-clear-point` (it needs the fix of #5)
- [x] Measure with no input: `D11_scrollbar_edge` in `claude_test/diag_selection` walks `WindowFromPoint` along the history's right edge and reports where `_EVA_CustomScrollCtrl` begins at 144 DPI; README row
- [x] Fix `PhotoLocator::selected`: drag end inset from the right edge becomes a named constant at 96 DPI, scaled by DPI, and checked against the measurement; no change to the `Win32Api` trait — `DRAG_END_RIGHT_INSET` 20 px at 96 DPI via `drag_end_x`: x 868 at 144 DPI
- [x] Stage 1: `cargo test --locked` (record), clippy at or under 30, changed lines rustfmt-clean — 293 passed, 1 ignored; 19 + 11 = 30 warnings, none in `win32_attachment.rs`; no rustfmt hunk on changed lines
- [x] Stage 2, self chat only: `read_attachment` on rows 10 and 11 with `output_path` in the scratch directory: `status: ok`, PNG signature, size equals `width` and `height`, what each PNG shows; `ocr=true` once; `output_path` omitted once; MCP `kakaotalk_ax_read_attachment` returns image content; 0 highlighted lines after; PNGs never committed — rows 6 to 9 `ok`, see `docs/verification/2026_12_17_photo_read_fix.md`
- [x] Verification record, commit, PR in the fork with `Closes #4`; restore KakaoTalk — PR #8

Part B, room list scrolling (new issue):
- [ ] Read how Windows `rooms` reads the list (`room_controls`, `list_rows`) and how macOS `rooms(scroll=true)` pages, stops and restores
- [ ] Diagnostic in `claude_test/`: wheel the main window's room list page by page, OCR each page, merge rows, detect the end, wheel back and check the first rows match the start; no room is opened, so nothing is marked read; README row
- [ ] Write the result in `docs/design/`, then ask the operator whether to implement `rooms(scroll=true)` on Windows
GitHub: part A plan posted on #4; part B is issue #7. Both wait for the operator's approval.

D11 at 144 DPI (self chat, client width 898): the history ends at x 876 at three heights; `_EVA_CustomScrollCtrl` covers x 877 to 897 (21 px, 14 px at 96 DPI). The old drag end x 878 was 2 px inside it; the scaled end x 868 is 8 px left of it.

Stage 2 progress (2026-12-17), self chat now has photo rows 6 (3 photos), 7 (2), 8 (1), 9 (1): row 8 `ok`, PNG signature, 315 x 177 equals the response and the bubble, shows the photo. Row 7 with `ocr=true` `ok` but 354 x 64, a strip across both cells, not the photo: a wrong crop reported as success. Row 9 with `output_path` omitted: `attachment_position_not_verified` after 15 s. Row 6: `user_input_active` twice, about 1 s into the call. 0 highlighted lines after every call. New experiment `D12_drag_input_stamp` (one drag like `PhotoLocator::selected`): the drag passes `visible_point` with the new end, and `GetLastInputInfo` after it equals the guard's own tick, so the drag does not trip `user_input_active`; but the drag from `(5, top)` selects nothing, the same ignored left margin as #2, which explains `attachment_position_not_verified`. The chat window's client width changed from 898 to 568 between runs without a `kax` call. Paused to ask the operator.

Plan update (2026-12-17, operator): the operator moved and resized the chat window, so row 6's `user_input_active` was operator input. Scope of #4 grows:

- [x] `D13_drag_start`: compare drag starts (the old `(5, top)`, left of the photo above it, left of the photo inside the row) by the bands `selected_ranges` sees, as `selected` does; clear with a posted click inside the row afterwards — no start selects a row; `D15_drag_motion` added: no motion does either
- [x] `D14_photo_boxes` with no input: `photo_boxes` on the current view, crops saved, to find why row 7 (2 photos) gave a 354 x 64 strip — cause found offline with `claude_test/diag_photo_boxes`
- [x] Fix the drag start in `PhotoLocator::selected` and the cause of the wrong crop; named constants scaled by DPI — crop fixed in `photo_boxes`; the drag was removed instead of fixed (operator decision below)
- [x] Redo stage 1 and stage 2 on rows 6 to 9

Progress (2026-12-17): the PC was locked (Windows lock screen in the foreground), so `open_room` returned `foreground_unavailable`; the main window was minimized again. Offline instead: new `claude_test/diag_photo_boxes` runs `photo_boxes` on the saved D12 capture (144 DPI, 568 x 923). Before the fix, the two-photo row broke into nine tracks, because pale areas split rows into fragments whose ends moved more than the 11 px tolerance; only the 354 x 64 strip (y 297 to 361) passed the filters, and the 2:50 single photo got no box. Fix in `photo_boxes`: a fragment also joins a track it lies inside, and a run that spans earlier fragments merges them, both only within the run gap (5 rows at 144 DPI); hits count distinct rows; the numbers became named constants. After it: 354 x 176, 315 x 177 and 315 x 177, crops checked by eye. Three new tests in `tests/win32_rows.rs` (inside fragment, top fragments, bubble 8 rows above stays separate). Stage 1 again: 296 passed, 1 ignored; clippy 19 + 11 = 30; no rustfmt hunk on changed lines. Still open: D13 (drag start), D14 live, stage 2, all waiting for the PC to be unlocked.

Live results (2026-12-17, PC unlocked, operator hands off): D14 on the live view gives the same three boxes as the offline run. `D13_drag_start` (starts `(5, top)`, left of the photo above it, left of the photo inside the row) and `D15_drag_motion` (small steps beside, across, and over the text row below) select no row with any start or motion; over the text row the drag selects only the text inside the bubble. So on this KakaoTalk build a drag selects text inside a bubble, never a row, and the slow path of `PhotoLocator::in_view` cannot bind a photo on this host. Stage 2 with the new `photo_boxes`: row 7 (`ocr=true`) `ok` 354 x 176, both photos; row 8 `ok` 315 x 177; row 9 (`output_path` omitted) `user_input_active` once at 535 ms, then `ok` 315 x 177 into `%TEMP%\kax-attachment-*.png` on retry; all three PNGs checked by eye. Row 6 (3 photos, cut off at the top, needs the wheel and the slow path): `user_input_active` after 9.2 s, and the history was left scrolled up with every row still selected by Ctrl+A: the error skipped `after_copy` and `restore`, which both start with `guard.check()`. Recovered by closing and reopening the self chat (0 bands). Candidate for the false `user_input_active`: `input_stamp` treats a modifier reported down by `GetAsyncKeyState` as user input, which a late key-up of kax's own Ctrl+A could trigger; not confirmed. KakaoTalk restored (self chat closed, main window minimized). Paused to ask the operator how to handle the slow path, the cleanup on errors and the false `user_input_active`.

Plan update (2026-12-17, operator): fix all three in this PR; replace the drag fallback with OCR of the time labels.

- [x] (3) False `user_input_active`: build a traced copy of `kax` outside the repository that logs `last_input`, the allowed ticks and the modifier state at every `user_input_active` site; reproduce on row 6 of the self chat; fix the cause in `ForegroundGuard`, with a unit test — `accept_recorded_input`
- [x] (2) Cleanup on errors: after Ctrl+A, `after_copy` runs on every path; `restore` of the wheel position runs even when the guard check fails (posted wheel, no input); unit tests with the fake host where the original tests have one — `after_copy` and `wheel_unchecked`
- [x] (1) Replace the drag fallback in `PhotoLocator::in_view`: OCR the time label beside each Ctrl+A band and match it to the rows' `timeText`, with a rule for rows that share a minute; no drag; unit tests — `time_label_offsets`
- [x] Redo stage 1 and stage 2 on rows 6 to 9 (row 6 needs the wheel), MCP image content, 0 lines after — 305 passed; rows 6 to 9 `ok`, MCP image, 0 lines, cleanup after injected input
- [x] Verification record, `claude_test/README.md` rows for D13 and D15, commit, PR with `Closes #4`; restore KakaoTalk — PR #8 (base `fix/read-attachment-clear-point`)

Progress (2026-12-17):
- (3) cause found with a traced build outside the repository: `keys [65] stamp=36498343 sent_at=36498359 last=36498359`. Windows recorded the guard's own Ctrl+A at the tick of the send, not at the stamp, whenever `GetTickCount` moved on in between. Fix: `ForegroundGuard::accept_recorded_input` takes a recorded time from the stamp to now as the guard's own, after `keys`, `click` and every `drag` send. Tests: `own_keys_recorded_at_a_later_tick_are_not_user_input`, `input_recorded_before_the_stamp_still_counts_as_user_input`.
- (2) `after_copy` no longer stops on the guard check (posted messages only); `restore` wheels back with `wheel_unchecked`. Tests: `selection_is_cleared_even_when_user_input_follows_the_copy`, `attachment_search_stopped_by_user_input_restores_the_scroll_position`. All three new tests fail on the pre-fix copy and pass now.
- (1) The drag fallback, `selected()`, `drag_end_x` and `DRAG_END_RIGHT_INSET` are removed. `time_label_offsets` OCRs the view once (enlarged twice) and keeps the band offsets at which every labelled band shows a row with that `timeText`; `ClockTime::parse` accepts a label alone, with the colon optional after a 오전/오후/AM/PM marker. Offline OCR of the D14 capture read `오후 1:51`, `오후 2:48`, `오후 2:49` and `오후 250`; a label beside a text bubble merged with the bubble text and is ignored. Tests: two in `tests/win32_rows.rs` for the offsets, one for `ClockTime`, two in `tests/win32_operations.rs`; the old success test now shows every row's band.
- Stage 1: 305 passed, 1 ignored; clippy 19 + 11 = 30, none on changed lines; no rustfmt change on changed lines.

## 2026-12-17 | README Quick Start for connecting kax to Claude, and a record of the fork's work

- [x] Check every connection step against the official Claude Code and Claude Desktop docs and `claude mcp add --help`: MCP registration, skill location, Desktop config file, and why a claude.ai web connector cannot run a local stdio server — code.claude.com mcp, setup and skills pages, modelcontextprotocol.io local servers page, support.claude.com skills and custom connectors
- [x] Branch `docs/readme-claude-connect` from `fix/photo-drag-dpi` (the docs describe the fixes in PR #8); gh issue — #9
- [x] `README.md`: a Quick Start near the top for this fork on Windows: prerequisites, clone with submodules, `cargo install --path . --locked`, `kax status`, then connect to Claude Code (`claude mcp add`, skill folder) and Claude Desktop (config file), why the claude.ai web connector does not fit, and the safety notes (opening a room marks it read, hands off during calls, approve sends). Keep the original sections; add a link to the work record — in English (operator), image of terminal output only in `docs/media/quickstart_terminal.png` (operator)
- [x] `docs/fork_worklog.md`: what the fork has done so far: setup, issues and PRs with their state, causes found, fixes, verification results, open items; links to the verification records; no names, room names or message text
- [x] `docs/README.md`: add the new document's row
- [x] Verify: run the Quick Start commands from a fresh clone in the scratchpad (install into a scratch root, `kax status`); register the server with local scope in a scratch folder, check `claude mcp get`, remove that entry; check every claim in the worklog against the ToDo, PRs and records — fresh clone built in 53 s, `kax build` built, `kax status` ok; registration done with a scratch user folder instead (operator settings untouched, nothing to remove), `claude mcp list` `√ Connected`; links resolve
- [x] Commit, push, PR (base `fix/photo-drag-dpi`) with the verification output — 04601ae, PR #10; NOT VERIFIED: Claude Desktop (2b) and the VS Code extension listing, not run on this host

Plan update (2026-12-18, operator): the README must always be written in English. Translate the whole `README.md`, including the original Korean sections, in PR #10.

- [x] Translate every Korean section of `README.md` into English; keep commands, links, tool names and the original install sections, and mark those as installing the original release — the summary and 8 sections; the ax-api reference and the skill are marked as written in Korean
- [x] Check that no Korean remains except literal app strings, that every link resolves, and that no fact changed in translation — only `나와의 채팅`, quoted and explained; 8 relative links resolve; same URLs and the same 18 tool names as before; limits and reason codes present
- [x] Commit and push to `docs/readme-claude-connect`; update the PR #10 body — 923c349

Plan update (2026-12-18, operator): merge PRs #3, #5, #8 and #10 into `main`, after verifying PR #10's open items on this host. RepoSetup checks 7 to 10 of PR #3 stay open, and the operator accepted that.

- [x] Install `kax` for real with `cargo install --path . --locked` (`%USERPROFILE%\.cargo\bin\kax.exe`, not there before) — `kax 1.0.11`, `kax status` ok
- [x] Register it with Claude Code (`--scope user`), copy the skill to `%USERPROFILE%\.claude\skills\kakaotalk-ax`, `claude mcp list`; the operator checks `/mcp` in a new VS Code extension session
- [x] Claude Desktop: back up `claude_desktop_config.json` to the scratchpad, add the server, restart, check the MCP log; the skill upload is in the app's UI
- [x] Record the results in PR #10 and the work log
- [x] Merge in order with merge commits, moving each base to `main`; check that no workflow ran; tick ToDo — #3 7d55fe8, #5 1cdf202, #8 806e9b5, 0 workflow runs; #10 last, with this commit

Progress (2026-12-18): settings backed up to the scratchpad (`backup_20261218`). Registered with Claude Code using the extension's bundled `claude.exe` (no `claude` on `PATH`): `claude mcp get` shows `Scope: User config`, `Status: √ Connected`. Skill copied (3 files). This running session listed the `kakaotalk-ax` skill right after the copy, with no restart. Claude Desktop is the Microsoft Store build, is running, and reads `%APPDATA%\Claude\claude_desktop_config.json` (no `mcpServers` yet, written by the app today). Editing it while the app runs could be overwritten, so this waits for the operator to quit the app. Skill zip for the upload: `kakaotalk-ax-skill-upload.zip` in the scratchpad.

Progress (2026-12-18): the operator's `/mcp` view in the VS Code extension shows `kakaotalk-ax` under User as Connected. At the operator's request, one message was sent to `<self>` through the MCP tools of this session: `open` ok with `isSelf: true`, `send` `observed_in_ax`, `nativeSendCalls: 1`. `close` was blocked once by `user_input_active`; on the retry the window was already closed. With Claude Desktop quit, `mcpServers` was added to its config file, every other key unchanged. Waiting for the operator to start the app and upload the skill.

## 2026-12-21 | Connect kax to Claude Desktop on this PC (operator request)

- [x] Check this host: toolchain, `kax.exe`, Claude Desktop config, KakaoTalk process — no Rust, no Build Tools, no `kax.exe`; Claude Desktop (Store build) has no `mcpServers`
- [x] Check the KakaoTalk build against the Windows backend — 26.11.0.552, `KakaoTalkUI.exe`, Qt 6; only `Qt6103QWindowIcon` and `_q_titlebar` windows, while `win32_engine.rs` needs `EVA_Window_Dblclk` and `kakaotalk.exe`, so every call would fail
- [x] gh issue — #12
- [x] Operator decision: port the backend to the Qt6 build (UI Automation survey first), or connect from a PC with the classic `KakaoTalk.exe` — port it (operator, 2026-12-21), goal: restore the original features on this PC

## 2026-12-21 | Port the Windows backend to the Qt6 KakaoTalk build (#12) — plan

Operator request: work on this PC from now on; port `kax` to KakaoTalk 26.11 (Qt6,
`KakaoTalkUI.exe`) and restore the original features, then use it from Claude Desktop.
Live tests use only the self chat, with the operator's hands off the keyboard and mouse.
Each phase is its own branch and PR (under about 400 lines where possible), verified live
before its commit.

- [x] Install the toolchain on this PC: rustup (stable 1.100.1, msvc) and VS 2022 Build Tools (C++); init the `external/commonclaude` submodule; baseline `cargo test --locked` — 305 passed, 1 ignored
- [x] Read-only UIA survey of the Qt6 build: main window, room list, friends tab, self chat window, composer; restore the app afterwards — `docs/design/qt6_uia_survey.md`; app restored (chat closed, main window minimized again)
- [x] Phase 0: PR with the survey document and its `docs/README.md` row — PR #13 (open)
- [x] Phase 1: UIA foundation: a `UiaApi` trait over the element tree with a COM implementation and a fake for tests; pick the Qt backend at run time when `KakaoTalkUI.exe` runs, keep the classic backend. Live rows: `--version`, `--help`, `build`; `status`, `ax-windows` — PR #14 (open)
- [x] Phase 2: `rooms`, `folders`, `open_room`, `close_room`; self-chat detection. Live rows: `rooms` with the main window minimized (`main_window_not_visible`, as before; no automatic restore), `rooms` after restore, `rooms` `isSelf` (Finding 2: group rows must be `false`), `open_room` `require_self=true`, `close_room`, `user_input_active` guard — PR #15 (open)
- [x] Phase 3: `read_messages` from `CommonChatItemDelegate` rows, snapshots, scrolling. Live rows: paging with one `snapshotId`, made-up `snapshot_id`, `ax-read` CLI — PR #16 (open)
- [x] Phase 4: `send_message` / `send_result` through `SendEngine` (composer ValuePattern, `전송`). Live rows: `send_message` `require_self=true`, `send_result`, same `operation_id`, same id with other text; Finding 3 behaviour unchanged (shared code, out of scope) — PR #21 (open)
- [ ] Phase 5: `search_rooms`, `load_more`, `search_messages`, `close_search`, `read_many`, `members`. Live rows: `search_rooms` and clearing, `load_more` (also more than one page, not covered before), `search_messages` / `close_search`, `read_many`
- [ ] Phase 6: `read_attachment`. Live rows: date row (`attachment_row_required`), image row, `ocr=true` (not covered before), off-screen row with scroll restore as in the #4 record; Finding 4 (calls 3 s apart and back to back)
- [ ] Phase 7: MCP `initialize`, `tools/list` (18 tools), `tools/call`; the 13 error paths; register with Claude Desktop on this PC; skill, README and ax-api reference; record `docs/verification/<date>_qt6_live_test.md` in the same table form as `2026_12_17_windows_live_test.md`

Acceptance (operator, 2026-12-21): the result table of `docs/verification/2026_12_17_windows_live_test.md` is the gate. Each phase ends only when its rows pass on the Qt build. Expected differences are recorded, not hidden (e.g. `rooms` `textExact: true` instead of OCR). `friends`, `open_friend_chat` and `friend_avatar` stay unsupported on Windows, as in the original; adding them is a separate decision.

## 2026-12-21 | Phase 1 of #12: UIA foundation, backend switch, `build` / `windows`

- [x] `src/uia_api.rs`: element tree model, `qml_class` (suffix-free class match), `UiaApi` trait, `qt_processes`
- [x] `src/uia_live.rs`: COM vtable client (slots from `UIAutomationClient.h` 10.0.26100.0), no new dependency
- [x] `src/qt_engine.rs`: `build`, `windows`; other tools validate like `win32_engine`, then `qt_build_unsupported`; send tools through `SendEngine` with a stub adapter (journal only, nothing sent, no new record)
- [x] `src/backend.rs`: `SwitchBackend` picks the Qt backend per call while `KakaoTalkUI.exe` runs
- [x] `tests/qt_windows.rs` (14 tests, temporary journal roots); `ax-api.md` codes `qt_build_unsupported`, `uia_unavailable`, `uia_element_unavailable`
- [x] Gates: `cargo test --locked` 319 passed, 1 ignored; clippy 22 distinct warnings on `main` and after, none new; new files rustfmt-clean, `backend.rs` keeps only its 5 earlier hunks
- [x] Live, no input: `--version`, `--help`, `build` built, `status` / `ax-windows` ok (`processId` 27560, 0 windows, main window minimized), `ax-read --limit -1` ValueError, `ax-call rooms` `qt_build_unsupported`
- [x] Live with a chat window: operator opens the self chat by hand; `ax-windows` normal, minimized (UIA), after close (UIA); minimize the main window again — operator asked Claude to open it: double-click after moving the cursor over the row (two direct double-clicks opened nothing); `<self>` listed `minimized: false`, then `true`, then gone; main window minimized again
- [x] Commit, push, PR (stacked on PR #13) with the output; tick Phase 1 above — f26a866, PR #14

Progress (2026-12-21): first full run failed `ax_read_negative_limit_returns_exit_1_and_json_value_error` and `an_old_completion_marker_rechecks_skipped_records_on_first_use`. Both spawn the real `kax`, which on this PC reached the Qt backend while `KakaoTalkUI.exe` ran: argument and journal errors must come before app access. Fixed with the classic validation in every tool and `SendEngine` for the send tools. First live run panicked: `bool::then_some` built and released a null `ComPtr`; fixed with `then`.

## 2026-12-21 | Phase 2 of #12: `rooms`, `open_room`, `close_room` on the Qt6 build

Operator: continue with phase 2. Gate rows of `docs/verification/2026_12_17_windows_live_test.md`: `rooms` minimized and restored, `rooms` `isSelf` (Finding 2), `open_room` `require_self=true`, `close_room`, `user_input_active` guard.

- [x] Probe: posted mouse messages (move, click, double-click) open the self chat without moving the cursor; posted wheel scrolls the list 120 px per notch — survey §2 updated
- [x] `uia_api` / `uia_live`: composer and body values for Edit elements, `close_window`, `post_double_click`, `post_wheel`, `window_at`, `idle`, `last_input`
- [x] `src/qt_rooms.rs`: room row label split (title, `<n>명`, `새로운 메시지 <n>개`, `알림 꺼짐`, message, time; self row), visible rows
- [x] `src/qt_room_ops.rs`: `rooms` (visible rows, query filter), `open_room` (label prefix match, wheel into view and back, input check before every posted message, title or self check of the new window), `close_room` (empty composer only); `folders` and the `folder` / `scroll` options stay unsupported as in the classic backend
- [x] `tests/qt_rooms.rs` (23 tests); `ax-api.md`; `claude_test/diag_qt_wheel` and its README row
- [x] Gates: `cargo test --locked` 342 passed, 1 ignored; clippy 22 distinct, none new; new files rustfmt-clean; `lib.rs` and `backend.rs` keep only their earlier hunks
- [x] Live: `rooms` minimized `main_window_not_visible`; restored 6 rows, `textExact: true`, 1 `isSelf` row; `open_room 나와의 채팅 require_self=true` opened (and `alreadyOpen` twice); `close_room` closed, then `alreadyClosed`; unread counts of the other rows unchanged; self row out of view: scrolled in, opened, scroll restored
- [x] Live: `user_input_active` with the operator moving the mouse during `open_room` — `blocked` / `user_input_active`, no chat window opened
- [x] Commit, push, PR stacked on #14; correct the `lib.rs` rustfmt line in PR #14 — c178557, PR #15; PR #14 body corrected

Progress (2026-12-21): the first scroll test failed: `open_room` posted wheel notches that did not move the list, then the list moved later, far past the row (stopped with `room_not_in_exposed_list`, list displaced; put back by hand). `claude_test/diag_qt_wheel` showed the cause: posted from a thread that is not DPI aware, the wheel point is rescaled and misses the list. Fixed by posting from a per-monitor DPI-aware thread; also added `room_list_obscured` (another window at the wheel point) and `room_list_scroll_not_observed` (a notch that did not move the row), and a 0.35 s settle for the 190 ms scroll animation. Retest passed. An earlier guess that the Windows Start menu covered the list was wrong.

## 2026-12-21 | Phase 3 of #12: `read_messages` on the Qt6 build

Operator: continue with phase 3. Gate rows of `docs/verification/2026_12_17_windows_live_test.md`: `read_messages` paging with one `snapshotId` (`sender`, `dateText`, `timeText` present), a made-up `snapshot_id` (`ValueError`), `ax-read` CLI.

- [x] Probe (`claude_test/diag_qt_history`, self chat, text masked): message rows are `CommonChatItemDelegate` children of the chat window, named `<body>, <time>` or `사진, 묶어보내기 <n>장, <time>`; some rows have no delegate node and show only their balloon or image group; each wheel notch moves the rows 120 px; a row scrolled out of view can keep a stale rectangle
- [x] `src/qt_messages.rs`: rows inside the message viewport, merged across wheel steps by their measured shift; text from the body `TextArea` value, images as `attachment` rows; `isSelf` from the balloon side
- [x] `read_messages`: scroll to the newest row, collect `offset + limit` rows upwards, restore the scroll; `snapshotId` from the newest viewport rows; classic paging fields and `snapshot_changed`
- [x] Tests with a fake chat window (`tests/qt_messages.rs`, 21 tests); `ax-api.md`; survey §3 note; `claude_test` README row
- [x] Gates: `cargo test --locked` 363 passed, 1 ignored; clippy 22 distinct, none new; new files rustfmt-clean; `lib.rs` and `win32_rows.rs` keep only their earlier hunks
- [x] Live, self chat only: pages of 5 at offsets 0, 5, 10 with one `snapshotId`, equal to one read of 11; made-up `snapshot_id` `failed` / `ValueError`, well-formed made-up id `snapshot_changed`; `ax-read --limit 3` 3 items; scroll restored after every call; a read of 60 reached the date separator, `dateText` on every newer row, times in order on both sides
- [x] Commit, push, PR stacked on #15; tick Phase 3 above and on #12 — e329059, PR #16

Progress (2026-12-21): the first live gate failed: page 2 returned `snapshot_changed` and page 1 did not restore the scroll. A row has its delegate node in some sightings and not in others, so its time, label and rectangle changed between frames; rows are now matched by their content group and merged across sightings. The second run placed a photo row among older text rows: three photos of one size paired with each other at wrong shifts; the shift a notch should make now wins when a row shows it. No date row was found at first: the separator is a `Control` group inside a row named with a word before the date, and was read as `unclassified`. Single photos (`ChatLogContentPhoto`) were added. The date search was cut from 15 to 3 steps after it cost about 8 s per call without reaching the separator.

## 2026-12-21 | Phase 3 of #12, follow-up: `read_messages` in other rooms

Operator: reading other rooms is fine (sending stays in the self chat). Covers the PR #16 limits "others' balloons only unit-tested" and "sender names not read".

- [x] Pick a group room with no unread messages (no read state changes); probe its message rows with `claude_test/diag_qt_history` (shapes only): a team chat; bodies are bare `TalkObjectText` Edits, others' rows are named `<sender>, <body>, <time>`
- [x] Read sender names from the row name (`senderSource: "row"`); `isSelf` from the left and right gaps instead of the centre line; bodies from any Edit; team chat rows (`팀채팅, <title>, ...`) give the bare title (`teamChat`)
- [x] Tests (`qt_messages` 22, `qt_rooms` 24), `ax-api.md`, survey §3; gates: `cargo test --locked` 365 passed, 1 ignored; clippy 22 distinct, none new; changed files rustfmt-clean
- [x] Live: `read_messages` in that room: 12 of 26 rows, 0 unclassified, others `isSelf: false` with a sender, own `isSelf: true`, times in order, scroll restored; self chat gate rerun unchanged (same `snapshotId`); push to PR #16, update #17

Progress (2026-12-21): the first `open_room` of the team chat stopped with `target_room_title_mismatch` (window closed again; the room had no unread messages): its row label starts with `팀채팅`, which the title split kept. The first read of the room had 20 of 23 rows `unclassified`: its bodies are `TalkObjectText` Edits without a balloon, which the parser did not take as bodies.

## 2026-12-22 | Live testing rule: reads in any room, sends in the self chat (#18)

Operator: write the 2026-12-21 permission into `CLAUDE.md`.

- [x] `CLAUDE.md` Live App Testing rule 1: sends only to the self chat; reads in any room, preferring rooms with no unread messages; records that leave this PC show only shapes
- [x] Commit, push, PR stacked on #16

## 2026-12-22 | Phase 4 of #12: `send_message`, `send_result` on the Qt6 build (#20)

Operator: continue with phase 4. Gate rows of `docs/verification/2026_12_17_windows_live_test.md`: `send_message` `require_self=true` (`observed_in_ax`, `nativeSendCalls: 1`, exactly one message in the chat afterwards), `send_result` (same outcome, read only), same `operation_id` (`deduplicated: true`, `nativeSendCalls: 0`), same id with other text (rejected). Sends go to the self chat only.

- [x] `UiaApi::set_value` and `UiaApi::invoke` (Value and Invoke patterns) in the live COM client; defaults for fakes
- [x] Probe (`claude_test/diag_qt_send`, self chat): SetValue sets the composer exactly (line break included) and enables `전송`; clearing disables it; Invoke on `전송` sent one test message and emptied the composer; `read_messages` showed it as the newest own row
- [x] `src/qt_send.rs`: prepare (open chat window, not minimized, empty composer, `require_self`, baseline of the newest 6 row signatures), dispatch (set, read back, `전송` enabled, no user input, Invoke), confirmation from the newest 10 rows after the baseline's newest occurrence and an empty composer
- [x] Tests (`tests/qt_send.rs`, 16 tests; `tests/qt_windows.rs` refused send without a journal record); `ax-api.md`; survey §3; `claude_test` README row
- [x] Gates: `cargo test --locked` 381 passed, 1 ignored; clippy 22 distinct, none new; changed files rustfmt-clean
- [x] Live, self chat only: the gate rows above, a two-line text, and a draft in the composer preserved (`existing_draft_preserved`, draft unchanged) — `observed_in_ax` with `nativeSendCalls: 1` (8.6 s and 7.8 s), `send_result` the same from the journal, `deduplicated: true` with 0 calls, other text `ValueError`, draft kept, exactly one of each test message afterwards
- [x] Commit, push, PR stacked on #19; tick Phase 4 above and on #12 — fb96bd2, PR #21

Not run live: `require_self=true` refused in a room that is not the self chat, because a fault there would send a message to other people; covered by `require_self_refuses_a_room_that_is_not_the_self_chat`.

## 2026-12-22 | Operator requests: a message to a friend, a message to the self chat through MCP

Operator: send a short message to a friend's 1:1 room; then, before that, send `MCP로 보냄` to the self chat through the MCP server. Uses the phase 4 build of #20; no code change.

- [x] Look up the friend's room (read only): not among the 6 visible rows of the room list
- [x] `open_room` by exact title: `room_not_in_exposed_list` (the row is outside the rows Qt keeps loaded; `search_rooms` is phase 5); nothing opened or sent, main window minimized again
- [x] Self chat through `kax mcp` (stdio JSON-RPC): `initialize`, `tools/list` 18 tools, `kakaotalk_ax_open` `isSelf: true`, `kakaotalk_ax_send` `observed_in_ax` with `nativeSendCalls: 1` (9.4 s), `kakaotalk_ax_read` shows it as the newest own row, `kakaotalk_ax_close` ok; main window minimized again
- [x] Message to the friend: waits for the operator to open that chat window by hand (or for `search_rooms` in phase 5); it would be the first live send outside the self chat — sent after #22 opened the room through the search: `observed_in_ax`, `nativeSendCalls: 1`, newest row own

## 2026-12-22 | Phase 5a of #12: `search_rooms`, and `open_room` through the room search (#22)

Operator: automate opening a room that `open_room` cannot reach (the classic backend typed the title into the chat list's search box); continue with phase 5. Reads in any room are allowed; sends only on the operator's request.

- [x] Probe (shapes only, nothing sent): `통합검색 Ctrl+F` shows an Edit `TextField` `채팅방, 참여자 검색` with a `GrayIconButton` `닫기` (the main window's own `닫기` is a `ControlButton`); SetValue filters `ChatRoomList` in place; an empty value shows the whole list; `닫기` hides the field; `나와의 채팅` finds no row
- [x] `src/qt_room_search.rs`: search state, show / set / hide through Value and Invoke, rows settled over up to 2 s; `search_rooms` (empty query clears and hides); `open_room` falls back to the search for `room_not_in_exposed_list` (not for `require_self`), matches only an exact split title, restores the search state (`roomSearchUsed`, `roomSearchRestored`); `rooms` reports `searchOpen` and `searchQuery`
- [x] Tests (`tests/qt_rooms.rs` 30 tests: 6 new, the missing-room test now searches first); `tests/qt_windows.rs` drops `search_rooms` from the not-ported list; `ax-api.md`; survey §2
- [x] Gates: `cargo test --locked` 387 passed, 1 ignored; clippy 22 distinct, none new; changed files rustfmt-clean
- [x] Live: `search_rooms` with a friend's name and clearing; `open_room` of that friend's room (outside the loaded rows) through the search, search state restored; then the operator's pending message to that room (logged in the entry above) — 6 rows, one exact title; cleared `searchOpen: false`; opened with `roomSearchUsed: true`, `roomSearchRestored: true`; message `observed_in_ax` in 4.5 s
- [x] Commit, push, PR stacked on #21 — f032287, PR #23

## 2026-12-22 | Live gaps of Qt6 phases 1-5a before merging (#24)

Operator: continue with what earlier phases left unverified; merge the PRs that are verified. Sends only to the self chat; in the friend's room only a local draft was set and removed.

- [x] #13 merged (docs only, clean Testing). Deleting its branch closed #14 instead of retargeting it; the branch was pushed back, #14 reopened and based on `main`, then the branch deleted again. Retarget the next PR before deleting a merged base from now on
- [x] #21: `require_self` is checked before the composer (6abd46f); live in the friend's room with a local draft: `self_chat_unverified`, draft unchanged and removed
- [x] #21: `outcome_unknown` live in the self chat (a draft put in right after the send kept confirmation from finishing), then `send_result` `observed_in_ax`
- [x] #21: mouse input during a send (1 px `mouse_event` jiggle): `user_input_active`, nothing sent
- [x] #14: `modal_dialog_present` live with a KakaoTalk `MenuWindow` (`컨텍스트 메뉴`) open from `설정`: `rooms` and `send_message` blocked; after closing it `rooms` ok
- [x] #16: 1:1 room read of 40: 9 of 10 others' rows with the friend as `sender` (`row`), 1 `not_own_layout`; emoticon attachments; `topReached` not reached. Found `scrollRestored: false` with every row back in place (`claude_test/diag_qt_restore`): an edge row created by the scroll, an emoticon row back without its delegate. Restore check now judged by row places (4960b9c); live 40, 10 and self chat 11 all `scrollRestored: true`
- [x] #23: a search left open is put back by `open_room` (`roomSearchRestored: true`, same query); unit test for `room_search_not_observed`
- [x] Gates on the top branch: `cargo test --locked` 392 passed, 1 ignored; clippy 22 distinct, none new; changed files rustfmt-clean
- [x] Update the PR bodies; ask the operator about what cannot run here (login screen, lock mode, the classic app, a message arriving from someone else, two rooms with one title) and about the active Release workflow before merging #14 onwards — operator: accept them as documented limits, no release

## 2026-12-22 | Merge the Qt6 stack, check `kax` from Claude Code, register it in Claude Desktop

Operator: do not release; merge every PR into `main`; check by sending a message to the self chat from Claude Code; register the server in Claude Desktop.

- [x] Release workflow disabled (`gh workflow disable Release`: `disabled_manually`), matching the Fork-Only Rule; no run started by the merges
- [x] Merged #14, #15, #16, #19, #21, #23 into `main` with merge commits, retargeting each next PR to `main` before its base branch was deleted; merged branches deleted locally and on `origin`
- [x] `main` (22d7d97): `cargo test --locked` 392 passed, 1 ignored
- [x] `cargo install --path . --locked` (`kax 1.0.11`); `claude mcp add --scope user` `kakaotalk-ax`: `Connected`
- [x] Headless Claude Code session allowed only the `kakaotalk-ax` tools: open the self chat with `require_self`, send one line, read, close — `observed_in_ax` with one send, newest row own, window closed
- [x] Claude Desktop: `mcpServers.kakaotalk-ax` added to `%APPDATA%\Claude\claude_desktop_config.json` (other keys unchanged, backup kept outside the repository)
- [x] Claude Desktop restarted by the operator (quit from the tray; closing the window only hides it): log `Connected to kakaotalk-ax (18 tools)`, `kax mcp` started by Desktop
- [x] ToDo entry and PR (#25)

## 2026-12-22 | Login screen live check of #14 (#27)

Operator: the app is logged out right now; verify what needs the login screen. Read-only calls plus one self-chat send that must be refused; no input to the login window.

- [x] Before the fix, logged out: `windows`, `rooms`, `search_rooms`, `open_room`, `read_messages`, `send_message` all `blocked` with `main_window_not_visible`, not the documented `not_logged_in`
- [x] `claude_test/diag_qt_login/dump_top.ps1`: the logged-out app shows a top-level `LoginWindow` instead of `MainWindow` (login fields and buttons, a `TalkMsgBox` after a login elsewhere)
- [x] `LOGIN_WINDOW_CLASS`; `QtUiaBackend::app` returns `not_logged_in` when a process shows the login window and no main window; test `the_login_window_instead_of_a_main_window_is_not_logged_in`; survey §1; `claude_test` README row
- [x] Gates: `cargo test --locked` 393 passed, 1 ignored; clippy 14 distinct warning lines before and after, none in the changed files; changed files rustfmt-clean
- [x] Live, logged out, new build: the six calls all `blocked` with `not_logged_in`; the refused send left no journal record (`send_result`: `Unknown AX operation_id`)
- [x] Live, after the operator logs in again: `windows` and `rooms` ok with the new build — `windows` ok (1 window, readable), `rooms` ok (6 rows)
- [ ] Commit, push, PR, merge; reinstall `kax` for Claude Code and Claude Desktop

