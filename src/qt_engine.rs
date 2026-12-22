//! Windows backend for the Qt6 KakaoTalk build (`KakaoTalkUI.exe`, 26.x), implementing the
//! [`KakaoBackend`] tools over UI Automation ([`UiaApi`]).
//!
//! The port follows the phases of issue #12. Served so far: `build`, `windows` (`kax status`,
//! `kax ax-windows`), `rooms`, `open_room` and `close_room` (`qt_room_ops`). Every other tool
//! answers `blocked` with `qt_build_unsupported` until it is ported, so that no call falls
//! back to the classic backend, which cannot see this build. Arguments are validated first, with the limits of
//! the classic backend (`win32_engine`), so that a bad call fails the same way on both.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use serde_json::{json, Map, Value};

use crate::ax_core::{KakaoBackend, SendDriver, SendEngine};
use crate::error::{KaxError, Result};
use crate::macos_ax_logic::{MAX_MEMBER_LIMIT, MAX_ROOM_SCROLL_LIMIT};
use crate::state::{default_send_state_root, default_ui_root, ui_session};
use crate::uia_api::{
    UiaApi, UiaNode, WindowState, CHAT_WINDOW_CLASS, MAIN_WINDOW_CLASS, SIDE_TAB_CLASS,
};
use crate::validation::{
    validate_integer, validate_output_path, validate_query_text, validate_snapshot_id_win32,
    validate_title, validate_win_text,
};

/// `source` of every response from this backend.
pub const UIA_SOURCE: &str = "windows_uia";

/// Reason code of the tools this backend does not serve yet.
pub const QT_UNSUPPORTED_REASON: &str = "qt_build_unsupported";

/// Argument limits of the classic backend (`win32_engine`), kept identical so that a call is
/// accepted or rejected the same way whichever KakaoTalk build runs.
const MAX_READ_LIMIT: i64 = 500;
const MAX_READ_OFFSET: i64 = 1000;
const MAX_ROW_INDEX: i64 = 1_000_000;
const MAX_READ_MANY_TITLES: usize = 20;
const MAX_READ_MANY_WORKERS: i64 = 4;
const MAX_LOAD_PAGES: i64 = 10;
const MAX_SEARCH_STEPS: i64 = 50;
const MAX_CONTEXT_ROWS: i64 = 10;

/// Levels below the main window at which the side tabs sit: window, `StackView` pane,
/// `메인` tab, then the `TabMenuButton` items (survey §2).
const SIDE_TABS_DEPTH: usize = 3;

/// The running Qt6 KakaoTalk: its process, its main window and its other top-level elements.
#[derive(Debug, Clone)]
pub struct QtApp {
    pub pid: u32,
    pub created: u64,
    /// The main window, without children.
    pub main: UiaNode,
    /// Every other top-level element of the process, without children.
    pub others: Vec<UiaNode>,
}

impl QtApp {
    /// The open chat windows: top-level `NormalChatWindow` elements with a title.
    pub fn chats(&self) -> Vec<&UiaNode> {
        self.others
            .iter()
            .filter(|w| w.qml_class() == CHAT_WINDOW_CLASS && !w.name.is_empty())
            .collect()
    }
}

/// Reason recorded for a send whose outcome could not be confirmed; the same code as the
/// classic Windows backend, so a journal record reads the same whichever build wrote it.
const UNKNOWN_REASON: &str = "windows_confirmation_not_established";

/// [`KakaoBackend`] for the Qt6 build.
pub struct QtKakao<U: UiaApi> {
    pub api: Arc<U>,
    /// Root of the UI session lock shared with the other backends.
    pub ui_root: PathBuf,
    /// Root of the send journal shared with the other backends.
    pub state_root: PathBuf,
}

/// A response of this backend: `status`, `source`, `databaseCalls` and the `extra` fields.
pub(crate) fn response(status: &str, extra: Map<String, Value>) -> Value {
    let mut out = Map::new();
    out.insert("status".to_string(), json!(status));
    out.insert("source".to_string(), json!(UIA_SOURCE));
    out.insert("databaseCalls".to_string(), json!(0));
    out.extend(extra);
    Value::Object(out)
}

fn blocked_value(reason: &str) -> Value {
    let mut m = Map::new();
    m.insert("reason".to_string(), json!(reason));
    response("blocked", m)
}

fn unsupported_value() -> Value {
    let mut m = Map::new();
    m.insert("reason".to_string(), json!(QT_UNSUPPORTED_REASON));
    response("blocked", m)
}

fn unsupported() -> Result<Value> {
    Ok(unsupported_value())
}

/// [`SendDriver`] for the Qt6 build. The send journal (deduplication, conflicting reuse of an
/// `operation_id`, `send_result` lookups) works as on the other backends; every step that would
/// touch the app answers `qt_build_unsupported` until sending is ported, so nothing is typed
/// or sent and no new journal record is written.
struct QtSendAdapter<'a, U: UiaApi> {
    qt: &'a QtKakao<U>,
}

impl<U: UiaApi> SendDriver for QtSendAdapter<'_, U> {
    fn source(&self) -> &'static str {
        UIA_SOURCE
    }

    fn confirmation_source(&self) -> &'static str {
        UIA_SOURCE
    }

    fn unknown_reason(&self) -> &'static str {
        UNKNOWN_REASON
    }

    fn ui_root(&self) -> &Path {
        &self.qt.ui_root
    }

    fn state_root(&self) -> &Path {
        &self.qt.state_root
    }

    fn prepare(
        &self,
        _window_title: &str,
        _require_self: bool,
    ) -> Result<(Value, Map<String, Value>)> {
        Ok((unsupported_value(), Map::new()))
    }

    fn dispatch(&self, _record: &Map<String, Value>, _text: &str) -> Result<Value> {
        unsupported()
    }

    fn read_for_confirmation(&self, _record: &Map<String, Value>) -> Result<Value> {
        unsupported()
    }

    fn inspect_for_confirmation(&self, _record: &Map<String, Value>) -> Result<Value> {
        unsupported()
    }
}

impl<U: UiaApi> QtKakao<U> {
    /// Creates the backend over a UIA client, with the default UI lock and journal roots.
    pub fn new(api: Arc<U>) -> Self {
        Self::with_roots(api, default_ui_root(), default_send_state_root())
    }

    /// Creates the backend with explicit UI lock and send journal roots (tests).
    pub fn with_roots(api: Arc<U>, ui_root: PathBuf, state_root: PathBuf) -> Self {
        Self {
            api,
            ui_root,
            state_root,
        }
    }

    /// Finds the one running Qt6 KakaoTalk and its main window.
    ///
    /// # Errors
    ///
    /// `app_not_running` when no `KakaoTalkUI.exe` runs, `main_window_not_visible` when it
    /// runs without a main window (for example closed to the tray), `app_window_ambiguous`
    /// when more than one main window is found.
    pub fn app(&self) -> Result<QtApp> {
        let processes = self.api.qt_processes();
        if processes.is_empty() {
            return Err(KaxError::blocked("app_not_running"));
        }
        let mut apps = Vec::new();
        for (pid, created) in processes {
            let (mains, others): (Vec<UiaNode>, Vec<UiaNode>) = self
                .api
                .top_level(pid)?
                .into_iter()
                .partition(|w| w.qml_class() == MAIN_WINDOW_CLASS);
            for main in mains {
                apps.push(QtApp {
                    pid,
                    created,
                    main,
                    others: others.clone(),
                });
            }
        }
        match apps.len() {
            0 => Err(KaxError::blocked("main_window_not_visible")),
            1 => Ok(apps.remove(0)),
            _ => Err(KaxError::blocked("app_window_ambiguous")),
        }
    }

    /// Checks that the app is ready for a tool call: logged in and without a modal window.
    ///
    /// # Errors
    ///
    /// `not_logged_in` when the main window has no side tabs, `modal_dialog_present` when a
    /// window is disabled or the process has a top-level element that is neither the main
    /// window nor a chat window.
    pub fn check_ready(&self, app: &QtApp) -> Result<()> {
        let main = self.api.tree(app.main.hwnd, SIDE_TABS_DEPTH)?;
        if !main.contains_class(SIDE_TAB_CLASS) {
            return Err(KaxError::blocked("not_logged_in"));
        }
        let unexpected = app
            .others
            .iter()
            .any(|w| w.qml_class() != CHAT_WINDOW_CLASS || !w.enabled);
        if !app.main.enabled || unexpected {
            return Err(KaxError::blocked("modal_dialog_present"));
        }
        Ok(())
    }

    /// Runs a tool that works the app's UI: holds the UI session lock shared with the other
    /// backends and turns a blocked stop into a `blocked` response, as the classic backend's
    /// `run_desktop` does.
    fn run_ui(&self, f: impl FnOnce() -> Result<Value>) -> Result<Value> {
        let _ui = ui_session(&self.ui_root)?;
        match f() {
            Err(KaxError::Blocked(reason)) => Ok(blocked_value(&reason)),
            other => other,
        }
    }

    fn windows_inner(&self) -> Result<Value> {
        let app = self.app()?;
        let reason = match self.check_ready(&app) {
            Ok(()) => None,
            Err(KaxError::Blocked(r)) => Some(r),
            Err(e) => return Err(e),
        };
        let chats = app.chats();
        let mut items = Vec::new();
        for chat in &chats {
            let same_title = chats.iter().filter(|c| c.name == chat.name).count();
            let minimized = self.api.window_state(chat.hwnd)? == WindowState::Minimized;
            let mut obj = Map::new();
            obj.insert("windowTitle".to_string(), json!(chat.name));
            obj.insert("minimized".to_string(), json!(minimized));
            obj.insert(
                "readable".to_string(),
                json!(reason.is_none() && same_title == 1 && chat.enabled),
            );
            if let Some(r) = &reason {
                obj.insert("reason".to_string(), json!(r));
            }
            items.push(Value::Object(obj));
        }
        let mut m = Map::new();
        m.insert("processId".to_string(), json!(app.pid));
        m.insert("items".to_string(), Value::Array(items));
        Ok(response("ok", m))
    }
}

impl<U: UiaApi> KakaoBackend for QtKakao<U> {
    fn build(&self, kind: &str) -> Result<Value> {
        if !matches!(kind, "send" | "read" | "control") {
            return Err(KaxError::validation("Unknown native bridge kind"));
        }
        let started = Instant::now();
        match self.app() {
            Ok(_) => {
                let elapsed = (started.elapsed().as_secs_f64() * 1000.0 * 10.0).round() / 10.0;
                Ok(json!({
                    "status": "built",
                    "kind": kind,
                    "elapsedMs": elapsed,
                }))
            }
            Err(KaxError::Blocked(r)) => Err(KaxError::validation(r)),
            Err(e) => Err(e),
        }
    }

    fn windows(&self) -> Result<Value> {
        match self.windows_inner() {
            Err(KaxError::Blocked(r)) => {
                let mut m = Map::new();
                m.insert("reason".to_string(), json!(r));
                m.insert("items".to_string(), json!([]));
                Ok(response("blocked", m))
            }
            other => other,
        }
    }

    fn rooms(&self, query: &str, scroll: bool, limit: i64, folder: Option<&str>) -> Result<Value> {
        validate_win_text(validate_query_text(query, true)?)?;
        validate_integer(limit, "limit", 1, MAX_ROOM_SCROLL_LIMIT)?;
        // Not on Windows, as in the classic backend (ax-api §2).
        if folder.is_some() {
            return Ok(blocked_value("folder_unsupported"));
        }
        if scroll {
            return Ok(blocked_value("room_list_scroll_unsupported"));
        }
        self.run_ui(|| self.rooms_inner(query))
    }

    fn folders(&self) -> Result<Value> {
        // Not on Windows, as in the classic backend (ax-api §2).
        Ok(blocked_value("folder_unsupported"))
    }

    fn search_rooms(&self, query: &str) -> Result<Value> {
        validate_win_text(validate_query_text(query, true)?)?;
        unsupported()
    }

    fn open_room(&self, window_title: &str, require_self: bool) -> Result<Value> {
        validate_win_text(validate_title(window_title)?)?;
        self.run_ui(|| self.open_room_inner(window_title, require_self))
    }

    fn close_room(&self, window_title: &str) -> Result<Value> {
        validate_win_text(validate_title(window_title)?)?;
        self.run_ui(|| self.close_room_inner(window_title))
    }

    fn members(&self, window_title: &str, limit: i64) -> Result<Value> {
        validate_win_text(validate_title(window_title)?)?;
        validate_integer(limit, "limit", 1, MAX_MEMBER_LIMIT)?;
        unsupported()
    }

    fn read_messages(
        &self,
        window_title: &str,
        limit: i64,
        offset: i64,
        snapshot_id: &str,
    ) -> Result<Value> {
        validate_win_text(validate_title(window_title)?)?;
        validate_integer(limit, "limit", 1, MAX_READ_LIMIT)?;
        validate_integer(offset, "offset", 0, MAX_READ_OFFSET)?;
        validate_snapshot_id_win32(snapshot_id, offset > 0)?;
        self.run_ui(|| self.read_messages_inner(window_title, limit, offset, snapshot_id))
    }

    fn read_attachment(
        &self,
        window_title: &str,
        row_index: i64,
        snapshot_id: &str,
        output_path: Option<&str>,
        _ocr: bool,
    ) -> Result<Value> {
        validate_win_text(validate_title(window_title)?)?;
        validate_integer(row_index, "row_index", 0, MAX_ROW_INDEX)?;
        validate_snapshot_id_win32(snapshot_id, true)?;
        validate_output_path(output_path)?;
        unsupported()
    }

    fn read_many(
        &self,
        window_titles: &[String],
        limit: i64,
        _open_if_needed: bool,
        _close_after: bool,
        max_workers: i64,
    ) -> Result<Value> {
        if window_titles.is_empty() || window_titles.len() > MAX_READ_MANY_TITLES {
            return Err(KaxError::validation(
                "window_titles must contain 1..20 exact titles",
            ));
        }
        let mut seen = std::collections::HashSet::new();
        for name in window_titles {
            validate_win_text(validate_title(name)?)?;
            if !seen.insert(name.as_str()) {
                return Err(KaxError::validation(
                    "Duplicate window_titles are not allowed",
                ));
            }
        }
        validate_integer(limit, "limit", 1, MAX_READ_LIMIT)?;
        validate_integer(max_workers, "max_workers", 1, MAX_READ_MANY_WORKERS)?;
        unsupported()
    }

    fn load_more(&self, window_title: &str, pages: i64) -> Result<Value> {
        validate_win_text(validate_title(window_title)?)?;
        validate_integer(pages, "pages", 1, MAX_LOAD_PAGES)?;
        unsupported()
    }

    fn search_messages(
        &self,
        window_title: &str,
        query: &str,
        limit: i64,
        load_pages: i64,
        _case_sensitive: bool,
        _use_app_search: bool,
        max_steps: i64,
        context_rows: i64,
    ) -> Result<Value> {
        validate_win_text(validate_title(window_title)?)?;
        validate_win_text(validate_query_text(query, false)?)?;
        validate_integer(limit, "limit", 1, MAX_READ_LIMIT)?;
        validate_integer(load_pages, "load_pages", 0, MAX_LOAD_PAGES)?;
        validate_integer(max_steps, "max_steps", 1, MAX_SEARCH_STEPS)?;
        validate_integer(context_rows, "context_rows", 0, MAX_CONTEXT_ROWS)?;
        unsupported()
    }

    fn close_search(&self, window_title: &str) -> Result<Value> {
        validate_win_text(validate_title(window_title)?)?;
        unsupported()
    }

    fn send_message(
        &self,
        window_title: &str,
        text: &str,
        operation_id: &str,
        wait_seconds: f64,
        require_self: bool,
    ) -> Result<Value> {
        validate_win_text(validate_title(window_title)?)?;
        validate_win_text(text)?;
        let adapter = QtSendAdapter { qt: self };
        SendEngine::new(&adapter).send(window_title, text, operation_id, wait_seconds, require_self)
    }

    fn send_result(&self, operation_id: &str, wait_seconds: f64) -> Result<Value> {
        let adapter = QtSendAdapter { qt: self };
        SendEngine::new(&adapter).result(operation_id, wait_seconds)
    }
}
