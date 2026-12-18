# read_attachment Fails with attachment_selection_not_cleared on Windows

Status: analysis and plan only. No code has been changed. Evidence:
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

## 6. Fix Options

To be chosen after the diagnostics. Each option keeps the current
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

Expected order: F4 first, because it costs nothing and shows H3 in
future reports. Then F1, with F2 as its fallback, if the diagnostics
point at H1 or H2.

## 7. Tests for the Fix

- Unit, `tests/win32_operations.rs` style with the mock `Win32Api`:
  the clearing point lies outside every selected band. A frame with no
  free margin selects the fallback. `after_copy` reports a skip when
  the foreground is another window.
- Live, on this host: `read_attachment` on both image rows of the self
  chat returns an `imagePath`, the PNG shows the photo, and no history
  row is highlighted after the call. Also run with `ocr=true`.
- Regression, live: `read_messages`, `search_messages` and
  `send_message` on the self chat still pass. The same 13 error paths
  still return their reasons.

## 8. Related Findings Not in Scope

From the same test run, tracked separately:

- `rooms` reports `isSelf: true` for group rooms with grey avatars
  (`self_badge_present`).
- `send_message` input validation errors report `outcome_unknown`.
- A call right after a failed `read_attachment` can return
  `user_input_active`.
