# read_attachment Fails with attachment_selection_not_cleared on Windows

Status: cause found by diagnostics on 2026-12-17 (§5, Results). The fix
is not implemented yet. Evidence:
[`docs/verification/2026_12_17_windows_live_test.md`](../verification/2026_12_17_windows_live_test.md).

## 1. Symptom

On the test host, `read_attachment` on an image row of the self chat
returns:

```json
{"databaseCalls": 0, "reason": "attachment_selection_not_cleared",
 "source": "windows_win32", "status": "blocked"}
```

It failed on both image rows, every time, with the chat window off the
screen edge and again with it moved fully onto the primary display.
After the calls returned, the chat history rows were still highlighted
as selected. Every other read path worked, including `read_messages`,
which uses the same select-all-and-copy step.

## 2. How the Windows Backend Finds a Photo

`read_attachment` cannot ask the app where a photo is, so it works from
the screen and the clipboard (`src/win32_attachment.rs`,
`PhotoLocator`):

1. Take a fresh snapshot with Ctrl+A, Ctrl+C on the history control and
   check that `snapshot_id` still matches.
2. `in_view`: press Ctrl+A again, capture the history control, compare
   it with the unselected capture to get one highlighted band per row
   (`selected_ranges`), then clear the selection (`after_copy`).
3. Fast path: if the scroll bar is at the top or bottom edge, the bands
   map to snapshot rows directly. When exactly one photo box sits
   inside the band of the target row, crop it and return.
4. Otherwise, take a clean capture (`clean_view`). For each photo box,
   drag-select around it, copy the selection, and match the copied
   text against the snapshot rows (`selected`, `candidate_rows`).

`clean_view` is where the reported error comes from:

```rust
fn clean_view(&mut self) -> Result<Frame> {
    let frame = self.view()?;
    if selection_overlay(&frame).is_empty() {
        return Ok(frame);
    }
    self.host.after_copy(self.guard)?;          // try 1: posted messages
    let frame = self.view()?;
    if selection_overlay(&frame).is_empty() {
        return Ok(frame);
    }
    self.guard
        .click(self.host.history_hwnd(), 5, frame.height as i32 - 8)?;
    // try 2: one real click, then poll for 0.4 s
    ...
    found.ok_or_else(|| KaxError::blocked("attachment_selection_not_cleared"))
}
```

`selection_overlay` reports a band wherever a row is drawn at 68.2 % of
the background brightness at `x = 3`. That is how the app tints a
selected row.

## 3. What the Evidence Shows

| Observation | Meaning |
|-------------|---------|
| A highlighted row sampled at `(127, 141, 152)` on a `(186, 206, 224)` background | The overlay is real, not a false positive of `selection_overlay`: 68.2 % of the background is `(127, 140, 153)` |
| Rows stayed highlighted after `kax` exited | Neither clearing attempt took effect, and nothing cleared it later |
| `read_messages` and `search_messages` passed | Select-all and copy work. Only the clearing step is in question |
| Same result with the window fully on screen | Off-screen geometry is not the cause |
| The whole call runs inside `run_desktop`, which sets per-monitor DPI awareness | Logical-versus-physical coordinate scaling at 150 % is unlikely to be the cause |

## 4. Hypotheses

**H1. Posted mouse messages do not clear the selection.**
`after_copy` calls `clear_selection` (`src/win32_live.rs`), which sends
`WM_LBUTTONDOWN`, `WM_MOUSEMOVE` and `WM_LBUTTONUP` with
`PostMessageW`, then a posted click at `(5, height - 8)`. Posted
messages skip the real input path: the mouse button state, mouse
capture and focus change that a real click causes do not happen. If the
history control checks any of them before it drops the selection, the
posted sequence does nothing. The unit tests use a mock `Win32Api`, so
they cannot show this.

**H2. The real click lands on a row instead of empty space.**
The fallback in `clean_view` clicks once, with `SendInput`, at
`(5, height - 8)` of the history control. When rows fill the view down
to the bottom edge, that point can be inside the last visible row. A
click on a row that is already selected may keep the selection, as
most list controls do to allow dragging. `visible_point` only checks
that the point belongs to the history window, not that it is empty.

**H3. `after_copy` is skipped silently.**
`after_copy` clears only if the foreground window is the chat window,
and otherwise returns `Ok(())`. If anything takes the foreground for a
moment, the selection stays and nothing records it. This would explain
the highlight left after `kax` exited, but not why the explicit click
in `clean_view` also fails, so it is at most a contributing cause.

**H4. 0.4 s is too short for the repaint.**
`clean_view` polls the capture for 0.4 s after the click. A slow
repaint on a large, high-DPI window could still show the old highlight
when the poll ends. This is the cheapest to test and to rule out.

## 5. Diagnostics to Run First

Each step is a script under `claude_test/` that drives the live app on
the self chat only, with the operator present and hands off
(`CLAUDE.md`, Live App Testing). Each records captures and
`selection_overlay` band counts before and after.

| No. | Question | Method | Tells apart |
|-----|----------|--------|-------------|
| D1 | Does `read_messages` alone leave the selection? | Run `read_messages`, then capture the history control and count bands | H1/H3 against a fault specific to `PhotoLocator` |
| D2 | Do posted messages clear anything? | Ctrl+A, then call only `clear_selection`, count bands at 0.1, 0.4 and 1.0 s | H1, and H4 |
| D3 | Does a real click on empty space clear it? | Ctrl+A, then one `SendInput` click on a point whose pixel equals the background, away from every band | H1 against H2 |
| D4 | Does a real click on a row keep it? | Ctrl+A, then one `SendInput` click inside the last band | H2 |
| D5 | Does a key clear it? | Ctrl+A, then send Escape, then Home, to the history control | Keyboard alternative for the fix |
| D6 | Is it specific to this host? | Repeat D1 to D4 at 100 % scaling on the primary display | DPI or display layout |

### Results, 2026-12-17

Run with [`claude_test/diag_selection`](../../claude_test/diag_selection/),
which calls the `kax` library functions themselves (`snapshot`,
`clear_selection`, `ForegroundGuard::click`, `selection_overlay`).
Same host as the live test, self chat only, operator hands off. Before
each experiment the chat window was closed and reopened with
`close_room` and `open_room`, and a capture with no input confirmed 0
highlighted lines. History control: 898×923 client pixels, 144 DPI.

Adjacent selected rows touch, so `selection_overlay` merges them into
one band. The table counts highlighted pixel lines instead: 906 means
every visible row is selected.

| No. | Method | Lines after Ctrl+A | Lines at 100, 400, 1000 ms | Runs | Result |
|-----|--------|--------------------|-----------------------------|------|--------|
| D1 | `snapshot`, the `read_messages` copy path with its `after_copy` | 0 before the call | 906, 906, 906 | 1 | Selection left behind |
| D2 | `clear_selection`: posted drag at `(5, 7)`→`(5, 33)`, posted click at `(5, height - 8)` | 906 | 906, 906, 906 | 1 | Not cleared |
| D3 | `SendInput` click in the left margin at `(5, 914)`, outside every band | 906 | 906, 906, 906 | 1 | Not cleared |
| D4 | `SendInput` click in the left margin at `(5, 453)`, inside the band | 906 | 906, 906, 906 | 2 | Not cleared |
| D5a | Escape to the history control | n/a | n/a | 1 | **Closes the chat window** (KakaoTalk binds Escape to close). The composer was empty, so no draft was lost |
| D5b | Home | n/a | n/a | 0 | Not run: the window was already closed by D5a |
| D7 | `SendInput` click in the empty composer at `(20, 20)` | 906 | 906, 906, 906 | 1 | Not cleared. Composer still empty |
| D8 | `SendInput` click on the tinted part of a row, at `(476, 453)`: 10 px right of where the tint begins, left of the message bubble | 906 | **0, 0, 0** | 2 | **Cleared** |
| D9 | The D8 point, clicked with posted `WM_LBUTTONDOWN`/`UP` | 906 | **0, 0, 0** | 1 | **Cleared** |

Three more runs, one each of D7, D8 and D9, stopped with
`user_input_active` before their clearing step and are not counted. D6,
at 100 % scaling, was not run: it needs the display setting changed.
The first, unreset run of D1 to D5 is not counted either, except for
the D5a observation.

**Cause.** Every clearing attempt in the current code clicks at
`x = 5`, in the left margin of the history control. On this host the
rows are drawn, and take clicks, only from `x ≈ 466` rightwards: the
self chat aligns messages to the right of an 898-pixel-wide control.
A click in the margin reaches the control (`visible_point` accepts it)
but lands on no row, so the selection stays. A click inside a row
clears it, with real input (D8) or with posted messages (D9).

| Hypothesis | Verdict |
|------------|---------|
| H1 posted messages are ignored | **Rejected.** D9 clears with posted messages at the right point |
| H2 the click lands in the wrong place | **Confirmed, in a different form**: not on a selected row but in a margin outside every row |
| H3 `after_copy` is skipped | Not the cause here. D1 ran with the chat in the foreground and still left the selection |
| H4 the poll is too short | **Rejected.** D8 and D9 clear within 100 ms; the others never clear within 1 s |

`read_messages` and `search_messages` still returned the right rows
while the selection stayed: their next Ctrl+A selects everything again
anyway. Only `PhotoLocator`, which needs an unselected capture, fails.

## 6. Fix Options

F6 was added after the diagnostics and is the chosen fix. Each option
keeps the current
safety rules: no click outside the chat window, foreground and user
input checks before every synthetic input, and the cursor restored
afterwards.

| Option | Change | When it fits | Risk |
|--------|--------|--------------|------|
| F1 | Pick the clearing point from the frame: the lowest point in the left margin whose pixel equals the background and lies outside every band. Click it with `SendInput` | D3 clears and D4 does not | Needs a margin. A full-width row at the bottom leaves none, so fall back to F2 |
| F2 | Clear with a key sent to the history control, if D5 finds one that drops the selection without scrolling or opening anything | D5 finds such a key | A key that scrolls the view would invalidate the clean frame |
| F3 | Replace the posted sequence in `clear_selection` with real input, reusing `ForegroundGuard::click` | D2 fails and D3 passes | `after_copy` then moves the mouse in every read, so `restore_cursor` and the `user_input_active` tick tracking must cover it |
| F4 | Make `after_copy` report a skipped clear instead of returning `Ok(())`, and log it in the response | Always, as a diagnostic aid | None to behaviour. Adds a response field |
| F5 | Raise the poll in `clean_view` from 0.4 s, as a named constant | D2 or D3 clears only after 0.4 s | Slower failure on hosts where clearing never works |
| F6 | Click inside a selected row instead of at `x = 5`: from the capture, find where the tint begins on a highlighted row and click a point in a plain tinted patch there, left of the bubble. Use it in `clear_selection` and in the `clean_view` fallback | D8 and D9 clear | A point must not hit a bubble, link, avatar or button. Require a patch of tint-only pixels around it, and keep the current `x = 5` click as the last resort |

Chosen order after the diagnostics:

1. **F6.** Because posted clicks work (D9), `clear_selection` can keep
   using posted messages and only needs a better point, so the mouse
   does not move during every read. `clear_selection` lives in
   `Win32Api`, which has no frame: pass the point in from the caller,
   which can capture the history control, or capture inside it.
2. **F4**, unchanged: report a skipped clear.
3. **F2 is dropped**: Escape closes the chat window (D5a). F1 and F3 do
   not apply: F1 clicks the margin, which D3 shows does nothing, and F3
   changes the input method, which D9 shows is not the problem. F5 is
   not needed (H4 rejected).

Open risk: only the self chat was tested. In a room with other people,
the start of the tint may sit next to an avatar, and a click on an
avatar opens a profile window. The tint-only patch check is meant to
avoid that; §7.2 stage 3 checks it in a real one-to-one room before
any click is sent.

## 7. Implementation and Verification Plan

Operator decisions, 2026-12-17: verify the fix only in the real
environment, with no new tests on the mock `Win32Api`; run the stage 3
check in the operator's one-to-one room with one friend, named in chat
and not recorded here because this repository is public.

### 7.1 Implementation

Branch `fix/read-attachment-clear-point`, cut from
`diag/read-attachment-selection`. The `Win32Api` trait does not change.

| Place | Change |
|-------|--------|
| `src/win32_attachment.rs` | New function `selection_clear_point(frame, dpi)`. For each highlighted band, find where the tint begins on the band's middle line, then return the first point to its right whose surrounding patch is tint only. Patch size, inset and tint tolerance are named constants scaled by DPI. `None` when no band has such a patch |
| `src/win32_engine.rs`, `after_copy` | Capture the history control, click the point from `selection_clear_point` with posted messages (the D9 method, so the cursor does not move), and fall back to `clear_selection` when there is no point. Return whether a clear was attempted or skipped (F4) |
| `src/win32_attachment.rs`, `clean_view` | Click the point from `selection_clear_point` with real input instead of `(5, height - 8)`; keep `(5, height - 8)` only when there is no point |
| `claude_test/diag_selection` | New experiment `D10_clear_point`: Ctrl+A, then save the capture with the chosen point marked, without clicking, so the point can be inspected before any click is sent |

### 7.2 Verification

Everything below runs before the first commit of the fix (CommonClaude
§5.1), and the real output goes into the PR's Testing section. The
operator keeps hands off the keyboard and mouse during stages 2 and 3,
and calls are at least 3 s apart.

**Stage 1, build and regression.** `cargo build --release` and
`cargo build` of `claude_test/diag_selection`. The existing
`cargo test --locked` suite runs unchanged as a regression check: 293
passed, 0 failed. It runs on the mock `Win32Api`, so it is kept as a
record that nothing else broke, not as evidence that the fix works.
`cargo clippy --all-targets --locked` reports no more than the
30-warning baseline and none in changed lines. New tests on the mock
`Win32Api` are not written.

**Stage 2, the self chat.**

1. `D10_clear_point`: the marked point lies inside a highlighted row,
   on plain tint, not on a bubble, link or the timestamp. Checked by
   looking at the saved capture.
2. `D1_snapshot_after_copy` with the fixed library: 0 highlighted lines
   after the `read_messages` copy path (906 before the fix).
3. `load_more` until both image rows are in the snapshot, then
   `read_attachment` on each: both return `status: ok` and an
   `imagePath`, and each PNG shows the photo. One of them again with
   `ocr=true`.
4. Saving the photo. `read_attachment` writes a PNG of the photo as
   drawn in the chat window, cut from a `PrintWindow` capture; it does
   not download the original file. Check:
   - With `output_path` set to a new absolute path outside the
     repository: the file exists there, starts with the PNG signature,
     and its pixel size equals the `width` and `height` in the response.
   - With `output_path` omitted: the temporary file named in
     `imagePath` exists and is a PNG.
   - With `output_path` set to a file that already exists: the call is
     rejected with "output_path already exists" and the file is not
     changed.
   - Open each PNG and record what it shows: one photo or a cell of a
     multi-photo row ("2 photos", "5 photos"), and its size against the
     bubble on screen.
   - Through MCP, `kakaotalk_ax_read_attachment` returns the image as
     image content as well as `imagePath`, as the API reference says.
   The PNGs hold the operator's photos: they stay in the session
   scratch directory and are never committed.
5. A capture with no input after the calls: 0 highlighted lines.
6. Regression: `read_messages` paging, `search_messages` and
   `close_search`, `read_many`, and the 13 error paths of the live test
   give the same results as on 2026-12-17.

**Stage 3, the operator's one-to-one room.** Read only: nothing is
sent, and message text is not recorded. Opening the room marks its
messages as read, which the operator accepted by choosing it.

1. Find the room with `search_rooms`, open it with `open_room`, and
   read the raw window title from `ax-windows`.
2. List every top-level window of the KakaoTalk process and of the
   default browser before the calls.
3. `D10_clear_point` on that window: the marked point avoids the
   friend's avatar and name. If it does not, stop here, before any
   click.
4. `read_messages`, then `read_attachment` on an image row if the
   snapshot has one.
5. List the windows again: no new profile window, image viewer or
   browser window. A capture with no input: 0 highlighted lines.
6. Close the room with `close_room` and clear the room search.

**Stage 4, wrap-up.** Restore KakaoTalk (opened windows closed, main
window minimized again), add a verification record under
`docs/verification/`, and open a PR inside the fork with `Closes #2`.
Any step not run is written as NOT VERIFIED, and such a PR is not
merged.

## 8. Related Findings Not in Scope

From the same test run, tracked separately:

- `rooms` reports `isSelf: true` for group rooms with grey avatars
  (`self_badge_present`).
- `send_message` input validation errors report `outcome_unknown`.
- A call right after a failed `read_attachment` can return
  `user_input_active`.
- Found while verifying this fix, issue #4: `PhotoLocator::selected`
  ends its drag at `frame.width - 20`, which is not scaled by DPI. At
  144 DPI that point is on the history's scroll bar window, so
  `read_attachment` stops with `click_target_obscured` right after the
  selection is cleared. Recorded only, by the operator's decision.
- Found while verifying this fix: `load_more` returned
  `user_input_active` after 61 s with no input, although it had loaded
  31 more rows.
- Found while verifying this fix: one `read_attachment` run in the self
  chat returned `attachment_position_not_verified` instead of
  `click_target_obscured`. Probably the same drag end as issue #4, not
  confirmed.
- Found while verifying this fix: a KakaoTalk promotion balloon, an
  untitled window owned by the main window, makes `open_room` return
  `modal_dialog_present` even though the room opens.

The verification results are in
[`../verification/2026_12_17_read_attachment_clear_point.md`](../verification/2026_12_17_read_attachment_clear_point.md).

Issue #4 later found the causes of the drag end and of the
`attachment_position_not_verified` run above, and a likely cause of the
unexplained `user_input_active` results: Windows can record kax's own
keys at a later tick than the guard's stamp. It replaced the drag with
OCR of the time labels. See
[`../verification/2026_12_17_photo_read_fix.md`](../verification/2026_12_17_photo_read_fix.md).
