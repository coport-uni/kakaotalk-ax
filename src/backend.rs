//! Platform dispatch creating the native live backend for macOS or Windows.

use serde_json::Value;

use crate::ax_core::KakaoBackend;
use crate::error::Result;

#[cfg(target_os = "macos")]
pub fn create_live_backend() -> Box<dyn KakaoBackend> {
    use crate::ax_core::AxEngine;
    use crate::macos_live::MacosAxDriver;
    Box::new(AxEngine::new(MacosAxDriver::new()))
}

/// Builds the Windows backend. Which KakaoTalk runs is decided on every call, because an MCP
/// server starts once (for example with Claude Desktop) and KakaoTalk may be started, quit or
/// updated while it runs: the Qt6 build (`KakaoTalkUI.exe`) gets the UI Automation backend,
/// anything else the classic Win32 backend.
#[cfg(target_os = "windows")]
pub fn create_live_backend() -> Box<dyn KakaoBackend> {
    use std::sync::Arc;

    use crate::qt_engine::QtKakao;
    use crate::uia_api::qt_processes;
    use crate::uia_live::UiaLive;
    use crate::win32_clipboard::Clipboard;
    use crate::win32_engine::WindowsAx;
    use crate::win32_live::{LiveClipboardSys, Win32Live};
    use crate::win32_ocr::WinRtOcr;

    let api = Arc::new(Win32Live::new());
    let clipboard = Arc::new(Clipboard::new(Arc::clone(&api), LiveClipboardSys));
    let ocr = Arc::new(WinRtOcr::new());
    let classic = Box::new(WindowsAx::new(Arc::clone(&api), clipboard, ocr));
    let qt = Box::new(QtKakao::new(Arc::new(UiaLive::new(Arc::clone(&api)))));
    let probe = Arc::clone(&api);
    Box::new(SwitchBackend::new(
        Box::new(move || !qt_processes(&*probe).is_empty()),
        classic,
        qt,
    ))
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn create_live_backend() -> Box<dyn KakaoBackend> {
    use serde_json::Value;
    use crate::error::{KaxError, Result};

    struct UnsupportedBackend;
    impl KakaoBackend for UnsupportedBackend {
        fn build(&self, _kind: &str) -> Result<Value> {
            Err(KaxError::validation("macOS or Windows is required"))
        }
        fn windows(&self) -> Result<Value> {
            Err(KaxError::validation("macOS or Windows is required"))
        }
        fn rooms(&self, _query: &str, _scroll: bool, _limit: i64, _folder: Option<&str>) -> Result<Value> {
            Err(KaxError::validation("macOS or Windows is required"))
        }
        fn folders(&self) -> Result<Value> {
            Err(KaxError::validation("macOS or Windows is required"))
        }
        fn search_rooms(&self, _query: &str) -> Result<Value> {
            Err(KaxError::validation("macOS or Windows is required"))
        }
        fn open_room(&self, _window_title: &str, _require_self: bool) -> Result<Value> {
            Err(KaxError::validation("macOS or Windows is required"))
        }
        fn close_room(&self, _window_title: &str) -> Result<Value> {
            Err(KaxError::validation("macOS or Windows is required"))
        }
        fn members(&self, _window_title: &str, _limit: i64) -> Result<Value> {
            Err(KaxError::validation("macOS or Windows is required"))
        }
        fn read_messages(&self, _window_title: &str, _limit: i64, _offset: i64, _snapshot_id: &str) -> Result<Value> {
            Err(KaxError::validation("macOS or Windows is required"))
        }
        fn read_attachment(&self, _window_title: &str, _row_index: i64, _snapshot_id: &str, _output_path: Option<&str>, _ocr: bool) -> Result<Value> {
            Err(KaxError::validation("macOS or Windows is required"))
        }
        fn read_many(&self, _window_titles: &[String], _limit: i64, _open_if_needed: bool, _close_after: bool, _max_workers: i64) -> Result<Value> {
            Err(KaxError::validation("macOS or Windows is required"))
        }
        fn load_more(&self, _window_title: &str, _pages: i64) -> Result<Value> {
            Err(KaxError::validation("macOS or Windows is required"))
        }
        fn search_messages(&self, _window_title: &str, _query: &str, _limit: i64, _load_pages: i64, _case_sensitive: bool, _use_app_search: bool, _max_steps: i64, _context_rows: i64) -> Result<Value> {
            Err(KaxError::validation("macOS or Windows is required"))
        }
        fn close_search(&self, _window_title: &str) -> Result<Value> {
            Err(KaxError::validation("macOS or Windows is required"))
        }
        fn send_message(&self, _window_title: &str, _text: &str, _operation_id: &str, _wait_seconds: f64, _require_self: bool) -> Result<Value> {
            Err(KaxError::validation("macOS or Windows is required"))
        }
        fn send_result(&self, _operation_id: &str, _wait_seconds: f64) -> Result<Value> {
            Err(KaxError::validation("macOS or Windows is required"))
        }
    }
    Box::new(UnsupportedBackend)
}

/// A [`KakaoBackend`] that forwards each call to one of two backends, chosen by `use_alt` at
/// the time of the call. On Windows it picks the Qt6 backend while `KakaoTalkUI.exe` runs and
/// the classic backend otherwise.
pub struct SwitchBackend {
    use_alt: Box<dyn Fn() -> bool + Send + Sync>,
    primary: Box<dyn KakaoBackend>,
    alt: Box<dyn KakaoBackend>,
}

impl SwitchBackend {
    /// Creates a switch that calls `alt` when `use_alt` returns `true`, `primary` otherwise.
    pub fn new(
        use_alt: Box<dyn Fn() -> bool + Send + Sync>,
        primary: Box<dyn KakaoBackend>,
        alt: Box<dyn KakaoBackend>,
    ) -> Self {
        Self {
            use_alt,
            primary,
            alt,
        }
    }

    fn pick(&self) -> &dyn KakaoBackend {
        if (self.use_alt)() {
            &*self.alt
        } else {
            &*self.primary
        }
    }
}

impl KakaoBackend for SwitchBackend {
    fn build(&self, kind: &str) -> Result<Value> {
        self.pick().build(kind)
    }
    fn windows(&self) -> Result<Value> {
        self.pick().windows()
    }
    fn rooms(&self, query: &str, scroll: bool, limit: i64, folder: Option<&str>) -> Result<Value> {
        self.pick().rooms(query, scroll, limit, folder)
    }
    fn folders(&self) -> Result<Value> {
        self.pick().folders()
    }
    fn search_rooms(&self, query: &str) -> Result<Value> {
        self.pick().search_rooms(query)
    }
    fn open_room(&self, window_title: &str, require_self: bool) -> Result<Value> {
        self.pick().open_room(window_title, require_self)
    }
    fn open_friend_chat(&self, friend_name: &str) -> Result<Value> {
        self.pick().open_friend_chat(friend_name)
    }
    fn friends(&self, query: &str, limit: i64) -> Result<Value> {
        self.pick().friends(query, limit)
    }
    fn friend_avatar(&self, friend_name: &str, output_path: Option<&str>) -> Result<Value> {
        self.pick().friend_avatar(friend_name, output_path)
    }
    fn close_room(&self, window_title: &str) -> Result<Value> {
        self.pick().close_room(window_title)
    }
    fn close_room_with(&self, window_title: &str, dismiss_modal: Option<&str>) -> Result<Value> {
        self.pick().close_room_with(window_title, dismiss_modal)
    }
    fn members(&self, window_title: &str, limit: i64) -> Result<Value> {
        self.pick().members(window_title, limit)
    }
    fn read_messages(
        &self,
        window_title: &str,
        limit: i64,
        offset: i64,
        snapshot_id: &str,
    ) -> Result<Value> {
        self.pick()
            .read_messages(window_title, limit, offset, snapshot_id)
    }
    fn read_messages_from_oldest(
        &self,
        window_title: &str,
        limit: i64,
        offset: i64,
        snapshot_id: &str,
    ) -> Result<Value> {
        self.pick()
            .read_messages_from_oldest(window_title, limit, offset, snapshot_id)
    }
    fn read_attachment(
        &self,
        window_title: &str,
        row_index: i64,
        snapshot_id: &str,
        output_path: Option<&str>,
        ocr: bool,
    ) -> Result<Value> {
        self.pick()
            .read_attachment(window_title, row_index, snapshot_id, output_path, ocr)
    }
    fn read_many(
        &self,
        window_titles: &[String],
        limit: i64,
        open_if_needed: bool,
        close_after: bool,
        max_workers: i64,
    ) -> Result<Value> {
        self.pick().read_many(
            window_titles,
            limit,
            open_if_needed,
            close_after,
            max_workers,
        )
    }
    fn load_more(&self, window_title: &str, pages: i64) -> Result<Value> {
        self.pick().load_more(window_title, pages)
    }
    fn load_more_with(
        &self,
        window_title: &str,
        pages: i64,
        read_after: bool,
        until_date: Option<&str>,
    ) -> Result<Value> {
        self.pick()
            .load_more_with(window_title, pages, read_after, until_date)
    }
    fn search_messages(
        &self,
        window_title: &str,
        query: &str,
        limit: i64,
        load_pages: i64,
        case_sensitive: bool,
        use_app_search: bool,
        max_steps: i64,
        context_rows: i64,
    ) -> Result<Value> {
        self.pick().search_messages(
            window_title,
            query,
            limit,
            load_pages,
            case_sensitive,
            use_app_search,
            max_steps,
            context_rows,
        )
    }
    fn close_search(&self, window_title: &str) -> Result<Value> {
        self.pick().close_search(window_title)
    }
    fn send_message(
        &self,
        window_title: &str,
        text: &str,
        operation_id: &str,
        wait_seconds: f64,
        require_self: bool,
    ) -> Result<Value> {
        self.pick()
            .send_message(window_title, text, operation_id, wait_seconds, require_self)
    }
    fn send_result(&self, operation_id: &str, wait_seconds: f64) -> Result<Value> {
        self.pick().send_result(operation_id, wait_seconds)
    }
}
