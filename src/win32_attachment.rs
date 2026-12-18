//! Locate a photo in a Windows KakaoTalk chat using rendered bounds and exact clipboard evidence.

use std::collections::HashSet;
use std::sync::OnceLock;
use std::time::Duration;

use regex::Regex;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::error::{KaxError, Result};
use crate::win32_api::{until, Win32Api};
use crate::win32_clipboard::ForegroundGuard;
use crate::win32_image::Frame;
use crate::win32_rows::{transcript_rows, OcrLine};

/// Shortest foreground run, in pixels at 96 DPI, that can be part of a
/// photo. Timestamps, read counts and avatars are narrower.
const PHOTO_MIN_RUN: f64 = 54.0;

/// How far, in pixels at 96 DPI, a run's ends may differ from a track's
/// and how many rows a track may skip while still continuing.
const PHOTO_TRACK_TOLERANCE: f64 = 7.0;

/// Longest stretch of background-like pixels, in pixels at 96 DPI, that
/// still counts as one run. Also the vertical slack for joining a
/// fragment to a track (see `photo_boxes`). Never below
/// `PHOTO_MIN_GAP_PX`.
const PHOTO_RUN_GAP: f64 = 3.0;
const PHOTO_MIN_GAP_PX: usize = 2;

/// Columns skipped at the left and right of the history, in pixels at
/// 96 DPI: the left margin, and the scroll bar with its gutter.
const PHOTO_LEFT_SKIP: f64 = 9.0;
const PHOTO_RIGHT_SKIP: f64 = 22.0;

/// Smallest per-channel difference from the row background, sampled at
/// `SELECTION_BACKGROUND_X`, that marks a pixel as foreground.
const PHOTO_FOREGROUND_DIFF: i32 = 25;

/// Shortest photo, in pixels at 96 DPI. Single-line bubbles are shorter.
const PHOTO_MIN_HEIGHT: f64 = 40.0;

/// Share of a photo's rows that must hold a run. Bubbles with a tail or
/// sparse text fall below it.
const PHOTO_MIN_COVERAGE: f64 = 0.76;

/// Rows at the top and bottom of the capture within which a box counts as
/// cut off by the view edge and is dropped.
const PHOTO_EDGE_MARGIN: usize = 2;

/// A rectangle being grown row by row in `photo_boxes`.
struct PhotoTrack {
    left: usize,
    top: usize,
    right: usize,
    /// One past the last row that held a run of this track.
    bottom: usize,
    /// The distinct rows that held a run of this track, ascending.
    rows: Vec<usize>,
}

impl PhotoTrack {
    fn add(&mut self, start: usize, end: usize, y: usize) {
        self.left = self.left.min(start);
        self.right = self.right.max(end);
        self.top = self.top.min(y);
        self.bottom = self.bottom.max(y + 1);
        if self.rows.last() != Some(&y) {
            self.rows.push(y);
        }
    }

    fn absorb(&mut self, other: PhotoTrack) {
        self.left = self.left.min(other.left);
        self.right = self.right.max(other.right);
        self.top = self.top.min(other.top);
        self.bottom = self.bottom.max(other.bottom);
        self.rows.extend(other.rows);
        self.rows.sort_unstable();
        self.rows.dedup();
    }
}

/// Find compact rectangular foreground regions against the chat background.
///
/// Each pixel row is split into runs of foreground pixels, and runs on
/// nearby rows are grown into rectangles. A photo may hold areas close to
/// the background colour, such as a pale wall, which split one of its
/// rows into fragments whose ends do not match the photo's. A fragment
/// therefore also joins a track it lies inside, and a run that spans
/// earlier fragments merges them, but only when it directly follows them
/// (within the run gap), so that separate messages stay apart. Without
/// this a two-photo row came back as a 64-pixel strip (issue #4).
pub fn photo_boxes(frame: &Frame, dpi: u32) -> Vec<(usize, usize, usize, usize)> {
    let scale = dpi as f64 / 96.0;
    let scaled = |value: f64| (value * scale).round() as usize;
    let minimum = scaled(PHOTO_MIN_RUN);
    let tolerance = scaled(PHOTO_TRACK_TOLERANCE);
    let gap = scaled(PHOTO_RUN_GAP).max(PHOTO_MIN_GAP_PX);
    let left = scaled(PHOTO_LEFT_SKIP);
    let right = frame.width.saturating_sub(scaled(PHOTO_RIGHT_SKIP));
    if right <= left || right - left < minimum {
        return Vec::new();
    }

    let mut tracks: Vec<PhotoTrack> = Vec::new();
    let mut finished: Vec<PhotoTrack> = Vec::new();

    for y in 1..frame.height.saturating_sub(1) {
        let (b, g, r) = frame.pixel(SELECTION_BACKGROUND_X, y);
        let mut runs: Vec<(usize, usize)> = Vec::new();
        let mut start: Option<usize> = None;
        let mut last: Option<usize> = None;

        for x in left..right {
            let (bb, gg, rr) = frame.pixel(x, y);
            let diff = (b as i32 - bb as i32)
                .abs()
                .max((g as i32 - gg as i32).abs())
                .max((r as i32 - rr as i32).abs());
            if diff >= PHOTO_FOREGROUND_DIFF {
                if last.is_none() || x - last.unwrap() > gap {
                    if let (Some(s), Some(l)) = (start, last) {
                        if l + 1 - s >= minimum {
                            runs.push((s, l + 1));
                        }
                    }
                    start = Some(x);
                }
                last = Some(x);
            }
        }
        if let (Some(s), Some(l)) = (start, last) {
            if l + 1 - s >= minimum {
                runs.push((s, l + 1));
            }
        }

        for (r_start, r_end) in runs {
            let near = |t: &PhotoTrack, slack: usize| y.saturating_sub(t.bottom) <= slack;
            let same_shape = tracks.iter().position(|t| {
                near(t, tolerance)
                    && t.left.abs_diff(r_start) <= tolerance
                    && t.right.abs_diff(r_end) <= tolerance
            });
            if let Some(i) = same_shape {
                tracks[i].add(r_start, r_end, y);
                continue;
            }
            let inside = tracks.iter().position(|t| {
                near(t, gap) && r_start + tolerance >= t.left && r_end <= t.right + tolerance
            });
            if let Some(i) = inside {
                tracks[i].add(r_start, r_end, y);
                continue;
            }
            let mut merged = PhotoTrack {
                left: r_start,
                top: y,
                right: r_end,
                bottom: y + 1,
                rows: vec![y],
            };
            let mut remaining = Vec::with_capacity(tracks.len());
            for t in tracks {
                if near(&t, gap) && t.left + tolerance >= r_start && t.right <= r_end + tolerance {
                    merged.absorb(t);
                } else {
                    remaining.push(t);
                }
            }
            remaining.push(merged);
            tracks = remaining;
        }

        let mut remaining = Vec::with_capacity(tracks.len());
        for t in tracks {
            if y.saturating_sub(t.bottom) > tolerance {
                finished.push(t);
            } else {
                remaining.push(t);
            }
        }
        tracks = remaining;
    }
    finished.extend(tracks);

    let min_height = scaled(PHOTO_MIN_HEIGHT);
    finished
        .into_iter()
        .filter(|t| {
            let h = t.bottom.saturating_sub(t.top);
            h >= min_height
                && (t.rows.len() as f64) >= (h as f64) * PHOTO_MIN_COVERAGE
                && t.top > PHOTO_EDGE_MARGIN
                && t.bottom < frame.height.saturating_sub(PHOTO_EDGE_MARGIN)
        })
        .map(|t| (t.left, t.top, t.right, t.bottom))
        .collect()
}

pub fn candidate_rows(rows: &[Value], copied: &str, last: bool) -> HashSet<usize> {
    if copied.is_empty() {
        return HashSet::new();
    }
    let part = transcript_rows(copied);
    let size = part.len();
    if size == 0 || size > rows.len() {
        return HashSet::new();
    }
    let single_plain = size == 1
        && part[0].get("sender").and_then(|v| v.as_str()).is_none()
        && part[0].get("kind").and_then(|v| v.as_str()) != Some("date");

    let mut result = HashSet::new();
    for start in 0..=(rows.len() - size) {
        let all_match = rows[start..start + size]
            .iter()
            .zip(part.iter())
            .all(|(full, selected)| {
                if single_plain {
                    full.get("text").and_then(|v| v.as_str()) == Some(copied)
                } else {
                    full.get("text") == selected.get("text")
                        && full.get("sender") == selected.get("sender")
                        && full.get("timeText") == selected.get("timeText")
                }
            });
        if all_match {
            let idx = if last { start + size - 1 } else { start };
            if let Some(ri) = rows[idx].get("rowIndex").and_then(|v| v.as_u64()) {
                result.insert(ri as usize);
            }
        }
    }
    result
}

pub fn viewport_key(frame: &Frame) -> Result<[u8; 32]> {
    if frame.width < 24 || frame.height < 8 {
        return Err(KaxError::blocked("capture_geometry_invalid"));
    }
    let cropped = frame.crop(1, 1, frame.width - 15, frame.height - 1)?;
    let mut hasher = Sha256::new();
    hasher.update(&cropped.data);
    let digest = hasher.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    Ok(out)
}

/// Viewport hash excluding the top floating date-pill band (y < 40 * scale) and scrollbar,
/// so fading date pills after search/scroll do not falsely report `scrollRestored: false`.
pub fn stable_viewport_key(frame: &Frame, dpi: u32) -> Result<[u8; 32]> {
    if frame.width < 24 || frame.height < 8 {
        return Err(KaxError::blocked("capture_geometry_invalid"));
    }
    let scale = (if dpi == 0 { 96 } else { dpi }) as f64 / 96.0;
    let top_cut = (40.0 * scale).round() as usize;
    let y_start = if frame.height > top_cut + 24 { top_cut } else { 1 };
    let cropped = frame.crop(1, y_start, frame.width - 15, frame.height - 1)?;
    let mut hasher = Sha256::new();
    hasher.update(&cropped.data);
    let digest = hasher.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    Ok(out)
}

pub fn selected_ranges(clean: &Frame, selected: &Frame) -> Vec<(usize, usize)> {
    if (clean.width, clean.height) != (selected.width, selected.height) {
        return Vec::new();
    }
    let mut bands: Vec<(usize, usize)> = Vec::new();
    for y in 1..clean.height.saturating_sub(1) {
        let mut darkened = 0usize;
        let mut x = 8usize;
        while x < clean.width.saturating_sub(17) {
            let (b1, g1, r1) = clean.pixel(x, y);
            let (b2, g2, r2) = selected.pixel(x, y);
            let sum1 = b1 as i32 + g1 as i32 + r1 as i32;
            let sum2 = b2 as i32 + g2 as i32 + r2 as i32;
            if sum1 - sum2 > 50 {
                darkened += 1;
            }
            x += 4;
        }
        if darkened < 7 {
            continue;
        }
        if let Some(last) = bands.last_mut() {
            if y.saturating_sub(last.1) <= 2 {
                last.1 = y + 1;
                continue;
            }
        }
        bands.push((y, y + 1));
    }
    bands.into_iter().filter(|(a, b)| b - a >= 12).collect()
}

/// Brightness ratio KakaoTalk applies to a selected history row: a
/// selected pixel is the unselected one times this ratio.
const SELECTION_TINT_RATIO: f64 = 0.682;

/// Largest per-channel difference still counted as the selection tint.
const SELECTION_TINT_TOLERANCE: i32 = 2;

/// Column of the history control that holds the plain row background.
/// It sits in the left margin, which a selection never tints.
const SELECTION_BACKGROUND_X: usize = 3;

/// The colour a background pixel takes when its row is selected.
fn selection_tint(background: (u8, u8, u8)) -> (i32, i32, i32) {
    let tint = |channel: u8| (channel as f64 * SELECTION_TINT_RATIO).round() as i32;
    (tint(background.0), tint(background.1), tint(background.2))
}

fn is_selection_tint(pixel: (u8, u8, u8), tint: (i32, i32, i32)) -> bool {
    (pixel.0 as i32 - tint.0).abs() <= SELECTION_TINT_TOLERANCE
        && (pixel.1 as i32 - tint.1).abs() <= SELECTION_TINT_TOLERANCE
        && (pixel.2 as i32 - tint.2).abs() <= SELECTION_TINT_TOLERANCE
}

pub fn selection_overlay(frame: &Frame) -> Vec<(usize, usize)> {
    let mut bands: Vec<(usize, usize)> = Vec::new();
    for y in 0..frame.height {
        let bg = frame.pixel(SELECTION_BACKGROUND_X, y);
        if bg.0.max(bg.1).max(bg.2) < 28 {
            continue;
        }
        let exp = selection_tint(bg);
        let mut matches = 0usize;
        let mut x = 12usize;
        while x < frame.width.saturating_sub(20) {
            if is_selection_tint(frame.pixel(x, y), exp) {
                matches += 1;
            }
            x += 3;
        }
        if matches < 6 {
            continue;
        }
        if let Some(last) = bands.last_mut() {
            if y.saturating_sub(last.1) <= 2 {
                last.1 = y + 1;
                continue;
            }
        }
        bands.push((y, y + 1));
    }
    bands.into_iter().filter(|(a, b)| b - a >= 12).collect()
}

/// The clearing click used before `selection_clear_point`: the left
/// margin near the bottom edge. KakaoTalk ignores it on hosts where the
/// rows start further right, so it is only a last resort.
const LEGACY_CLEAR_X: i32 = 5;
const LEGACY_CLEAR_BOTTOM_OFFSET: i32 = 8;

/// Half the side of the square around a clearing point that must be
/// tint only, in pixels at 96 DPI. It keeps the point off bubbles,
/// links, avatars and text, which are never drawn in the tinted
/// background colour.
const CLEAR_PATCH_HALF_SIDE: f64 = 4.0;

/// How far right of the start of the tint the search begins, in pixels
/// at 96 DPI, so that the point is not on the tint's anti-aliased edge.
const CLEAR_START_INSET: f64 = 6.0;

/// How far right of the start of the tint the search goes, in pixels at
/// 96 DPI. The plain strip between the row edge and the first bubble or
/// avatar is narrower than this.
const CLEAR_SEARCH_WIDTH: f64 = 120.0;

/// Find a point inside a selected history row where a click clears the
/// selection.
///
/// KakaoTalk ignores clicks in the margin left of its rows, which is
/// where the old clearing click at `x = 5` landed. A click on the row
/// itself clears the selection. The point returned lies on a square of
/// plain tinted background, so it is not on a bubble, link, avatar or
/// button that a click would open.
///
/// Returns `None` when no selected row has such a square, for example
/// when nothing is selected.
pub fn selection_clear_point(frame: &Frame, dpi: u32) -> Option<(i32, i32)> {
    let scale = (if dpi == 0 { 96 } else { dpi }) as f64 / 96.0;
    let half = (CLEAR_PATCH_HALF_SIDE * scale).round() as usize;
    let inset = (CLEAR_START_INSET * scale).round() as usize;
    let search = (CLEAR_SEARCH_WIDTH * scale).round() as usize;

    let tint_at = |y: usize| selection_tint(frame.pixel(SELECTION_BACKGROUND_X, y));
    let patch_is_tint = |cx: usize, cy: usize| {
        (cy - half..=cy + half).all(|y| {
            let tint = tint_at(y);
            (cx - half..=cx + half).all(|x| is_selection_tint(frame.pixel(x, y), tint))
        })
    };

    // Adjacent selected rows merge into one band, and its middle line can
    // fall on the untinted gap between two rows. Try lines from the
    // middle outwards, one patch apart.
    let step = 2 * half + 1;
    for &(top, bottom) in selection_overlay(frame).iter().rev() {
        if bottom - top <= 2 * half {
            continue;
        }
        let (low, high) = (top + half, bottom - half - 1);
        let middle = (top + bottom) / 2;
        let lines = (0..)
            .map(|i: usize| i.div_ceil(2) * step)
            .take_while(|&offset| middle >= low + offset || middle + offset <= high)
            .enumerate()
            .filter_map(|(i, offset)| {
                if i % 2 == 0 {
                    middle.checked_add(offset).filter(|&y| y <= high)
                } else {
                    middle.checked_sub(offset).filter(|&y| y >= low)
                }
            });
        for y in lines {
            let tint = tint_at(y);
            let Some(start) = (SELECTION_BACKGROUND_X + 1..frame.width)
                .find(|&x| is_selection_tint(frame.pixel(x, y), tint))
            else {
                continue;
            };
            let first = (start + inset).max(half);
            let last = (start + search).min(frame.width.saturating_sub(half + 1));
            if let Some(x) = (first..=last).find(|&x| patch_is_tint(x, y)) {
                return Some((x as i32, y as i32));
            }
        }
    }
    None
}

pub fn scrollbar_edge(frame: &Frame, dpi: u32) -> Option<&'static str> {
    let scale = dpi as f64 / 96.0;
    let margin = ((4.0 * scale).round() as usize).max(3);
    let column = frame.width.saturating_sub((8.0 * scale).round() as usize);
    if column <= 4 || column >= frame.width {
        return None;
    }
    let mut thumb = Vec::new();
    for y in 0..frame.height {
        let bg = frame.pixel(3, y);
        let shade = frame.pixel(column, y);
        let d0 = bg.0 as i32 - shade.0 as i32;
        let d1 = bg.1 as i32 - shade.1 as i32;
        let d2 = bg.2 as i32 - shade.2 as i32;
        if (12..=100).contains(&d0) && (12..=100).contains(&d1) && (12..=100).contains(&d2) {
            thumb.push(y);
        }
    }
    if thumb.len() < (20.0 * scale).round() as usize
        || thumb[thumb.len() - 1] - thumb[0] + 1 != thumb.len()
    {
        return None;
    }
    if thumb[0] <= margin && thumb[thumb.len() - 1] < frame.height.saturating_sub(margin + 1) {
        return Some("top");
    }
    if thumb[thumb.len() - 1] >= frame.height.saturating_sub(margin + 1) && thumb[0] > margin {
        return Some("bottom");
    }
    None
}

/// What an attempt to clear the history selection did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionClear {
    /// Clicked a point inside a selected row (`selection_clear_point`).
    RowClicked,
    /// No point inside a selected row was found, so the older margin
    /// sequence of `Win32Api::clear_selection` was sent instead.
    MarginFallback,
    /// Nothing was sent, because the chat window was not in the
    /// foreground or its history control was gone.
    Skipped,
}

/// Factor by which the history capture is enlarged before its time labels
/// are read with OCR. The labels are about 11 pixels tall at 96 DPI; the
/// self-chat menu check in `win32_engine` enlarges by the same factor.
pub const TIME_LABEL_OCR_SCALE: usize = 2;

/// A time of day as a history row shows it, such as `오후 2:48`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockTime {
    /// `Some(true)` for 오후 or PM, `Some(false)` for 오전 or AM, `None`
    /// when the text carries no marker.
    pub afternoon: Option<bool>,
    pub hour: u32,
    pub minute: u32,
}

fn clock_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(오전|오후|AM|PM)?(\d{1,2})([:;.]?)(\d{2})(AM|PM)?$").unwrap())
}

impl ClockTime {
    /// Reads a text that is a time label and nothing else, such as
    /// `오후 2:48`, `PM 2:48` or `2:48`.
    ///
    /// OCR of the history drops the colon now and then (`오후 250`), so a
    /// text with a 오전, 오후, AM or PM marker may lack it; a bare number
    /// needs it, since a read count or a figure in a bubble could be read
    /// as a time otherwise. Any other text, such as a bubble line that
    /// OCR joined to its label, gives `None`.
    pub fn parse(text: &str) -> Option<Self> {
        let compact: String = text
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect::<String>()
            .to_uppercase();
        let caps = clock_regex().captures(&compact)?;
        let marker = caps.get(1).or_else(|| caps.get(5)).map(|m| m.as_str());
        if marker.is_none() && caps[3].is_empty() {
            return None;
        }
        let hour: u32 = caps[2].parse().ok()?;
        let minute: u32 = caps[4].parse().ok()?;
        if hour > 23 || minute > 59 {
            return None;
        }
        Some(Self {
            afternoon: marker.map(|m| m == "오후" || m == "PM"),
            hour,
            minute,
        })
    }

    /// Whether two times can be the same: hour and minute equal, and the
    /// markers equal where both texts have one.
    pub fn agrees_with(&self, other: &ClockTime) -> bool {
        self.hour == other.hour
            && self.minute == other.minute
            && match (self.afternoon, other.afternoon) {
                (Some(a), Some(b)) => a == b,
                _ => true,
            }
    }
}

/// The offsets at which the selected history bands line up with the rows
/// by their time labels.
///
/// `bands` are the Ctrl+A bands of the view from top to bottom, one per
/// row, and band `b` shows row `b + offset`. `lines` are OCR lines of the
/// view enlarged `scale` times. Each line that is a time label alone
/// (see `ClockTime::parse`) is put on the band holding its centre, and an
/// offset is kept only when every band with a label shows a row whose
/// `timeText` agrees with it. Bands without a label do not constrain the
/// offset: KakaoTalk draws the time only on the last message of a run
/// sent in the same minute, and OCR misses some labels. When no band has
/// a label, every possible offset is returned.
///
/// This replaces the drag selection that `PhotoLocator` used to bind a
/// photo to its row: on current KakaoTalk builds a drag selects text
/// inside one bubble and never a row (issue #4).
pub fn time_label_offsets(
    rows: &[Value],
    bands: &[(usize, usize)],
    lines: &[OcrLine],
    scale: f64,
) -> Vec<usize> {
    if bands.is_empty() || bands.len() > rows.len() {
        return Vec::new();
    }
    let labels: Vec<(usize, ClockTime)> = lines
        .iter()
        .filter_map(|line| {
            let time = ClockTime::parse(&line.text)?;
            let centre = (line.y + line.height / 2.0) / scale;
            let band = bands
                .iter()
                .position(|&(top, bottom)| top as f64 <= centre && centre < bottom as f64)?;
            Some((band, time))
        })
        .collect();
    (0..=rows.len() - bands.len())
        .filter(|&offset| {
            labels.iter().all(|&(band, time)| {
                rows[band + offset]
                    .get("timeText")
                    .and_then(Value::as_str)
                    .and_then(ClockTime::parse)
                    .is_some_and(|row_time| row_time.agrees_with(&time))
            })
        })
        .collect()
}

/// Callbacks required by `PhotoLocator` to interact with the chat history list.
pub trait PhotoLocatorHost<A: Win32Api> {
    fn api(&self) -> &A;
    fn chat_hwnd(&self) -> usize;
    fn history_hwnd(&self) -> usize;
    fn arm_history(&self, guard: &mut ForegroundGuard<'_, A>) -> Result<()>;
    fn after_copy(&self, guard: &mut ForegroundGuard<'_, A>) -> Result<SelectionClear>;
    /// Reads the text lines of `frame` with OCR, for the time labels.
    fn ocr_lines(&self, frame: &Frame) -> Result<Vec<OcrLine>>;
}

pub struct PhotoLocator<'a, 'b, 'g, A: Win32Api, H: PhotoLocatorHost<A>> {
    host: &'a H,
    guard: &'b mut ForegroundGuard<'g, A>,
    rows: &'a [Value],
    target_row_index: usize,
    wheel_steps: i32,
}

impl<'a, 'b, 'g, A: Win32Api, H: PhotoLocatorHost<A>> PhotoLocator<'a, 'b, 'g, A, H> {
    pub fn new(
        host: &'a H,
        guard: &'b mut ForegroundGuard<'g, A>,
        rows: &'a [Value],
        target_row_index: usize,
    ) -> Self {
        Self {
            host,
            guard,
            rows,
            target_row_index,
            wheel_steps: 0,
        }
    }

    fn view(&self) -> Result<Frame> {
        self.host.api().capture(self.host.history_hwnd())
    }

    fn clean_view(&mut self) -> Result<Frame> {
        let frame = self.view()?;
        if selection_overlay(&frame).is_empty() {
            return Ok(frame);
        }
        if self.host.after_copy(self.guard)? == SelectionClear::Skipped {
            return Err(KaxError::blocked("foreground_changed"));
        }
        let frame = self.view()?;
        if selection_overlay(&frame).is_empty() {
            return Ok(frame);
        }
        // Second attempt with real input. The margin point is kept only
        // for a frame with no plain tinted patch to click.
        let dpi = self.host.api().get_dpi_for_window(self.host.chat_hwnd());
        let (x, y) = selection_clear_point(&frame, dpi).unwrap_or((
            LEGACY_CLEAR_X,
            frame.height as i32 - LEGACY_CLEAR_BOTTOM_OFFSET,
        ));
        self.guard.click(self.host.history_hwnd(), x, y)?;
        let found = until(
            || {
                let pic = self.view().ok()?;
                if selection_overlay(&pic).is_empty() {
                    Some(pic)
                } else {
                    None
                }
            },
            0.4,
            0.025,
        );
        found.ok_or_else(|| KaxError::blocked("attachment_selection_not_cleared"))
    }

    fn in_view(&mut self, frame: &Frame) -> Result<Option<Frame>> {
        let dpi = self.host.api().get_dpi_for_window(self.host.chat_hwnd());
        let dpi = if dpi == 0 { 96 } else { dpi };
        let boxes = photo_boxes(frame, dpi);
        if boxes.is_empty() {
            return Ok(None);
        }
        let index = self.target_row_index;
        let history = self.host.history_hwnd();
        self.host.arm_history(self.guard)?;
        self.guard.keys(history, &[65], true)?;
        let bands = {
            std::thread::sleep(Duration::from_millis(130));
            let res = self.view().map(|v| selected_ranges(frame, &v));
            let _ = self.host.after_copy(self.guard);
            res?
        };

        let mut offset: Option<usize> = None;
        if !bands.is_empty() && bands.len() <= self.rows.len() {
            let edge = scrollbar_edge(frame, dpi);
            if bands[0].0 > 3
                && (edge == Some("top")
                    || (bands.len() == self.rows.len()
                        && bands[bands.len() - 1].1 < frame.height.saturating_sub(3)))
            {
                offset = Some(0);
            } else if edge == Some("bottom")
                && bands[bands.len() - 1].1 < frame.height.saturating_sub(3)
            {
                offset = Some(self.rows.len() - bands.len());
            }
        }
        if offset.is_none() && !bands.is_empty() && bands.len() <= self.rows.len() {
            let lines = self.host.ocr_lines(&frame.scale(TIME_LABEL_OCR_SCALE))?;
            let found = time_label_offsets(self.rows, &bands, &lines, TIME_LABEL_OCR_SCALE as f64);
            if found.len() == 1 {
                offset = Some(found[0]);
            }
        }
        let Some(off) = offset else {
            return Ok(None);
        };
        if index < off || index - off >= bands.len() {
            return Ok(None);
        }
        let (top, bottom) = bands[index - off];
        let inside: Vec<_> = boxes
            .iter()
            .copied()
            .filter(|b| top.saturating_sub(3) <= b.1 && b.3 <= bottom + 3)
            .collect();
        if inside.len() != 1 {
            return Ok(None);
        }
        let b = inside[0];
        Ok(Some(frame.crop(b.0, b.1, b.2, b.3)?))
    }

    fn wheel(&mut self, direction: i32) -> Result<Frame> {
        self.guard.check()?;
        self.wheel_unchecked(direction)
    }

    /// Scrolls the history one wheel notch without the guard's input check.
    ///
    /// Only `restore` uses it: the wheel is a posted message and moves no
    /// cursor, and a search that stopped with `user_input_active` used to
    /// leave the history scrolled away from where the caller had it
    /// (issue #4).
    fn wheel_unchecked(&mut self, direction: i32) -> Result<Frame> {
        self.host
            .api()
            .wheel(self.host.history_hwnd(), 120 * direction)?;
        self.wheel_steps += direction;
        std::thread::sleep(Duration::from_millis(140));
        self.clean_view()
    }

    fn restore(&mut self, initial: [u8; 32], initial_stable: [u8; 32], dpi: u32) -> Result<bool> {
        if self.wheel_steps == 0 {
            return Ok(true);
        }
        let steps = self.wheel_steps.unsigned_abs();
        for _ in 0..steps {
            let step = if self.wheel_steps > 0 { -1 } else { 1 };
            let f = self.wheel_unchecked(step)?;
            if viewport_key(&f)? == initial || stable_viewport_key(&f, dpi)? == initial_stable {
                self.wheel_steps = 0;
                return Ok(true);
            }
        }
        let f = self.clean_view()?;
        Ok(viewport_key(&f)? == initial || stable_viewport_key(&f, dpi)? == initial_stable)
    }

    pub fn locate(&mut self) -> Result<(Frame, bool)> {
        let dpi = self.host.api().get_dpi_for_window(self.host.chat_hwnd());
        let mut frame = self.clean_view()?;
        let initial = viewport_key(&frame)?;
        let initial_stable = stable_viewport_key(&frame, dpi)?;
        let mut image = self.in_view(&frame)?;
        if let Some(img) = image {
            return Ok((img, true));
        }

        let mut seen = HashSet::new();
        seen.insert(initial);
        let search_res: Result<Option<Frame>> = (|| {
            for direction in [1i32, -1] {
                for _ in 0..16 {
                    let old = viewport_key(&frame)?;
                    frame = self.wheel(direction)?;
                    let current = viewport_key(&frame)?;
                    if current == old {
                        self.wheel_steps -= direction;
                        break;
                    }
                    if seen.insert(current) {
                        if let Some(found) = self.in_view(&frame)? {
                            return Ok(Some(found));
                        }
                    }
                }
                if direction == 1 {
                    let _ = self.restore(initial, initial_stable, dpi)?;
                    frame = self.clean_view()?;
                }
            }
            Ok(None)
        })();

        let restored = self.restore(initial, initial_stable, dpi).unwrap_or(false);
        image = search_res?;
        let Some(img) = image else {
            return Err(KaxError::blocked("attachment_position_not_verified"));
        };
        Ok((img, restored))
    }
}
