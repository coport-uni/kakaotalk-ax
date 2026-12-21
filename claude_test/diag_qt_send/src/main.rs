//! Issue #20 diagnostic: with the self chat as the one open chat window, prints the footer
//! elements (composer, buttons) and then, by mode:
//!
//! - `probe <text>`: sets the composer to `<text>`, reads it back, clears it again. Sends
//!   nothing.
//! - `send <text>`: sets the composer to `<text>`, reads it back, invokes `전송`, then reads the
//!   composer and the newest message row again.
//!
//! Refuses to act unless the chat window's room profile is the self chat's. `\n` in `<text>`
//! stands for a line break.

use std::sync::Arc;
use std::thread::sleep;
use std::time::Duration;

use kakaotalk_ax::uia_api::{
    control_type, UiaApi, UiaNode, CHAT_WINDOW_CLASS, COMPOSER_CLASS, SELF_PROFILE_LABEL,
};
use kakaotalk_ax::uia_live::UiaLive;
use kakaotalk_ax::win32_live::Win32Live;

const SEND_BUTTON_NAME: &str = "전송";
const SEARCH_DEPTH: usize = 6;

fn dump(node: &UiaNode, depth: usize) {
    let value = node
        .value
        .as_ref()
        .map(|v| {
            format!(
                " <value {} chars {:?}>",
                v.chars().count(),
                v.contains('\n')
            )
        })
        .unwrap_or_default();
    println!(
        "{}{} {} \"{}\" enabled={}{} y={}..{} x={}..{}",
        "  ".repeat(depth),
        node.control_type,
        node.qml_class(),
        node.name,
        node.enabled,
        value,
        node.rect.top,
        node.rect.bottom,
        node.rect.left,
        node.rect.right
    );
    for c in &node.children {
        dump(c, depth + 1);
    }
}

fn composer(tree: &UiaNode) -> Option<String> {
    tree.find_all(&|n| n.qml_class() == COMPOSER_CLASS)
        .first()
        .and_then(|n| n.value.clone())
}

fn send_button(tree: &UiaNode) -> Option<bool> {
    tree.find_all(&|n| n.control_type == control_type::BUTTON && n.name == SEND_BUTTON_NAME)
        .first()
        .map(|n| n.enabled)
}

fn newest_row(tree: &UiaNode) -> Option<String> {
    tree.children
        .iter()
        .find(|n| n.qml_class() == "CommonChatItemDelegate")
        .map(|n| n.name.clone())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mode = args.get(1).map(String::as_str).unwrap_or("");
    let text = args
        .get(2)
        .map(|t| t.replace("\\n", "\n"))
        .unwrap_or_default();
    if !matches!(mode, "probe" | "send" | "dump") || (mode != "dump" && text.is_empty()) {
        eprintln!("usage: diag_qt_send dump | probe <text> | send <text>");
        std::process::exit(2);
    }
    let win32 = Arc::new(Win32Live::new());
    let api = UiaLive::new(win32);
    let (pid, _) = *api
        .qt_processes()
        .first()
        .expect("KakaoTalkUI.exe is not running");
    let chats: Vec<UiaNode> = api
        .top_level(pid)
        .expect("top level")
        .into_iter()
        .filter(|w| w.qml_class() == CHAT_WINDOW_CLASS)
        .collect();
    assert_eq!(
        chats.len(),
        1,
        "open exactly one chat window, the self chat"
    );
    let hwnd = chats[0].hwnd;
    let tree = api.tree(hwnd, SEARCH_DEPTH).expect("chat tree");
    let is_self = tree
        .children
        .iter()
        .any(|n| n.qml_class() == "TalkProfile" && n.name == SELF_PROFILE_LABEL);
    assert!(is_self, "the open chat window is not the self chat");
    println!("== footer elements");
    for c in tree
        .children
        .iter()
        .filter(|n| n.control_type != control_type::TEXT && n.qml_class() != "TalkProfile")
    {
        if !c.find_all(&|n| n.qml_class() == COMPOSER_CLASS).is_empty()
            || c.control_type == control_type::BUTTON
        {
            dump(c, 0);
        }
    }
    let before = composer(&tree);
    println!(
        "composer before: {:?}, send enabled: {:?}",
        before.as_ref().map(|v| v.chars().count()),
        send_button(&tree)
    );
    if mode == "dump" {
        return;
    }
    if before.as_deref() != Some("") {
        println!("composer is not empty: stop");
        return;
    }
    let is_composer = |n: &UiaNode| n.qml_class() == COMPOSER_CLASS;
    let set = api.set_value(hwnd, SEARCH_DEPTH, &is_composer, &text);
    println!("set_value: {set:?}");
    sleep(Duration::from_millis(300));
    let tree = api.tree(hwnd, SEARCH_DEPTH).expect("chat tree");
    let after_set = composer(&tree);
    println!(
        "composer after set: exact={} chars={:?}, send enabled: {:?}",
        after_set.as_deref() == Some(text.as_str()),
        after_set.as_ref().map(|v| v.chars().count()),
        send_button(&tree)
    );
    if mode == "probe" {
        let clear = api.set_value(hwnd, SEARCH_DEPTH, &is_composer, "");
        sleep(Duration::from_millis(300));
        let tree = api.tree(hwnd, SEARCH_DEPTH).expect("chat tree");
        println!(
            "clear: {clear:?}, composer after clear: {:?}, send enabled: {:?}",
            composer(&tree),
            send_button(&tree)
        );
        return;
    }
    let newest_before = newest_row(&tree);
    let is_send =
        |n: &UiaNode| n.control_type == control_type::BUTTON && n.name == SEND_BUTTON_NAME;
    let invoked = api.invoke(hwnd, SEARCH_DEPTH, &is_send);
    println!("invoke 전송: {invoked:?}");
    for wait in [300u64, 700, 1500] {
        sleep(Duration::from_millis(wait));
        let tree = api.tree(hwnd, SEARCH_DEPTH).expect("chat tree");
        let newest = newest_row(&tree);
        println!(
            "+{wait} ms: composer={:?} newest row changed={} newest starts with text={}",
            composer(&tree).map(|v| v.chars().count()),
            newest != newest_before,
            newest
                .as_deref()
                .map(|n| n.starts_with(text.as_str()))
                .unwrap_or(false)
        );
    }
}
