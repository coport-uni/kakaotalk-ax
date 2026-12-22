//! Issue #24 diagnostic: with one chat window open (a room the operator allows reading),
//! reads its message frame, runs one `read_messages` of `<limit>` rows through the backend,
//! reads the frame again (also 1 s and 3 s later) and prints each row of the frames as kind,
//! attachment type, height and top, with text reduced to its length. Sends nothing.

use std::sync::Arc;
use std::thread::sleep;
use std::time::Duration;

use kakaotalk_ax::ax_core::KakaoBackend;
use kakaotalk_ax::qt_engine::QtKakao;
use kakaotalk_ax::qt_messages::{frame_rows, message_viewport, QtMessageRow};
use kakaotalk_ax::uia_api::{UiaApi, CHAT_WINDOW_CLASS};
use kakaotalk_ax::uia_live::UiaLive;
use kakaotalk_ax::win32_live::Win32Live;

/// Levels of the chat window tree that hold the message rows, as `qt_messages` reads them.
const MESSAGE_DEPTH: usize = 3;

fn frame(api: &UiaLive, hwnd: usize) -> Vec<QtMessageRow> {
    let tree = api.tree(hwnd, MESSAGE_DEPTH).expect("chat tree");
    let viewport = message_viewport(&tree).expect("viewport");
    frame_rows(&tree, &viewport)
}

fn show(label: &str, rows: &[QtMessageRow]) {
    println!("== {label}: {} rows", rows.len());
    for r in rows {
        println!(
            "  {:<12} {:<9} h={:>4} top={:>5} text={} time={}",
            r.kind,
            r.attachment_type.unwrap_or("-"),
            r.rect.height(),
            r.rect.top,
            r.text.chars().count(),
            r.time_text.is_some()
        );
    }
}

fn main() {
    let limit: i64 = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(40);
    let win32 = Arc::new(Win32Live::new());
    let api = Arc::new(UiaLive::new(Arc::clone(&win32)));
    let (pid, _) = *api
        .qt_processes()
        .first()
        .expect("KakaoTalkUI.exe is not running");
    let chats: Vec<_> = api
        .top_level(pid)
        .expect("top level")
        .into_iter()
        .filter(|w| w.qml_class() == CHAT_WINDOW_CLASS)
        .collect();
    assert_eq!(chats.len(), 1, "open exactly one chat window");
    let (hwnd, title) = (chats[0].hwnd, chats[0].name.clone());
    let before = frame(&api, hwnd);
    show("before", &before);
    let qt = QtKakao::new(Arc::clone(&api));
    let out = qt.read_messages(&title, limit, 0, "").expect("read");
    println!(
        "read: status={} total={} topReached={} scrollRestored={} uiActions={}",
        out["status"],
        out["total"],
        out["coverage"]["topReached"],
        out["coverage"]["scrollRestored"],
        out["uiActions"]
    );
    show("right after", &frame(&api, hwnd));
    sleep(Duration::from_secs(1));
    show("+1 s", &frame(&api, hwnd));
    sleep(Duration::from_secs(2));
    show("+3 s", &frame(&api, hwnd));
}
