# Windows Live Test of kax 1.0.11 (2026-12-17)

A check of the `kax` 1.0.11 release against the README and
`skills/kakaotalk-ax/references/ax-api.md`, run on a real logged-in
KakaoTalk PC. Room names, the user's own window title and message text
are left out because this repository is public. `<self>` stands for
the title of the user's own chat window.

## Setup

| Item        | Value                                                                   |
|-------------|-------------------------------------------------------------------------|
| Binary      | `kax-windows-x86_64.zip` from release `v1.0.11`, SHA-256 `23615b41…6cef`, matches `checksums.txt` |
| Source      | Commit `a5e1079`. Not built locally: no MSVC linker on the host         |
| Unit tests  | Not run locally. GitHub CI run `48241995922` on `a5e1079`: `cargo test --locked` passed on `windows-latest` and `macos-latest` |
| Host        | Windows 11 Education 10.0.26100, 150 % scaling                          |
| Displays    | Primary 2560×1440 landscape, secondary 1440×2560 portrait at the left   |
| App         | KakaoTalk PC, main window minimized at the start                        |
| Operator    | Present, hands off the keyboard and mouse except where noted            |

## Results

| Area                                   | Result | Observed                                                                                         |
|----------------------------------------|--------|--------------------------------------------------------------------------------------------------|
| `--version`, `--help`, `build`         | Pass   | `kax 1.0.11`, 7 subcommands, `build` → `"status": "built"`                                       |
| `status`, `ax-windows`                 | Pass   | Found the KakaoTalk process, 0 open chat windows                                                 |
| `rooms` with the main window minimized | Pass   | `blocked` / `main_window_not_visible`, as `win32_engine.rs` intends                              |
| `rooms` after `ShowWindow(SW_RESTORE)` | Pass   | 8 rows, `textExact: false`, `source: windows_ocr`, no room opened                                |
| `rooms` `isSelf`                       | Caveat | 2 group rooms reported `isSelf: true` beside the real self row. See Findings 2                   |
| `search_rooms` and clearing it         | Pass   | 6 matches for a query, list restored with an empty query                                         |
| `open_room` with `require_self=true`   | Pass   | Opened the self chat and returned its raw title, `isSelf: true`                                  |
| `read_messages` paging                 | Pass   | 11 rows, pages of 5 with the same `snapshotId`, `sender`, `dateText` and `timeText` present      |
| `read_messages` with a made-up `snapshot_id` | Pass | `failed` / `ValueError`: "A current read_messages snapshot_id is required"                  |
| `ax-read` CLI                          | Pass   | 3 items                                                                                          |
| `load_more` `pages=1`                  | Pass   | Exposed rows 11 → 41, `historyComplete: false`, `endOfHistory: null`                             |
| `search_messages`, `close_search`      | Pass   | `searchVerified: true`, `stopReason: result_limit`, `appSearchUsed: true`                        |
| `read_many`                            | Pass   | `parallel: false`, 1 of 1 succeeded                                                              |
| `read_attachment` on a date row        | Pass   | `blocked` / `attachment_row_required`                                                            |
| `read_attachment` on an image row      | **Fail** | `blocked` / `attachment_selection_not_cleared` on both image rows, on every attempt. See Findings 1 |
| `send_message` `require_self=true`     | Pass   | `observed_in_ax`, `nativeSendCalls: 1`, exactly one message in the chat afterwards               |
| `send_result`                          | Pass   | Same outcome, read only                                                                          |
| `send_message`, same `operation_id`    | Pass   | `deduplicated: true`, `nativeSendCalls: 0`                                                       |
| `send_message`, same id, other text    | Pass   | Rejected: "operation_id is already bound to another target or message"                           |
| Error paths, 13 calls                  | Pass   | Missing room, closed window, bad id, empty text, unknown id, `limit=0`, 6 macOS-only methods, unknown method |
| MCP `initialize`, `tools/list`, `tools/call` | Pass | Server `kakaotalk-ax 1.0.11`, 18 tools as in the README table                              |
| `close_room`                           | Pass   | Self chat closed, 0 open windows                                                                 |
| `user_input_active` guard              | Pass   | Calls stopped when the operator typed during them                                                |

## Findings

1. **`read_attachment` fails with `attachment_selection_not_cleared`.**
   The history rows stayed highlighted after the calls returned. A
   screen sample of a highlighted row was `(127, 141, 152)` against a
   background of `(186, 206, 224)`, which matches the overlay test in
   `selection_overlay` (68.2 % of the background) within 1 per channel.
   Moving the chat window fully onto the primary display, at 600×820
   logical pixels, did not change the result. Analysis and fix options:
   [`docs/design/read_attachment_selection_not_cleared.md`](../design/read_attachment_selection_not_cleared.md).
2. **`isSelf` false positives in `rooms`.** `self_badge_present` counts
   slate-grey pixels where the "me" badge sits on the avatar. Two group
   rooms whose avatars contain grey areas passed the count. Sending is
   not affected: `send_message` checks `require_self` separately.
3. **Validation errors in `send_message` report `outcome_unknown`.** A
   bad `operation_id` or an empty text is rejected before anything is
   sent, yet the status is `outcome_unknown`. The README tells agents
   to call `send_result` with the same id on `outcome_unknown`, and for
   these cases that call can only fail.
4. **Back-to-back calls after a failure.** A call made right after a
   failed `read_attachment` returned `user_input_active`. With a 3 s
   pause it passed. The synthetic clicks of the failed call appear to
   count as user input for the next call.

## Not Covered

- `read_attachment` with `ocr=true`, because no image could be located.
- `load_more` with more than one page.
- Rooms other than the self chat, so that no messages were marked read.
