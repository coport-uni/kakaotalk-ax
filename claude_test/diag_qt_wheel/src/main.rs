//! Issue #12 diagnostic: posts one wheel notch down and one up to the Qt6 main window in
//! three ways and prints how far the self chat row moved after each. Needs the main window
//! restored and the self row inside the room list. Sends only wheel messages, net zero.

use std::sync::Arc;
use std::time::{Duration, Instant};

use kakaotalk_ax::qt_rooms::{all_rows, room_list};
use kakaotalk_ax::uia_api::UiaApi;
use kakaotalk_ax::uia_live::UiaLive;
use kakaotalk_ax::win32_api::Win32Api;
use kakaotalk_ax::win32_live::Win32Live;

const WM_MOUSEWHEEL: u32 = 0x020A;

fn packed(x: i32, y: i32) -> isize {
    (((y as u16 as u32) << 16) | (x as u16 as u32)) as i32 as isize
}

fn self_y(uia: &UiaLive, main: usize) -> Option<i32> {
    let tree = uia.tree(main, 3).ok()?;
    let list = room_list(&tree)?;
    all_rows(list)
        .into_iter()
        .find(|r| r.is_self)
        .map(|r| r.rect.top)
}

fn watch(uia: &UiaLive, main: usize, label: &str) {
    let start = self_y(uia, main);
    let t0 = Instant::now();
    let mut last = start;
    let mut moves = Vec::new();
    while t0.elapsed() < Duration::from_millis(1200) {
        let now = self_y(uia, main);
        if now != last {
            moves.push(format!("{}ms:{:?}", t0.elapsed().as_millis(), now));
            last = now;
        }
    }
    println!("{label}: start {start:?} -> {last:?} moves {moves:?}");
}

fn main() {
    let win32 = Arc::new(Win32Live::new());
    let uia = UiaLive::new(Arc::clone(&win32));
    let (pid, _) = uia.qt_processes()[0];
    let main = uia
        .top_level(pid)
        .unwrap()
        .into_iter()
        .find(|w| w.qml_class() == "MainWindow")
        .unwrap()
        .hwnd;
    let tree = uia.tree(main, 3).unwrap();
    let (x, y) = room_list(&tree).unwrap().rect.center();
    println!(
        "main {main:#x} list centre {x},{y} window_at {:#x}",
        uia.window_at(x, y)
    );

    uia.post_wheel(main, x, y, -1).unwrap();
    watch(&uia, main, "A post_wheel(-1)");
    uia.post_wheel(main, x, y, 1).unwrap();
    watch(&uia, main, "A post_wheel(+1)");

    let down = ((-120i32 as u16) as usize) << 16;
    let up = (120usize) << 16;
    win32.post(main, WM_MOUSEWHEEL, down, packed(x, y)).unwrap();
    watch(&uia, main, "B raw post down");
    win32.post(main, WM_MOUSEWHEEL, up, packed(x, y)).unwrap();
    watch(&uia, main, "B raw post up");

    {
        let _dpi = win32.dpi_aware();
        win32.post(main, WM_MOUSEWHEEL, down, packed(x, y)).unwrap();
    }
    watch(&uia, main, "C raw post down, DPI aware thread");
    {
        let _dpi = win32.dpi_aware();
        win32.post(main, WM_MOUSEWHEEL, up, packed(x, y)).unwrap();
    }
    watch(&uia, main, "C raw post up, DPI aware thread");
}
