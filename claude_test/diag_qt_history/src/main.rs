//! Issue #12 diagnostic: with one chat window open (the self chat, or another room the operator
//! allows reading), scrolls its message list up in steps and prints the direct children of the
//! chat window with message text masked, then scrolls the same number of notches back down.
//! Sends only wheel messages to that chat window.

use std::sync::Arc;
use std::thread::sleep;
use std::time::Duration;

use kakaotalk_ax::uia_api::{UiaApi, UiaNode};
use kakaotalk_ax::uia_live::UiaLive;
use kakaotalk_ax::win32_live::Win32Live;
use regex::Regex;

fn shape(s: &str, keep: &Regex) -> String {
    if keep.is_match(s) {
        return s.to_string();
    }
    s.chars()
        .map(|c| match c {
            '\u{AC00}'..='\u{D7A3}' => 'H',
            c if c.is_alphabetic() => 'L',
            c if c.is_ascii_digit() => '9',
            c => c,
        })
        .collect()
}

fn mask(name: &str, bodies: &[String], keep: &Regex) -> String {
    let mut n = name.to_string();
    for b in bodies {
        if !b.is_empty() {
            n = n.replace(b.as_str(), "<BODY>");
        }
    }
    n.split(", ")
        .map(|p| shape(p, keep))
        .collect::<Vec<_>>()
        .join(", ")
}

fn dump(node: &UiaNode, depth: usize, bodies: &[String], keep: &Regex) {
    let value = node
        .value
        .as_ref()
        .map(|v| format!(" <value {} chars>", v.chars().count()))
        .unwrap_or_default();
    println!(
        "{}{} {} \"{}\"{} y={}..{} x={}..{}",
        "  ".repeat(depth),
        node.control_type,
        node.qml_class(),
        mask(&node.name, bodies, keep),
        value,
        node.rect.top,
        node.rect.bottom,
        node.rect.left,
        node.rect.right
    );
    for c in &node.children {
        dump(c, depth + 1, bodies, keep);
    }
}

fn main() {
    let keep = Regex::new(
        r"^((오전|오후) \d{1,2}:\d{2}|\d{4}년 \d{1,2}월 \d{1,2}일.*|Kakao Tools|사진|묶어보내기 \d+장|나와의 채팅.*)$",
    )
    .unwrap();
    let steps: usize = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(4);
    let notches: i32 = std::env::args()
        .nth(2)
        .and_then(|a| a.parse().ok())
        .unwrap_or(3);
    let win32 = Arc::new(Win32Live::new());
    let uia = UiaLive::new(Arc::clone(&win32));
    let (pid, _) = uia.qt_processes()[0];
    let chat = uia
        .top_level(pid)
        .unwrap()
        .into_iter()
        .find(|w| w.qml_class() == "NormalChatWindow")
        .expect("open one chat window first");
    let tree = uia.tree(chat.hwnd, 4).unwrap();
    assert!(tree.contains_class("TalkProfile"));
    let footer = tree
        .children
        .iter()
        .find(|c| c.qml_class() == "ChatViewFooterNormal")
        .unwrap();
    let (x, _) = tree.rect.center();
    let y = (tree.rect.top + footer.rect.top) / 2;
    println!(
        "chat rect {:?} wheel point {x},{y} window_at matches {}",
        tree.rect,
        uia.window_at(x, y) == chat.hwnd
    );
    let mut scrolled = 0;
    for step in 0..=steps {
        if step > 0 {
            uia.post_wheel(chat.hwnd, x, y, notches).unwrap();
            scrolled += notches;
            sleep(Duration::from_millis(500));
        }
        let tree = uia.tree(chat.hwnd, 4).unwrap();
        let bodies: Vec<String> = {
            let mut b: Vec<String> = tree
                .find_all(&|n| n.value.is_some())
                .into_iter()
                .filter_map(|n| n.value.clone())
                .collect();
            b.push(tree.name.clone());
            b.sort_by_key(|s| std::cmp::Reverse(s.len()));
            b
        };
        println!(
            "=== step {step} scrolled up {scrolled} notches, {} children",
            tree.children.len()
        );
        for c in &tree.children {
            let cls = c.qml_class();
            if matches!(
                cls,
                "ControlButton" | "IconButton" | "ChatViewFooterNormal" | "TalkProfile"
            ) {
                continue;
            }
            dump(c, 1, &bodies, &keep);
        }
    }
    uia.post_wheel(chat.hwnd, x, y, -scrolled).unwrap();
    sleep(Duration::from_millis(800));
    println!("scrolled back down {scrolled} notches");
}
