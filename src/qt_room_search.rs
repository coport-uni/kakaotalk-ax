//! The chat list's room search on the Qt6 build: `search_rooms`, and the search step of
//! `open_room` for a room whose row Qt has not loaded.
//!
//! `통합검색 Ctrl+F` in the chat list header shows an Edit `TextField` named `채팅방, 참여자
//! 검색` above the room list, with a `GrayIconButton` `닫기` that hides it again (survey §2).
//! Its text filters the room list by room title and by member name. The field is set through
//! its Value pattern and the buttons are invoked through their Invoke pattern, so no key is
//! typed and the foreground window does not change.
//!
//! The main window has a second `닫기`, the `ControlButton` that closes the window, so the
//! close button is always matched by its class as well as its name.

use serde_json::{json, Map, Value};

use crate::error::{KaxError, Result};
use crate::qt_engine::{response, QtApp, QtKakao};
use crate::qt_room_ops::{check_no_input, INPUT_IDLE_MS, ROOM_ROWS_DEPTH};
use crate::qt_rooms::QtRoomRow;
use crate::uia_api::{control_type, UiaApi, UiaNode};

/// QML class of the room search field.
pub const SEARCH_FIELD_CLASS: &str = "TextField";
/// Name of the header button that shows the room search field.
pub const SEARCH_OPEN_NAME: &str = "통합검색 Ctrl+F";
/// QML class and name of the button that hides the room search field.
pub const SEARCH_CLOSE_CLASS: &str = "GrayIconButton";
pub const SEARCH_CLOSE_NAME: &str = "닫기";

/// Levels below the main window at which the search field and its close button sit: window,
/// `StackView` pane, field (survey §2).
const SEARCH_FIELD_DEPTH: usize = 2;
/// Levels below the main window at which the header button sits: window, `StackView` pane,
/// `채팅 목록` tab, button (survey §2).
const SEARCH_OPEN_DEPTH: usize = 3;
/// Reads of the room list while it follows a new query, and the pause between them: up to
/// 2 s in all. In the live probe the filtered rows were in place when read 1.5 s after the
/// value was set; no shorter wait was measured.
const SEARCH_POLLS: usize = 20;
const SEARCH_POLL_SECS: f64 = 0.1;

fn is_field(node: &UiaNode) -> bool {
    node.control_type == control_type::EDIT && node.qml_class() == SEARCH_FIELD_CLASS
}

fn is_open_button(node: &UiaNode) -> bool {
    node.control_type == control_type::BUTTON && node.name == SEARCH_OPEN_NAME
}

fn is_close_button(node: &UiaNode) -> bool {
    node.control_type == control_type::BUTTON
        && node.qml_class() == SEARCH_CLOSE_CLASS
        && node.name == SEARCH_CLOSE_NAME
}

/// The room search field's state: whether it is shown, and its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchState {
    pub open: bool,
    pub query: String,
}

impl<U: UiaApi> QtKakao<U> {
    /// The room search field's state, read from the main window.
    ///
    /// # Errors
    ///
    /// `room_search_unavailable` when there are several fields or the field has no value.
    pub(crate) fn search_state(&self, app: &QtApp) -> Result<SearchState> {
        let tree = self.api.tree(app.main.hwnd, ROOM_ROWS_DEPTH)?;
        let fields = tree.find_all(&is_field);
        match fields.as_slice() {
            [] => Ok(SearchState {
                open: false,
                query: String::new(),
            }),
            [one] => Ok(SearchState {
                open: true,
                query: one
                    .value
                    .clone()
                    .ok_or_else(|| KaxError::blocked("room_search_unavailable"))?,
            }),
            _ => Err(KaxError::blocked("room_search_unavailable")),
        }
    }

    /// Reads the main window until `done` holds for the search state and the visible rows,
    /// and the rows read the same twice in a row.
    fn settled_rows(
        &self,
        app: &QtApp,
        done: &dyn Fn(&SearchState, &[QtRoomRow]) -> bool,
    ) -> Result<Vec<QtRoomRow>> {
        let mut last: Option<Vec<String>> = None;
        for _ in 0..SEARCH_POLLS {
            self.api.pause(SEARCH_POLL_SECS);
            let state = self.search_state(app)?;
            let rows = self.visible_room_rows(app)?;
            let labels: Vec<String> = rows.iter().map(|r| r.label.clone()).collect();
            if done(&state, &rows) && last.as_ref() == Some(&labels) {
                return Ok(rows);
            }
            last = Some(labels);
        }
        Err(KaxError::blocked("room_search_not_observed"))
    }

    /// Shows the room search field if it is hidden; returns whether this call showed it.
    fn show_search(&self, app: &QtApp, stamp: u32) -> Result<bool> {
        if self.search_state(app)?.open {
            return Ok(false);
        }
        check_no_input(&*self.api, stamp)?;
        self.api
            .invoke(app.main.hwnd, SEARCH_OPEN_DEPTH, &is_open_button)?;
        self.settled_rows(app, &|state, _| state.open)?;
        Ok(true)
    }

    /// Sets the search text to `query` and returns the visible rows once the list follows it.
    fn set_search(&self, app: &QtApp, query: &str, stamp: u32) -> Result<Vec<QtRoomRow>> {
        let before: Vec<String> = self
            .visible_room_rows(app)?
            .iter()
            .map(|r| r.label.clone())
            .collect();
        let changed = self.search_state(app)?.query != query;
        check_no_input(&*self.api, stamp)?;
        self.api
            .set_value(app.main.hwnd, SEARCH_FIELD_DEPTH, &is_field, query)?;
        self.settled_rows(app, &|state, rows| {
            // A new query must change the rows, unless they happen to be the same: the
            // repeated read in `settled_rows` then decides at the end of the polls.
            let moved = !changed || rows.iter().map(|r| &r.label).ne(before.iter());
            state.open && state.query == query && moved
        })
        .or_else(|err| {
            let state = self.search_state(app)?;
            if state.open && state.query == query {
                self.visible_room_rows(app)
            } else {
                Err(err)
            }
        })
    }

    /// Clears the search text and hides the field.
    fn hide_search(&self, app: &QtApp, stamp: u32) -> Result<Vec<QtRoomRow>> {
        if !self.search_state(app)?.open {
            return self.visible_room_rows(app);
        }
        self.set_search(app, "", stamp)?;
        check_no_input(&*self.api, stamp)?;
        self.api
            .invoke(app.main.hwnd, SEARCH_FIELD_DEPTH, &is_close_button)?;
        self.settled_rows(app, &|state, _| !state.open)
    }

    /// Puts the search field back as `previous` was, after this call changed it.
    pub(crate) fn restore_search(&self, app: &QtApp, previous: &SearchState, stamp: u32) -> bool {
        let restored = if previous.open {
            self.set_search(app, &previous.query, stamp).map(|_| ())
        } else {
            self.hide_search(app, stamp).map(|_| ())
        };
        restored.is_ok() && self.search_state(app).ok().as_ref() == Some(previous)
    }

    /// `search_rooms` without its argument checks: shows the field if needed and sets
    /// `query`, or for an empty query clears and hides it, and returns the rows then visible.
    pub(crate) fn search_rooms_inner(&self, query: &str) -> Result<Value> {
        let app = self.app()?;
        self.check_ready(&app)?;
        // Checks the main window is shown and the room list is there.
        self.visible_room_rows(&app)?;
        let stamp = self.api.idle(INPUT_IDLE_MS)?;
        let rows = if query.is_empty() {
            self.hide_search(&app, stamp)?
        } else {
            self.show_search(&app, stamp)?;
            self.set_search(&app, query, stamp)?
        };
        let state = self.search_state(&app)?;
        let items: Vec<Value> = rows
            .iter()
            .enumerate()
            .map(|(i, r)| r.to_public_json(i))
            .collect();
        let mut m = Map::new();
        m.insert("textExact".to_string(), json!(true));
        m.insert("query".to_string(), json!(query));
        m.insert("searchQuery".to_string(), json!(state.query));
        m.insert("searchOpen".to_string(), json!(state.open));
        m.insert("scope".to_string(), json!("currently_visible_room_list"));
        m.insert("total".to_string(), json!(items.len()));
        m.insert("totalExposed".to_string(), json!(rows.len()));
        m.insert("reportedRowCount".to_string(), Value::Null);
        m.insert("items".to_string(), Value::Array(items));
        Ok(response("ok", m))
    }

    /// Opens the room titled exactly `window_title` through the room search, for a room whose
    /// row is not among the rows Qt has loaded, and puts the search field back afterwards.
    /// Only a row whose split title equals `window_title` counts, so that a group room
    /// named after its members (`<title>, <member>, ...`) is not taken for it.
    pub(crate) fn open_by_search(
        &self,
        app: &QtApp,
        window_title: &str,
        stamp: u32,
    ) -> Result<Value> {
        let previous = self.search_state(app)?;
        let outcome = (|| {
            self.show_search(app, stamp)?;
            self.set_search(app, window_title, stamp)?;
            let wanted = |row: &QtRoomRow| !row.is_self && row.title == window_title;
            let mut scrolled = 0;
            self.open_row(
                app,
                &wanted,
                window_title,
                false,
                false,
                stamp,
                &mut scrolled,
            )
        })();
        let restored = self.restore_search(app, &previous, stamp);
        let mut value = outcome?;
        if let Some(obj) = value.as_object_mut() {
            obj.insert("roomSearchUsed".to_string(), json!(true));
            obj.insert("roomSearchRestored".to_string(), json!(restored));
        }
        Ok(value)
    }
}
