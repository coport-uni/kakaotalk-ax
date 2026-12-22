//! Tests of the Qt6 backend's `read_messages`: reading one frame of message rows, joining
//! frames across wheel steps, and paging over a fake chat window whose rows scroll and are
//! realised only near the viewport.

use std::sync::{Arc, Mutex, OnceLock};

use kakaotalk_ax::ax_core::KakaoBackend;
use kakaotalk_ax::error::{KaxError, Result};
use kakaotalk_ax::qt_engine::{QtKakao, UIA_SOURCE};
use kakaotalk_ax::qt_messages::{frame_rows, measure_shift, message_viewport, Transcript};
use kakaotalk_ax::uia_api::{
    control_type, UiaApi, UiaNode, UiaRect, WindowState, SELF_PROFILE_LABEL,
};
use serde_json::Value;

const PID: u32 = 4100;
const CREATED: u64 = 133_000_000_000_000_000;
const MAIN_HWND: usize = 0x1000;
const CHAT_HWND: usize = 0x2000;
const OTHER_APP_HWND: usize = 0x9000;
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
const TITLE_RECT: UiaRect = UiaRect {
    left: 2467,
    top: 484,
    right: 2889,
    bottom: 524,
};
const FOOTER_TOP: i32 = 1422;
/// Gap between the newest row and the footer when the chat shows its newest row.
const BOTTOM_GAP: i32 = 20;
/// Pixels one wheel notch moved the surveyed rows.
const NOTCH_PX: i32 = 120;
/// How far beyond the viewport the fake keeps rows realised, like Qt's cache buffer.
const CACHE_PX: i32 = 600;
/// Balloon columns of the surveyed window: the user's own on the right, others on the left.
const OWN_BALLOON: (i32, i32) = (2629, 3049);
const OTHER_BALLOON: (i32, i32) = (2420, 2840);
/// Bare body columns of the surveyed group room: others' start at 2458 px, own end at 3052.
const BARE_OTHER_LEFT: i32 = 2458;
const BARE_RIGHT: i32 = 3052;
const ROW_HEIGHT: i32 = 200;
const OWN_NAME: &str = "Own Name";
const DATE: &str = "2026년 12월 21일 일요일";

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
enum Content {
    Text(String),
    Images(String),
    Photo(String),
    Date,
}

#[derive(Clone)]
struct Msg {
    content: Content,
    time: Option<String>,
    /// Shown without a delegate node: its balloon is a direct child of the window.
    loose: bool,
    /// Shown with its delegate node only while the chat shows its newest row.
    flaky: bool,
    /// Laid out as in the surveyed group room: a bare `TalkObjectText` body, no balloon, and
    /// for others' messages the sender before the body in the row name.
    sender: Option<String>,
    bare: bool,
    /// Content width for a bare body (balloons use the fixed columns).
    width: i32,
    own: bool,
    height: i32,
}

fn text(body: &str, time: &str) -> Msg {
    Msg {
        content: Content::Text(body.to_string()),
        time: Some(time.to_string()),
        loose: false,
        flaky: false,
        sender: None,
        bare: false,
        width: 0,
        own: true,
        height: ROW_HEIGHT,
    }
}

fn images(label: &str, time: &str) -> Msg {
    Msg {
        content: Content::Images(label.to_string()),
        time: Some(time.to_string()),
        loose: false,
        flaky: false,
        sender: None,
        bare: false,
        width: 0,
        own: true,
        height: ROW_HEIGHT * 2,
    }
}

fn date() -> Msg {
    Msg {
        content: Content::Date,
        time: None,
        loose: false,
        flaky: false,
        sender: None,
        bare: false,
        width: 0,
        own: true,
        height: ROW_HEIGHT / 2,
    }
}

fn loose(mut msg: Msg) -> Msg {
    msg.loose = true;
    msg
}

fn flaky(mut msg: Msg) -> Msg {
    msg.flaky = true;
    msg
}

/// A message of the surveyed group room's layout: from `sender`, or the user's own when
/// `sender` is `None`, with a bare body `width` px wide.
fn bare(sender: Option<&str>, body: &str, time: &str, width: i32) -> Msg {
    Msg {
        sender: sender.map(ToString::to_string),
        bare: true,
        width,
        own: sender.is_none(),
        ..text(body, time)
    }
}

fn other(mut msg: Msg) -> Msg {
    msg.own = false;
    msg
}

struct State {
    /// Oldest first.
    msgs: Vec<Msg>,
    /// Pixels the rows moved down from the newest position (0: newest row shown).
    offset: i32,
    open: bool,
    self_chat: bool,
    minimized: bool,
    obscured: bool,
    /// A notch moves the rows this far instead of one notch: frames no longer overlap.
    jump_px: Option<i32>,
    /// The newest row keeps a stale rectangle far below while it is not realised.
    stale_newest: bool,
    /// A row cut by the viewport's top edge is created only after the first wheel notch.
    late_edge_row: bool,
    /// After the first wheel notch the newest row shows only as a bare 32 px text element,
    /// like an emoticon row seen live without its delegate.
    newest_degrades: bool,
    /// Downward notches the fake drops, so that a restore falls short.
    lost_down_notches: i32,
    input_tick: u32,
    user_types_after_idle: bool,
    /// Messages that arrive once this many wheel notches were posted.
    arriving: Option<(usize, Msg)>,
    wheels: Vec<i32>,
}

struct FakeChat {
    st: Mutex<State>,
}

impl FakeChat {
    fn new(msgs: Vec<Msg>) -> Self {
        Self {
            st: Mutex::new(State {
                msgs,
                offset: 0,
                open: true,
                self_chat: true,
                minimized: false,
                obscured: false,
                jump_px: None,
                stale_newest: false,
                late_edge_row: false,
                newest_degrades: false,
                lost_down_notches: 0,
                input_tick: 0,
                user_types_after_idle: false,
                arriving: None,
                wheels: Vec::new(),
            }),
        }
    }

    fn offset(&self) -> i32 {
        self.st.lock().unwrap().offset
    }

    fn max_offset(st: &State) -> i32 {
        let total: i32 = st.msgs.iter().map(|m| m.height).sum();
        let room = FOOTER_TOP - BOTTOM_GAP - PROFILE_RECT.bottom;
        (total - room).max(0)
    }

    fn row_rects(st: &State) -> Vec<UiaRect> {
        let mut bottom = FOOTER_TOP - BOTTOM_GAP + st.offset;
        let mut rects: Vec<UiaRect> = st
            .msgs
            .iter()
            .rev()
            .map(|m| {
                let rect = UiaRect {
                    left: WINDOW_RECT.left,
                    top: bottom - m.height,
                    right: WINDOW_RECT.right - 28,
                    bottom,
                };
                bottom -= m.height;
                rect
            })
            .collect();
        rects.reverse();
        rects
    }

    fn message_nodes(msg: &Msg, rect: UiaRect) -> (String, Vec<UiaNode>) {
        let (left, right) = if msg.own { OWN_BALLOON } else { OTHER_BALLOON };
        let inner = UiaRect {
            left,
            top: rect.top + 12,
            right,
            bottom: rect.bottom - 12,
        };
        let time_rect = UiaRect {
            left: left - 100,
            top: inner.bottom - 30,
            right: left - 8,
            bottom: inner.bottom,
        };
        let time_node = msg.time.as_ref().map(|t| {
            node(
                control_type::TEXT,
                "BaseText_QMLTYPE_12",
                t,
                time_rect,
                vec![],
            )
        });
        let with_time = |label: &str| match &msg.time {
            Some(t) if label.is_empty() => t.clone(),
            Some(t) => format!("{label}, {t}"),
            None => label.to_string(),
        };
        match &msg.content {
            Content::Text(body) if msg.bare => {
                // Others' bodies start after the avatar gap; own bodies end near the right.
                let (left, right) = if msg.own {
                    (BARE_RIGHT - msg.width, BARE_RIGHT)
                } else {
                    (BARE_OTHER_LEFT, BARE_OTHER_LEFT + msg.width)
                };
                let mut area = node(
                    control_type::EDIT,
                    "TalkObjectText_QMLTYPE_44",
                    "",
                    UiaRect {
                        left,
                        right,
                        ..inner
                    },
                    vec![],
                );
                area.value = Some(body.clone());
                let mut kids = Vec::new();
                if let Some(sender) = &msg.sender {
                    kids.push(node(
                        control_type::TEXT,
                        "BaseText_QMLTYPE_12",
                        sender,
                        UiaRect::default(),
                        vec![],
                    ));
                }
                kids.push(area);
                kids.extend(time_node);
                let name = match &msg.sender {
                    Some(sender) => format!("{sender}, {}", with_time(body)),
                    None => with_time(body),
                };
                (name, kids)
            }
            Content::Text(body) => {
                let mut area = node(control_type::EDIT, "TextArea_QMLTYPE_40", "", inner, vec![]);
                area.value = Some(body.clone());
                let label = node(
                    control_type::TEXT,
                    "BaseText_QMLTYPE_12",
                    "Kakao Tools",
                    inner,
                    vec![],
                );
                let balloon = node(
                    control_type::GROUP,
                    "ChatLogContentBalloonFactory_QMLTYPE_77",
                    "",
                    inner,
                    vec![area, label],
                );
                let mut kids = vec![balloon];
                kids.extend(time_node);
                (with_time(body), kids)
            }
            Content::Images(label) => {
                let group = node(
                    control_type::GROUP,
                    "ChatLogContentImages_QMLTYPE_80",
                    "",
                    inner,
                    vec![],
                );
                let mut kids = vec![group];
                kids.extend(time_node);
                let name = match &msg.sender {
                    Some(sender) => format!("{sender}, {}", with_time(label)),
                    None => with_time(label),
                };
                (name, kids)
            }
            Content::Date => {
                let label = node(
                    control_type::TEXT,
                    "BaseText_QMLTYPE_12",
                    DATE,
                    inner,
                    vec![],
                );
                let group = node(control_type::GROUP, "Control", "", inner, vec![label]);
                // The surveyed row name puts a word before the date.
                (format!("Separator {DATE}"), vec![group])
            }
            Content::Photo(label) => {
                let group = node(
                    control_type::GROUP,
                    "ChatLogContentPhoto_QMLTYPE_81",
                    "",
                    inner,
                    vec![],
                );
                let mut kids = vec![group];
                kids.extend(time_node);
                (with_time(label), kids)
            }
        }
    }

    fn chat_tree(st: &State) -> UiaNode {
        let profile_name = if st.self_chat {
            SELF_PROFILE_LABEL.to_string()
        } else {
            "Team, 채팅방 프로필".to_string()
        };
        let mut children = vec![
            node(
                control_type::BUTTON,
                "ControlButton",
                "닫기",
                UiaRect::default(),
                vec![],
            ),
            node(
                control_type::BUTTON,
                "TalkProfile",
                &profile_name,
                PROFILE_RECT,
                vec![],
            ),
            node(
                control_type::TEXT,
                "BaseText_QMLTYPE_12",
                OWN_NAME,
                TITLE_RECT,
                vec![],
            ),
        ];
        let rects = Self::row_rects(st);
        let near = UiaRect {
            top: PROFILE_RECT.bottom - CACHE_PX,
            bottom: FOOTER_TOP + CACHE_PX,
            ..WINDOW_RECT
        };
        let newest = st.msgs.len().saturating_sub(1);
        for (i, (msg, rect)) in st.msgs.iter().zip(rects).enumerate().rev() {
            let mut rect = rect;
            if !rect.overlaps_rows(&near) {
                if !(st.stale_newest && i == newest) {
                    continue;
                }
                rect.top = FOOTER_TOP + st.offset * 2 + 1000;
                rect.bottom = rect.top + msg.height;
            }
            let cut_by_top = rect.top < PROFILE_RECT.bottom && rect.bottom > PROFILE_RECT.bottom;
            if st.late_edge_row && st.wheels.is_empty() && cut_by_top {
                continue;
            }
            if st.newest_degrades && !st.wheels.is_empty() && i == newest {
                let bare = UiaRect {
                    top: rect.bottom - 44,
                    bottom: rect.bottom - 12,
                    ..rect
                };
                children.push(node(
                    control_type::TEXT,
                    "BaseText_QMLTYPE_12",
                    "이모티",
                    bare,
                    vec![],
                ));
                continue;
            }
            let (name, kids) = Self::message_nodes(msg, rect);
            if msg.loose || (msg.flaky && st.offset != 0) {
                children.extend(kids);
            } else {
                children.push(node(
                    control_type::TEXT,
                    "CommonChatItemDelegate_QMLTYPE_51",
                    &name,
                    rect,
                    kids,
                ));
            }
        }
        let mut composer = node(
            control_type::EDIT,
            "TextObjectTextArea_QMLTYPE_382",
            "",
            UiaRect::default(),
            vec![],
        );
        composer.value = Some(String::new());
        children.push(node(
            control_type::PANE,
            "ChatViewFooterNormal",
            "",
            UiaRect {
                top: FOOTER_TOP,
                ..WINDOW_RECT
            },
            vec![composer],
        ));
        let mut window = node(
            control_type::WINDOW,
            "NormalChatWindow_QMLTYPE_358",
            OWN_NAME,
            WINDOW_RECT,
            children,
        );
        window.hwnd = CHAT_HWND;
        window
    }

    fn main_tree() -> UiaNode {
        let tab = node(
            control_type::TAB_ITEM,
            "TabMenuButton_QML_250",
            "채팅",
            UiaRect::default(),
            vec![],
        );
        let mut main = node(
            control_type::WINDOW,
            "MainWindow_QMLTYPE_171",
            "카카오톡",
            UiaRect::default(),
            vec![tab],
        );
        main.hwnd = MAIN_HWND;
        main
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

    fn window_state(&self, hwnd: usize) -> Result<WindowState> {
        let st = self.st.lock().unwrap();
        Ok(if hwnd == CHAT_HWND && st.minimized {
            WindowState::Minimized
        } else {
            WindowState::Normal
        })
    }

    fn close_window(&self, _hwnd: usize) -> Result<()> {
        self.st.lock().unwrap().open = false;
        Ok(())
    }

    fn post_double_click(&self, _hwnd: usize, _x: i32, _y: i32) -> Result<()> {
        Ok(())
    }

    fn window_at(&self, _x: i32, _y: i32) -> usize {
        if self.st.lock().unwrap().obscured {
            OTHER_APP_HWND
        } else {
            CHAT_HWND
        }
    }

    fn post_wheel(&self, hwnd: usize, _x: i32, _y: i32, notches: i32) -> Result<()> {
        assert_eq!(hwnd, CHAT_HWND);
        let mut st = self.st.lock().unwrap();
        st.wheels.push(notches);
        let mut notches = notches;
        if notches < 0 && st.lost_down_notches > 0 {
            let lost = st.lost_down_notches.min(-notches);
            st.lost_down_notches -= lost;
            notches += lost;
        }
        let moved = match st.jump_px {
            Some(px) => px * notches.signum(),
            None => notches * NOTCH_PX,
        };
        st.offset = (st.offset + moved).clamp(0, Self::max_offset(&st));
        let posted = st.wheels.len();
        if let Some((after, msg)) = st.arriving.clone() {
            if posted >= after {
                st.msgs.push(msg);
                st.arriving = None;
            }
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

    fn pause(&self, _seconds: f64) {}
}

/// Eleven rows as in the verification record: a date row, nine texts (two of them alike) and
/// a photo row, with one loose balloon and one loose photo group.
fn eleven_rows() -> Vec<Msg> {
    vec![
        date(),
        text("m01", "오후 1:27"),
        text("m02", "오후 1:27"),
        loose(images("사진, 묶어보내기 3장", "오후 2:09")),
        text("m04, with a comma", "오후 2:09"),
        loose(text("m05", "오후 3:00")),
        text("same", "오후 3:27"),
        text("same", "오후 3:27"),
        text("m08\nsecond line", "오후 5:27"),
        text("m09", "오후 5:27"),
        images("사진, 묶어보내기 2장", "오후 9:20"),
    ]
}

fn backend(app: Arc<FakeChat>) -> QtKakao<FakeChat> {
    static ROOT: OnceLock<tempfile::TempDir> = OnceLock::new();
    let root = ROOT.get_or_init(|| tempfile::tempdir().unwrap()).path();
    QtKakao::with_roots(app, root.join("ui"), root.join("send"))
}

fn texts(out: &Value) -> Vec<String> {
    out["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["text"].as_str().unwrap().to_string())
        .collect()
}

fn frame_of(app: &FakeChat) -> Vec<kakaotalk_ax::qt_messages::QtMessageRow> {
    let tree = app.tree(CHAT_HWND, 3).unwrap();
    let viewport = message_viewport(&tree).unwrap();
    frame_rows(&tree, &viewport)
}

#[test]
fn the_viewport_runs_from_the_profile_button_to_the_footer() {
    let app = FakeChat::new(eleven_rows());
    let tree = app.tree(CHAT_HWND, 3).unwrap();
    let viewport = message_viewport(&tree).unwrap();
    assert_eq!(viewport.top, PROFILE_RECT.bottom);
    assert_eq!(viewport.bottom, FOOTER_TOP);
    let mut no_footer = tree.clone();
    no_footer
        .children
        .retain(|c| c.qml_class() != "ChatViewFooterNormal");
    assert_eq!(message_viewport(&no_footer), None);
}

#[test]
fn a_frame_holds_the_rows_inside_the_viewport_from_the_top_down() {
    let app = FakeChat::new(eleven_rows());
    let frame = frame_of(&app);
    let shown: Vec<&str> = frame.iter().map(|r| r.text.as_str()).collect();
    // The newest four rows, 400 + 200 * 3 px, overlap the viewport's 878 px; the fifth ends
    // above it.
    assert_eq!(
        shown,
        vec!["same", "m08\nsecond line", "m09", "사진, 묶어보내기 2장"]
    );
    assert!(frame.windows(2).all(|w| w[0].rect.top < w[1].rect.top));
    let photo = frame.last().unwrap();
    assert_eq!(photo.kind, "attachment");
    assert_eq!(photo.attachment_type, Some("image"));
    assert_eq!(photo.time_text.as_deref(), Some("오후 9:20"));
    assert_eq!(frame[1].kind, "text");
    assert_eq!(frame[1].time_text.as_deref(), Some("오후 5:27"));
    assert!(frame.iter().all(|r| r.is_self == Some(true)));
}

#[test]
fn loose_groups_become_rows_with_the_time_label_inside_them() {
    let app = FakeChat::new(eleven_rows());
    app.st.lock().unwrap().offset = 1000;
    let frame = frame_of(&app);
    let loose_text = frame.iter().find(|r| r.text == "m05").unwrap();
    assert_eq!(loose_text.kind, "text");
    assert_eq!(loose_text.time_text.as_deref(), Some("오후 3:00"));
    let loose_photo = frame.iter().find(|r| r.kind == "attachment").unwrap();
    // A loose photo group has no name, so its label is unknown; the time label is inside it.
    assert_eq!(loose_photo.text, "");
    assert_eq!(loose_photo.time_text.as_deref(), Some("오후 2:09"));
    let comma = frame.iter().find(|r| r.text.starts_with("m04")).unwrap();
    assert_eq!(comma.text, "m04, with a comma");
}

#[test]
fn a_stale_rectangle_outside_the_viewport_is_not_read() {
    let app = FakeChat::new(eleven_rows());
    {
        let mut st = app.st.lock().unwrap();
        st.stale_newest = true;
        st.offset = 1400;
    }
    let tree = app.tree(CHAT_HWND, 3).unwrap();
    assert!(tree
        .children
        .iter()
        .any(|c| c.name == "사진, 묶어보내기 2장, 오후 9:20"));
    assert!(frame_of(&app)
        .iter()
        .all(|r| r.text != "사진, 묶어보내기 2장"));
}

#[test]
fn frames_are_joined_by_the_shift_of_the_rows_they_share() {
    let app = FakeChat::new(eleven_rows());
    let first = frame_of(&app);
    app.st.lock().unwrap().offset = 360;
    let second = frame_of(&app);
    assert_eq!(measure_shift(&first, &second, 360), Some(360));
    let mut transcript = Transcript::new(first);
    assert_eq!(transcript.add(second, 360).unwrap(), 360);
    let joined: Vec<String> = transcript.rows().iter().map(|r| r.text.clone()).collect();
    // The two "same" rows stay two rows, and no row is counted twice.
    assert_eq!(joined.iter().filter(|t| *t == "same").count(), 2);
    assert_eq!(joined.iter().filter(|t| *t == "m09").count(), 1);
    assert!(joined.contains(&"m05".to_string()));
}

#[test]
fn frames_without_a_shared_row_are_refused() {
    let app = FakeChat::new(eleven_rows());
    let first = frame_of(&app);
    app.st.lock().unwrap().offset = 1700;
    let far = frame_of(&app);
    assert_eq!(measure_shift(&first, &far, 360), None);
    let mut transcript = Transcript::new(first);
    assert!(matches!(
        transcript.add(far, 360),
        Err(KaxError::Blocked(r)) if r == "chat_scroll_not_contiguous"
    ));
}

#[test]
fn the_newest_page_comes_from_the_viewport_and_the_scroll_is_restored() {
    let app = Arc::new(FakeChat::new(eleven_rows()));
    let qt = backend(Arc::clone(&app));
    let out = qt.read_messages(OWN_NAME, 5, 0, "").unwrap();
    assert_eq!(out["status"], "ok", "{out}");
    assert_eq!(out["source"], UIA_SOURCE);
    assert_eq!(out["windowTitle"], OWN_NAME);
    assert_eq!(
        texts(&out),
        vec![
            "same",
            "same",
            "m08\nsecond line",
            "m09",
            "사진, 묶어보내기 2장"
        ]
    );
    let items = out["items"].as_array().unwrap();
    let indexes: Vec<i64> = items
        .iter()
        .map(|i| i["rowIndex"].as_i64().unwrap())
        .collect();
    assert_eq!(indexes, vec![4, 3, 2, 1, 0]);
    for item in items {
        assert_eq!(item["sender"], OWN_NAME);
        assert_eq!(item["isSelf"], true);
        assert_eq!(item["senderSource"], "self_chat");
        assert_eq!(item["dateText"], DATE);
        assert!(item["timeText"].is_string());
    }
    assert_eq!(items[4]["kind"], "attachment");
    assert_eq!(items[4]["attachments"][0]["type"], "image");
    assert_eq!(out["hasMore"], true);
    assert_eq!(out["nextOffset"], 5);
    assert_eq!(out["textExact"], true);
    let snapshot = out["snapshotId"].as_str().unwrap();
    assert_eq!(snapshot.len(), 24);
    assert_eq!(out["coverage"]["scope"], "scrolled_chat_rows");
    assert_eq!(out["coverage"]["scrollRestored"], true);
    // The date separator lies above the six rows the page needed and was searched for.
    assert_eq!(out["coverage"]["dateSearch"], "above");
    assert_eq!(app.offset(), 0);
}

#[test]
fn pages_of_five_share_one_snapshot_and_end_at_the_oldest_row() {
    let app = Arc::new(FakeChat::new(eleven_rows()));
    let qt = backend(Arc::clone(&app));
    let first = qt.read_messages(OWN_NAME, 5, 0, "").unwrap();
    let snapshot = first["snapshotId"].as_str().unwrap().to_string();
    let second = qt.read_messages(OWN_NAME, 5, 5, &snapshot).unwrap();
    assert_eq!(second["status"], "ok", "{second}");
    assert_eq!(second["snapshotId"], snapshot.as_str());
    assert_eq!(
        texts(&second),
        vec!["m01", "m02", "", "m04, with a comma", "m05"]
    );
    assert_eq!(second["items"][0]["rowIndex"], 9);
    assert_eq!(second["hasMore"], true);
    assert_eq!(second["nextOffset"], 10);
    assert_eq!(app.offset(), 0);
    let third = qt.read_messages(OWN_NAME, 5, 10, &snapshot).unwrap();
    assert_eq!(third["status"], "ok", "{third}");
    assert_eq!(third["items"].as_array().unwrap().len(), 1);
    assert_eq!(third["items"][0]["kind"], "date");
    assert_eq!(third["items"][0]["rowIndex"], 10);
    assert_eq!(third["total"], 11);
    assert_eq!(third["hasMore"], false);
    assert_eq!(third["nextOffset"], Value::Null);
    assert_eq!(third["coverage"]["topReached"], true);
    assert_eq!(third["textMessageCount"], 8);
    assert_eq!(third["attachmentRowCount"], 2);
    assert_eq!(app.offset(), 0);
}

#[test]
fn a_new_message_changes_the_snapshot() {
    let app = Arc::new(FakeChat::new(eleven_rows()));
    let qt = backend(Arc::clone(&app));
    let first = qt.read_messages(OWN_NAME, 5, 0, "").unwrap();
    let snapshot = first["snapshotId"].as_str().unwrap().to_string();
    app.st
        .lock()
        .unwrap()
        .msgs
        .push(text("new one", "오후 9:30"));
    let second = qt.read_messages(OWN_NAME, 5, 5, &snapshot).unwrap();
    assert_eq!(second["status"], "snapshot_changed", "{second}");
    assert_ne!(second["snapshotId"], snapshot.as_str());
    assert_eq!(second["items"], serde_json::json!([]));
    let made_up = "0123456789abcdef01234567";
    let third = qt.read_messages(OWN_NAME, 5, 5, made_up).unwrap();
    assert_eq!(third["status"], "snapshot_changed");
    assert_eq!(app.offset(), 0);
}

#[test]
fn a_malformed_snapshot_id_fails_validation_before_the_app_is_used() {
    let app = Arc::new(FakeChat::new(eleven_rows()));
    let qt = backend(Arc::clone(&app));
    for (offset, id) in [(5, ""), (5, "made-up"), (0, "made-up")] {
        let err = qt.read_messages(OWN_NAME, 5, offset, id).unwrap_err();
        assert!(
            matches!(&err, KaxError::Validation(m) if m == "A current read_messages snapshot_id is required"),
            "got {err:?}"
        );
    }
    assert!(app.st.lock().unwrap().wheels.is_empty());
}

#[test]
fn a_chat_scrolled_up_by_the_user_is_read_from_its_newest_row_and_put_back() {
    let app = Arc::new(FakeChat::new(eleven_rows()));
    app.st.lock().unwrap().offset = 600;
    let qt = backend(Arc::clone(&app));
    let out = qt.read_messages(OWN_NAME, 3, 0, "").unwrap();
    assert_eq!(out["status"], "ok", "{out}");
    assert_eq!(
        texts(&out),
        vec!["m08\nsecond line", "m09", "사진, 묶어보내기 2장"]
    );
    assert_eq!(out["coverage"]["scrollRestored"], true);
    assert_eq!(app.offset(), 600);
    let again = qt.read_messages(OWN_NAME, 3, 0, "").unwrap();
    assert_eq!(again["snapshotId"], out["snapshotId"]);
}

#[test]
fn messages_from_others_take_their_side_from_the_balloon() {
    let app = Arc::new(FakeChat::new(vec![
        other(text("theirs", "오전 9:00")),
        text("mine", "오전 9:01"),
    ]));
    app.st.lock().unwrap().self_chat = false;
    let qt = backend(Arc::clone(&app));
    let out = qt.read_messages(OWN_NAME, 5, 0, "").unwrap();
    assert_eq!(out["status"], "ok", "{out}");
    let items = out["items"].as_array().unwrap();
    assert_eq!(items[0]["isSelf"], false);
    assert_eq!(items[0]["senderSource"], "not_own_layout");
    assert_eq!(items[0]["sender"], Value::Null);
    assert_eq!(items[1]["isSelf"], true);
    assert_eq!(items[1]["senderSource"], "self_layout");
    assert_eq!(items[0]["dateText"], Value::Null);
    assert_eq!(out["coverage"]["dateSearch"], "not_found");
    assert_eq!(out["hasMore"], false);
}

#[test]
fn an_empty_chat_reads_no_rows() {
    let app = Arc::new(FakeChat::new(vec![]));
    let qt = backend(Arc::clone(&app));
    let out = qt.read_messages(OWN_NAME, 5, 0, "").unwrap();
    assert_eq!(out["status"], "ok", "{out}");
    assert_eq!(out["items"], serde_json::json!([]));
    assert_eq!(out["total"], 0);
    assert_eq!(out["hasMore"], false);
}

#[test]
fn the_chat_must_be_open_and_shown() {
    let app = Arc::new(FakeChat::new(eleven_rows()));
    let qt = backend(Arc::clone(&app));
    let out = qt.read_messages("Somebody Else", 5, 0, "").unwrap();
    assert_eq!(out["status"], "blocked");
    assert_eq!(out["reason"], "target_room_window_not_open");
    app.st.lock().unwrap().minimized = true;
    let out = qt.read_messages(OWN_NAME, 5, 0, "").unwrap();
    assert_eq!(out["reason"], "chat_window_minimized");
    assert!(app.st.lock().unwrap().wheels.is_empty());
}

#[test]
fn a_covered_chat_is_not_scrolled() {
    let app = Arc::new(FakeChat::new(eleven_rows()));
    app.st.lock().unwrap().obscured = true;
    let qt = backend(Arc::clone(&app));
    let out = qt.read_messages(OWN_NAME, 5, 0, "").unwrap();
    assert_eq!(out["status"], "blocked");
    assert_eq!(out["reason"], "chat_view_obscured");
    assert!(app.st.lock().unwrap().wheels.is_empty());
}

#[test]
fn user_input_stops_the_read_before_a_wheel_message() {
    let app = Arc::new(FakeChat::new(eleven_rows()));
    app.st.lock().unwrap().user_types_after_idle = true;
    let qt = backend(Arc::clone(&app));
    let out = qt.read_messages(OWN_NAME, 5, 0, "").unwrap();
    assert_eq!(out["status"], "blocked");
    assert_eq!(out["reason"], "user_input_active");
    assert!(app.st.lock().unwrap().wheels.is_empty());
}

#[test]
fn a_scroll_that_skips_rows_stops_the_read() {
    let app = Arc::new(FakeChat::new(eleven_rows()));
    let qt = backend(Arc::clone(&app));
    app.st.lock().unwrap().jump_px = Some(1700);
    let out = qt.read_messages(OWN_NAME, 8, 0, "").unwrap();
    assert_eq!(out["status"], "blocked");
    assert_eq!(out["reason"], "chat_scroll_not_contiguous");
}

#[test]
fn a_message_arriving_during_the_read_does_not_break_it() {
    let app = Arc::new(FakeChat::new(eleven_rows()));
    app.st.lock().unwrap().arriving = Some((3, text("late", "오후 9:40")));
    let qt = backend(Arc::clone(&app));
    let out = qt.read_messages(OWN_NAME, 8, 0, "").unwrap();
    assert_eq!(out["status"], "ok", "{out}");
    // The snapshot names the rows seen before the message arrived; the next page reports
    // the change.
    let snapshot = out["snapshotId"].as_str().unwrap().to_string();
    let next = qt.read_messages(OWN_NAME, 5, 8, &snapshot).unwrap();
    assert_eq!(next["status"], "snapshot_changed");
}

#[test]
fn a_row_seen_with_and_without_its_delegate_is_one_row_with_its_time() {
    let mut msgs = eleven_rows();
    msgs[9] = flaky(text("m09", "오후 5:27"));
    msgs[4] = flaky(text("m04, with a comma", "오후 2:09"));
    let app = Arc::new(FakeChat::new(msgs));
    let qt = backend(Arc::clone(&app));
    let first = qt.read_messages(OWN_NAME, 5, 0, "").unwrap();
    let snapshot = first["snapshotId"].as_str().unwrap().to_string();
    let all = qt.read_messages(OWN_NAME, 11, 0, &snapshot).unwrap();
    assert_eq!(all["status"], "ok", "{all}");
    assert_eq!(all["total"], 11);
    let items = all["items"].as_array().unwrap();
    // Seen first without its delegate (scrolled), later with it (newest view): one row
    // with the delegate's time.
    let m04 = items
        .iter()
        .find(|i| i["text"] == "m04, with a comma")
        .unwrap();
    assert_eq!(m04["timeText"], "오후 2:09");
    assert_eq!(items.iter().filter(|i| i["text"] == "m09").count(), 1);
    let second = qt.read_messages(OWN_NAME, 5, 5, &snapshot).unwrap();
    assert_eq!(second["status"], "ok", "{second}");
    assert_eq!(app.offset(), 0);
}

#[test]
fn a_single_photo_and_a_loose_date_separator_are_read() {
    let mut msgs = eleven_rows();
    msgs[0] = loose(date());
    msgs.push(Msg {
        content: Content::Photo("사진".to_string()),
        ..text("", "오후 9:30")
    });
    let app = Arc::new(FakeChat::new(msgs));
    let qt = backend(Arc::clone(&app));
    let out = qt.read_messages(OWN_NAME, 12, 0, "").unwrap();
    assert_eq!(out["status"], "ok", "{out}");
    let items = out["items"].as_array().unwrap();
    assert_eq!(items[0]["kind"], "date");
    assert_eq!(items[0]["text"], DATE);
    let photo = items.last().unwrap();
    assert_eq!(photo["kind"], "attachment");
    assert_eq!(photo["attachments"][0]["type"], "image");
    assert_eq!(photo["timeText"], "오후 9:30");
    assert_eq!(out["unclassifiedRowCount"], 0);
    assert_eq!(out["coverage"]["dateSearch"], "page");
}

#[test]
fn rows_that_look_alike_do_not_outvote_the_expected_shift() {
    // Three photos of one size, then the newest text: after one notch the photos pair with
    // each other at 400 px shifts as often as with themselves at the real one.
    let app = FakeChat::new(vec![
        images("사진, 묶어보내기 3장", "오후 2:09"),
        loose(images("사진, 묶어보내기 3장", "오후 2:09")),
        images("사진, 묶어보내기 3장", "오후 2:09"),
        text("last", "오후 3:00"),
    ]);
    app.st.lock().unwrap().offset = 240;
    let before = frame_of(&app);
    app.st.lock().unwrap().offset = 360;
    let after = frame_of(&app);
    assert_eq!(measure_shift(&before, &after, NOTCH_PX), Some(NOTCH_PX));
    // At an end of the chat the notch moves the rows less; the common shift wins.
    assert_eq!(measure_shift(&before, &before, NOTCH_PX), Some(0));
}

#[test]
fn group_room_messages_take_the_sender_from_the_row_name() {
    let alice = "Alice Kim";
    let app = Arc::new(FakeChat::new(vec![
        bare(Some(alice), "hello, all", "오후 7:26", 70),
        flaky(bare(Some(alice), "second", "오후 7:26", 200)),
        // The widest message of others still starts after the avatar gap.
        bare(Some(alice), "a long message from Alice", "오후 7:27", 518),
        bare(None, "a long reply of mine", "오후 7:29", 518),
        bare(None, "ok", "오후 7:30", 60),
        Msg {
            sender: Some(alice.to_string()),
            own: false,
            ..images("사진, 묶어보내기 2장", "오후 7:31")
        },
    ]));
    app.st.lock().unwrap().self_chat = false;
    let qt = backend(Arc::clone(&app));
    let out = qt.read_messages(OWN_NAME, 6, 0, "").unwrap();
    assert_eq!(out["status"], "ok", "{out}");
    assert_eq!(out["unclassifiedRowCount"], 0);
    let items = out["items"].as_array().unwrap();
    let texts: Vec<&str> = items.iter().map(|i| i["text"].as_str().unwrap()).collect();
    assert_eq!(
        texts,
        vec![
            "hello, all",
            "second",
            "a long message from Alice",
            "a long reply of mine",
            "ok",
            "사진, 묶어보내기 2장"
        ]
    );
    for i in [0, 2] {
        assert_eq!(items[i]["isSelf"], false, "{}", items[i]);
        assert_eq!(items[i]["sender"], alice);
        assert_eq!(items[i]["senderSource"], "row");
    }
    // Seen only without its delegate node, so its name, and with it the sender, is unknown.
    assert_eq!(items[1]["isSelf"], false);
    assert_eq!(items[1]["sender"], Value::Null);
    assert_eq!(items[1]["senderSource"], "not_own_layout");
    for i in [3, 4] {
        assert_eq!(items[i]["isSelf"], true, "{}", items[i]);
        assert_eq!(items[i]["sender"], Value::Null);
        assert_eq!(items[i]["senderSource"], "self_layout");
    }
    // The sender comes off the photo row's label before the `사진` marker.
    assert_eq!(items[5]["kind"], "attachment");
    assert_eq!(items[5]["isSelf"], false);
    assert_eq!(items[5]["sender"], alice);
    assert_eq!(
        items[5]["attachments"][0]["description"],
        "사진, 묶어보내기 2장"
    );
    assert_eq!(out["coverage"]["scrollRestored"], true);
}

#[test]
fn a_row_on_the_top_edge_created_by_the_scroll_does_not_fail_the_restore_check() {
    let app = Arc::new(FakeChat::new(eleven_rows()));
    app.st.lock().unwrap().late_edge_row = true;
    let out = backend(Arc::clone(&app))
        .read_messages(OWN_NAME, 8, 0, "")
        .unwrap();
    assert_eq!(out["status"], "ok");
    assert_eq!(app.offset(), 0);
    assert_eq!(out["coverage"]["scrollRestored"], true);
}

#[test]
fn a_newest_row_that_comes_back_without_its_delegate_does_not_fail_the_restore_check() {
    let app = Arc::new(FakeChat::new(eleven_rows()));
    app.st.lock().unwrap().newest_degrades = true;
    let out = backend(Arc::clone(&app))
        .read_messages(OWN_NAME, 8, 0, "")
        .unwrap();
    assert_eq!(out["status"], "ok");
    assert_eq!(app.offset(), 0);
    assert_eq!(out["coverage"]["scrollRestored"], true);
}

#[test]
fn a_restore_that_falls_short_is_reported() {
    let app = Arc::new(FakeChat::new(eleven_rows()));
    // Every notch back down is lost, more than the one-step overshoot of the restore.
    app.st.lock().unwrap().lost_down_notches = 1000;
    let out = backend(Arc::clone(&app))
        .read_messages(OWN_NAME, 8, 0, "")
        .unwrap();
    assert_eq!(out["status"], "ok");
    assert_ne!(app.offset(), 0);
    assert_eq!(out["coverage"]["scrollRestored"], false);
}
