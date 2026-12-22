//! Tests of the Qt6 backend's room list: splitting row labels, `rooms`, `search_rooms`,
//! `open_room` and `close_room`, over a fake app whose room list scrolls, filters by its
//! search field and whose rows open chat windows.

use std::sync::{Arc, Mutex, OnceLock};

use kakaotalk_ax::ax_core::KakaoBackend;
use kakaotalk_ax::error::{KaxError, Result};
use kakaotalk_ax::qt_engine::{QtKakao, UIA_SOURCE};
use kakaotalk_ax::qt_rooms::parse_room_label;
use kakaotalk_ax::uia_api::{
    control_type, UiaApi, UiaNode, UiaRect, WindowState, SELF_PROFILE_LABEL,
};
use serde_json::{json, Value};

const PID: u32 = 4100;
const CREATED: u64 = 133_000_000_000_000_000;
const MAIN_HWND: usize = 0x1000;
const SELF_HWND: usize = 0x2000;
const ROOM_HWND: usize = 0x3000;
const CAROL_HWND: usize = 0x4000;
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
const CAROL: &str = "Carol";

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
    /// Rooms whose rows Qt has not loaded: only the search finds them.
    hidden: Vec<Room>,
    search_open: bool,
    query: String,
    /// The main window's own `닫기` was invoked.
    main_closed: bool,
    /// The search field ignores new values, as if the app never took them.
    search_frozen: bool,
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

    fn with_hidden(self, hidden: Vec<Room>) -> Self {
        self.st.lock().unwrap().hidden = hidden;
        self
    }

    fn search(&self) -> (bool, String, bool) {
        let st = self.st.lock().unwrap();
        (st.search_open, st.query.clone(), st.main_closed)
    }

    /// The rows the list shows: every loaded row, scrolled, or with a query the rows whose
    /// label contains it, loaded or not, from the top of the list.
    fn shown(st: &State) -> Vec<(String, UiaRect, Option<Chat>)> {
        if st.query.is_empty() {
            return st
                .rooms
                .iter()
                .map(|r| (r.label.clone(), rect_at(r.top + st.offset), r.opens.clone()))
                .collect();
        }
        st.rooms
            .iter()
            .chain(st.hidden.iter())
            .filter(|r| r.label.contains(st.query.as_str()))
            .enumerate()
            .map(|(i, r)| {
                let top = LIST_RECT.top + ROW_HEIGHT * i as i32;
                (r.label.clone(), rect_at(top), r.opens.clone())
            })
            .collect()
    }

    /// The one element of the main tree for which `target` holds, judged without children.
    fn unique(st: &State, target: &dyn Fn(&UiaNode) -> bool) -> Result<UiaNode> {
        let tree = Self::main_tree(st);
        let found: Vec<UiaNode> = tree
            .find_all(&|n| {
                target(&UiaNode {
                    children: vec![],
                    ..n.clone()
                })
            })
            .into_iter()
            .cloned()
            .collect();
        match found.len() {
            1 => Ok(found[0].clone()),
            0 => Err(KaxError::blocked("uia_element_unavailable")),
            _ => Err(KaxError::blocked("uia_element_not_unique")),
        }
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
        let rows = Self::shown(st)
            .into_iter()
            .map(|(label, rect, _)| {
                node(
                    control_type::LIST_ITEM,
                    "ChatRoomItemDelegate_QMLTYPE_303",
                    &label,
                    rect,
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
        let header = node(
            control_type::TAB,
            "QQuickRowLayout",
            "채팅 목록",
            UiaRect::default(),
            vec![node(
                control_type::BUTTON,
                "BlackIconButton",
                "통합검색 Ctrl+F",
                UiaRect::default(),
                vec![],
            )],
        );
        let mut stack_children = vec![side, header];
        if st.search_open {
            let mut field = node(
                control_type::EDIT,
                "TextField",
                "채팅방, 참여자 검색",
                UiaRect::default(),
                vec![],
            );
            field.value = Some(st.query.clone());
            stack_children.push(field);
            stack_children.push(node(
                control_type::BUTTON,
                "GrayIconButton",
                "닫기",
                UiaRect::default(),
                vec![],
            ));
        }
        stack_children.push(list);
        let stack = node(
            control_type::PANE,
            "StackView_QMLTYPE_338",
            "",
            UiaRect::default(),
            stack_children,
        );
        // The window's own close button shares its name with the search's.
        let window_close = node(
            control_type::BUTTON,
            "ControlButton",
            "닫기",
            UiaRect::default(),
            vec![],
        );
        let mut main = node(
            control_type::WINDOW,
            "MainWindow_QMLTYPE_171",
            "카카오톡",
            UiaRect::default(),
            vec![stack, window_close],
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
        let hit = Self::shown(&st).into_iter().find(|(_, rect, _)| {
            x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom
        });
        if let Some(chat) = hit.and_then(|(_, _, opens)| opens) {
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
        if !st.obscured && !st.stuck && st.query.is_empty() {
            st.offset += notches * NOTCH_PX;
        }
        Ok(())
    }

    fn pause(&self, _seconds: f64) {}

    fn set_value(
        &self,
        hwnd: usize,
        _depth: usize,
        target: &dyn Fn(&UiaNode) -> bool,
        text: &str,
    ) -> Result<()> {
        assert_eq!(hwnd, MAIN_HWND);
        let mut st = self.st.lock().unwrap();
        let element = Self::unique(&st, target)?;
        assert_eq!(element.class_name, "TextField");
        st.log.push(format!("search {text:?}"));
        if !st.search_frozen {
            st.query = text.to_string();
        }
        Ok(())
    }

    fn invoke(&self, hwnd: usize, _depth: usize, target: &dyn Fn(&UiaNode) -> bool) -> Result<()> {
        assert_eq!(hwnd, MAIN_HWND);
        let mut st = self.st.lock().unwrap();
        let element = Self::unique(&st, target)?;
        st.log.push(format!("invoke {}", element.name));
        match element.class_name.as_str() {
            "BlackIconButton" => st.search_open = true,
            "GrayIconButton" => {
                st.search_open = false;
                st.query.clear();
            }
            "ControlButton" => st.main_closed = true,
            other => panic!("unexpected invoke of {other}"),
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

fn carol_chat() -> Chat {
    Chat {
        title: CAROL.to_string(),
        hwnd: CAROL_HWND,
        is_self: false,
        draft: String::new(),
    }
}

/// A room whose row is not loaded, so only the search finds it.
fn hidden(label: &str, opens: Option<Chat>) -> Room {
    room(label, 0, opens)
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
    assert!(!app.log().iter().any(|l| l.starts_with("double-click")));
    // The search found nothing and was put back as it was.
    assert_eq!(app.search(), (false, String::new(), false));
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

#[test]
fn search_rooms_shows_the_field_and_lists_the_matching_rows() {
    let app = Arc::new(
        FakeApp::with_rooms(standard_rooms()).with_hidden(vec![hidden(
            &format!("{CAROL}, yo, 오후 2:00"),
            Some(carol_chat()),
        )]),
    );
    let out = backend(Arc::clone(&app)).search_rooms("o").unwrap();
    assert_eq!(out["status"], "ok");
    assert_eq!(out["searchOpen"], true);
    assert_eq!(out["searchQuery"], "o");
    let names: Vec<Value> = items(&out).iter().map(|i| i["name"].clone()).collect();
    // The search matches titles and messages, so the self row and Alice's match too.
    assert_eq!(
        names,
        vec![
            json!("나와의 채팅"),
            json!(ALICE),
            json!("Bob"),
            json!(CAROL)
        ]
    );
    assert_eq!(app.log(), ["invoke 통합검색 Ctrl+F", "search \"o\""]);
}

#[test]
fn search_rooms_with_an_empty_query_clears_and_hides_the_field() {
    let app = Arc::new(FakeApp::with_rooms(standard_rooms()));
    let qt = backend(Arc::clone(&app));
    qt.search_rooms("Bob").unwrap();
    let out = qt.search_rooms("").unwrap();
    assert_eq!(out["searchOpen"], false);
    assert_eq!(out["searchQuery"], "");
    assert_eq!(items(&out).len(), 3);
    assert_eq!(app.search(), (false, String::new(), false));
    // Clearing a search that is not shown touches nothing.
    let before = app.log().len();
    qt.search_rooms("").unwrap();
    assert_eq!(app.log().len(), before);
}

#[test]
fn rooms_reports_an_open_search() {
    let app = Arc::new(FakeApp::with_rooms(standard_rooms()));
    let qt = backend(Arc::clone(&app));
    qt.search_rooms("Bob").unwrap();
    let out = qt.rooms("", false, 300, None).unwrap();
    assert_eq!(out["searchOpen"], true);
    assert_eq!(out["searchQuery"], "Bob");
    assert_eq!(items(&out).len(), 1);
}

#[test]
fn a_room_whose_row_is_not_loaded_is_opened_through_the_search() {
    let app = Arc::new(
        FakeApp::with_rooms(standard_rooms()).with_hidden(vec![hidden(
            &format!("{CAROL}, yo, 26. 12. 1."),
            Some(carol_chat()),
        )]),
    );
    let out = backend(Arc::clone(&app)).open_room(CAROL, false).unwrap();
    assert_eq!(out["status"], "ok");
    assert_eq!(out["windowTitle"], CAROL);
    assert_eq!(out["roomSearchUsed"], true);
    assert_eq!(out["roomSearchRestored"], true);
    assert_eq!(app.search(), (false, String::new(), false));
    let (x, y) = rect_at(LIST_RECT.top).center();
    assert_eq!(
        app.log(),
        [
            "invoke 통합검색 Ctrl+F".to_string(),
            format!("search {CAROL:?}"),
            format!("double-click {MAIN_HWND:#x} {x},{y}"),
            "search \"\"".to_string(),
            "invoke 닫기".to_string(),
        ]
    );
}

#[test]
fn the_search_skips_a_group_room_named_after_its_members() {
    let group = format!("{CAROL}, Dave, 3명, hi, 오후 1:00");
    let app = Arc::new(FakeApp::with_rooms(standard_rooms()).with_hidden(vec![
        hidden(&group, None),
        hidden(&format!("{CAROL}, yo, 오후 2:00"), Some(carol_chat())),
    ]));
    let out = backend(Arc::clone(&app)).open_room(CAROL, false).unwrap();
    assert_eq!(out["windowTitle"], CAROL);

    let only_group =
        Arc::new(FakeApp::with_rooms(standard_rooms()).with_hidden(vec![hidden(&group, None)]));
    let out = backend(Arc::clone(&only_group))
        .open_room(CAROL, false)
        .unwrap();
    assert_eq!(out["reason"], "room_not_in_exposed_list");
    assert!(!only_group
        .log()
        .iter()
        .any(|l| l.starts_with("double-click")));
}

#[test]
fn opening_through_the_search_puts_back_a_search_the_user_had_open() {
    let app = Arc::new(
        FakeApp::with_rooms(standard_rooms()).with_hidden(vec![hidden(
            &format!("{CAROL}, yo, 오후 2:00"),
            Some(carol_chat()),
        )]),
    );
    let qt = backend(Arc::clone(&app));
    qt.search_rooms("Bo").unwrap();
    let out = qt.open_room(CAROL, false).unwrap();
    assert_eq!(out["roomSearchRestored"], true);
    assert_eq!(app.search(), (true, "Bo".to_string(), false));
}

#[test]
fn a_search_field_that_does_not_take_the_query_stops_the_search() {
    let app = Arc::new(FakeApp::with_rooms(standard_rooms()));
    app.st.lock().unwrap().search_frozen = true;
    let out = backend(Arc::clone(&app)).search_rooms("Bob").unwrap();
    assert_eq!(out["status"], "blocked");
    assert_eq!(out["reason"], "room_search_not_observed");
    let (open, _, main_closed) = app.search();
    assert!(open);
    assert!(!main_closed);
}
