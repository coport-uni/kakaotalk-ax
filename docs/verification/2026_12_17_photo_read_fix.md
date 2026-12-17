# Live Verification of the Photo Read Fix (2026-12-17)

A record of how issue #4 was diagnosed and fixed on branch
`fix/photo-drag-dpi`, and of the checks run against the real KakaoTalk
PC. It continues
[`2026_12_17_read_attachment_clear_point.md`](2026_12_17_read_attachment_clear_point.md),
whose photo-saving rows were NOT VERIFIED. Room names, window titles
and message text are left out because this repository is public:
`<self>` is the user's own chat window. Only that chat was used.

## Summary

| Question | Answer |
|----------|--------|
| Can a photo be read and saved on this host? | **Yes.** All four photo rows of `<self>` return `ok`, and each PNG shows the whole photo set of its message |
| Why did a two-photo row come back as a 354 x 64 strip? | `photo_boxes` split a photo wherever pale areas broke a pixel row into fragments. Fixed |
| Why did reads stop with `attachment_position_not_verified`? | The fallback drag selects nothing on this KakaoTalk build. Replaced with OCR of the time labels |
| Why did `user_input_active` occur with the operator's hands off? | Windows recorded kax's own Ctrl+A at a later tick than the stamp the guard allowed. Fixed |
| What did a stopped call leave behind? | Every row selected and the history scrolled away. Both are now cleaned up |

## Setup

| Item        | Value                                                                    |
|-------------|--------------------------------------------------------------------------|
| Code        | Working tree of `fix/photo-drag-dpi` on top of `94f227b`, `cargo build --release --locked` |
| Diagnostics | `claude_test/diag_selection` (D11 to D15), `claude_test/diag_photo_boxes` (offline), a traced copy of `kax` built outside the repository |
| Host        | Windows 11 Education 10.0.26100, 150 % scaling (144 DPI), chat window on a second monitor |
| App         | KakaoTalk PC; main window minimized at the start and again at the end    |
| Chat        | `<self>`: rows 6 to 9 are photos (3, 2, 1 and 1 photos), row 10 is text |
| Operator    | Present; hands off during the runs except where a result says otherwise  |

## Findings

### 1. The drag end sat on the scroll bar

`D11_scrollbar_edge` walks `WindowFromPoint` along the history's right
edge. At 144 DPI, with a client width of 898, the history ends at x 876
at three heights. The scroll bar, class `_EVA_CustomScrollCtrl`, covers
x 877 to 897, 21 px (14 px at 96 DPI). The old drag end
`width - 20` = 878 was 2 px inside it. Scaling the inset by DPI moved it
8 px left of the bar. Finding 3 later removed the drag altogether.

### 2. Pale areas split a photo into fragments

`photo_boxes` grows a rectangle from per-row runs of non-background
pixels. A run joined a track only when both of its ends matched the
track's within 11 px. A pale wall or curtain inside a photo breaks a
row into fragments whose ends move further than that, so the photo
became many short tracks. `diag_photo_boxes` on a saved 568 x 923
capture showed this:

| Photo row | Tracks before | Box before | Box after |
|-----------|---------------|------------|-----------|
| 2:48 PM, 2 photos | 9 | 354 x 64, a strip (y 297 to 361) | 354 x 176 (y 263 to 439) |
| 2:49 PM, 1 photo | 1 | 315 x 177 | 315 x 177 |
| 2:50 PM, 1 photo | several | none | 315 x 177 (y 660 to 837) |

The fix lets a fragment join a track it lies inside, and lets a run
that spans earlier fragments merge them. Both are allowed only when the
run directly follows them (within the 5-row run gap at 144 DPI), so that
separate messages stay apart. Coverage now counts distinct rows. The
numbers became named constants.

### 3. A drag never selects a row on this build

`PhotoLocator` binds a photo to its row from the Ctrl+A bands, and
needs to know which row the first visible band shows. When the view did
not reach the top or the bottom of the chat, it fell back to dragging
across each photo and matching the copied text. Every drag selected
nothing:

| Experiment | Drag | Rows selected |
|------------|------|---------------|
| D12 | `(5, top)` to the scaled end, one jump through the photo centre | 0 |
| D13 | Starts at `(5, top)`, left of the photo above it, left of it inside the row | 0, 0, 0 |
| D15 | 12 px steps beside and below the photo, and straight across it | 0, 0 |
| D15 | 12 px steps across the text row below | 0 rows; only the text inside the bubble was selected |

On this KakaoTalk build a drag selects text inside one bubble and never
a row. The fallback could not succeed here, so it was removed.
`time_label_offsets` replaces it. It reads the view once with WinRT OCR
(enlarged twice), puts each line that is a time label alone on its
band, and keeps the band offsets at which every labelled band shows a
row with that `timeText`. A unique offset binds the photo; otherwise the
search goes on, and ends in `attachment_position_not_verified`. Offline
OCR of the capture read `오후 1:51`, `오후 2:48`, `오후 2:49` and
`오후 250` (colon lost) beside the photos. The label beside the text
bubble merged with the bubble's text and is ignored.

### 4. kax's own Ctrl+A counted as user input

`ForegroundGuard` stamps its input with `GetTickCount` and treats any
other `GetLastInputInfo` time as user input. A traced build, run on row
6 with the operator's hands off, logged:

```
TRACE keys [65] stamp=36498343 sent_at=36498359 last=36498359
TRACE check at src\win32_engine.rs:978:19 last=36498359 tick=36498640 allowed=[36475953, 36498343]
```

The tick moved on (15.6 ms steps) between the stamp and the send, and
Windows recorded the keyboard input at the later tick, so the guard's
own Ctrl+A failed `check`. The fix, `accept_recorded_input`, takes a
recorded time from the stamp to now as the guard's own after `keys`,
`click` and every `drag` send.

### 5. A stopped call left the history selected and scrolled

When that check failed, `after_copy` returned before its clearing click
and `restore` before its first wheel step, because both began with
`guard.check()`. The history stayed scrolled up with every row
selected. Both now run without the check: they send posted messages
only and move no cursor.

## Stage 1, Build and Regression

| Check | Result |
|-------|--------|
| `cargo build --release --locked` | Built |
| `cargo test --locked` | 305 passed, 0 failed, 1 ignored (baseline 293 + 12 new) |
| New tests on the pre-fix code | `own_keys_recorded_at_a_later_tick_are_not_user_input`, `selection_is_cleared_even_when_user_input_follows_the_copy` and `attachment_search_stopped_by_user_input_restores_the_scroll_position` fail; all pass on the fix |
| `cargo clippy --all-targets --locked` | 19 warnings in the library and 11 in `tests/`, 30 in all, the same as the baseline; none on a changed line |
| `rustfmt --check --edition 2021` | No rustfmt difference falls on a changed line of the six changed Rust files; both `claude_test` programs are clean |

## Stage 2, the Self Chat

Run after closing and reopening `<self>`, which starts at the bottom.

| Check | Result | Observed |
|-------|--------|----------|
| Highlighted lines before the calls | Pass | 0 |
| Row 6, 3 photos, cut off at the top | Pass | `ok`, 354 x 355, all three photos, `scrollRestored: true`, 2.0 s (needs the wheel and the time labels) |
| Row 7, 2 photos, `ocr=true` | Pass | `ok`, 354 x 176, both photos, `ocrPerformed: true`, `ocr: ""` (no text in the photos) |
| Row 8, 1 photo | Pass | `ok`, 315 x 177, the photo |
| Row 9, `output_path` omitted | Pass | `ok`, 315 x 177, temporary PNG in `%TEMP%`, the photo |
| PNG signature and size | Pass | Every file starts with the PNG signature; each size equals the response's `width` and `height` |
| MCP `kakaotalk_ax_read_attachment`, row 8 | Pass | `isError: false`; content is a text item with `status: ok` and an `image/png` item of 116,880 bytes with a PNG signature |
| Highlighted lines after the calls | Pass | 0; the view is back at the bottom |
| Row 6 stopped by input at 0.9 s and at 1.4 s | Pass | A 1 px mouse move sent from outside kax during the call: `user_input_active` both times (after 1.85 s in the second), then 0 highlighted lines and a capture identical, byte for byte, to the one before the calls |

The PNGs show the operator's photos and stay outside the repository.
The second stopped call ended 1.85 s after it began, which fits a stop
after at least one wheel step, but the trace was not running, so the
wheel step itself was not observed. The mock test
`attachment_search_stopped_by_user_input_restores_the_scroll_position`
covers that path.

## Not Covered

- Rows sent in the same minute as their neighbours, where only the last
  one carries a time label. `time_label_offsets` returns every offset
  that fits (unit test `rows_sent_in_one_minute_stay_ambiguous_without_more_labels`),
  so such a row fails with `attachment_position_not_verified` rather than
  a guess. It was not seen live, because `<self>` has no such run.
- Friends' chats, where the time label sits right of the bubble, and
  other DPI settings. Only `<self>` at 144 DPI was run.
