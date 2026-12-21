//! Tests of the Qt6 backend's room list: splitting row labels, `rooms`, `open_room` and
//! `close_room`, over a fake app whose room list scrolls and whose rows open chat windows.

use std::sync::{Arc, Mutex, OnceLock};

use kakaotalk_ax::ax_core::KakaoBackend;
use kakaotalk_ax::error::{KaxError, Result};
use kakaotalk_ax::qt_engine::{QtKakao, UIA_SOURCE};
use kakaotalk_ax::qt_rooms::parse_room_label;
use kakaotalk_ax::uia_api::{
    control_type, UiaApi, UiaNode, UiaRect, WindowState, SELF_PROFILE_LABEL,
};
use serde_json::Value;

const PID: u32 = 4100;
const CREATED: u64 = 133_000_000_000_000_000;
const MAIN_HWND: usize = 0x1000;
const SELF_HWND: usize = 0x2000;
const ROOM_HWND: usize = 0x3000;
const OTHER_APP_HWND: usize = 0x9000;
/// Geometry of the surveyed main window (physical pixels).
const LIST_RECT: UiaRect = UiaRect {
    left: 1656,
    top: 620,
    right: 2320,
    bottom: 1470,
};
const ROW_LEFT: i32 = 1684;
const ROW_RIGHT: i32 = 2292;
const ROW_HEIGHT: i32 = 140;
/// Pixels one wheel notch moved the surveyed list.
const NOTCH_PX: i32 = 120;
const OWN_NAME: &str = "Own Name";
const ALICE: &str = "Alice";
const TEAM: &str = "Team";

fn rect_at(top: i32) -> UiaRect {
    UiaRect {
        left: ROW_LEFT,
        top,
        right: ROW_RIGHT,
        bottom: top + ROW_HEIGHT,
    }
}

fn node(
    control: i32,
    class_name: &str,
    name: &str,
    rect: UiaRect,
    children: Vec<UiaNode>,
) -> UiaNode {
    UiaNode {
        control_type: control,
        class_name: class_name.to_string(),
        name: name.to_string(),
        rect,
        enabled: true,
        children,
        ..UiaNode::default()
    }
}

#[derive(Clone)]
struct Chat {
    title: String,
    hwnd: usize,
    is_self: bool,
    draft: String,
}

struct Room {
    label: String,
    /// Top of the row before any scrolling.
    top: i32,
    opens: Option<Chat>,
}

#[derive(Default)]
struct State {
    rooms: Vec<Room>,
    /// Pixels the rows moved down from scrolling up.
    offset: i32,
    minimized: bool,
    chats: Vec<Chat>,
    input_tick: u32,
    user_types_after_idle: bool,
    /// Another window covers the list: `window_at` reports it and wheel notches are lost.
    obscured: bool,
    /// The list is at its end: wheel notches do not move it.
    stuck: bool,
    log: Vec<String>,
}

#[derive(Default)]
struct FakeApp {
    st: Mutex<State>,
}

impl FakeApp {
    fn with_rooms(rooms: Vec<Room>) -> Self {
        let app = Self::default();
        app.st.lock().unwrap().rooms = rooms;
        app
    }

    fn log(&self) -> Vec<String> {
        self.st.lock().unwrap().log.clone()
    }

    fn row_rect(st: &State, room: &Room) -> UiaRect {
        rect_at(room.top + st.offset)
    }

    fn main_tree(st: &State) -> UiaNode {
        let tabs = vec![node(
            control_type::TAB_ITEM,
            "TabMenuButton_QML_250",
            "채팅",
            UiaRect::default(),
            vec![],
        )];
        let side = node(
            control_type::TAB,
            "QQuickFocusScope",
            "메인",
            UiaRect::default(),
            tabs,
        );
        let rows = st
            .rooms
            .iter()
            .map(|r| {
                node(
                    control_type::LIST_ITEM,
                    "ChatRoomItemDelegate_QMLTYPE_303",
                    &r.label,
                    Self::row_rect(st, r),
                    vec![],
                )
            })
            .collect();
        let list = node(
            control_type::LIST,
            "ChatRoomList_QMLTYPE_295",
            "전체 채팅방",
            LIST_RECT,
            rows,
        );
        let stack = node(
            control_type::PANE,
            "StackView_QMLTYPE_338",
            "",
            UiaRect::default(),
            vec![side, list],
        );
        let mut main = node(
            control_type::WINDOW,
            "MainWindow_QMLTYPE_171",
            "카카오톡",
            UiaRect::default(),
            vec![stack],
        );
        main.hwnd = MAIN_HWND;
        main
    }

    fn chat_tree(chat: &Chat) -> UiaNode {
        let profile_name = if chat.is_self {
            SELF_PROFILE_LABEL.to_string()
        } else {
            format!("{}, 채팅방 프로필", chat.title)
        };
        let profile = node(
            control_type::BUTTON,
            "TalkProfile",
            &profile_name,
            UiaRect::default(),
            vec![],
        );
        let mut composer = node(
            control_type::EDIT,
            "TextObjectTextArea_QMLTYPE_382_QML_387",
            "",
            UiaRect::default(),
            vec![],
        );
        composer.value = Some(chat.draft.clone());
        let input = node(
            control_type::GROUP,
            "ChatInput",
            "",
            UiaRect::default(),
            vec![composer],
        );
        let footer = node(
            control_type::PANE,
            "ChatViewFooterNormal",
            "",
            UiaRect::default(),
            vec![input],
        );
        let mut window = node(
            control_type::WINDOW,
            "NormalChatWindow_QMLTYPE_358",
            &chat.title,
            UiaRect::default(),
            vec![profile, footer],
        );
        window.hwnd = chat.hwnd;
        window
    }
}

impl UiaApi for FakeApp {
    fn qt_processes(&self) -> Vec<(u32, u64)> {
        vec![(PID, CREATED)]
    }

    fn top_level(&self, _pid: u32) -> Result<Vec<UiaNode>> {
        let st = self.st.lock().unwrap();
        let mut tops = vec![UiaNode {
            children: vec![],
            ..Self::main_tree(&st)
        }];
        for chat in &st.chats {
            tops.push(UiaNode {
                children: vec![],
                ..Self::chat_tree(chat)
            });
        }
        Ok(tops)
    }

    fn tree(&self, hwnd: usize, _depth: usize) -> Result<UiaNode> {
        let st = self.st.lock().unwrap();
        if hwnd == MAIN_HWND {
            return Ok(Self::main_tree(&st));
        }
        st.chats
            .iter()
            .find(|c| c.hwnd == hwnd)
            .map(Self::chat_tree)
            .ok_or_else(|| KaxError::blocked("uia_element_unavailable"))
    }

    fn window_state(&self, hwnd: usize) -> Result<WindowState> {
        let st = self.st.lock().unwrap();
        Ok(if hwnd == MAIN_HWND && st.minimized {
            WindowState::Minimized
        } else {
            WindowState::Normal
        })
    }

    fn close_window(&self, hwnd: usize) -> Result<()> {
        let mut st = self.st.lock().unwrap();
        st.log.push(format!("close {hwnd:#x}"));
        st.chats.retain(|c| c.hwnd != hwnd);
        Ok(())
    }

    fn post_double_click(&self, hwnd: usize, x: i32, y: i32) -> Result<()> {
        let mut st = self.st.lock().unwrap();
        st.log.push(format!("double-click {hwnd:#x} {x},{y}"));
        let hit = st.rooms.iter().find(|r| {
            let rect = Self::row_rect(&st, r);
            x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom
        });
        if let Some(chat) = hit.and_then(|r| r.opens.clone()) {
            st.chats.push(chat);
        }
        Ok(())
    }

    fn window_at(&self, _x: i32, _y: i32) -> usize {
        if self.st.lock().unwrap().obscured {
            OTHER_APP_HWND
        } else {
            MAIN_HWND
        }
    }

    fn post_wheel(&self, hwnd: usize, _x: i32, _y: i32, notches: i32) -> Result<()> {
        let mut st = self.st.lock().unwrap();
        st.log.push(format!("wheel {hwnd:#x} {notches}"));
        if !st.obscured && !st.stuck {
            st.offset += notches * NOTCH_PX;
        }
        Ok(())
    }

    fn idle(&self, _milliseconds: u32) -> Result<u32> {
        let mut st = self.st.lock().unwrap();
        let tick = st.input_tick;
        if st.user_types_after_idle {
            st.input_tick += 1;
        }
        Ok(tick)
    }

    fn last_input(&self) -> Result<u32> {
        Ok(self.st.lock().unwrap().input_tick)
    }
}

fn self_chat() -> Chat {
    Chat {
        title: OWN_NAME.to_string(),
        hwnd: SELF_HWND,
        is_self: true,
        draft: String::new(),
    }
}

fn alice_chat() -> Chat {
    Chat {
        title: ALICE.to_string(),
        hwnd: ROOM_HWND,
        is_self: false,
        draft: String::new(),
    }
}

fn room(label: &str, top: i32, opens: Option<Chat>) -> Room {
    Room {
        label: label.to_string(),
        top,
        opens,
    }
}

/// Four rows: one above the viewport (the self chat), three inside it.
fn standard_rooms() -> Vec<Room> {
    vec![
        room(
            &format!("나와의 채팅, {OWN_NAME}, note to self, 오후 5:27"),
            LIST_RECT.top - ROW_HEIGHT * 2,
            Some(self_chat()),
        ),
        room(
            &format!("{ALICE}, see you, 오후 7:52"),
            LIST_RECT.top,
            Some(alice_chat()),
        ),
        room(
            &format!("{TEAM}, 5명, 새로운 메시지 3개, 알림 꺼짐, a, b, 오후 4:32"),
            LIST_RECT.top + ROW_HEIGHT,
            None,
        ),
        room("Bob, hi, 어제", LIST_RECT.top + ROW_HEIGHT * 2, None),
    ]
}

fn backend(app: Arc<FakeApp>) -> QtKakao<FakeApp> {
    static ROOT: OnceLock<tempfile::TempDir> = OnceLock::new();
    let root = ROOT.get_or_init(|| tempfile::tempdir().unwrap()).path();
    QtKakao::with_roots(app, root.join("ui"), root.join("send"))
}

fn items(value: &Value) -> Vec<Value> {
    value["items"].as_array().cloned().expect("items array")
}

#[test]
fn a_plain_row_splits_into_title_preview_and_time() {
    let row = parse_room_label("Alice, see you, 오후 7:52", rect_at(0));
    assert_eq!(row.title, ALICE);
    assert_eq!(row.preview.as_deref(), Some("see you"));
    assert_eq!(row.time.as_deref(), Some("오후 7:52"));
    assert_eq!(
        (row.unread_count, row.member_count, row.muted, row.is_self),
        (0, None, false, false)
    );
}

#[test]
fn markers_end_the_title_and_commas_stay_in_the_message() {
    let row = parse_room_label(
        "A, B, C, 3명, 새로운 메시지 12개, 알림 꺼짐, x, y, 오후 4:32",
        rect_at(0),
    );
    assert_eq!(row.title, "A, B, C");
    assert_eq!(row.member_count, Some(3));
    assert_eq!(row.unread_count, 12);
    assert!(row.muted);
    assert_eq!(row.preview.as_deref(), Some("x, y"));
}

#[test]
fn the_self_row_drops_the_own_name_part() {
    let row = parse_room_label("나와의 채팅, Own Name, note, 오후 5:27", rect_at(0));
    assert!(row.is_self);
    assert_eq!(row.title, "나와의 채팅");
    assert_eq!(row.preview.as_deref(), Some("note"));
}

#[test]
fn a_title_matches_only_up_to_the_separator() {
    let row = parse_room_label("Alice, hi, 오후 1:00", rect_at(0));
    assert!(row.has_title(ALICE));
    assert!(!row.has_title("Ali"));
    assert!(!row.has_title("Alice, hi, 오후 1:00"));
}

#[test]
fn a_label_without_a_time_keeps_its_last_part() {
    let row = parse_room_label("Alice, still typing", rect_at(0));
    assert_eq!(row.time, None);
    assert_eq!(row.preview.as_deref(), Some("still typing"));
}

#[test]
fn rooms_lists_the_visible_rows_top_to_bottom() {
    let qt = backend(Arc::new(FakeApp::with_rooms(standard_rooms())));
    let out = qt.rooms("", false, 300, None).unwrap();
    assert_eq!(out["status"], "ok");
    assert_eq!(out["source"], UIA_SOURCE);
    assert_eq!(out["textExact"], true);
    assert_eq!(out["scope"], "currently_visible_room_list");
    let rows = items(&out);
    let names: Vec<&str> = rows.iter().map(|r| r["name"].as_str().unwrap()).collect();
    assert_eq!(names, [ALICE, TEAM, "Bob"]);
    assert_eq!(rows[1]["rowIndex"], 1);
    assert_eq!(rows[1]["unread"], true);
    assert_eq!(rows[1]["unreadCount"], 3);
    assert!(rows.iter().all(|r| r["isSelf"] == false));
    assert_eq!(out["totalExposed"], 3);
}

#[test]
fn rooms_marks_only_the_self_row_as_self() {
    let app = Arc::new(FakeApp::with_rooms(standard_rooms()));
    app.st.lock().unwrap().offset = ROW_HEIGHT * 2;
    let rows = items(&backend(app).rooms("", false, 300, None).unwrap());
    let flags: Vec<bool> = rows
        .iter()
        .map(|r| r["isSelf"].as_bool().unwrap())
        .collect();
    assert_eq!(flags.iter().filter(|f| **f).count(), 1);
    assert_eq!(rows[0]["name"], "나와의 채팅");
    assert_eq!(rows[0]["isSelf"], true);
}

#[test]
fn rooms_filters_by_title_ignoring_case() {
    let qt = backend(Arc::new(FakeApp::with_rooms(standard_rooms())));
    let rows = items(&qt.rooms("aLiC", false, 300, None).unwrap());
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["name"], ALICE);
}

#[test]
fn rooms_with_the_main_window_minimized_is_main_window_not_visible() {
    let app = Arc::new(FakeApp::with_rooms(standard_rooms()));
    app.st.lock().unwrap().minimized = true;
    let out = backend(app).rooms("", false, 300, None).unwrap();
    assert_eq!(out["status"], "blocked");
    assert_eq!(out["reason"], "main_window_not_visible");
}

#[test]
fn folders_and_room_scrolling_stay_unsupported_on_windows() {
    let qt = backend(Arc::new(FakeApp::with_rooms(standard_rooms())));
    assert_eq!(qt.folders().unwrap()["reason"], "folder_unsupported");
    assert_eq!(
        qt.rooms("", false, 300, Some("x")).unwrap()["reason"],
        "folder_unsupported"
    );
    assert_eq!(
        qt.rooms("", true, 300, None).unwrap()["reason"],
        "room_list_scroll_unsupported"
    );
}

#[test]
fn opening_the_self_chat_scrolls_to_its_row_and_back() {
    let app = Arc::new(FakeApp::with_rooms(standard_rooms()));
    let out = backend(Arc::clone(&app))
        .open_room("나와의 채팅", true)
        .unwrap();
    assert_eq!(out["status"], "ok", "{out}");
    assert_eq!(out["windowTitle"], OWN_NAME);
    assert_eq!(out["alreadyOpen"], false);
    assert_eq!(out["isSelf"], true);
    assert_eq!(out["roomListScrolled"], true);
    assert_eq!(out["roomListScrollRestored"], true);
    let log = app.log();
    let up: i32 = log
        .iter()
        .filter(|l| l.starts_with("wheel") && l.ends_with(" 1"))
        .count() as i32;
    assert!(up > 0);
    assert_eq!(
        log.iter().filter(|l| l.starts_with("double-click")).count(),
        1
    );
    assert_eq!(app.st.lock().unwrap().offset, 0, "the list is put back");
}

#[test]
fn an_open_self_window_is_reused_without_input() {
    let app = Arc::new(FakeApp::with_rooms(standard_rooms()));
    app.st.lock().unwrap().chats.push(self_chat());
    let out = backend(Arc::clone(&app))
        .open_room("나와의 채팅", true)
        .unwrap();
    assert_eq!(out["alreadyOpen"], true);
    assert_eq!(out["windowTitle"], OWN_NAME);
    assert!(app.log().is_empty());
}

#[test]
fn opening_by_title_double_clicks_the_row_centre() {
    let app = Arc::new(FakeApp::with_rooms(standard_rooms()));
    let out = backend(Arc::clone(&app)).open_room(ALICE, false).unwrap();
    assert_eq!(out["status"], "ok", "{out}");
    assert_eq!(out["windowTitle"], ALICE);
    assert!(out.get("isSelf").is_none());
    let (x, y) = rect_at(LIST_RECT.top).center();
    assert_eq!(app.log(), [format!("double-click {MAIN_HWND:#x} {x},{y}")]);
}

#[test]
fn a_room_missing_from_the_list_is_not_clicked() {
    let app = Arc::new(FakeApp::with_rooms(standard_rooms()));
    let out = backend(Arc::clone(&app))
        .open_room("Nobody", false)
        .unwrap();
    assert_eq!(out["reason"], "room_not_in_exposed_list");
    assert!(app.log().is_empty());
}

#[test]
fn two_rows_with_the_same_title_are_ambiguous() {
    let mut rooms = standard_rooms();
    rooms.push(room(
        &format!("{ALICE}, other room, 오후 1:00"),
        LIST_RECT.top + ROW_HEIGHT * 3,
        None,
    ));
    let app = Arc::new(FakeApp::with_rooms(rooms));
    let out = backend(Arc::clone(&app)).open_room(ALICE, false).unwrap();
    assert_eq!(out["reason"], "target_room_ambiguous");
    assert!(app.log().is_empty());
}

#[test]
fn a_window_with_another_title_is_closed_again() {
    let mut rooms = standard_rooms();
    rooms[1].opens = Some(Chat {
        title: "Someone Else".to_string(),
        ..alice_chat()
    });
    let app = Arc::new(FakeApp::with_rooms(rooms));
    let out = backend(Arc::clone(&app)).open_room(ALICE, false).unwrap();
    assert_eq!(out["reason"], "target_room_title_mismatch");
    assert!(app.log().contains(&format!("close {ROOM_HWND:#x}")));
    assert!(app.st.lock().unwrap().chats.is_empty());
}

#[test]
fn require_self_rejects_an_open_window_that_is_not_the_self_chat() {
    let app = Arc::new(FakeApp::with_rooms(standard_rooms()));
    app.st.lock().unwrap().chats.push(alice_chat());
    let out = backend(app).open_room(ALICE, true).unwrap();
    assert_eq!(out["reason"], "self_chat_unverified");
}

#[test]
fn user_input_stops_the_open_before_the_click() {
    let app = Arc::new(FakeApp::with_rooms(standard_rooms()));
    app.st.lock().unwrap().user_types_after_idle = true;
    let out = backend(Arc::clone(&app)).open_room(ALICE, false).unwrap();
    assert_eq!(out["reason"], "user_input_active");
    assert!(app.log().iter().all(|l| !l.starts_with("double-click")));
}

#[test]
fn close_room_closes_a_window_with_an_empty_composer() {
    let app = Arc::new(FakeApp::with_rooms(standard_rooms()));
    app.st.lock().unwrap().chats.push(self_chat());
    let out = backend(Arc::clone(&app)).close_room(OWN_NAME).unwrap();
    assert_eq!(out["status"], "ok", "{out}");
    assert_eq!(out["alreadyClosed"], false);
    assert!(app.st.lock().unwrap().chats.is_empty());
}

#[test]
fn close_room_keeps_a_window_with_a_draft() {
    let app = Arc::new(FakeApp::with_rooms(standard_rooms()));
    app.st.lock().unwrap().chats.push(Chat {
        draft: "unsent".to_string(),
        ..self_chat()
    });
    let out = backend(Arc::clone(&app)).close_room(OWN_NAME).unwrap();
    assert_eq!(out["reason"], "existing_draft_preserved");
    assert_eq!(app.st.lock().unwrap().chats.len(), 1);
}

#[test]
fn close_room_of_a_closed_window_reports_already_closed() {
    let qt = backend(Arc::new(FakeApp::with_rooms(standard_rooms())));
    let out = qt.close_room(OWN_NAME).unwrap();
    assert_eq!(out["status"], "ok");
    assert_eq!(out["alreadyClosed"], true);
}

#[test]
fn a_covered_list_is_not_scrolled() {
    let app = Arc::new(FakeApp::with_rooms(standard_rooms()));
    app.st.lock().unwrap().obscured = true;
    let out = backend(Arc::clone(&app))
        .open_room("나와의 채팅", true)
        .unwrap();
    assert_eq!(out["reason"], "room_list_obscured");
    assert!(
        app.log().is_empty(),
        "no wheel and no click: {:?}",
        app.log()
    );
}

#[test]
fn a_notch_that_does_not_move_the_list_stops_the_open() {
    let app = Arc::new(FakeApp::with_rooms(standard_rooms()));
    app.st.lock().unwrap().stuck = true;
    let out = backend(Arc::clone(&app))
        .open_room("나와의 채팅", true)
        .unwrap();
    assert_eq!(out["reason"], "room_list_scroll_not_observed");
    let log = app.log();
    assert_eq!(
        log.iter().filter(|l| l.starts_with("wheel")).count(),
        1,
        "{log:?}"
    );
    assert!(log.iter().all(|l| !l.starts_with("double-click")));
}

#[test]
fn a_team_chat_row_drops_its_mark_from_the_title() {
    let row = parse_room_label(
        "팀채팅, [Dev Team], 9명, 알림 꺼짐, see you, 오후 4:32",
        rect_at(0),
    );
    assert!(row.team_chat);
    assert_eq!(row.title, "[Dev Team]");
    assert_eq!(row.member_count, Some(9));
    assert!(row.muted);
    assert_eq!(row.preview.as_deref(), Some("see you"));
    assert!(row.has_title("[Dev Team]"));
    assert!(!row.has_title("팀채팅"));
    assert_eq!(row.to_public_json(0)["teamChat"], true);
    assert!(!parse_room_label("팀채팅", rect_at(0)).team_chat);
}
