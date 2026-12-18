# Live Verification of the read_attachment Clearing Fix (2026-12-17)

A record of the checks in
[`design/read_attachment_selection_not_cleared.md`](../design/read_attachment_selection_not_cleared.md)
§7.2, run on the fixed code of branch `fix/read-attachment-clear-point`
(issue #2) against the real KakaoTalk PC. Room names, window titles and
message text are left out because this repository is public: `<self>`
is the user's own chat window and `<friend>` the one-to-one room with
one friend that the operator chose.

## Summary

| Question | Answer |
|----------|--------|
| Does the fix clear the selection that `read_attachment` and the copy path leave behind? | **Yes.** 906 highlighted lines before, 0 after, in both rooms and after every call |
| Is `attachment_selection_not_cleared` gone? | **Yes.** It did not occur in any run, including one `read_attachment` that cleared the view on every scroll step |
| Did anything else change? | No regression found: tests, clippy, the 13 error paths and the read and search calls behave as before |
| Can a photo be read and saved on this host? | **NOT VERIFIED.** The next step on the same path stops first, see issue #4 |

## Setup

| Item       | Value                                                                    |
|------------|--------------------------------------------------------------------------|
| Code       | Working tree of `fix/read-attachment-clear-point` on top of `efce273`, `cargo build --release` |
| Reference  | `kax` 1.0.11 release binary, as in `2026_12_17_windows_live_test.md`     |
| Diagnostics | `claude_test/diag_selection`, built against the fixed library           |
| Host       | Windows 11 Education 10.0.26100, 150 % scaling (144 DPI)                 |
| App        | KakaoTalk PC, main window minimized at the start and again at the end    |
| Operator   | Present; hands off during the runs except where a result says otherwise  |

## Stage 1, Build and Regression

The suite runs on the mock `Win32Api`, so it shows that nothing else
broke, not that the fix works.

| Check | Result |
|-------|--------|
| `cargo build --release` | Built, `kax --version` → `kax 1.0.11` |
| `cargo test --locked` | 293 passed, 0 failed, 1 ignored, the same as the baseline |
| `cargo clippy --all-targets --locked` | 19 warnings in the library and 11 in `tests/`, 30 in all, the same as the baseline; none in the changed lines |
| `rustfmt --check --edition 2021` | No rustfmt difference falls on a changed line of `src/win32_attachment.rs` or `src/win32_engine.rs` (neither file was rustfmt-clean before); `claude_test/diag_selection/src/main.rs` is clean |

## Stage 2, the Self Chat

| Check | Result | Observed |
|-------|--------|----------|
| `D10_clear_point` | Pass | Point (475, 453), on plain tint left of the bubble, not on a bubble, link or timestamp |
| `D1_snapshot_after_copy`, fixed library | Pass | 0 highlighted lines after the copy path (906 before the fix) |
| Fixed `read_messages`, then a capture with no input | Pass | 0 highlighted lines |
| `load_more` until both image rows are in the snapshot | Pass | Rows 10 and 11 ("2 photos", "5 photos") in a 102-row snapshot |
| `read_attachment` on the image rows, PNG checks, `ocr=true` | **NOT VERIFIED** | Stops before the PNG is written, see below |
| `output_path` naming a file that already exists | Pass | Rejected with "output_path already exists", file unchanged |
| `output_path` omitted, MCP image content | **NOT VERIFIED** | Not reached, same stop |
| Capture with no input after the calls | Pass | 0 highlighted lines, after every call of this stage |
| `read_messages` paging | Pass | 5 + 5 rows with the same `snapshotId` |
| `read_many` | Pass | 1 of 1, `parallel: false` |
| `search_messages`, `close_search` | Pass | Run alternately with v1.0.11: both returned `ok` with 20 matches once; the other runs stopped with `user_input_active` (fixed) and `modal_dialog_present` (v1.0.11) |
| 13 error paths | Pass | Same `status` and `reason` as v1.0.11 in the live test; no message sent |

`read_attachment` on an image row now gets past the clearing step and
stops one step later:

- `click_target_obscured`, twice. `PhotoLocator::selected` ends its
  drag at `frame.width - 20`. At 144 DPI that is client x 878, and
  `WindowFromPoint` there returns the history's scroll bar child
  `_EVA_CustomScrollCtrl`; client x 859 is still the list. The offset
  is not scaled by DPI. Issue #4, recorded only by the operator's
  decision.
- `attachment_position_not_verified`, once, with `output_path` set to a
  new path outside the repository. The locator scrolled the history and
  matched the row to no photo; no file was written. A capture with no
  input afterwards showed the view back at the bottom with 0 highlighted
  lines, so `clean_view` cleared the selection on every scroll step.
  The likely cause is the same drag end, since a drag that ends on the
  scroll bar selects nothing, but this run did not report
  `click_target_obscured`, so it is not confirmed.

Runs stopped by the environment, not by `kax`: the Windows Start menu
covering the chat window (`click_target_obscured`), a clipboard holding
an `EnterpriseDataProtectionId` format (`clipboard_backup_failed`), the
self chat window closed between calls (`target_room_window_not_open`)
and operator input (`user_input_active`). Each was rerun.

## Stage 3, the One-to-One Room

Read only: nothing was sent. Opening the room marks its messages as
read, which the operator accepted; the room had no unread messages.

| Check | Result | Observed |
|-------|--------|----------|
| `search_rooms`, `open_room` | Pass | The room found at row 0 and opened. `open_room` returned `modal_dialog_present` because a KakaoTalk promotion balloon, an untitled window owned by the main window, was showing |
| Windows before the calls | Recorded | `windows`: `<self>` only |
| `D10_clear_point` | Pass | Point (547, 788), on plain tint left of the operator's own bubble. The friend's avatar and name lie left of every highlighted band, so the point avoids them |
| `read_messages` | Pass | 11 rows, twice. 0 highlighted lines afterwards, including the full selection that D10 had left |
| `read_attachment` | Pass, no image row | The only attachment row is an emoticon (`type: emoticon`), so the call returned `attachment_row_required` before any input, as intended. A photo read in this room is not verified |
| Windows after the calls | Pass | No profile window, image viewer or browser window opened |
| `close_room`, room search cleared | Pass | `ok`, `ok` with an empty query |

The operator closed the promotion balloon and the `<self>` window
during this stage; one `read_attachment` run stopped with
`user_input_active` meanwhile and was rerun.

## Stage 4, Wrap-up

KakaoTalk was left as found: no chat window open, main window
minimized.

## Not Verified

- Reading and saving a photo with `read_attachment` on this host:
  `status: ok`, `imagePath`, the PNG signature and size, what each PNG
  shows, `ocr=true`, `output_path` omitted, and MCP image content. These
  wait for issue #4.
- A photo read in a room with other people (the one-to-one room had no
  photo row in view).

The PR for this fix stays unmerged while these are open.
