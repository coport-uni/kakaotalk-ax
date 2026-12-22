//! Tests of the Qt6 backend's `send_message` and `send_result`: the composer is set through
//! its Value pattern, `전송` is invoked, and the send is confirmed from the newest rows of a
//! fake chat window whose rows all fit in view.

use std::sync::{Arc, Mutex};

use kakaotalk_ax::ax_core::KakaoBackend;
use kakaotalk_ax::error::{KaxError, Result};
use kakaotalk_ax::qt_engine::QtKakao;
use kakaotalk_ax::qt_send::{new_rows, RowSig, SEND_BUTTON_NAME};
use kakaotalk_ax::uia_api::{
    control_type, UiaApi, UiaNode, UiaRect, WindowState, SELF_PROFILE_LABEL,
};
use serde_json::Value;

const PID: u32 = 4100;
const CREATED: u64 = 133_000_000_000_000_000;
const MAIN_HWND: usize = 0x1000;
const CHAT_HWND: usize = 0x2000;
/// Geometry of the surveyed self chat window (physical pixels, survey §3).
const WINDOW_RECT: UiaRect = UiaRect {
    left: 2335,
    top: 392,
    right: 3095,
    bottom: 1672,
};
const PROFILE_RECT: UiaRect = UiaRect {
    left: 2363,
    top: 464,
    right: 2443,
    bottom: 544,
};
const FOOTER_TOP: i32 = 1422;
/// Gap between the newest row and the footer when the chat shows its newest row.
const BOTTOM_GAP: i32 = 20;
/// Balloon columns of the surveyed window: the user's own on the right, others on the left.
const OWN_BALLOON: (i32, i32) = (2629, 3049);
const OTHER_BALLOON: (i32, i32) = (2420, 2840);
/// Short rows, so that every row of these chats fits in the 858 px viewport and no read
/// needs to scroll.
const ROW_HEIGHT: i32 = 80;
const OWN_NAME: &str = "Own Name";
const TIME: &str = "오전 7:32";
const DATE: &str = "2026년 12월 22일 화요일";
/// A wait long enough for the first confirmation read.
const WAIT: f64 = 1.0;

fn node(control: i32, class_name: &str, name: &str, rect: UiaRect) -> UiaNode {
    UiaNode {
        control_type: control,
        class_name: class_name.to_string(),
        name: name.to_string(),
        rect,
        enabled: true,
        ..UiaNode::default()
    }
}

#[derive(Clone)]
enum Msg {
    Text { body: String, own: bool },
    Date,
}

fn own(body: &str) -> Msg {
    Msg::Text {
        body: body.to_string(),
        own: true,
    }
}

fn other(body: &str) -> Msg {
    Msg::Text {
        body: body.to_string(),
        own: false,
    }
}

/// What the fake app does when `전송` is invoked.
#[derive(Clone, Copy, PartialEq)]
enum OnSend {
    /// Adds the composer text as the user's own message and empties the composer.
    Deliver,
    /// Empties the composer without adding a message.
    Swallow,
}

struct State {
    /// Oldest first.
    msgs: Vec<Msg>,
    composer: String,
    self_chat: bool,
    open: bool,
    on_send: OnSend,
    /// A date separator comes before the sent message (the first message of the day).
    first_of_day: bool,
    /// A message from someone else arrives with the sent one.
    arrives_with_send: Option<Msg>,
    /// The composer stores another text than the one set.
    alters_value: bool,
    /// The user types while the composer is being set.
    types_on_set: bool,
    input_tick: u32,
    set_values: Vec<String>,
    invokes: usize,
}

struct FakeChat {
    st: Mutex<State>,
}

impl FakeChat {
    fn new(msgs: Vec<Msg>) -> Self {
        Self {
            st: Mutex::new(State {
                msgs,
                composer: String::new(),
                self_chat: true,
                open: true,
                on_send: OnSend::Deliver,
                first_of_day: false,
                arrives_with_send: None,
                alters_value: false,
                types_on_set: false,
                input_tick: 0,
                set_values: Vec::new(),
                invokes: 0,
            }),
        }
    }

    fn with(self, f: impl FnOnce(&mut State)) -> Self {
        f(&mut self.st.lock().unwrap());
        self
    }

    fn row(msg: &Msg, bottom: i32) -> UiaNode {
        let rect = UiaRect {
            left: WINDOW_RECT.left,
            top: bottom - ROW_HEIGHT,
            right: WINDOW_RECT.right - 28,
            bottom,
        };
        let inner = |(left, right): (i32, i32)| UiaRect {
            left,
            top: rect.top + 8,
            right,
            bottom: rect.bottom - 8,
        };
        let (name, kids) = match msg {
            Msg::Text { body, own } => {
                let columns = if *own { OWN_BALLOON } else { OTHER_BALLOON };
                let mut area = node(
                    control_type::EDIT,
                    "TextArea_QMLTYPE_40",
                    "",
                    inner(columns),
                );
                area.value = Some(body.clone());
                let mut balloon = node(
                    control_type::GROUP,
                    "ChatLogContentBalloonFactory_QMLTYPE_77",
                    "",
                    inner(columns),
                );
                balloon.children = vec![area];
                let time = node(
                    control_type::TEXT,
                    "BaseText_QMLTYPE_12",
                    TIME,
                    UiaRect {
                        left: columns.0 - 100,
                        right: columns.0 - 8,
                        ..inner(columns)
                    },
                );
                (format!("{body}, {TIME}"), vec![balloon, time])
            }
            Msg::Date => {
                let label = node(
                    control_type::TEXT,
                    "BaseText_QMLTYPE_12",
                    DATE,
                    inner(OTHER_BALLOON),
                );
                let mut group = node(control_type::GROUP, "Control", "", inner(OTHER_BALLOON));
                group.children = vec![label];
                (format!("Separator {DATE}"), vec![group])
            }
        };
        let mut row = node(
            control_type::TEXT,
            "CommonChatItemDelegate_QMLTYPE_51",
            &name,
            rect,
        );
        row.children = kids;
        row
    }

    fn chat_tree(st: &State) -> UiaNode {
        let profile = if st.self_chat {
            SELF_PROFILE_LABEL.to_string()
        } else {
            "Team, 채팅방 프로필".to_string()
        };
        let mut children = vec![node(
            control_type::BUTTON,
            "TalkProfile",
            &profile,
            PROFILE_RECT,
        )];
        let mut bottom = FOOTER_TOP - BOTTOM_GAP;
        for msg in st.msgs.iter().rev() {
            children.push(Self::row(msg, bottom));
            bottom -= ROW_HEIGHT;
        }
        let mut composer = node(
            control_type::EDIT,
            "TextObjectTextArea_QMLTYPE_382",
            "",
            UiaRect::default(),
        );
        composer.value = Some(st.composer.clone());
        let mut input = node(control_type::GROUP, "ChatInput", "", UiaRect::default());
        input.children = vec![composer];
        let mut send = node(
            control_type::BUTTON,
            "AbstractButton",
            SEND_BUTTON_NAME,
            UiaRect::default(),
        );
        send.enabled = !st.composer.is_empty();
        let mut footer = node(
            control_type::PANE,
            "ChatViewFooterNormal",
            "",
            UiaRect {
                top: FOOTER_TOP,
                ..WINDOW_RECT
            },
        );
        footer.children = vec![input, send];
        children.push(footer);
        let mut window = node(
            control_type::WINDOW,
            "NormalChatWindow_QMLTYPE_358",
            OWN_NAME,
            WINDOW_RECT,
        );
        window.hwnd = CHAT_HWND;
        window.children = children;
        window
    }

    fn main_tree() -> UiaNode {
        let mut main = node(
            control_type::WINDOW,
            "MainWindow_QMLTYPE_171",
            "카카오톡",
            UiaRect::default(),
        );
        main.hwnd = MAIN_HWND;
        main.children = vec![node(
            control_type::TAB_ITEM,
            "TabMenuButton_QML_250",
            "채팅",
            UiaRect::default(),
        )];
        main
    }

    /// The one element of the chat tree for which `target` holds, judged without children.
    fn unique(st: &State, target: &dyn Fn(&UiaNode) -> bool) -> Result<UiaNode> {
        let tree = Self::chat_tree(st);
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

    fn composer(&self) -> String {
        self.st.lock().unwrap().composer.clone()
    }

    fn invokes(&self) -> usize {
        self.st.lock().unwrap().invokes
    }

    fn set_values(&self) -> Vec<String> {
        self.st.lock().unwrap().set_values.clone()
    }

    fn texts(&self) -> Vec<String> {
        self.st
            .lock()
            .unwrap()
            .msgs
            .iter()
            .filter_map(|m| match m {
                Msg::Text { body, .. } => Some(body.clone()),
                Msg::Date => None,
            })
            .collect()
    }
}

impl UiaApi for FakeChat {
    fn qt_processes(&self) -> Vec<(u32, u64)> {
        vec![(PID, CREATED)]
    }

    fn top_level(&self, _pid: u32) -> Result<Vec<UiaNode>> {
        let st = self.st.lock().unwrap();
        let mut tops = vec![UiaNode {
            children: vec![],
            ..Self::main_tree()
        }];
        if st.open {
            tops.push(UiaNode {
                children: vec![],
                ..Self::chat_tree(&st)
            });
        }
        Ok(tops)
    }

    fn tree(&self, hwnd: usize, _depth: usize) -> Result<UiaNode> {
        let st = self.st.lock().unwrap();
        match hwnd {
            MAIN_HWND => Ok(Self::main_tree()),
            CHAT_HWND if st.open => Ok(Self::chat_tree(&st)),
            _ => Err(KaxError::blocked("uia_element_unavailable")),
        }
    }

    fn window_state(&self, _hwnd: usize) -> Result<WindowState> {
        Ok(WindowState::Normal)
    }

    fn close_window(&self, _hwnd: usize) -> Result<()> {
        self.st.lock().unwrap().open = false;
        Ok(())
    }

    fn post_double_click(&self, _hwnd: usize, _x: i32, _y: i32) -> Result<()> {
        Ok(())
    }

    fn window_at(&self, _x: i32, _y: i32) -> usize {
        CHAT_HWND
    }

    fn post_wheel(&self, _hwnd: usize, _x: i32, _y: i32, _notches: i32) -> Result<()> {
        // Every row is in view, so the list cannot move.
        Ok(())
    }

    fn idle(&self, _milliseconds: u32) -> Result<u32> {
        Ok(self.st.lock().unwrap().input_tick)
    }

    fn last_input(&self) -> Result<u32> {
        Ok(self.st.lock().unwrap().input_tick)
    }

    fn pause(&self, _seconds: f64) {}

    fn set_value(
        &self,
        hwnd: usize,
        _depth: usize,
        target: &dyn Fn(&UiaNode) -> bool,
        text: &str,
    ) -> Result<()> {
        assert_eq!(hwnd, CHAT_HWND);
        let mut st = self.st.lock().unwrap();
        let element = Self::unique(&st, target)?;
        assert_eq!(element.control_type, control_type::EDIT);
        st.set_values.push(text.to_string());
        st.composer = if st.alters_value && !text.is_empty() {
            format!("{text} ")
        } else {
            text.to_string()
        };
        if st.types_on_set {
            st.input_tick += 1;
        }
        Ok(())
    }

    fn invoke(&self, hwnd: usize, _depth: usize, target: &dyn Fn(&UiaNode) -> bool) -> Result<()> {
        assert_eq!(hwnd, CHAT_HWND);
        let mut st = self.st.lock().unwrap();
        let element = Self::unique(&st, target)?;
        assert_eq!(element.name, SEND_BUTTON_NAME);
        st.invokes += 1;
        let text = std::mem::take(&mut st.composer);
        if st.on_send == OnSend::Deliver {
            if st.first_of_day {
                st.msgs.push(Msg::Date);
            }
            st.msgs.push(own(&text));
        }
        if let Some(msg) = st.arrives_with_send.take() {
            st.msgs.push(msg);
        }
        Ok(())
    }
}

fn four_rows() -> Vec<Msg> {
    vec![own("m01"), own("m02"), own("same"), own("same")]
}

/// The backend over `app` with its own journal, kept alive by the returned directory.
fn backend(app: Arc<FakeChat>) -> (QtKakao<FakeChat>, tempfile::TempDir) {
    let root = tempfile::tempdir().unwrap();
    let qt = QtKakao::with_roots(app, root.path().join("ui"), root.path().join("send"));
    (qt, root)
}

fn status(out: &Value) -> (&str, &str) {
    (
        out["status"].as_str().unwrap_or(""),
        out["reason"].as_str().unwrap_or(""),
    )
}

#[test]
fn a_message_to_the_self_chat_is_sent_and_confirmed() {
    let app = Arc::new(FakeChat::new(four_rows()));
    let (qt, _root) = backend(Arc::clone(&app));
    let out = qt
        .send_message(OWN_NAME, "hello\nsecond line", "op-1", WAIT, true)
        .unwrap();
    assert_eq!(
        status(&out),
        ("observed_in_ax", "new_text_occurrence_and_empty_composer")
    );
    assert_eq!(out["nativeSendCalls"], 1);
    assert_eq!(out["source"], "windows_uia");
    assert_eq!(app.invokes(), 1);
    assert_eq!(app.composer(), "");
    assert_eq!(app.texts().last().unwrap(), "hello\nsecond line");
}

#[test]
fn the_same_operation_id_is_deduplicated_and_send_result_reads_the_journal() {
    let app = Arc::new(FakeChat::new(four_rows()));
    let (qt, _root) = backend(Arc::clone(&app));
    qt.send_message(OWN_NAME, "hello", "op-dup", WAIT, true)
        .unwrap();
    let again = qt
        .send_message(OWN_NAME, "hello", "op-dup", WAIT, true)
        .unwrap();
    assert_eq!(status(&again).0, "observed_in_ax");
    assert_eq!(again["deduplicated"], true);
    assert_eq!(again["nativeSendCalls"], 0);
    let result = qt.send_result("op-dup", 0.0).unwrap();
    assert_eq!(status(&result).0, "observed_in_ax");
    assert_eq!(app.invokes(), 1);
}

#[test]
fn an_operation_id_bound_to_other_text_is_rejected() {
    let app = Arc::new(FakeChat::new(four_rows()));
    let (qt, _root) = backend(Arc::clone(&app));
    qt.send_message(OWN_NAME, "hello", "op-bound", WAIT, true)
        .unwrap();
    let err = qt
        .send_message(OWN_NAME, "other text", "op-bound", WAIT, true)
        .unwrap_err();
    assert!(err
        .to_string()
        .contains("operation_id is already bound to another target or message"));
    assert_eq!(app.invokes(), 1);
}

#[test]
fn a_draft_in_the_composer_is_preserved() {
    let app = Arc::new(FakeChat::new(four_rows()).with(|st| st.composer = "draft".to_string()));
    let (qt, _root) = backend(Arc::clone(&app));
    let out = qt
        .send_message(OWN_NAME, "hello", "op-draft", WAIT, true)
        .unwrap();
    assert_eq!(status(&out), ("blocked", "existing_draft_preserved"));
    assert_eq!(app.composer(), "draft");
    assert!(app.set_values().is_empty());
    assert_eq!(app.invokes(), 0);
}

#[test]
fn require_self_refuses_a_room_that_is_not_the_self_chat() {
    let app = Arc::new(FakeChat::new(four_rows()).with(|st| st.self_chat = false));
    let (qt, _root) = backend(Arc::clone(&app));
    let out = qt
        .send_message(OWN_NAME, "hello", "op-notself", WAIT, true)
        .unwrap();
    assert_eq!(status(&out), ("blocked", "self_chat_unverified"));
    assert!(app.set_values().is_empty());
    assert_eq!(app.invokes(), 0);
}

#[test]
fn require_self_is_checked_before_the_composer() {
    let app = Arc::new(FakeChat::new(four_rows()).with(|st| {
        st.self_chat = false;
        st.composer = "draft".to_string();
    }));
    let (qt, _root) = backend(Arc::clone(&app));
    let out = qt
        .send_message(OWN_NAME, "hello", "op-order", WAIT, true)
        .unwrap();
    assert_eq!(status(&out), ("blocked", "self_chat_unverified"));
    assert_eq!(app.composer(), "draft");
    assert_eq!(app.invokes(), 0);
}

#[test]
fn a_closed_chat_window_is_not_opened_for_sending() {
    let app = Arc::new(FakeChat::new(four_rows()).with(|st| st.open = false));
    let (qt, _root) = backend(Arc::clone(&app));
    let out = qt
        .send_message(OWN_NAME, "hello", "op-closed", WAIT, true)
        .unwrap();
    assert_eq!(status(&out), ("blocked", "target_room_window_not_open"));
    assert_eq!(app.invokes(), 0);
}

#[test]
fn a_composer_that_changes_the_text_stops_before_sending() {
    let app = Arc::new(FakeChat::new(four_rows()).with(|st| st.alters_value = true));
    let (qt, _root) = backend(Arc::clone(&app));
    let out = qt
        .send_message(OWN_NAME, "hello", "op-altered", WAIT, true)
        .unwrap();
    assert_eq!(status(&out), ("blocked", "composer_text_not_exact"));
    assert_eq!(app.invokes(), 0);
    // The altered text is not this call's own text, so it is left for the user.
    assert_eq!(app.composer(), "hello ");
}

#[test]
fn user_input_while_the_composer_is_set_stops_and_clears_it() {
    let app = Arc::new(FakeChat::new(four_rows()).with(|st| st.types_on_set = true));
    let (qt, _root) = backend(Arc::clone(&app));
    let out = qt
        .send_message(OWN_NAME, "hello", "op-input", WAIT, true)
        .unwrap();
    assert_eq!(status(&out), ("blocked", "user_input_active"));
    assert_eq!(app.invokes(), 0);
    assert_eq!(app.set_values(), vec!["hello".to_string(), String::new()]);
    assert_eq!(app.composer(), "");
}

#[test]
fn a_send_that_adds_no_row_stays_unknown() {
    let app = Arc::new(FakeChat::new(four_rows()).with(|st| st.on_send = OnSend::Swallow));
    let (qt, _root) = backend(Arc::clone(&app));
    let out = qt
        .send_message(OWN_NAME, "hello", "op-swallow", 0.0, true)
        .unwrap();
    assert_eq!(
        status(&out),
        ("outcome_unknown", "windows_confirmation_not_established")
    );
    assert_eq!(out["nativeSendCalls"], 1);
    let result = qt.send_result("op-swallow", 0.0).unwrap();
    assert_eq!(status(&result).0, "outcome_unknown");
    assert_eq!(app.invokes(), 1);
}

#[test]
fn the_first_message_of_the_day_is_confirmed_after_its_date_row() {
    let app = Arc::new(FakeChat::new(four_rows()).with(|st| st.first_of_day = true));
    let (qt, _root) = backend(Arc::clone(&app));
    let out = qt
        .send_message(OWN_NAME, "hello", "op-day", WAIT, true)
        .unwrap();
    assert_eq!(status(&out).0, "observed_in_ax");
}

#[test]
fn repeating_the_newest_text_is_confirmed() {
    let app = Arc::new(FakeChat::new(four_rows()));
    let (qt, _root) = backend(Arc::clone(&app));
    let out = qt
        .send_message(OWN_NAME, "same", "op-same", WAIT, true)
        .unwrap();
    assert_eq!(status(&out).0, "observed_in_ax");
}

#[test]
fn a_message_to_another_room_is_confirmed_by_its_own_side_layout() {
    let app =
        Arc::new(FakeChat::new(vec![other("hi"), own("m01")]).with(|st| st.self_chat = false));
    let (qt, _root) = backend(Arc::clone(&app));
    let out = qt
        .send_message(OWN_NAME, "hello", "op-room", WAIT, false)
        .unwrap();
    assert_eq!(status(&out).0, "observed_in_ax");
}

#[test]
fn a_message_from_someone_else_arriving_with_ours_leaves_it_unknown() {
    let app = Arc::new(FakeChat::new(four_rows()).with(|st| {
        st.self_chat = false;
        st.arrives_with_send = Some(other("hi there"));
    }));
    let (qt, _root) = backend(Arc::clone(&app));
    let out = qt
        .send_message(OWN_NAME, "hello", "op-busy", 0.0, false)
        .unwrap();
    assert_eq!(status(&out).0, "outcome_unknown");
}

#[test]
fn the_same_text_from_someone_else_does_not_confirm_a_lost_send() {
    let app = Arc::new(FakeChat::new(four_rows()).with(|st| {
        st.self_chat = false;
        st.on_send = OnSend::Swallow;
        st.arrives_with_send = Some(other("hello"));
    }));
    let (qt, _root) = backend(Arc::clone(&app));
    let out = qt
        .send_message(OWN_NAME, "hello", "op-echo", 0.0, false)
        .unwrap();
    assert_eq!(status(&out).0, "outcome_unknown");
}

#[test]
fn a_message_to_an_empty_chat_is_confirmed() {
    let app = Arc::new(FakeChat::new(Vec::new()));
    let (qt, _root) = backend(Arc::clone(&app));
    let out = qt
        .send_message(OWN_NAME, "hello", "op-empty", WAIT, true)
        .unwrap();
    assert_eq!(status(&out).0, "observed_in_ax");
}

fn sigs(list: &[&str]) -> Vec<RowSig> {
    list.iter()
        .map(|s| RowSig {
            sig: s.to_string(),
            own: true,
        })
        .collect()
}

fn names(rows: &[RowSig]) -> Vec<&str> {
    rows.iter().map(|r| r.sig.as_str()).collect()
}

#[test]
fn new_rows_follow_the_newest_occurrence_of_the_baseline() {
    let baseline: Vec<String> = vec!["t:a".into(), "t:a".into()];
    let after = sigs(&["t:a", "t:a", "t:a", "t:b"]);
    assert_eq!(names(new_rows(&baseline, &after).unwrap()), vec!["t:b"]);
    let unchanged = sigs(&["t:x", "t:a", "t:a"]);
    assert!(new_rows(&baseline, &unchanged).unwrap().is_empty());
    let rewritten = sigs(&["t:a", "t:c", "t:b"]);
    assert!(new_rows(&baseline, &rewritten).is_none());
    assert_eq!(names(new_rows(&[], &after).unwrap()).len(), 4);
}
