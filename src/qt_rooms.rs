//! Room list rows of the Qt6 KakaoTalk build: reading the room list from a UIA tree and
//! splitting each row's accessible name into its parts.
//!
//! A row's `Name` joins its parts with `, `: the title, then for some rooms the member count
//! (`<n>명`), the unread count (`새로운 메시지 <n>개`) and `알림 꺼짐`, then the last message
//! and its time (survey §2). The self chat reads `나와의 채팅, <own name>, <message>, <time>`.
//! Titles and messages can contain `, ` themselves, so the split is a best effort: callers
//! that must be exact match on [`QtRoomRow::label`] instead.

use std::sync::OnceLock;

use regex::Regex;
use serde_json::{json, Value};

use crate::uia_api::{UiaNode, UiaRect, ROOM_LIST_CLASS, ROOM_ROW_CLASS, SELF_ROOM_TITLE};

/// Separator Qt puts between the parts of a row's accessible name.
const PART_SEPARATOR: &str = ", ";

/// `source` of room rows read from the Qt6 build.
pub const ROOM_ROW_SOURCE: &str = "windows_uia";

/// One row of the room list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QtRoomRow {
    /// The row's whole accessible name, exactly as UIA reports it.
    pub label: String,
    /// The room title split off the label.
    pub title: String,
    /// The last message, when the label has one.
    pub preview: Option<String>,
    /// The time of the last message (`오전/오후 h:mm` or a date), when the label ends with one.
    pub time: Option<String>,
    /// The member count of a group room.
    pub member_count: Option<u32>,
    /// The number of unread messages (0 when the label has no unread part).
    pub unread_count: u32,
    /// Whether notifications are off (`알림 꺼짐`).
    pub muted: bool,
    /// Whether this is the self chat (`나와의 채팅`).
    pub is_self: bool,
    /// Whether the label starts with `팀채팅`, the mark of a team chat; the title follows it.
    pub team_chat: bool,
    /// The row's rectangle on screen.
    pub rect: UiaRect,
}

impl QtRoomRow {
    /// Returns whether the row belongs to a room titled exactly `title`: the label starts with
    /// the title followed by the part separator. This does not depend on how the rest of the
    /// label splits.
    pub fn has_title(&self, title: &str) -> bool {
        let label = if self.team_chat {
            &self.label[TEAM_CHAT_PART.len() + PART_SEPARATOR.len()..]
        } else {
            self.label.as_str()
        };
        label
            .strip_prefix(title)
            .is_some_and(|rest| rest.starts_with(PART_SEPARATOR))
    }

    /// The row as `rooms` reports it, with the fields of the classic backend's rows.
    pub fn to_public_json(&self, row_index: usize) -> Value {
        json!({
            "rowIndex": row_index,
            "name": self.title,
            "preview": self.preview,
            "unread": self.unread_count > 0,
            "unreadCount": self.unread_count,
            "isSelf": self.is_self,
            "teamChat": self.team_chat,
            "label": self.label,
            "textExact": true,
            "source": ROOM_ROW_SOURCE,
        })
    }
}

fn time_pattern() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"^(?:(?:오전|오후) \d{1,2}:\d{2}|어제|\d{1,2}월 \d{1,2}일|\d{4}\. \d{1,2}\. \d{1,2}\.)$",
        )
        .unwrap()
    })
}

fn member_pattern() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(\d+)명$").unwrap())
}

fn unread_pattern() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^새로운 메시지 (\d+)개$").unwrap())
}

/// Label text for rooms with notifications off.
const MUTED_PART: &str = "알림 꺼짐";
/// First label part of a team chat row, before the title (seen on the survey host's two team
/// chats: `팀채팅, <title>, <n>명, ...`); the chat window's title is the title alone.
const TEAM_CHAT_PART: &str = "팀채팅";

fn is_marker(part: &str) -> bool {
    part == MUTED_PART || member_pattern().is_match(part) || unread_pattern().is_match(part)
}

/// Splits a row's accessible name into a [`QtRoomRow`] at `rect`.
pub fn parse_room_label(label: &str, rect: UiaRect) -> QtRoomRow {
    let mut parts: Vec<&str> = label.split(PART_SEPARATOR).collect();
    let team_chat = parts.len() > 1 && parts[0] == TEAM_CHAT_PART;
    if team_chat {
        parts.remove(0);
    }
    let time = match parts.last() {
        Some(last) if parts.len() > 1 && time_pattern().is_match(last) => {
            parts.pop().map(str::to_string)
        }
        _ => None,
    };
    let mut row = QtRoomRow {
        label: label.to_string(),
        title: String::new(),
        preview: None,
        time,
        member_count: None,
        unread_count: 0,
        muted: false,
        is_self: parts.first() == Some(&SELF_ROOM_TITLE),
        team_chat,
        rect,
    };
    let join = |slice: &[&str]| (!slice.is_empty()).then(|| slice.join(PART_SEPARATOR));
    if row.is_self {
        row.title = SELF_ROOM_TITLE.to_string();
        // The part after the title is the user's own profile name, not the message.
        let message_start = if parts.len() > 2 { 2 } else { 1 };
        row.preview = join(&parts[message_start.min(parts.len())..]);
        return row;
    }
    // The title ends at the first marker part; without markers it is the first part.
    let first_marker = parts
        .iter()
        .skip(1)
        .position(|p| is_marker(p))
        .map(|i| i + 1);
    let (title_end, message_start) = match first_marker {
        Some(start) => {
            let mut end = start;
            while end < parts.len() && is_marker(parts[end]) {
                let part = parts[end];
                if part == MUTED_PART {
                    row.muted = true;
                } else if let Some(c) = member_pattern().captures(part) {
                    row.member_count = c[1].parse().ok();
                } else if let Some(c) = unread_pattern().captures(part) {
                    row.unread_count = c[1].parse().unwrap_or(0);
                }
                end += 1;
            }
            (start, end)
        }
        None => (1.min(parts.len()), 1.min(parts.len())),
    };
    row.title = parts[..title_end].join(PART_SEPARATOR);
    row.preview = join(&parts[message_start..]);
    row
}

/// The room list of a main window tree, or `None` when the `채팅` tab with its list is not
/// shown.
pub fn room_list(main: &UiaNode) -> Option<&UiaNode> {
    main.find_all(&|n| n.qml_class() == ROOM_LIST_CLASS)
        .into_iter()
        .next()
}

/// The rows of `list` whose centre lies inside the list's own rectangle, top to bottom. Qt
/// keeps delegates outside the viewport in its cache and reports them as on screen, so the
/// rectangles decide what is visible (survey §2).
pub fn visible_rows(list: &UiaNode) -> Vec<QtRoomRow> {
    let mut rows: Vec<QtRoomRow> = all_rows(list)
        .into_iter()
        .filter(|row| {
            let (_, y) = row.rect.center();
            y >= list.rect.top && y < list.rect.bottom
        })
        .collect();
    rows.sort_by_key(|row| row.rect.top);
    rows
}

/// Every row delegate of `list`, cached ones outside the viewport included, in UIA order.
pub fn all_rows(list: &UiaNode) -> Vec<QtRoomRow> {
    list.children
        .iter()
        .filter(|n| n.qml_class() == ROOM_ROW_CLASS)
        .map(|n| parse_room_label(&n.name, n.rect))
        .collect()
}
