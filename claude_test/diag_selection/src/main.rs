//! One-off diagnostic for coport-uni/kakaotalk-ax#2.
//!
//! Runs experiments D1 to D5 and D7 to D15 of
//! `docs/design/read_attachment_selection_not_cleared.md` against an
//! already open KakaoTalk chat window and prints one JSON line per
//! experiment. Each experiment selects every history row with Ctrl+A,
//! the way `PhotoLocator::in_view` does, applies one clearing method,
//! and counts the highlighted bands that `selection_overlay` still sees.
//!
//! Usage: `diag_selection <exact window title> <capture dir> <experiment>...`
//! where an experiment is `probe` (capture only, no input) or one of
//! the names in `EXPERIMENTS`. `D5a_escape_key` closes the chat window:
//! KakaoTalk binds Escape to closing it.
//! Only run it on the user's own chat, with the operator hands off.

use std::path::Path;
use std::sync::Arc;
use std::thread::sleep;
use std::time::Duration;

use kakaotalk_ax::error::Result;
use kakaotalk_ax::win32_api::Win32Api;
use kakaotalk_ax::win32_attachment::{
    photo_boxes, selected_ranges, selection_clear_point, selection_overlay,
};
use kakaotalk_ax::win32_clipboard::{Clipboard, ForegroundGuard};
use kakaotalk_ax::win32_engine::{ChatInfo, WindowsAx};
use kakaotalk_ax::win32_image::Frame;
use kakaotalk_ax::win32_live::{LiveClipboardSys, Win32Live};
use kakaotalk_ax::win32_ocr::WinRtOcr;
use serde_json::{json, Value};

/// Virtual-key codes sent to the history control.
const VK_A: u16 = 0x41;
const VK_ESCAPE: u16 = 0x1B;
const VK_HOME: u16 = 0x24;

/// Time the app gets to paint the Ctrl+A highlight, matching the 130 ms
/// that `PhotoLocator::in_view` waits.
const SELECT_PAINT_MS: u64 = 130;

/// Moments after a clearing attempt at which the bands are counted. The
/// 400 ms mark is the poll limit of `clean_view`.
const WATCH_MS: [u64; 3] = [100, 400, 1000];

/// Distance from the bottom edge of the click in `clean_view`.
const CLEAN_VIEW_BOTTOM_OFFSET: usize = 8;

/// Left margin x of every click, as in `clear_selection` and `clean_view`.
const MARGIN_X: usize = 5;

/// Margin kept between a chosen blank point and any highlighted band.
const BAND_CLEARANCE: usize = 4;

/// Pause between experiments so that the synthetic input of one does not
/// count as user input in the next (see `CLAUDE.md`, Live App Testing).
const BETWEEN_EXPERIMENTS: Duration = Duration::from_secs(3);

type Live = WindowsAx<Win32Live, Clipboard<Win32Live, LiveClipboardSys>, WinRtOcr>;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 4 {
        eprintln!("usage: diag_selection <exact window title> <capture dir> <experiment>...");
        std::process::exit(2);
    }
    let title = &args[1];
    let capture_dir = Path::new(&args[2]);

    let api = Arc::new(Win32Live::new());
    let clipboard = Arc::new(Clipboard::new(Arc::clone(&api), LiveClipboardSys));
    let win: Live = WindowsAx::new(Arc::clone(&api), clipboard, Arc::new(WinRtOcr::new()));
    let _dpi = api.dpi_aware();

    let chat = match win
        .app(true)
        .and_then(|app| win.exact_chat(&app, title, false))
    {
        Ok(Some(chat)) => chat,
        Ok(None) => fail("chat window not found"),
        Err(e) => fail(&format!("{e:?}")),
    };
    println!(
        "{}",
        json!({
            "experiment": "setup",
            "dpi": api.get_dpi_for_window(chat.hwnd),
            "historyClientRect": api.rect(chat.history, true).ok(),
            "historyScreenRect": api.rect(chat.history, false).ok(),
        })
    );

    for name in &args[3..] {
        let Some(&(_, experiment)) = EXPERIMENTS.iter().find(|(n, _)| n == name) else {
            println!(
                "{}",
                json!({"experiment": name, "error": "unknown experiment"})
            );
            continue;
        };
        let name = name.as_str();
        sleep(BETWEEN_EXPERIMENTS);
        let result = ForegroundGuard::with_activated(api.as_ref(), chat.hwnd, |guard| {
            experiment(&win, &chat, guard, capture_dir, name)
        });
        let line = match result {
            Ok(mut v) => {
                v["experiment"] = json!(name);
                v
            }
            Err(e) => json!({"experiment": name, "error": format!("{e:?}")}),
        };
        println!("{line}");
    }
}

const EXPERIMENTS: [(&str, Experiment); 16] = [
    ("probe", probe),
    ("D1_snapshot_after_copy", d1_snapshot),
    ("D2_posted_clear_selection", d2_posted),
    ("D3_real_click_blank", d3_real_click_blank),
    ("D4_real_click_on_band", d4_real_click_band),
    ("D5a_escape_key", d5_escape),
    ("D5b_home_key", d5_home),
    ("D7_real_click_composer", d7_click_composer),
    ("D8_real_click_tinted_row", d8_click_tinted_row),
    ("D9_posted_click_tinted_row", d9_posted_click_tinted_row),
    ("D10_clear_point", d10_clear_point),
    ("D11_scrollbar_edge", d11_scrollbar_edge),
    ("D12_drag_input_stamp", d12_drag_input_stamp),
    ("D13_drag_start", d13_drag_start),
    ("D14_photo_boxes", d14_photo_boxes),
    ("D15_drag_motion", d15_drag_motion),
];

type Experiment =
    fn(&Live, &ChatInfo, &mut ForegroundGuard<'_, Win32Live>, &Path, &str) -> Result<Value>;

fn fail(message: &str) -> ! {
    println!("{}", json!({"experiment": "setup", "error": message}));
    std::process::exit(1);
}

/// Counts the bands `selection_overlay` reports in a fresh capture.
fn bands(win: &Live, chat: &ChatInfo) -> Result<Vec<(usize, usize)>> {
    Ok(selection_overlay(&win.api.capture(chat.history)?))
}

/// Selects every history row the way `PhotoLocator::in_view` does and
/// returns the capture taken once the highlight is painted.
fn select_all(
    win: &Live,
    chat: &ChatInfo,
    guard: &mut ForegroundGuard<'_, Win32Live>,
) -> Result<Frame> {
    guard.check()?;
    win.api.arm_list(chat.history)?;
    guard.focus(chat.history)?;
    guard.keys(chat.history, &[VK_A], true)?;
    sleep(Duration::from_millis(SELECT_PAINT_MS));
    win.api.capture(chat.history)
}

/// Counts the bands at each `WATCH_MS` mark after a clearing attempt.
fn watch(win: &Live, chat: &ChatInfo) -> Result<Vec<Value>> {
    let mut counts = Vec::new();
    let mut elapsed = 0;
    for mark in WATCH_MS {
        sleep(Duration::from_millis(mark - elapsed));
        elapsed = mark;
        let found = bands(win, chat)?;
        counts.push(json!({"ms": mark, "bands": found.len(), "lines": tinted_lines(&found)}));
    }
    Ok(counts)
}

/// Number of pixel rows inside highlighted bands. Adjacent selected rows
/// merge into one band, so this tells one selected row from all of them.
fn tinted_lines(bands: &[(usize, usize)]) -> usize {
    bands.iter().map(|(top, bottom)| bottom - top).sum()
}

fn inside_band(bands: &[(usize, usize)], y: usize) -> bool {
    bands
        .iter()
        .any(|&(top, bottom)| y + BAND_CLEARANCE >= top && y <= bottom + BAND_CLEARANCE)
}

/// Lowest y in the left margin that is outside every band and drawn in
/// the plain background colour of that row.
fn blank_point(frame: &Frame, bands: &[(usize, usize)]) -> Option<usize> {
    (0..frame.height.saturating_sub(CLEAN_VIEW_BOTTOM_OFFSET))
        .rev()
        .find(|&y| !inside_band(bands, y) && frame.pixel(MARGIN_X, y) == frame.pixel(3, y))
}

fn save(frame: &Frame, dir: &Path, name: &str) -> Option<String> {
    let path = dir.join(format!("{name}.png"));
    let png = frame.png().ok()?;
    std::fs::write(&path, png).ok()?;
    Some(path.display().to_string())
}

/// The point `clean_view` clicks, and whether it falls inside a band.
fn clean_view_point(frame: &Frame, bands: &[(usize, usize)]) -> Value {
    let y = frame.height.saturating_sub(CLEAN_VIEW_BOTTOM_OFFSET);
    json!({"x": MARGIN_X, "y": y, "insideBand": inside_band(bands, y)})
}

/// Pixel offset inside the composer for the D7 click, away from its
/// border and buttons.
const COMPOSER_CLICK: (i32, i32) = (20, 20);

/// Brightness ratio of the selection tint, as in `selection_overlay`.
const TINT_RATIO: f64 = 0.682;

/// Largest per-channel difference still counted as the tint.
const TINT_TOLERANCE: i32 = 2;

/// Distance into the tinted area of the D8 click, so that it lands on
/// the row but left of the message bubble and any link inside it.
const TINT_CLICK_INSET: usize = 10;

/// Captures the history control without sending any input, to see the
/// state the app draws on its own.
fn probe(
    win: &Live,
    chat: &ChatInfo,
    _guard: &mut ForegroundGuard<'_, Win32Live>,
    dir: &Path,
    name: &str,
) -> Result<Value> {
    let frame = win.api.capture(chat.history)?;
    let found = selection_overlay(&frame);
    Ok(json!({"bands": found, "capture": save(&frame, dir, name)}))
}

/// D1: does the `read_messages` copy path leave the selection behind?
fn d1_snapshot(
    win: &Live,
    chat: &ChatInfo,
    guard: &mut ForegroundGuard<'_, Win32Live>,
    dir: &Path,
    name: &str,
) -> Result<Value> {
    let before = bands(win, chat)?.len();
    let (_, rows, _) = win.snapshot(chat, Some(guard))?;
    let frame = win.api.capture(chat.history)?;
    Ok(json!({
        "bandsBefore": before,
        "rows": rows.len(),
        "after": watch(win, chat)?,
        "capture": save(&frame, dir, name),
    }))
}

/// D2: do the posted messages of `clear_selection` clear anything?
fn d2_posted(
    win: &Live,
    chat: &ChatInfo,
    guard: &mut ForegroundGuard<'_, Win32Live>,
    dir: &Path,
    name: &str,
) -> Result<Value> {
    let selected = select_all(win, chat, guard)?;
    let selected_bands = selection_overlay(&selected);
    guard.check()?;
    win.api.clear_selection(chat.history)?;
    Ok(json!({
        "bandsSelected": selected_bands.len(),
        "linesSelected": tinted_lines(&selected_bands),
        "cleanViewPoint": clean_view_point(&selected, &selected_bands),
        "after": watch(win, chat)?,
        "capture": save(&selected, dir, name),
    }))
}

/// D3: does one real click on blank margin clear it?
fn d3_real_click_blank(
    win: &Live,
    chat: &ChatInfo,
    guard: &mut ForegroundGuard<'_, Win32Live>,
    dir: &Path,
    name: &str,
) -> Result<Value> {
    let selected = select_all(win, chat, guard)?;
    let selected_bands = selection_overlay(&selected);
    let Some(y) = blank_point(&selected, &selected_bands) else {
        return Ok(json!({"bandsSelected": selected_bands.len(), "blankPoint": null}));
    };
    guard.click(chat.history, MARGIN_X as i32, y as i32)?;
    Ok(json!({
        "bandsSelected": selected_bands.len(),
        "linesSelected": tinted_lines(&selected_bands),
        "blankPoint": {"x": MARGIN_X, "y": y},
        "after": watch(win, chat)?,
        "capture": save(&selected, dir, name),
    }))
}

/// D4: does one real click inside the last band keep the selection?
fn d4_real_click_band(
    win: &Live,
    chat: &ChatInfo,
    guard: &mut ForegroundGuard<'_, Win32Live>,
    dir: &Path,
    name: &str,
) -> Result<Value> {
    let selected = select_all(win, chat, guard)?;
    let selected_bands = selection_overlay(&selected);
    let Some(&(top, bottom)) = selected_bands.last() else {
        return Ok(json!({"bandsSelected": 0}));
    };
    let y = (top + bottom) / 2;
    guard.click(chat.history, MARGIN_X as i32, y as i32)?;
    Ok(json!({
        "bandsSelected": selected_bands.len(),
        "linesSelected": tinted_lines(&selected_bands),
        "clickPoint": {"x": MARGIN_X, "y": y},
        "after": watch(win, chat)?,
        "capture": save(&selected, dir, name),
    }))
}

/// D5: does a key clear it, and does the view scroll?
fn key_experiment(
    win: &Live,
    chat: &ChatInfo,
    guard: &mut ForegroundGuard<'_, Win32Live>,
    key: u16,
) -> Result<Value> {
    let selected = select_all(win, chat, guard)?;
    let selected_bands = selection_overlay(&selected);
    guard.keys(chat.history, &[key], false)?;
    let after = watch(win, chat)?;
    let settled = win.api.capture(chat.history)?;
    let scrolled = {
        // Compare a strip of the left margin, which the highlight does
        // not change, to tell a scroll apart from a repaint.
        let strip = |f: &Frame| f.crop(0, 0, MARGIN_X + 1, f.height).ok();
        strip(&selected) != strip(&settled)
    };
    Ok(json!({"bandsSelected": selected_bands.len(), "after": after, "viewChanged": scrolled}))
}

fn d5_escape(
    win: &Live,
    chat: &ChatInfo,
    guard: &mut ForegroundGuard<'_, Win32Live>,
    _dir: &Path,
    _name: &str,
) -> Result<Value> {
    key_experiment(win, chat, guard, VK_ESCAPE)
}

fn d5_home(
    win: &Live,
    chat: &ChatInfo,
    guard: &mut ForegroundGuard<'_, Win32Live>,
    _dir: &Path,
    _name: &str,
) -> Result<Value> {
    key_experiment(win, chat, guard, VK_HOME)
}

/// D7: does moving focus to the empty composer with a real click clear it?
fn d7_click_composer(
    win: &Live,
    chat: &ChatInfo,
    guard: &mut ForegroundGuard<'_, Win32Live>,
    dir: &Path,
    name: &str,
) -> Result<Value> {
    if !win.composer_empty(chat)? {
        return Ok(json!({"skipped": "composer holds a draft"}));
    }
    let selected = select_all(win, chat, guard)?;
    let selected_bands = selection_overlay(&selected);
    guard.click(chat.composer, COMPOSER_CLICK.0, COMPOSER_CLICK.1)?;
    Ok(json!({
        "bandsSelected": selected_bands.len(),
        "linesSelected": tinted_lines(&selected_bands),
        "after": watch(win, chat)?,
        "composerEmptyAfter": win.composer_empty(chat)?,
        "capture": save(&selected, dir, name),
    }))
}

/// First x in row `y` drawn with the selection tint of that row's
/// background, which is where the highlighted part of the row begins.
fn first_tinted_x(frame: &Frame, y: usize) -> Option<usize> {
    let bg = frame.pixel(3, y);
    let expected = |c: u8| (c as f64 * TINT_RATIO).round() as i32;
    let (eb, eg, er) = (expected(bg.0), expected(bg.1), expected(bg.2));
    (MARGIN_X..frame.width).find(|&x| {
        let p = frame.pixel(x, y);
        (p.0 as i32 - eb).abs() <= TINT_TOLERANCE
            && (p.1 as i32 - eg).abs() <= TINT_TOLERANCE
            && (p.2 as i32 - er).abs() <= TINT_TOLERANCE
    })
}

/// D8: does a real click on the tinted part of a row clear it?
fn d8_click_tinted_row(
    win: &Live,
    chat: &ChatInfo,
    guard: &mut ForegroundGuard<'_, Win32Live>,
    dir: &Path,
    name: &str,
) -> Result<Value> {
    tinted_row_click(win, chat, guard, dir, name, true)
}

/// D9: the D8 point, clicked with posted messages instead of real input.
fn d9_posted_click_tinted_row(
    win: &Live,
    chat: &ChatInfo,
    guard: &mut ForegroundGuard<'_, Win32Live>,
    dir: &Path,
    name: &str,
) -> Result<Value> {
    tinted_row_click(win, chat, guard, dir, name, false)
}

fn tinted_row_click(
    win: &Live,
    chat: &ChatInfo,
    guard: &mut ForegroundGuard<'_, Win32Live>,
    dir: &Path,
    name: &str,
    real_input: bool,
) -> Result<Value> {
    let selected = select_all(win, chat, guard)?;
    let selected_bands = selection_overlay(&selected);
    let Some(&(top, bottom)) = selected_bands.last() else {
        return Ok(json!({"bandsSelected": 0}));
    };
    let y = (top + bottom) / 2;
    let Some(x) = first_tinted_x(&selected, y) else {
        return Ok(json!({"bandsSelected": selected_bands.len(), "tintedX": null}));
    };
    let x = x + TINT_CLICK_INSET;
    if real_input {
        guard.click(chat.history, x as i32, y as i32)?;
    } else {
        guard.check()?;
        win.api
            .click(chat.history, x as i32, y as i32, false, false)?;
    }
    Ok(json!({
        "bandsSelected": selected_bands.len(),
        "linesSelected": tinted_lines(&selected_bands),
        "clickPoint": {"x": x, "y": y},
        "realInput": real_input,
        "after": watch(win, chat)?,
        "capture": save(&selected, dir, name),
    }))
}

/// Half the length of each arm of the D10 marker, in pixels.
const MARKER_ARM: usize = 12;

/// Colour of the D10 marker, in the frame's blue, green, red order:
/// pure red, which the chat theme never uses.
const MARKER_COLOUR: (u8, u8, u8) = (0, 0, 255);

/// D10: where would the fixed `after_copy` click? Selects everything,
/// asks `selection_clear_point`, and saves the capture with the point
/// marked. Sends no click, so the point can be checked first.
fn d10_clear_point(
    win: &Live,
    chat: &ChatInfo,
    guard: &mut ForegroundGuard<'_, Win32Live>,
    dir: &Path,
    name: &str,
) -> Result<Value> {
    let selected = select_all(win, chat, guard)?;
    let selected_bands = selection_overlay(&selected);
    let point = selection_clear_point(&selected, win.api.get_dpi_for_window(chat.hwnd));
    let marked = match point {
        Some((x, y)) => {
            let (x, y) = (x as usize, y as usize);
            selected
                .fill(
                    x.saturating_sub(MARKER_ARM),
                    y,
                    x + MARKER_ARM + 1,
                    y + 1,
                    MARKER_COLOUR,
                )
                .fill(
                    x,
                    y.saturating_sub(MARKER_ARM),
                    x + 1,
                    y + MARKER_ARM + 1,
                    MARKER_COLOUR,
                )
        }
        None => selected.clone(),
    };
    Ok(json!({
        "bandsSelected": selected_bands.len(),
        "linesSelected": tinted_lines(&selected_bands),
        "point": point.map(|(x, y)| json!({"x": x, "y": y})),
        "capture": save(&marked, dir, name),
    }))
}

/// How far in from the history's right edge D11 looks for the scroll bar,
/// in client pixels. Wider than any scroll bar seen at 150 % scaling.
const SCROLLBAR_SEARCH_PX: i32 = 80;

/// D11: where does the history's scroll bar begin? Walks `WindowFromPoint`
/// leftwards from the right edge at three heights and reports, for each,
/// the rightmost client x that still hits the history control and the
/// window class hit right of it. Sends no input, so it is safe anywhere;
/// it exists to size the drag end of `PhotoLocator::selected` (issue #4).
fn d11_scrollbar_edge(
    win: &Live,
    chat: &ChatInfo,
    _guard: &mut ForegroundGuard<'_, Win32Live>,
    _dir: &Path,
    _name: &str,
) -> Result<Value> {
    let (_, _, width, height) = win.api.rect(chat.history, true)?;
    let mut heights = Vec::new();
    for y in [height / 4, height / 2, height - height / 8] {
        let mut last_history_x = None;
        let mut other_class = None;
        for inset in 1..=SCROLLBAR_SEARCH_PX {
            let x = width - inset;
            let (sx, sy) = win.api.point(chat.history, x, y, true)?;
            let hit = win.api.window_from_point(sx, sy);
            if hit == chat.history {
                last_history_x = Some(x);
                break;
            }
            other_class.get_or_insert_with(|| win.api.class_name(hit));
        }
        heights.push(json!({
            "y": y,
            "lastHistoryX": last_history_x,
            "insetFromRight": last_history_x.map(|x| width - x),
            "classRightOfIt": other_class,
        }));
    }
    Ok(json!({
        "clientWidth": width,
        "dpi": win.api.get_dpi_for_window(chat.hwnd),
        "currentDragEndX": width - 20,
        "heights": heights,
    }))
}

/// Drag-end inset at 96 DPI that `PhotoLocator::selected` used, scaled by
/// DPI, before #4 removed the drag from `src/win32_attachment.rs`.
const DRAG_END_RIGHT_INSET: f64 = 20.0;

/// D12: does a drag like the one in `PhotoLocator::selected` trip the
/// guard's own input check? Drags over the lowest photo fully in view,
/// the way `selected` does, then reports `GetLastInputInfo` against the
/// tick the guard stamped on its events. Clears the selection afterwards
/// with a posted click on `selection_clear_point`, which needs no stamp.
fn d12_drag_input_stamp(
    win: &Live,
    chat: &ChatInfo,
    guard: &mut ForegroundGuard<'_, Win32Live>,
    dir: &Path,
    name: &str,
) -> Result<Value> {
    let dpi = win.api.get_dpi_for_window(chat.hwnd);
    let frame = win.api.capture(chat.history)?;
    let Some(&(x, top, right, bottom)) = photo_boxes(&frame, dpi).last() else {
        return Ok(json!({"error": "no photo box in view"}));
    };
    let scale = dpi as f64 / 96.0;
    let end_x = frame.width as i32 - (DRAG_END_RIGHT_INSET * scale).round() as i32;
    let sel_top = (top as i32 - 5).max(4);
    let sel_bottom = (bottom as i32 + 4).min(frame.height as i32 - 5);
    let point = (((x + right) / 2) as i32, ((top + bottom) / 2) as i32);

    let before = win.api.last_input()?;
    guard.focus(chat.history)?;
    let drag = guard.drag(chat.history, (5, sel_top), (end_x, sel_bottom), &[point]);
    let after_drag = win.api.last_input()?;
    sleep(Duration::from_millis(200));
    let after_wait = win.api.last_input()?;
    let selected = win.api.capture(chat.history)?;
    let selected_bands = selection_overlay(&selected);
    let capture = save(&selected, dir, name);

    let cleared = match selection_clear_point(&selected, dpi) {
        Some((cx, cy)) => {
            win.api.click(chat.history, cx, cy, false, false)?;
            sleep(Duration::from_millis(400));
            bands(win, chat)?.is_empty()
        }
        None => selected_bands.is_empty(),
    };
    Ok(json!({
        "photoBox": [x, top, right, bottom],
        "dragStart": [5, sel_top],
        "dragVia": [point.0, point.1],
        "dragEnd": [end_x, sel_bottom],
        "dragResult": match &drag { Ok(()) => "ok".to_string(), Err(e) => format!("{e:?}") },
        "ownTick": guard.own_tick,
        "lastInputBefore": before,
        "lastInputAfterDrag": after_drag,
        "lastInputAfter200ms": after_wait,
        "afterDragIsOwn": guard.allowed_ticks.contains(&after_drag),
        "afterWaitIsOwn": guard.allowed_ticks.contains(&after_wait),
        "bandsSelected": selected_bands.len(),
        "linesSelected": tinted_lines(&selected_bands),
        "capture": capture,
        "clearedAfter": cleared,
    }))
}

/// How far left of the photo the D13 starts sit, in pixels at 96 DPI:
/// clear of the photo's edge, but inside the row.
const DRAG_START_LEFT_GAP: f64 = 8.0;

/// Time the app gets to paint the drag highlight, as in `SELECT_PAINT_MS`.
const DRAG_PAINT_MS: u64 = 130;

/// D13: which drag start selects the photo row? Drags from three starts
/// to the end `PhotoLocator::selected` uses, over the lowest photo in
/// view: the old left margin `(5, top)`, left of the photo above it, and
/// left of the photo inside its row. Counts the bands with
/// `selected_ranges`, as `selected` does, and clears each selection with
/// a posted click on `selection_clear_point` before the next start.
fn d13_drag_start(
    win: &Live,
    chat: &ChatInfo,
    guard: &mut ForegroundGuard<'_, Win32Live>,
    dir: &Path,
    name: &str,
) -> Result<Value> {
    let dpi = win.api.get_dpi_for_window(chat.hwnd);
    let first = win.api.capture(chat.history)?;
    let Some(&(x, top, right, bottom)) = photo_boxes(&first, dpi).last() else {
        return Ok(json!({"error": "no photo box in view"}));
    };
    let scale = dpi as f64 / 96.0;
    let end_x = first.width as i32 - (DRAG_END_RIGHT_INSET * scale).round() as i32;
    let sel_top = (top as i32 - 5).max(4);
    let sel_bottom = (bottom as i32 + 4).min(first.height as i32 - 5);
    let point = (((x + right) / 2) as i32, ((top + bottom) / 2) as i32);
    let left_x = x as i32 - (DRAG_START_LEFT_GAP * scale).round() as i32;
    let starts = [
        ("margin", (MARGIN_X as i32, sel_top)),
        ("leftAbove", (left_x, sel_top)),
        ("leftInside", (left_x, (top + (bottom - top) / 4) as i32)),
    ];

    let mut results = Vec::new();
    for (label, start) in starts {
        let clean = win.api.capture(chat.history)?;
        guard.focus(chat.history)?;
        let drag = guard.drag(chat.history, start, (end_x, sel_bottom), &[point]);
        sleep(Duration::from_millis(DRAG_PAINT_MS));
        let selected = win.api.capture(chat.history)?;
        let ranges = selected_ranges(&clean, &selected);
        let covers = ranges
            .iter()
            .any(|&(t, b)| t.saturating_sub(3) <= top && bottom <= b + 3);
        let overlay = selection_overlay(&selected);
        let capture = save(&selected, dir, &format!("{name}_{label}"));
        let cleared = match selection_clear_point(&selected, dpi) {
            Some((cx, cy)) => {
                win.api.click(chat.history, cx, cy, false, false)?;
                sleep(Duration::from_millis(400));
                bands(win, chat)?.is_empty()
            }
            None => overlay.is_empty(),
        };
        results.push(json!({
            "start": label,
            "dragStart": [start.0, start.1],
            "dragResult": match &drag { Ok(()) => "ok".to_string(), Err(e) => format!("{e:?}") },
            "selectedRanges": ranges,
            "rangeCoversPhoto": covers,
            "overlayBands": overlay.len(),
            "capture": capture,
            "clearedAfter": cleared,
        }));
        sleep(BETWEEN_EXPERIMENTS);
    }
    Ok(json!({
        "photoBox": [x, top, right, bottom],
        "dragVia": [point.0, point.1],
        "dragEnd": [end_x, sel_bottom],
        "starts": results,
    }))
}

/// D14: which rectangles does `photo_boxes` find in the current view?
/// Sends no input. Saves the capture and one crop per box, so a box that
/// covers only part of a photo (the 354 x 64 strip of issue #4) shows.
fn d14_photo_boxes(
    win: &Live,
    chat: &ChatInfo,
    _guard: &mut ForegroundGuard<'_, Win32Live>,
    dir: &Path,
    name: &str,
) -> Result<Value> {
    let dpi = win.api.get_dpi_for_window(chat.hwnd);
    let frame = win.api.capture(chat.history)?;
    let boxes = photo_boxes(&frame, dpi);
    let mut listed = Vec::new();
    for (i, &(x1, y1, x2, y2)) in boxes.iter().enumerate() {
        let crop = frame.crop(x1, y1, x2, y2)?;
        listed.push(json!({
            "box": [x1, y1, x2, y2],
            "size": [x2 - x1, y2 - y1],
            "crop": save(&crop, dir, &format!("{name}_box{i}")),
        }));
    }
    Ok(json!({
        "dpi": dpi,
        "frame": [frame.width, frame.height],
        "capture": save(&frame, dir, name),
        "boxes": listed,
    }))
}

/// Step between interpolated drag points in D15, in client pixels.
const DRAG_STEP_PX: i32 = 12;

/// Points from `from` to `to`, `DRAG_STEP_PX` apart, `to` included.
fn interpolate(from: (i32, i32), to: (i32, i32)) -> Vec<(i32, i32)> {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let steps = (dx.abs().max(dy.abs()) / DRAG_STEP_PX).max(1);
    (1..=steps)
        .map(|i| (from.0 + dx * i / steps, from.1 + dy * i / steps))
        .collect()
}

/// D15: does the motion of the drag matter? D13 found no start that
/// selects with the one jump through the photo centre that
/// `PhotoLocator::selected` makes. Tries small steps beside and below the
/// photo, small steps straight across it, and small steps across the row
/// below the photo (a text row in the self chat), each judged with
/// `selected_ranges` and cleared with a posted click afterwards.
fn d15_drag_motion(
    win: &Live,
    chat: &ChatInfo,
    guard: &mut ForegroundGuard<'_, Win32Live>,
    dir: &Path,
    name: &str,
) -> Result<Value> {
    let dpi = win.api.get_dpi_for_window(chat.hwnd);
    let first = win.api.capture(chat.history)?;
    let Some(&(x, top, _right, bottom)) = photo_boxes(&first, dpi).last() else {
        return Ok(json!({"error": "no photo box in view"}));
    };
    let scale = dpi as f64 / 96.0;
    let end_x = first.width as i32 - (DRAG_END_RIGHT_INSET * scale).round() as i32;
    let sel_bottom = (bottom as i32 + 4).min(first.height as i32 - 5);
    let left_x = x as i32 - (DRAG_START_LEFT_GAP * scale).round() as i32;
    let start = (left_x, (top + (bottom - top) / 4) as i32);
    let corner = (left_x, sel_bottom);

    let mut beside = interpolate(start, corner);
    beside.extend(interpolate(corner, (end_x, sel_bottom)));
    let across = interpolate(start, (end_x, sel_bottom));
    let text_start = ((first.width / 4) as i32, sel_bottom + 16);
    let text_end = (end_x, first.height as i32 - 8);
    let text_row = interpolate(text_start, text_end);
    let variants = [
        ("smoothBeside", start, beside),
        ("smoothAcross", start, across),
        ("textRow", text_start, text_row),
    ];

    let mut results = Vec::new();
    for (label, origin, mut path) in variants {
        let end = path.pop().unwrap_or(origin);
        let clean = win.api.capture(chat.history)?;
        guard.focus(chat.history)?;
        let drag = guard.drag(chat.history, origin, end, &path);
        sleep(Duration::from_millis(DRAG_PAINT_MS));
        let selected = win.api.capture(chat.history)?;
        let ranges = selected_ranges(&clean, &selected);
        let overlay = selection_overlay(&selected);
        let capture = save(&selected, dir, &format!("{name}_{label}"));
        let cleared = match selection_clear_point(&selected, dpi) {
            Some((cx, cy)) => {
                win.api.click(chat.history, cx, cy, false, false)?;
                sleep(Duration::from_millis(400));
                bands(win, chat)?.is_empty()
            }
            None => overlay.is_empty(),
        };
        results.push(json!({
            "variant": label,
            "dragStart": [origin.0, origin.1],
            "dragEnd": [end.0, end.1],
            "points": path.len() + 2,
            "dragResult": match &drag { Ok(()) => "ok".to_string(), Err(e) => format!("{e:?}") },
            "selectedRanges": ranges,
            "overlayBands": overlay.len(),
            "capture": capture,
            "clearedAfter": cleared,
        }));
        sleep(BETWEEN_EXPERIMENTS);
    }
    Ok(json!({"photoBox": [x, top, _right, bottom], "variants": results}))
}
