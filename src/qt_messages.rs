//! Chat transcript of the Qt6 backend: `read_messages`.
//!
//! The Qt6 build has no transcript copy like the classic build's Ctrl+A, Ctrl+C. Its chat
//! window exposes the message rows it has realised around the viewport as UIA elements
//! (survey §3): one `CommonChatItemDelegate` per row, named `<body>, <time>`, with the exact
//! body in a read-only `TextArea` value. Rows far from the viewport are not realised, so older
//! rows are reached with wheel messages posted to the chat window, as `open_room` does for the
//! room list, and the scroll position is put back afterwards.
//!
//! Two quirks shape the reading (survey §3). Some rows have no delegate node: their balloon
//! or image group is a direct child of the window instead. And a row that has scrolled out of
//! view can keep a stale rectangle. So a frame is only the rows that overlap the message
//! viewport, and frames taken after each wheel step are joined by the shift measured on the
//! rows that both frames show.

use std::sync::OnceLock;
use std::time::Instant;

use regex::Regex;
use serde_json::{json, Map, Value};

use crate::ax_core::legacy_snapshot_id;
use crate::error::{KaxError, Result};
use crate::qt_engine::{response, QtKakao, UIA_SOURCE};
use crate::qt_room_ops::{check_no_input, INPUT_IDLE_MS, SCROLL_SETTLE_SECS};
use crate::uia_api::{control_type, UiaApi, UiaNode, UiaRect, WindowState};
use crate::win32_rows::{attachment_type, is_date_line};

/// QML class of a message row of the chat window.
pub const MESSAGE_ROW_CLASS: &str = "CommonChatItemDelegate";
/// QML class of the group that shows a message's photos sent together.
pub const IMAGES_CLASS: &str = "ChatLogContentImages";
/// QML class of the group that shows a message's single photo.
pub const PHOTO_CLASS: &str = "ChatLogContentPhoto";
/// QML class of the chat window's footer pane, which holds the composer.
pub const CHAT_FOOTER_CLASS: &str = "ChatViewFooterNormal";
/// QML class of the room profile button in the chat window's header.
pub const ROOM_PROFILE_CLASS: &str = "TalkProfile";

/// Own balloons end close to the window's right edge, while others' start after a gap for
/// the sender's profile picture on the left (survey §3). A row is the user's own when its
/// gap on the left is more than this many times its gap on the right: on the survey host a
/// long own message had 199 px against 43 px, and the widest message of others 123 px
/// against at least 119 px.
const OWN_SIDE_GAP_RATIO: i32 = 2;
/// Levels below a chat window down to a message body: window, row, balloon, body.
const MESSAGE_DEPTH: usize = 3;
/// Pixels one wheel notch moves the chat's rows (measured on the survey host, survey §3).
const NOTCH_PX: i32 = 120;
/// Largest difference in pixels for which two sightings of a row count as the same row.
/// Rows move by whole notches, so this only absorbs rounding of the reported rectangles.
const SAME_ROW_TOLERANCE_PX: i32 = 4;
/// Upper bound on wheel steps towards older rows in one call. A step moves two thirds of a
/// viewport, about two rows on the survey host, so this reaches well over the 11 rows of the
/// verification record within the call.
const MAX_HISTORY_STEPS: i32 = 60;
/// Upper bound on wheel steps towards the newest row before reading. A chat that was opened by
/// `open_room` starts there, so this matters only after the user scrolled up.
const MAX_NEWEST_STEPS: i32 = 60;
/// Upper bound on further wheel steps towards older rows when the requested rows hold no
/// date separator above the page, so that `dateText` can be filled, as the macOS backend's
/// date search does for its pages. Kept short: a step costs about 0.85 s on the survey host,
/// and in a busy chat the day's separator can be a hundred notches up, out of reach anyway.
const MAX_DATE_SEARCH_STEPS: i32 = 3;
/// Frames read after a wheel step until two in a row agree.
const MAX_SETTLE_READS: usize = 6;
/// Pause between the frames compared after a wheel step.
const STABLE_POLL_SECS: f64 = 0.1;
/// Wait before a second try when a step towards older rows did not move them: at the top of
/// what it has loaded, the app asks the server for older rows and adds them a moment later.
const HISTORY_LOAD_SECS: f64 = 1.0;

fn time_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^(?:(?:오전|오후|AM|PM) )?\d{1,2}:\d{2}(?: (?:AM|PM))?$").unwrap()
    })
}

/// One message row of the chat window, in the screen position it had when it was read.
#[derive(Debug, Clone, PartialEq)]
pub struct QtMessageRow {
    /// `text`, `attachment`, `date` or `unclassified`, as in the classic transcript rows.
    pub kind: &'static str,
    /// The exact body of a text row; the row's label without its time otherwise.
    pub text: String,
    /// The time shown with the row, such as `오후 5:27`, when the row has one.
    pub time_text: Option<String>,
    /// `image` for a row that shows photos.
    pub attachment_type: Option<&'static str>,
    /// Whether the content sits on the right, the user's own side; `None` for rows without
    /// message content.
    pub is_self: Option<bool>,
    /// The sender's name, which the row's name puts before the body in others' messages.
    pub sender: Option<String>,
    /// The rectangle of the row's balloon or image group, or of the row itself when it has
    /// neither. The content keeps its place and size whether or not the app exposes the
    /// row's delegate node, which it does for some sightings of a row and not for others.
    pub rect: UiaRect,
}

impl QtMessageRow {
    /// Returns whether `other` can be this row seen at another scroll position: the same
    /// kind, body and content height. The time and a photo row's label come from the
    /// delegate's name, which is missing from some sightings, so they are compared only when
    /// both sightings have them.
    pub fn same_content(&self, other: &QtMessageRow) -> bool {
        let agree = |a: &str, b: &str| a.is_empty() || b.is_empty() || a == b;
        self.kind == other.kind
            && self.attachment_type == other.attachment_type
            && self.rect.height() == other.rect.height()
            && if self.kind == "attachment" {
                agree(&self.text, &other.text)
            } else {
                self.text == other.text
            }
            && agree(
                self.time_text.as_deref().unwrap_or(""),
                other.time_text.as_deref().unwrap_or(""),
            )
    }

    /// Takes the time and label that a sighting with the delegate node shows, where this
    /// sighting lacks them.
    fn complete_from(&mut self, other: &QtMessageRow) {
        if self.time_text.is_none() {
            self.time_text.clone_from(&other.time_text);
        }
        if self.text.is_empty() {
            self.text.clone_from(&other.text);
        }
        if self.sender.is_none() {
            self.sender.clone_from(&other.sender);
        }
    }

    fn snapshot_key(&self) -> Value {
        let body = if self.kind == "attachment" {
            ""
        } else {
            self.text.as_str()
        };
        json!([self.kind, self.attachment_type, body])
    }

    fn moved(&self, pixels: i32) -> QtMessageRow {
        let mut row = self.clone();
        row.rect.top += pixels;
        row.rect.bottom += pixels;
        row
    }
}

/// Splits `<label>, <time>` into the label and the time; a label without a trailing time is
/// returned whole.
fn split_time(name: &str) -> (&str, Option<&str>) {
    if time_regex().is_match(name) {
        return ("", Some(name));
    }
    match name.rsplit_once(", ") {
        Some((head, tail)) if time_regex().is_match(tail) => (head, Some(tail)),
        _ => (name, None),
    }
}

/// The element that holds the content of `node`: its first balloon, image or date group,
/// or its body Edit where the body has no balloon around it (others' messages, survey §3);
/// the node itself when it is one.
fn content_group(node: &UiaNode) -> Option<&UiaNode> {
    node.find_all(&|n| matches!(n.control_type, control_type::GROUP | control_type::EDIT))
        .into_iter()
        .next()
}

/// Splits the sender off a row label: the parts before `body` (a text row's exact body) or
/// before the first attachment marker part. Returns the sender, if any, and the rest.
fn split_sender<'a>(label: &'a str, body: Option<&str>) -> (Option<&'a str>, &'a str) {
    if let Some(body) = body.filter(|b| !b.is_empty()) {
        if label.starts_with(body) {
            return (None, label);
        }
        return match label.find(&format!(", {body}")) {
            Some(end) if end > 0 => (Some(&label[..end]), &label[end + 2..]),
            _ => (None, label),
        };
    }
    let mut start = 0;
    for part in label.split(", ") {
        if attachment_type(part).is_some() {
            return match start {
                0 => (None, label),
                _ => (Some(&label[..start - 2]), &label[start..]),
            };
        }
        start += part.len() + 2;
    }
    (None, label)
}

/// The row that `node` shows: a message row or a loose balloon or image group. `label` and
/// `time` come from the row's name; a loose group has neither.
fn content_row(
    node: &UiaNode,
    label: &str,
    time: Option<&str>,
    window: &UiaRect,
) -> Option<QtMessageRow> {
    // A body is a read-only Edit: `TextArea` in a balloon or a bare `TalkObjectText`
    // (survey §3). The composer is an Edit too, but it sits in the footer, which is skipped.
    let bodies: Vec<&str> = node
        .find_all(&|n| n.control_type == control_type::EDIT)
        .into_iter()
        .filter_map(|n| n.value.as_deref())
        .collect();
    let images = [IMAGES_CLASS, PHOTO_CLASS]
        .iter()
        .any(|c| node.qml_class() == *c || node.contains_class(c));
    // A date separator is a group with the date as its text; its row's name puts a word
    // before the date (survey §3).
    let date = node
        .find_all(&|n| n.control_type == control_type::TEXT && is_date_line(&n.name))
        .into_iter()
        .map(|n| n.name.clone())
        .next()
        .or_else(|| is_date_line(label).then(|| label.to_string()));
    let body = (!bodies.is_empty()).then(|| bodies.join("\n"));
    let (sender, rest) = split_sender(label, body.as_deref());
    let marker = attachment_type(rest.split(", ").next().unwrap_or(""));
    let (kind, text, attachment) = if let Some(body) = body {
        ("text", body, None)
    } else if images {
        ("attachment", rest.to_string(), Some("image"))
    } else if let Some(date) = date {
        ("date", date, None)
    } else if marker.is_some() {
        ("attachment", rest.to_string(), marker)
    } else if !label.is_empty() {
        ("unclassified", label.to_string(), None)
    } else {
        return None;
    };
    let time_text = time.map(ToString::to_string).or_else(|| {
        node.children
            .iter()
            .find(|c| c.control_type == control_type::TEXT && time_regex().is_match(&c.name))
            .map(|c| c.name.clone())
    });
    let group = content_group(node);
    let is_self = match (kind, group) {
        ("text" | "attachment", Some(g)) => {
            let left_gap = g.rect.left - window.left;
            let right_gap = window.right - g.rect.right;
            Some(left_gap > right_gap * OWN_SIDE_GAP_RATIO)
        }
        _ => None,
    };
    let sender = match kind {
        "text" | "attachment" => sender.map(ToString::to_string),
        _ => None,
    };
    Some(QtMessageRow {
        kind,
        text,
        time_text,
        attachment_type: attachment,
        is_self,
        sender,
        rect: group.map_or(node.rect, |g| g.rect),
    })
}

/// The chat window's message viewport: between the header's room profile button and the
/// footer. `None` when the window has no footer, as while it is still being built.
pub fn message_viewport(window: &UiaNode) -> Option<UiaRect> {
    let footer = window
        .children
        .iter()
        .find(|c| c.qml_class() == CHAT_FOOTER_CLASS)?;
    let top = window
        .children
        .iter()
        .find(|c| c.qml_class() == ROOM_PROFILE_CLASS)
        .map_or(window.rect.top, |p| p.rect.bottom);
    let viewport = UiaRect {
        left: window.rect.left,
        top,
        right: window.rect.right,
        bottom: footer.rect.top,
    };
    (viewport.height() > 0).then_some(viewport)
}

/// The message rows of `window` that overlap `viewport`, from the top down.
///
/// A loose balloon or image group stands for a row without a delegate node; a loose time
/// label is the time of the loose group it lies in.
pub fn frame_rows(window: &UiaNode, viewport: &UiaRect) -> Vec<QtMessageRow> {
    let mut rows: Vec<(QtMessageRow, bool)> = Vec::new();
    let mut loose_times: Vec<&UiaNode> = Vec::new();
    for child in &window.children {
        if child.control_type == control_type::BUTTON || child.qml_class() == CHAT_FOOTER_CLASS {
            continue;
        }
        if child.qml_class() == MESSAGE_ROW_CLASS {
            let (label, time) = split_time(&child.name);
            if let Some(row) = content_row(child, label, time, &window.rect) {
                rows.push((row, true));
            }
        } else if child.control_type == control_type::TEXT && child.children.is_empty() {
            if time_regex().is_match(&child.name) {
                loose_times.push(child);
            } else if let Some(row) = content_row(child, &child.name, None, &window.rect) {
                rows.push((row, false));
            }
        } else {
            let (label, time) = split_time(&child.name);
            if let Some(row) = content_row(child, label, time, &window.rect) {
                rows.push((row, false));
            }
        }
    }
    for label in loose_times {
        let (_, y) = label.rect.center();
        if let Some((row, _)) = rows.iter_mut().find(|(r, has_node)| {
            !has_node && r.time_text.is_none() && r.rect.top <= y && y <= r.rect.bottom
        }) {
            row.time_text = Some(label.name.clone());
        }
    }
    let mut frame: Vec<QtMessageRow> = rows
        .into_iter()
        .map(|(r, _)| r)
        .filter(|r| r.rect.overlaps_rows(viewport))
        .collect();
    frame.sort_by_key(|r| r.rect.top);
    frame
}

/// How far the rows moved from `before` to `after`, in pixels (positive: down), judged by
/// the rows that both frames show. `expected` is the shift the posted notches make away from
/// the ends of the chat: it wins when some row shows it, because rows that look alike, such
/// as photos of one size, also pair with each other at wrong shifts. Otherwise, at an end of
/// the chat, the most common shift wins and ties go to the one nearest `expected`. `None`
/// when no row of `after` was seen in `before`.
pub fn measure_shift(
    before: &[QtMessageRow],
    after: &[QtMessageRow],
    expected: i32,
) -> Option<i32> {
    if before.is_empty() && after.is_empty() {
        return Some(0);
    }
    let mut counts: Vec<(i32, usize)> = Vec::new();
    for a in after {
        for b in before.iter().filter(|b| a.same_content(b)) {
            let shift = a.rect.top - b.rect.top;
            match counts.iter_mut().find(|(s, _)| *s == shift) {
                Some((_, n)) => *n += 1,
                None => counts.push((shift, 1)),
            }
        }
    }
    if counts.iter().any(|(shift, _)| *shift == expected) {
        return Some(expected);
    }
    counts
        .into_iter()
        .max_by_key(|(shift, n)| (*n, -(shift - expected).abs()))
        .map(|(shift, _)| shift)
}

/// Returns whether `after` shows the rows of `before` at their places: more than half of the
/// rows of `before` wholly inside `viewport` are found in `after` with the same content
/// within [`SAME_ROW_TOLERANCE_PX`]. Seen live in a 1:1 room (#24), a frame read after a
/// scroll was undone can differ from the one read before it although no row moved: a row cut
/// by the viewport's edge is created only once it has been scrolled near, and an emoticon row
/// can come back as a bare 32 px element without its delegate. A scroll that was not undone
/// moves every row, by at least one 120 px notch, so it cannot pass.
fn same_view(before: &[QtMessageRow], after: &[QtMessageRow], viewport: &UiaRect) -> bool {
    let inside: Vec<&QtMessageRow> = before
        .iter()
        .filter(|r| viewport.contains(&r.rect))
        .collect();
    if inside.is_empty() {
        return !after.iter().any(|r| viewport.contains(&r.rect));
    }
    let placed = inside
        .iter()
        .filter(|r| {
            after.iter().any(|a| {
                a.same_content(r) && (a.rect.top - r.rect.top).abs() <= SAME_ROW_TOLERANCE_PX
            })
        })
        .count();
    placed * 2 > inside.len()
}

/// Returns whether two frames show the same rows at the same places.
fn same_frame(a: &[QtMessageRow], b: &[QtMessageRow]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            x.same_content(y) && (x.rect.top - y.rect.top).abs() <= SAME_ROW_TOLERANCE_PX
        })
}

/// The rows of several frames joined in the coordinates of the first frame.
pub struct Transcript {
    rows: Vec<QtMessageRow>,
    last: Vec<QtMessageRow>,
    /// Pixels the rows have moved down since the first frame.
    moved: i32,
}

impl Transcript {
    /// Starts a transcript with the rows of one frame.
    pub fn new(frame: Vec<QtMessageRow>) -> Self {
        Self {
            rows: frame.clone(),
            last: frame,
            moved: 0,
        }
    }

    /// Adds the frame read after a wheel step that should move the rows `expected` pixels
    /// and returns how far they moved, see [`measure_shift`].
    ///
    /// # Errors
    ///
    /// `chat_scroll_not_contiguous` when the frame shares no row with the previous one, so
    /// the rows in between may have been skipped.
    pub fn add(&mut self, frame: Vec<QtMessageRow>, expected: i32) -> Result<i32> {
        let shift = measure_shift(&self.last, &frame, expected)
            .ok_or_else(|| KaxError::blocked("chat_scroll_not_contiguous"))?;
        self.moved += shift;
        for row in &frame {
            let base = row.moved(-self.moved);
            let known = self.rows.iter_mut().find(|r| {
                r.same_content(&base) && (r.rect.top - base.rect.top).abs() <= SAME_ROW_TOLERANCE_PX
            });
            match known {
                Some(r) => r.complete_from(&base),
                None => self.rows.push(base),
            }
        }
        self.last = frame;
        Ok(shift)
    }

    /// The rows of the frame added last.
    pub fn last_frame(&self) -> &[QtMessageRow] {
        &self.last
    }

    /// The number of distinct rows seen so far.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Returns whether no row was seen.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The rows seen so far, oldest first.
    pub fn rows(&self) -> Vec<QtMessageRow> {
        let mut rows = self.rows.clone();
        rows.sort_by_key(|r| r.rect.top);
        rows
    }
}

/// The public JSON rows of `rows` (oldest first), in the classic transcript row shape.
/// `rowIndex` counts back from the newest row, which is 0, so that it stays the same for
/// every page of one snapshot however far a call scrolled. In the self chat every message is
/// the user's own and `sender` is the window title, the user's name.
pub fn rows_json(rows: &[QtMessageRow], self_chat_title: Option<&str>) -> Vec<Value> {
    let mut date: Option<String> = None;
    let newest = rows.len().saturating_sub(1);
    rows.iter()
        .enumerate()
        .map(|(i, r)| {
            if r.kind == "date" {
                date = Some(r.text.clone());
            }
            let message = matches!(r.kind, "text" | "attachment");
            let (is_self, sender, source) = match (message, self_chat_title, r.is_self) {
                (false, _, _) => (Value::Null, Value::Null, Value::Null),
                (true, Some(title), _) => (json!(true), json!(title), json!("self_chat")),
                (true, None, Some(true)) => (json!(true), Value::Null, json!("self_layout")),
                (true, None, Some(false)) => match &r.sender {
                    Some(name) => (json!(false), json!(name), json!("row")),
                    None => (json!(false), Value::Null, json!("not_own_layout")),
                },
                (true, None, None) => (Value::Null, Value::Null, Value::Null),
            };
            let attachments = match r.attachment_type {
                Some(kind) => json!([{
                    "type": kind,
                    "description": if r.text.is_empty() { Value::Null } else { json!(r.text) },
                    "title": Value::Null,
                    "textSource": "uia_name",
                }]),
                None => json!([]),
            };
            json!({
                "rowIndex": newest - i,
                "kind": r.kind,
                "sender": sender,
                "isSelf": is_self,
                "senderSource": source,
                "timeText": r.time_text,
                "dateText": date,
                "text": r.text,
                "attachments": attachments,
                "links": [],
                "axParts": [],
            })
        })
        .collect()
}

/// The chat window a `read_messages` call works in.
struct ChatView {
    hwnd: usize,
    /// The message viewport, between the room profile button and the footer.
    viewport: UiaRect,
    /// Where wheel messages are posted: the centre of the message viewport.
    point: (i32, i32),
    /// Notches per wheel step: two thirds of a viewport, so that consecutive frames share a
    /// band of a third of the viewport, which some row always crosses.
    step: i32,
}

/// Returns whether `rows` (oldest first) hold a date separator at or above the oldest of the
/// `newest` rows that a page returns.
fn date_known(rows: &[QtMessageRow], newest: usize) -> bool {
    let Some(last) = rows.len().checked_sub(1) else {
        return false;
    };
    let oldest = rows.len().saturating_sub(newest).min(last);
    rows[..=oldest].iter().any(|r| r.kind == "date")
}

fn count_kind(rows: &[QtMessageRow], kind: &str) -> usize {
    rows.iter().filter(|r| r.kind == kind).count()
}

impl<U: UiaApi> QtKakao<U> {
    fn chat_frame(&self, hwnd: usize) -> Result<Vec<QtMessageRow>> {
        let tree = self.api.tree(hwnd, MESSAGE_DEPTH)?;
        let viewport =
            message_viewport(&tree).ok_or_else(|| KaxError::blocked("chat_view_unavailable"))?;
        Ok(frame_rows(&tree, &viewport))
    }

    /// The frame after a wheel step, once the scroll animation has ended: the rows moved the
    /// `expected` pixels from `previous`, or two frames read apart agree (at an end of the
    /// chat), or the read limit is reached. With no `previous` frame only the agreement
    /// counts, as after the large steps that restore the scroll.
    fn settled_frame(
        &self,
        hwnd: usize,
        previous: Option<&[QtMessageRow]>,
        expected: i32,
    ) -> Result<Vec<QtMessageRow>> {
        self.api.pause(SCROLL_SETTLE_SECS);
        let arrived = |frame: &[QtMessageRow]| {
            previous.is_some_and(|p| measure_shift(p, frame, expected) == Some(expected))
        };
        let mut frame = self.chat_frame(hwnd)?;
        for _ in 0..MAX_SETTLE_READS {
            if arrived(&frame) {
                break;
            }
            self.api.pause(STABLE_POLL_SECS);
            let next = self.chat_frame(hwnd)?;
            if same_frame(&frame, &next) {
                return Ok(next);
            }
            frame = next;
        }
        Ok(frame)
    }

    /// Posts `notches` wheel notches (positive: towards older rows) to the chat, after
    /// checking that the user has not touched the input and that the chat is on top at the
    /// wheel point, and returns the settled frame (see [`Self::settled_frame`]).
    fn wheel_chat(
        &self,
        view: &ChatView,
        notches: i32,
        previous: Option<&[QtMessageRow]>,
        stamp: u32,
        actions: &mut usize,
    ) -> Result<Vec<QtMessageRow>> {
        check_no_input(&*self.api, stamp)?;
        let (x, y) = view.point;
        if self.api.window_at(x, y) != view.hwnd {
            return Err(KaxError::blocked("chat_view_obscured"));
        }
        self.api.post_wheel(view.hwnd, x, y, notches)?;
        *actions += 1;
        self.settled_frame(view.hwnd, previous, notches * NOTCH_PX)
    }

    /// Scrolls to the newest row. Returns its frame and the pixels the rows moved up.
    fn scroll_to_newest(
        &self,
        view: &ChatView,
        start: &[QtMessageRow],
        stamp: u32,
        actions: &mut usize,
    ) -> Result<(Vec<QtMessageRow>, i32)> {
        let mut frame = start.to_vec();
        let mut moved_up = 0;
        for _ in 0..MAX_NEWEST_STEPS {
            let next = self.wheel_chat(view, -view.step, Some(&frame), stamp, actions)?;
            let shift = measure_shift(&frame, &next, -view.step * NOTCH_PX)
                .ok_or_else(|| KaxError::blocked("chat_scroll_not_contiguous"))?;
            frame = next;
            if shift == 0 {
                return Ok((frame, moved_up));
            }
            moved_up -= shift;
        }
        Err(KaxError::blocked("chat_newest_row_not_reached"))
    }

    /// Puts the scroll back where the call found it: down to the newest row past the
    /// `older_notches` posted towards older rows, then up by the pixels the rows moved to
    /// reach the newest row. Returns whether the rows are back where they started.
    fn restore_chat_scroll(
        &self,
        view: &ChatView,
        older_notches: i32,
        newest_moved: i32,
        start: &[QtMessageRow],
        stamp: u32,
        actions: &mut usize,
    ) -> Result<bool> {
        let mut frame = None;
        if older_notches > 0 {
            let notches = -(older_notches + view.step);
            frame = Some(self.wheel_chat(view, notches, None, stamp, actions)?);
        }
        let back = (newest_moved + NOTCH_PX / 2) / NOTCH_PX;
        if back > 0 {
            frame = Some(self.wheel_chat(view, back, None, stamp, actions)?);
        }
        let frame = match frame {
            Some(f) => f,
            None => self.chat_frame(view.hwnd)?,
        };
        Ok(same_view(&frame, start, &view.viewport))
    }

    /// `read_messages` without its argument checks.
    pub(crate) fn read_messages_inner(
        &self,
        window_title: &str,
        limit: i64,
        offset: i64,
        snapshot_id: &str,
    ) -> Result<Value> {
        self.read_rows(
            window_title,
            limit,
            offset,
            snapshot_id,
            MAX_DATE_SEARCH_STEPS,
        )
    }

    /// The newest `limit` rows of the chat window `window_title`, in the `read_messages`
    /// shape, without searching above them for a date separator: send confirmation needs
    /// only the rows, and the date search costs a few seconds.
    pub(crate) fn newest_rows(&self, window_title: &str, limit: i64) -> Result<Value> {
        self.read_rows(window_title, limit, 0, "", 0)
    }

    /// `read_messages` with at most `max_date_steps` wheel steps spent above the page to find
    /// its date separator.
    fn read_rows(
        &self,
        window_title: &str,
        limit: i64,
        offset: i64,
        snapshot_id: &str,
        max_date_steps: i32,
    ) -> Result<Value> {
        let started = Instant::now();
        let app = self.app()?;
        self.check_ready(&app)?;
        let chat = self
            .exact_chat(&app, window_title)?
            .ok_or_else(|| KaxError::blocked("target_room_window_not_open"))?;
        if self.api.window_state(chat.hwnd)? == WindowState::Minimized {
            return Err(KaxError::blocked("chat_window_minimized"));
        }
        let self_chat = self.is_self_window(chat.hwnd)?;
        let tree = self.api.tree(chat.hwnd, MESSAGE_DEPTH)?;
        let viewport =
            message_viewport(&tree).ok_or_else(|| KaxError::blocked("chat_view_unavailable"))?;
        let view = ChatView {
            hwnd: chat.hwnd,
            viewport,
            point: viewport.center(),
            step: (viewport.height() * 2 / 3 / NOTCH_PX).max(1),
        };
        let start = frame_rows(&tree, &viewport);
        let stamp = self.api.idle(INPUT_IDLE_MS)?;
        let mut actions = 0;

        let (newest, newest_moved) = self.scroll_to_newest(&view, &start, stamp, &mut actions)?;
        let anchor: Vec<Value> = newest.iter().map(QtMessageRow::snapshot_key).collect();
        let actual = legacy_snapshot_id(&json!([chat.name, UIA_SOURCE, anchor]));
        if !snapshot_id.is_empty() && snapshot_id != actual {
            let restored =
                self.restore_chat_scroll(&view, 0, newest_moved, &start, stamp, &mut actions)?;
            let mut m = Map::new();
            m.insert(
                "reason".to_string(),
                json!("Chat rows changed; restart at offset 0"),
            );
            m.insert("snapshotId".to_string(), json!(actual));
            m.insert("items".to_string(), json!([]));
            m.insert("uiActions".to_string(), json!(actions));
            m.insert("scrollRestored".to_string(), json!(restored));
            return Ok(response("snapshot_changed", m));
        }

        let page_rows = (offset + limit) as usize;
        let wanted = page_rows + 1;
        let mut transcript = Transcript::new(newest);
        let mut older_notches = 0;
        let mut top_reached = false;
        let mut waited_for_load = false;
        let mut history_steps = 0;
        let mut date_steps = 0;
        loop {
            if transcript.is_empty() {
                break;
            }
            if transcript.len() < wanted {
                if history_steps == MAX_HISTORY_STEPS {
                    break;
                }
                history_steps += 1;
            } else if date_known(&transcript.rows(), page_rows) {
                break;
            } else {
                if date_steps == max_date_steps {
                    break;
                }
                date_steps += 1;
            }
            let previous = transcript.last_frame().to_vec();
            let frame = self.wheel_chat(&view, view.step, Some(&previous), stamp, &mut actions)?;
            older_notches += view.step;
            if transcript.add(frame, view.step * NOTCH_PX)? != 0 {
                waited_for_load = false;
            } else if waited_for_load {
                top_reached = true;
                break;
            } else {
                waited_for_load = true;
                self.api.pause(HISTORY_LOAD_SECS);
            }
        }
        if transcript.is_empty() {
            top_reached = true;
        }
        let restored = self.restore_chat_scroll(
            &view,
            older_notches,
            newest_moved,
            &start,
            stamp,
            &mut actions,
        )?;

        let rows = transcript.rows();
        let date_search = match (date_known(&rows, page_rows), date_steps) {
            (true, 0) => "page",
            (true, _) => "above",
            (false, _) => "not_found",
        };
        let title = self_chat.then_some(chat.name.as_str());
        let all = rows_json(&rows, title);
        let end = all.len().saturating_sub(offset as usize);
        let begin = end.saturating_sub(limit as usize);
        let has_more = begin > 0 || !top_reached;
        let next_offset = if has_more {
            json!(offset as usize + (end - begin))
        } else {
            Value::Null
        };
        let elapsed = (started.elapsed().as_secs_f64() * 1000.0 * 10.0).round() / 10.0;
        let mut m = Map::new();
        m.insert("windowTitle".to_string(), json!(chat.name));
        m.insert("items".to_string(), Value::Array(all[begin..end].to_vec()));
        m.insert("total".to_string(), json!(rows.len()));
        m.insert("limit".to_string(), json!(limit));
        m.insert("offset".to_string(), json!(offset));
        m.insert("hasMore".to_string(), json!(has_more));
        m.insert("nextOffset".to_string(), next_offset);
        m.insert("snapshotId".to_string(), json!(actual));
        m.insert("textExact".to_string(), json!(true));
        m.insert(
            "textMessageCount".to_string(),
            json!(count_kind(&rows, "text")),
        );
        m.insert(
            "unclassifiedRowCount".to_string(),
            json!(count_kind(&rows, "unclassified")),
        );
        m.insert(
            "attachmentRowCount".to_string(),
            json!(count_kind(&rows, "attachment")),
        );
        m.insert(
            "coverage".to_string(),
            json!({
                "scope": "scrolled_chat_rows",
                "historyComplete": false,
                "consistency": "best_effort",
                "exposedRowCount": rows.len(),
                "rowsTruncated": false,
                "rowStart": 0,
                "rowLimit": wanted,
                "topReached": top_reached,
                "dateSearch": date_search,
                "scrollPerformed": actions > 0,
                "scrollRestored": restored,
            }),
        );
        m.insert("uiActions".to_string(), json!(actions));
        m.insert("elapsedMs".to_string(), json!(elapsed));
        Ok(response("ok", m))
    }
}
