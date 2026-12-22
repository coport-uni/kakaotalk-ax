//! Tests of the Qt6 KakaoTalk backend's `build` and `windows`, and of the run-time backend
//! switch, over a fake UIA tree shaped like the survey in `docs/design/qt6_uia_survey.md`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use kakaotalk_ax::ax_core::KakaoBackend;
use kakaotalk_ax::backend::SwitchBackend;
use kakaotalk_ax::error::{KaxError, Result};
use kakaotalk_ax::qt_engine::{QtKakao, QT_UNSUPPORTED_REASON, UIA_SOURCE};
use kakaotalk_ax::uia_api::{control_type, qml_class, UiaApi, UiaNode, WindowState};

const PID: u32 = 4100;
const OTHER_PID: u32 = 4200;
const CREATED: u64 = 133_000_000_000_000_000;
const MAIN_HWND: usize = 0x1000;
const SECOND_MAIN_HWND: usize = 0x1100;
const SELF_CHAT_HWND: usize = 0x2000;
const GROUP_CHAT_HWND: usize = 0x3000;
const POPUP_HWND: usize = 0x4000;
const SELF_TITLE: &str = "Self Profile";
const GROUP_TITLE: &str = "Group Room";

#[derive(Default)]
struct FakeUia {
    processes: Vec<(u32, u64)>,
    tops: HashMap<u32, Vec<UiaNode>>,
    trees: HashMap<usize, UiaNode>,
    states: HashMap<usize, WindowState>,
}

impl UiaApi for FakeUia {
    fn qt_processes(&self) -> Vec<(u32, u64)> {
        self.processes.clone()
    }

    fn top_level(&self, pid: u32) -> Result<Vec<UiaNode>> {
        Ok(self.tops.get(&pid).cloned().unwrap_or_default())
    }

    fn tree(&self, hwnd: usize, _depth: usize) -> Result<UiaNode> {
        self.trees
            .get(&hwnd)
            .cloned()
            .ok_or_else(|| KaxError::blocked("uia_element_unavailable"))
    }

    fn window_state(&self, hwnd: usize) -> Result<WindowState> {
        self.states
            .get(&hwnd)
            .copied()
            .ok_or_else(|| KaxError::blocked("uia_element_unavailable"))
    }

    fn close_window(&self, _hwnd: usize) -> Result<()> {
        Ok(())
    }

    fn post_double_click(&self, _hwnd: usize, _x: i32, _y: i32) -> Result<()> {
        Ok(())
    }

    fn window_at(&self, _x: i32, _y: i32) -> usize {
        MAIN_HWND
    }

    fn post_wheel(&self, _hwnd: usize, _x: i32, _y: i32, _notches: i32) -> Result<()> {
        Ok(())
    }

    fn idle(&self, _milliseconds: u32) -> Result<u32> {
        Ok(0)
    }

    fn last_input(&self) -> Result<u32> {
        Ok(0)
    }
}

fn node(
    control: i32,
    class_name: &str,
    name: &str,
    hwnd: usize,
    children: Vec<UiaNode>,
) -> UiaNode {
    UiaNode {
        control_type: control,
        class_name: class_name.to_string(),
        name: name.to_string(),
        enabled: true,
        hwnd,
        children,
        ..UiaNode::default()
    }
}

fn top(class_name: &str, name: &str, hwnd: usize) -> UiaNode {
    node(control_type::WINDOW, class_name, name, hwnd, Vec::new())
}

/// The main window as the survey saw it once logged in: window, `StackView`, `메인` tab, side
/// tab buttons.
fn logged_in_main() -> UiaNode {
    let tabs = ["친구", "채팅", "더보기"]
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let class_name = format!("TabMenuButton_QML_{}", 250 + i);
            node(control_type::TAB_ITEM, &class_name, name, 0, Vec::new())
        })
        .collect();
    let side = node(control_type::TAB, "QQuickFocusScope", "메인", 0, tabs);
    let stack = node(
        control_type::PANE,
        "StackView_QMLTYPE_338",
        "",
        0,
        vec![side],
    );
    node(
        control_type::WINDOW,
        "MainWindow_QMLTYPE_171",
        "카카오톡",
        MAIN_HWND,
        vec![stack],
    )
}

/// A logged-in app with the self chat (normal) and a group chat (minimized) open.
fn ready_app() -> FakeUia {
    let mut fake = FakeUia {
        processes: vec![(PID, CREATED)],
        ..FakeUia::default()
    };
    fake.tops.insert(
        PID,
        vec![
            top("MainWindow_QMLTYPE_171", "카카오톡", MAIN_HWND),
            top("NormalChatWindow_QMLTYPE_358", SELF_TITLE, SELF_CHAT_HWND),
            top("NormalChatWindow_QMLTYPE_358", GROUP_TITLE, GROUP_CHAT_HWND),
        ],
    );
    fake.trees.insert(MAIN_HWND, logged_in_main());
    fake.states.insert(MAIN_HWND, WindowState::Minimized);
    fake.states.insert(SELF_CHAT_HWND, WindowState::Normal);
    fake.states.insert(GROUP_CHAT_HWND, WindowState::Minimized);
    fake
}

/// A backend whose UI lock and send journal live in a temporary folder, never in the user's.
fn backend_in(fake: FakeUia, root: &std::path::Path) -> QtKakao<FakeUia> {
    QtKakao::with_roots(Arc::new(fake), root.join("ui"), root.join("send"))
}

/// [`backend_in`] with a folder shared by the tests that never write to it.
fn backend(fake: FakeUia) -> QtKakao<FakeUia> {
    static ROOT: OnceLock<tempfile::TempDir> = OnceLock::new();
    backend_in(
        fake,
        ROOT.get_or_init(|| tempfile::tempdir().unwrap()).path(),
    )
}

fn items(value: &serde_json::Value) -> Vec<serde_json::Value> {
    value["items"].as_array().cloned().expect("items array")
}

#[test]
fn qml_class_drops_the_generated_suffixes() {
    assert_eq!(
        qml_class("NormalChatWindow_QMLTYPE_358"),
        "NormalChatWindow"
    );
    assert_eq!(qml_class("TabChip_QMLTYPE_265_QML_266"), "TabChip");
    assert_eq!(qml_class("TabMenuButton_QML_250"), "TabMenuButton");
    assert_eq!(qml_class("QQuickFocusScope"), "QQuickFocusScope");
}

#[test]
fn windows_lists_open_chats_with_their_window_state() {
    let out = backend(ready_app()).windows().unwrap();
    assert_eq!(out["status"], "ok");
    assert_eq!(out["source"], UIA_SOURCE);
    assert_eq!(out["processId"], PID);
    let rows = items(&out);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["windowTitle"], SELF_TITLE);
    assert_eq!(rows[0]["minimized"], false);
    assert_eq!(rows[0]["readable"], true);
    assert_eq!(rows[1]["windowTitle"], GROUP_TITLE);
    assert_eq!(rows[1]["minimized"], true);
    assert_eq!(rows[1]["readable"], true);
    assert!(rows.iter().all(|r| r.get("reason").is_none()));
}

#[test]
fn windows_with_no_process_is_blocked_app_not_running() {
    let out = backend(FakeUia::default()).windows().unwrap();
    assert_eq!(out["status"], "blocked");
    assert_eq!(out["reason"], "app_not_running");
    assert!(items(&out).is_empty());
}

#[test]
fn a_process_without_a_main_window_is_main_window_not_visible() {
    let mut fake = ready_app();
    fake.tops.get_mut(&PID).unwrap().remove(0);
    let out = backend(fake).windows().unwrap();
    assert_eq!(out["status"], "blocked");
    assert_eq!(out["reason"], "main_window_not_visible");
}

#[test]
fn the_login_window_instead_of_a_main_window_is_not_logged_in() {
    let mut fake = ready_app();
    let windows = fake.tops.get_mut(&PID).unwrap();
    windows.clear();
    windows.push(top("LoginWindow_QMLTYPE_0", "카카오톡", MAIN_HWND));
    let out = backend(fake).windows().unwrap();
    assert_eq!(out["status"], "blocked");
    assert_eq!(out["reason"], "not_logged_in");
}

#[test]
fn two_main_windows_are_app_window_ambiguous() {
    let mut fake = ready_app();
    fake.processes.push((OTHER_PID, CREATED));
    fake.tops.insert(
        OTHER_PID,
        vec![top("MainWindow_QMLTYPE_171", "카카오톡", SECOND_MAIN_HWND)],
    );
    let out = backend(fake).windows().unwrap();
    assert_eq!(out["status"], "blocked");
    assert_eq!(out["reason"], "app_window_ambiguous");
}

#[test]
fn a_main_window_without_side_tabs_is_not_logged_in() {
    let mut fake = ready_app();
    fake.trees.insert(
        MAIN_HWND,
        top("MainWindow_QMLTYPE_171", "카카오톡", MAIN_HWND),
    );
    let out = backend(fake).windows().unwrap();
    assert_eq!(out["status"], "ok");
    for row in items(&out) {
        assert_eq!(row["readable"], false);
        assert_eq!(row["reason"], "not_logged_in");
    }
}

#[test]
fn an_unknown_top_level_element_is_a_modal_dialog() {
    let mut fake = ready_app();
    fake.tops
        .get_mut(&PID)
        .unwrap()
        .push(top("Popup_QMLTYPE_500", "", POPUP_HWND));
    let out = backend(fake).windows().unwrap();
    let rows = items(&out);
    assert_eq!(rows.len(), 2);
    for row in rows {
        assert_eq!(row["readable"], false);
        assert_eq!(row["reason"], "modal_dialog_present");
    }
}

#[test]
fn a_disabled_chat_window_is_a_modal_dialog() {
    let mut fake = ready_app();
    fake.tops.get_mut(&PID).unwrap()[2].enabled = false;
    let rows = items(&backend(fake).windows().unwrap());
    assert!(rows.iter().all(|r| r["reason"] == "modal_dialog_present"));
}

#[test]
fn two_chat_windows_with_the_same_title_are_not_readable() {
    let mut fake = ready_app();
    fake.tops.get_mut(&PID).unwrap()[2].name = SELF_TITLE.to_string();
    let rows = items(&backend(fake).windows().unwrap());
    assert_eq!(rows.len(), 2);
    assert!(rows
        .iter()
        .all(|r| r["readable"] == false && r.get("reason").is_none()));
}

#[test]
fn build_reports_built_or_the_blocked_reason_as_a_value_error() {
    let built = backend(ready_app()).build("send").unwrap();
    assert_eq!(built["status"], "built");
    assert_eq!(built["kind"], "send");
    match backend(FakeUia::default()).build("read") {
        Err(KaxError::Validation(reason)) => assert_eq!(reason, "app_not_running"),
        other => panic!("expected a validation error, got {other:?}"),
    }
    assert!(matches!(
        backend(ready_app()).build("other"),
        Err(KaxError::Validation(_))
    ));
}

#[test]
fn tools_not_ported_yet_are_blocked_without_touching_the_app() {
    let qt = backend(FakeUia::default());
    let calls = [
        qt.load_more(SELF_TITLE, 1).unwrap(),
        qt.close_search(SELF_TITLE).unwrap(),
    ];
    for out in calls {
        assert_eq!(out["status"], "blocked");
        assert_eq!(out["reason"], QT_UNSUPPORTED_REASON);
        assert_eq!(out["source"], UIA_SOURCE);
    }
}

#[test]
fn a_send_refused_before_dispatch_leaves_no_journal_record() {
    let root = tempfile::tempdir().unwrap();
    let qt = backend_in(ready_app(), root.path());
    let op = "qt-refused";
    // The group chat window is minimized, so the send stops before the composer is touched.
    let out = qt.send_message(GROUP_TITLE, "hi", op, 0.0, false).unwrap();
    assert_eq!(out["status"], "blocked");
    assert_eq!(out["reason"], "chat_window_minimized");
    assert_eq!(out["operationId"], op);
    assert_eq!(out["retrySafe"], false);
    // No record was written, so the id is still unknown to send_result.
    match qt.send_result(op, 0.0) {
        Err(KaxError::Validation(message)) => assert_eq!(message, "Unknown AX operation_id"),
        other => panic!("expected an unknown operation_id, got {other:?}"),
    }
}

#[test]
fn the_switch_decides_on_every_call() {
    let qt_running = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&qt_running);
    let switch = SwitchBackend::new(
        Box::new(move || flag.load(Ordering::SeqCst)),
        Box::new(backend(FakeUia::default())),
        Box::new(backend(ready_app())),
    );
    assert_eq!(switch.windows().unwrap()["reason"], "app_not_running");
    qt_running.store(true, Ordering::SeqCst);
    assert_eq!(switch.windows().unwrap()["status"], "ok");
    assert_eq!(
        switch.friends("", 10).unwrap()["reason"],
        "friends_unsupported"
    );
    qt_running.store(false, Ordering::SeqCst);
    assert_eq!(switch.windows().unwrap()["reason"], "app_not_running");
}

#[test]
fn bad_arguments_fail_validation_before_the_app_is_looked_up() {
    // No KakaoTalk in the fake: a validation error proves the arguments were checked first.
    let qt = backend(FakeUia::default());
    let bad_limit = -1;
    let rejected = [
        qt.read_messages(SELF_TITLE, bad_limit, 0, ""),
        qt.read_messages("", 5, 0, ""),
        qt.rooms("", false, 0, None),
        qt.send_message(SELF_TITLE, "", "op-1", 3.0, true),
        qt.send_message(SELF_TITLE, "hi", "bad id", 3.0, true),
        qt.send_result("", 0.0),
        qt.read_many(&[], 5, true, false, 1),
    ];
    for result in rejected {
        assert!(
            matches!(result, Err(KaxError::Validation(_))),
            "got {result:?}"
        );
    }
}
