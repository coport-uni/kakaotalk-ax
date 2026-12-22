//! Room list and chat window operations of the Qt6 backend: `rooms`, `open_room` and
//! `close_room`.
//!
//! Opening a room needs a double-click on its row and, for a row outside the viewport, wheel
//! steps over the list (survey §2). Both are posted to the main window as mouse messages, the
//! way the classic backend clicks, so the cursor does not move and the foreground window does
//! not change. The user's own input is still checked before every posted message, so that a
//! call never runs into what the user is doing.
//!
//! Qt applies a posted wheel message to the window it finds under the message's point, not
//! to the window it was posted to, so a notch is posted only while the main window is on top
//! at that point. Every notch must also be seen to move the row before the next one: in a
//! live run, notches posted with a point Windows had rescaled did nothing at first and moved
//! the list later, far past the row.

use std::collections::HashSet;

use serde_json::{json, Map, Value};

use crate::error::{KaxError, Result};
use crate::qt_engine::{response, QtApp, QtKakao};
use crate::qt_rooms::{all_rows, room_list, visible_rows, QtRoomRow};
use crate::uia_api::{
    control_type, UiaApi, UiaNode, UiaRect, WindowState, COMPOSER_CLASS, SELF_PROFILE_LABEL,
};
use crate::win32_api::until;
use crate::win32_engine::is_self_alias;

/// Levels below the main window at which the room rows sit: window, `StackView` pane, room
/// list, rows (survey §2).
pub(crate) const ROOM_ROWS_DEPTH: usize = 3;
/// Levels below a chat window at which its room profile button sits (a direct child).
const PROFILE_BUTTON_DEPTH: usize = 1;
/// Levels below a chat window at which the composer sits: window, footer pane, `ChatInput`
/// group, composer (survey §3).
const COMPOSER_DEPTH: usize = 3;
/// Quiet time required before posting input, as in the classic backend's `open_room`.
pub(crate) const INPUT_IDLE_MS: u32 = 400;
/// Upper bound on wheel notches used to bring one row into view. A row is 140 px high and a
/// notch moves the list 120 px (measured on the survey host), so the rows Qt keeps cached
/// around the viewport are reached well within this.
const MAX_SCROLL_NOTCHES: i32 = 40;
/// Pause after a wheel notch before the rows are read again. Qt animates each notch: in
/// the live diagnostic the row moved for 190 ms after the notch was posted, so this waits
/// well past the end of the animation.
pub(crate) const SCROLL_SETTLE_SECS: f64 = 0.35;
/// How long to wait for the chat window after the double-click, as in the classic backend.
const OPEN_WAIT_SECS: f64 = 1.5;
/// How long to wait for a closed chat window to disappear (classic backend: 0.7 s; UIA
/// reports the change later than Win32 does).
const CLOSE_WAIT_SECS: f64 = 1.5;
/// Poll interval of the waits above, as in the classic backend.
const POLL_SECS: f64 = 0.025;

/// Fails with `user_input_active` once the user has typed or moved the mouse after `stamp`.
pub(crate) fn check_no_input<U: UiaApi>(api: &U, stamp: u32) -> Result<()> {
    if api.last_input()? != stamp {
        return Err(KaxError::blocked("user_input_active"));
    }
    Ok(())
}

impl<U: UiaApi> QtKakao<U> {
    /// The main window's tree down to the room rows, after checking that the main window is
    /// not minimized (its rectangles are stale then, survey §2).
    fn main_rows_tree(&self, app: &QtApp) -> Result<UiaNode> {
        if self.api.window_state(app.main.hwnd)? == WindowState::Minimized {
            return Err(KaxError::blocked("main_window_not_visible"));
        }
        self.api.tree(app.main.hwnd, ROOM_ROWS_DEPTH)
    }

    /// The room rows currently visible in the room list.
    ///
    /// # Errors
    ///
    /// `main_window_not_visible` while the main window is minimized, `room_list_not_visible`
    /// when another tab than `채팅` is shown.
    pub(crate) fn visible_room_rows(&self, app: &QtApp) -> Result<Vec<QtRoomRow>> {
        let tree = self.main_rows_tree(app)?;
        let list = room_list(&tree).ok_or_else(|| KaxError::blocked("room_list_not_visible"))?;
        Ok(visible_rows(list))
    }

    /// `rooms` without its argument checks: the visible room rows whose title contains
    /// `query`, compared case-insensitively.
    pub(crate) fn rooms_inner(&self, query: &str) -> Result<Value> {
        let app = self.app()?;
        self.check_ready(&app)?;
        let rows = self.visible_room_rows(&app)?;
        let needle = caseless::default_case_fold_str(query);
        let items: Vec<Value> = rows
            .iter()
            .filter(|r| caseless::default_case_fold_str(&r.title).contains(&needle))
            .enumerate()
            .map(|(i, r)| r.to_public_json(i))
            .collect();
        let mut m = Map::new();
        m.insert("textExact".to_string(), json!(true));
        let search = self.search_state(&app)?;
        m.insert("query".to_string(), json!(query));
        m.insert("searchQuery".to_string(), json!(search.query));
        m.insert("searchOpen".to_string(), json!(search.open));
        m.insert("scope".to_string(), json!("currently_visible_room_list"));
        m.insert("total".to_string(), json!(items.len()));
        m.insert("totalExposed".to_string(), json!(rows.len()));
        m.insert("reportedRowCount".to_string(), Value::Null);
        m.insert("items".to_string(), Value::Array(items));
        Ok(response("ok", m))
    }

    /// The one open chat window titled exactly `title`, or `None`.
    ///
    /// # Errors
    ///
    /// `target_room_window_ambiguous` when more than one window has that title.
    pub(crate) fn exact_chat(&self, app: &QtApp, title: &str) -> Result<Option<UiaNode>> {
        let matches: Vec<&UiaNode> = app
            .chats()
            .into_iter()
            .filter(|c| c.name == title)
            .collect();
        match matches.len() {
            0 => Ok(None),
            1 => Ok(Some(matches[0].clone())),
            _ => Err(KaxError::blocked("target_room_window_ambiguous")),
        }
    }

    /// Returns whether the chat window `hwnd` is the self chat: its room profile button reads
    /// `나와의 채팅, 채팅방 프로필`.
    pub(crate) fn is_self_window(&self, hwnd: usize) -> Result<bool> {
        let tree = self.api.tree(hwnd, PROFILE_BUTTON_DEPTH)?;
        Ok(tree
            .children
            .iter()
            .any(|c| c.control_type == control_type::BUTTON && c.name == SELF_PROFILE_LABEL))
    }

    /// Finds the one row for which `wanted` holds and scrolls the list until the row is fully
    /// inside the viewport. `scrolled` accumulates the notches posted (positive: up).
    fn row_in_view(
        &self,
        app: &QtApp,
        wanted: &dyn Fn(&QtRoomRow) -> bool,
        stamp: u32,
        scrolled: &mut i32,
    ) -> Result<QtRoomRow> {
        let mut posted: Option<(i32, UiaRect)> = None;
        loop {
            let tree = self.main_rows_tree(app)?;
            let list =
                room_list(&tree).ok_or_else(|| KaxError::blocked("room_list_not_visible"))?;
            let matches: Vec<QtRoomRow> =
                all_rows(list).into_iter().filter(|r| wanted(r)).collect();
            let row = match matches.len() {
                0 => return Err(KaxError::blocked("room_not_in_exposed_list")),
                1 => matches.into_iter().next().unwrap(),
                _ => return Err(KaxError::blocked("target_room_ambiguous")),
            };
            if let Some((notch, before)) = posted.take() {
                if row.rect == before {
                    return Err(KaxError::blocked("room_list_scroll_not_observed"));
                }
                *scrolled += notch;
            }
            if list.rect.contains(&row.rect) {
                return Ok(row);
            }
            if scrolled.abs() >= MAX_SCROLL_NOTCHES {
                return Err(KaxError::blocked("room_not_in_exposed_list"));
            }
            let notch = if row.rect.top < list.rect.top { 1 } else { -1 };
            check_no_input(&*self.api, stamp)?;
            let (x, y) = list.rect.center();
            if self.api.window_at(x, y) != app.main.hwnd {
                return Err(KaxError::blocked("room_list_obscured"));
            }
            self.api.post_wheel(app.main.hwnd, x, y, notch)?;
            posted = Some((notch, row.rect));
            self.api.pause(SCROLL_SETTLE_SECS);
        }
    }

    /// `open_room` without its argument checks.
    pub(crate) fn open_room_inner(&self, window_title: &str, require_self: bool) -> Result<Value> {
        let app = self.app()?;
        self.check_ready(&app)?;
        let by_alias = require_self && is_self_alias(window_title);
        if by_alias {
            let mut selves = Vec::new();
            for chat in app.chats() {
                if self.is_self_window(chat.hwnd)? {
                    selves.push(chat.clone());
                }
            }
            match selves.len() {
                0 => {}
                1 => return Ok(opened_output(&selves[0].name, true, true)),
                _ => return Err(KaxError::blocked("target_room_window_ambiguous")),
            }
        } else if let Some(chat) = self.exact_chat(&app, window_title)? {
            if require_self && !self.is_self_window(chat.hwnd)? {
                return Err(KaxError::blocked("self_chat_unverified"));
            }
            return Ok(opened_output(&chat.name, true, require_self));
        }

        // The self chat's row is titled `나와의 채팅` while its window carries the user's
        // name, so a self target is found by the row's self flag and checked by its window.
        let wanted = |row: &QtRoomRow| {
            if require_self {
                row.is_self
            } else {
                row.has_title(window_title)
            }
        };
        let stamp = self.api.idle(INPUT_IDLE_MS)?;
        let mut scrolled = 0;
        let outcome = self.open_row(
            &app,
            &wanted,
            window_title,
            require_self,
            by_alias,
            stamp,
            &mut scrolled,
        );
        // Put the list back where the user left it, also when opening failed.
        let restored = if scrolled == 0 {
            true
        } else {
            let (x, y) = list_center(self, &app);
            self.api.window_at(x, y) == app.main.hwnd
                && self.api.post_wheel(app.main.hwnd, x, y, -scrolled).is_ok()
        };
        // A room whose row Qt has not loaded is found through the room search, as the classic
        // backend always does. The self chat's row is titled `나와의 채팅` in the list but
        // carries the user's name in the search, so it is not searched for.
        let mut value = match outcome {
            Err(KaxError::Blocked(reason))
                if reason == "room_not_in_exposed_list" && !require_self =>
            {
                self.open_by_search(&app, window_title, stamp)?
            }
            other => other?,
        };
        if let Some(obj) = value.as_object_mut() {
            obj.insert("roomListScrolled".to_string(), json!(scrolled != 0));
            obj.insert("roomListScrollRestored".to_string(), json!(restored));
        }
        Ok(value)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn open_row(
        &self,
        app: &QtApp,
        wanted: &dyn Fn(&QtRoomRow) -> bool,
        window_title: &str,
        require_self: bool,
        by_alias: bool,
        stamp: u32,
        scrolled: &mut i32,
    ) -> Result<Value> {
        let row = self.row_in_view(app, wanted, stamp, scrolled)?;
        let before: HashSet<usize> = self.app()?.chats().iter().map(|c| c.hwnd).collect();
        check_no_input(&*self.api, stamp)?;
        self.check_ready(&self.app()?)?;
        // The list is live: the row must still be where it was read before it is clicked.
        let again = self.row_in_view(app, wanted, stamp, scrolled)?;
        if again.rect != row.rect {
            return Err(KaxError::blocked("room_list_changed"));
        }
        check_no_input(&*self.api, stamp)?;
        let (x, y) = row.rect.center();
        self.api.post_double_click(app.main.hwnd, x, y)?;
        let opened = until(
            || {
                let fresh = self.app().ok()?;
                let new: Vec<UiaNode> = fresh
                    .chats()
                    .into_iter()
                    .filter(|c| !before.contains(&c.hwnd))
                    .cloned()
                    .collect();
                (!new.is_empty()).then_some(new)
            },
            OPEN_WAIT_SECS,
            POLL_SECS,
        )
        .ok_or_else(|| KaxError::blocked("room_open_not_observed"))?;
        if opened.len() != 1 {
            return Err(KaxError::blocked("room_open_not_observed"));
        }
        let chat = &opened[0];
        let title_ok = by_alias || chat.name == window_title;
        let self_ok = !require_self || self.is_self_window(chat.hwnd)?;
        if !title_ok || !self_ok {
            let _ = self.api.close_window(chat.hwnd);
            return Err(KaxError::blocked(if self_ok {
                "target_room_title_mismatch"
            } else {
                "self_chat_unverified"
            }));
        }
        Ok(opened_output(&chat.name, false, require_self))
    }

    /// `close_room` without its argument checks. A window with text in its composer is left
    /// open (`existing_draft_preserved`), as in the classic backend.
    pub(crate) fn close_room_inner(&self, window_title: &str) -> Result<Value> {
        let app = self.app()?;
        self.check_ready(&app)?;
        let Some(chat) = self.exact_chat(&app, window_title)? else {
            return Ok(closed_output(window_title, true));
        };
        self.check_composer_empty(chat.hwnd)?;
        let stamp = self.api.idle(INPUT_IDLE_MS)?;
        self.check_composer_empty(chat.hwnd)?;
        check_no_input(&*self.api, stamp)?;
        self.api.close_window(chat.hwnd)?;
        let gone = until(
            || {
                let fresh = self.app().ok()?;
                (!fresh.chats().iter().any(|c| c.hwnd == chat.hwnd)).then_some(())
            },
            CLOSE_WAIT_SECS,
            POLL_SECS,
        );
        if gone.is_none() {
            return Err(KaxError::blocked("room_close_not_observed"));
        }
        Ok(closed_output(window_title, false))
    }

    /// Fails unless the chat window `hwnd` has exactly one composer and it is empty.
    fn check_composer_empty(&self, hwnd: usize) -> Result<()> {
        let tree = self.api.tree(hwnd, COMPOSER_DEPTH)?;
        let composers = tree.find_all(&|n| n.qml_class() == COMPOSER_CLASS);
        match composers.as_slice() {
            [one] => match &one.value {
                Some(text) if text.is_empty() => Ok(()),
                Some(_) => Err(KaxError::blocked("existing_draft_preserved")),
                None => Err(KaxError::blocked("chat_composer_unavailable")),
            },
            [] => Err(KaxError::blocked("chat_composer_unavailable")),
            _ => Err(KaxError::blocked("chat_composer_not_unique")),
        }
    }
}

/// The centre of the room list, where wheel notches are posted; the main window's centre
/// when the list cannot be read.
fn list_center<U: UiaApi>(qt: &QtKakao<U>, app: &QtApp) -> (i32, i32) {
    qt.api
        .tree(app.main.hwnd, ROOM_ROWS_DEPTH)
        .ok()
        .and_then(|tree| room_list(&tree).map(|l| l.rect.center()))
        .unwrap_or_else(|| app.main.rect.center())
}

fn opened_output(window_title: &str, already_open: bool, is_self: bool) -> Value {
    let mut m = Map::new();
    m.insert("windowTitle".to_string(), json!(window_title));
    m.insert("alreadyOpen".to_string(), json!(already_open));
    if is_self {
        m.insert("isSelf".to_string(), json!(true));
    }
    m.insert("roomSearchUsed".to_string(), json!(false));
    response("ok", m)
}

fn closed_output(window_title: &str, already_closed: bool) -> Value {
    let mut m = Map::new();
    m.insert("windowTitle".to_string(), json!(window_title));
    m.insert("alreadyClosed".to_string(), json!(already_closed));
    response("ok", m)
}
