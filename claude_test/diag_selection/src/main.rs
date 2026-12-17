//! One-off diagnostic for coport-uni/kakaotalk-ax#2.
//!
//! Runs experiments D1 to D5 and D7 to D10 of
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
use kakaotalk_ax::win32_attachment::{selection_clear_point, selection_overlay};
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

const EXPERIMENTS: [(&str, Experiment); 11] = [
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
