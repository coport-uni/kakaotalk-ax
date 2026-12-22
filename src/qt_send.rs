//! `send_message` and `send_result` for the Qt6 KakaoTalk build: the [`SendDriver`] that
//! [`crate::ax_core::SendEngine`] runs, so that the send journal, deduplication and
//! `send_result` work as on the other backends.
//!
//! The text goes into the composer through its Value pattern and is sent by invoking the
//! `전송` button through its Invoke pattern (survey §3). Neither moves the cursor, types a key
//! or changes the foreground window. A send is confirmed from the newest message rows, read
//! with [`QtKakao::newest_rows`], and an empty composer.
//!
//! Confirmation compares rows by signature, a kind and a text hash. `prepare` reads the
//! newest [`BASELINE_ROWS`] rows and keeps their signatures in the journal record. A
//! confirmation read takes [`CONFIRM_MARGIN_ROWS`] more and finds the baseline in it, at its
//! newest occurrence, so that an ambiguous match yields fewer new rows, never more. The rows
//! after it are new. The engine is then given text hashes and a text count measured from the
//! baseline, the form it checks for the classic backend: the baseline's text rows followed by
//! the new ones, so that it confirms when exactly one new text row is the sent text. A new
//! text row not laid out as the user's own counts, but never matches the sent text.

use std::path::Path;

use serde_json::{json, Map, Value};

use crate::ax_core::SendDriver;
use crate::error::{KaxError, Result};
use crate::qt_engine::{response, QtKakao, UIA_SOURCE};
use crate::qt_room_ops::{check_no_input, INPUT_IDLE_MS};
use crate::state::sha256_hex;
use crate::uia_api::{control_type, UiaApi, UiaNode, WindowState, COMPOSER_CLASS};
use crate::win32_api::until;
use crate::win32_engine::composer_text_normalized;

/// Name of the send button in the chat footer (survey §3).
pub const SEND_BUTTON_NAME: &str = "전송";

/// Newest rows read before sending, whose signatures confirmation looks for again. Six rows
/// fill about two thirds of the self chat's viewport on the survey host, so the read needs no
/// wheel step in most chats, and six signatures in a row are rarely repeated elsewhere.
pub const BASELINE_ROWS: i64 = 6;

/// Rows a confirmation read takes beyond the baseline: the sent message, a date separator
/// when it is the first message of the day, and two for messages arriving meanwhile.
pub const CONFIRM_MARGIN_ROWS: i64 = 4;

/// Levels below a chat window at which the composer sits: window, footer pane, `ChatInput`
/// group, composer (survey §3).
const COMPOSER_DEPTH: usize = 3;

/// Levels below a chat window at which the send button sits: window, footer pane, button
/// (survey §3).
const SEND_BUTTON_DEPTH: usize = 2;

/// Wait for the send button to turn enabled after the composer was set. In the live probe
/// (claude_test/diag_qt_send) it was enabled at the first read, 300 ms after the value was
/// set; the classic backend waits 0.45 s for its button.
const SEND_BUTTON_WAIT_SECS: f64 = 0.45;

/// Wait for the composer to empty after `전송` was invoked. In the live probe it was empty at
/// the first read, 300 ms after the Invoke.
const COMPOSER_CLEAR_WAIT_SECS: f64 = 1.5;

/// Poll interval of the waits above, as in the classic backend.
const POLL_SECS: f64 = 0.025;

/// Journal key of the baseline row signatures, written by `prepare`.
const BASELINE_SIGS_KEY: &str = "qtBaselineSigs";

/// Journal key the engine writes the baseline text count under, after the baseline read.
const BASELINE_COUNT_KEY: &str = "baselineTextCount";

/// Journal key of the chat window identity: process id, process creation time, window
/// handle.
const IDENTITY_KEY: &str = "windowIdentity";

/// Prefix of a text signature.
const TEXT_SIG: &str = "t:";

/// Prefix of the text hash given to the engine for a new text row not laid out as the user's
/// own, so that it counts as new but never matches the sent text.
const NOT_OWN_HASH: &str = "not_own:";

/// Reason recorded for a send whose outcome could not be confirmed; the same code as the
/// classic Windows backend, so a journal record reads the same whichever build wrote it.
const UNKNOWN_REASON: &str = "windows_confirmation_not_established";

/// One message row as confirmation compares it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowSig {
    /// `t:<text hash>` for a text row, `a:<type>` for an attachment, `d:<text hash>` for a
    /// date separator.
    pub sig: String,
    /// The row is laid out as the user's own message.
    pub own: bool,
}

/// Hash of a message text as the composer and the transcript show it.
pub fn qt_text_hash(text: &str) -> String {
    sha256_hex(composer_text_normalized(text))
}

/// The signatures of the rows of a `read_messages` result, oldest first. Unclassified rows
/// are left out, so that one appearing or disappearing does not break the match.
pub fn row_sigs(read: &Value) -> Vec<RowSig> {
    let items = read
        .get("items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    items
        .iter()
        .filter_map(|item| {
            let text = item.get("text").and_then(Value::as_str).unwrap_or("");
            let sig = match item.get("kind").and_then(Value::as_str)? {
                "text" => format!("{TEXT_SIG}{}", qt_text_hash(text)),
                "date" => format!("d:{}", qt_text_hash(text)),
                "attachment" => {
                    let kind = item
                        .pointer("/attachments/0/type")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    format!("a:{kind}")
                }
                _ => return None,
            };
            let own = item.get("isSelf") == Some(&Value::Bool(true));
            Some(RowSig { sig, own })
        })
        .collect()
}

/// The rows of `after` (oldest first) that are newer than the baseline `baseline`, found at
/// its newest occurrence in `after`; `None` when `after` does not contain it. An empty
/// baseline (an empty chat) makes every row new.
pub fn new_rows<'a>(baseline: &[String], after: &'a [RowSig]) -> Option<&'a [RowSig]> {
    if baseline.is_empty() {
        return Some(after);
    }
    if after.len() < baseline.len() {
        return None;
    }
    (0..=after.len() - baseline.len())
        .rev()
        .find(|&start| {
            after[start..start + baseline.len()]
                .iter()
                .zip(baseline)
                .all(|(row, sig)| row.sig == *sig)
        })
        .map(|start| &after[start + baseline.len()..])
}

/// The text hashes of `sigs` in the form the engine checks: a text row's hash, or for a text
/// row not laid out as the user's own a hash that never matches.
fn engine_hashes(sigs: &[RowSig]) -> Vec<String> {
    sigs.iter()
        .filter_map(|r| {
            let hash = r.sig.strip_prefix(TEXT_SIG)?;
            Some(if r.own {
                hash.to_string()
            } else {
                format!("{NOT_OWN_HASH}{hash}")
            })
        })
        .collect()
}

/// A read result for the engine: `ok`, the text rows as `items` with a `textHash`, and
/// `textMessageCount`.
fn hashes_result(hashes: Vec<String>, count: usize) -> Value {
    let items: Vec<Value> = hashes
        .into_iter()
        .map(|h| json!({"kind": "text", "textHash": h}))
        .collect();
    let mut m = Map::new();
    m.insert("items".to_string(), Value::Array(items));
    m.insert("textMessageCount".to_string(), json!(count));
    response("ok", m)
}

fn blocked_value(reason: &str) -> Value {
    let mut m = Map::new();
    m.insert("reason".to_string(), json!(reason));
    response("blocked", m)
}

fn strings(record: &Map<String, Value>, key: &str) -> Vec<String> {
    record
        .get(key)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(ToString::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn is_composer(node: &UiaNode) -> bool {
    node.qml_class() == COMPOSER_CLASS
}

fn is_send_button(node: &UiaNode) -> bool {
    node.control_type == control_type::BUTTON && node.name == SEND_BUTTON_NAME
}

/// [`SendDriver`] for the Qt6 build.
pub(crate) struct QtSendAdapter<'a, U: UiaApi> {
    pub(crate) qt: &'a QtKakao<U>,
}

impl<U: UiaApi> QtSendAdapter<'_, U> {
    /// The chat window a journal record was prepared for.
    ///
    /// # Errors
    ///
    /// `target_room_window_not_open` when no window has the record's title,
    /// `target_room_window_changed` when the window or the app process is another one.
    fn bound_chat(&self, record: &Map<String, Value>) -> Result<UiaNode> {
        let title = record
            .get("windowTitle")
            .and_then(Value::as_str)
            .unwrap_or("");
        let app = self.qt.app()?;
        self.qt.check_ready(&app)?;
        let chat = self
            .qt
            .exact_chat(&app, title)?
            .ok_or_else(|| KaxError::blocked("target_room_window_not_open"))?;
        let expected: Option<Vec<u64>> = record
            .get(IDENTITY_KEY)
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_u64).collect());
        let actual = vec![u64::from(app.pid), app.created, chat.hwnd as u64];
        if expected.as_ref() != Some(&actual) {
            return Err(KaxError::blocked("target_room_window_changed"));
        }
        Ok(chat)
    }

    /// The text of the one composer of chat window `hwnd`.
    ///
    /// # Errors
    ///
    /// `chat_composer_unavailable` when there is none or it has no Value pattern,
    /// `chat_composer_not_unique` when there are several.
    fn composer_text(&self, hwnd: usize) -> Result<String> {
        let tree = self.qt.api.tree(hwnd, COMPOSER_DEPTH)?;
        match tree.find_all(&is_composer).as_slice() {
            [one] => one
                .value
                .clone()
                .ok_or_else(|| KaxError::blocked("chat_composer_unavailable")),
            [] => Err(KaxError::blocked("chat_composer_unavailable")),
            _ => Err(KaxError::blocked("chat_composer_not_unique")),
        }
    }

    /// Whether the send button of chat window `hwnd` is enabled; `false` when it is not found.
    fn send_button_enabled(&self, hwnd: usize) -> Result<bool> {
        let tree = self.qt.api.tree(hwnd, SEND_BUTTON_DEPTH)?;
        Ok(tree.find_all(&is_send_button).iter().any(|b| b.enabled))
    }

    fn prepare_inner(
        &self,
        window_title: &str,
        require_self: bool,
    ) -> Result<(Value, Map<String, Value>)> {
        let app = self.qt.app()?;
        self.qt.check_ready(&app)?;
        let chat = self
            .qt
            .exact_chat(&app, window_title)?
            .ok_or_else(|| KaxError::blocked("target_room_window_not_open"))?;
        if self.qt.api.window_state(chat.hwnd)? == WindowState::Minimized {
            return Err(KaxError::blocked("chat_window_minimized"));
        }
        // The room is checked before its composer: a window that is not the self chat is
        // refused whatever it holds, and a draft then still stops a send there if this
        // check were ever wrong.
        if require_self && !self.qt.is_self_window(chat.hwnd)? {
            return Err(KaxError::blocked("self_chat_unverified"));
        }
        if !self.composer_text(chat.hwnd)?.is_empty() {
            return Err(KaxError::blocked("existing_draft_preserved"));
        }
        let read = self.qt.newest_rows(window_title, BASELINE_ROWS)?;
        let sigs: Vec<String> = row_sigs(&read).into_iter().map(|r| r.sig).collect();
        let mut out = Map::new();
        out.insert("windowTitle".to_string(), json!(chat.name));
        let mut target = Map::new();
        target.insert(
            IDENTITY_KEY.to_string(),
            json!([app.pid, app.created, chat.hwnd]),
        );
        target.insert(BASELINE_SIGS_KEY.to_string(), json!(sigs));
        Ok((response("ok", out), target))
    }

    /// Sets the composer, checks it and invokes `전송`. `attempted` is set just before the
    /// Invoke, after which the outcome is unknown until confirmed.
    fn dispatch_inner(
        &self,
        record: &Map<String, Value>,
        text: &str,
        attempted: &mut bool,
    ) -> Result<()> {
        let chat = self.bound_chat(record)?;
        let stamp = self.qt.api.idle(INPUT_IDLE_MS)?;
        if !self.composer_text(chat.hwnd)?.is_empty() {
            return Err(KaxError::blocked("existing_draft_preserved"));
        }
        let wanted = composer_text_normalized(text);
        self.qt
            .api
            .set_value(chat.hwnd, COMPOSER_DEPTH, &is_composer, text)?;
        let checked: Result<()> = (|| {
            if composer_text_normalized(&self.composer_text(chat.hwnd)?) != wanted {
                return Err(KaxError::blocked("composer_text_not_exact"));
            }
            let enabled = until(
                || self.send_button_enabled(chat.hwnd).ok().filter(|e| *e),
                SEND_BUTTON_WAIT_SECS,
                POLL_SECS,
            );
            if enabled.is_none() {
                return Err(KaxError::blocked("send_button_not_enabled"));
            }
            check_no_input(&*self.qt.api, stamp)?;
            self.bound_chat(record)?;
            if composer_text_normalized(&self.composer_text(chat.hwnd)?) != wanted {
                return Err(KaxError::blocked("composer_text_not_exact"));
            }
            Ok(())
        })();
        if let Err(err) = checked {
            // Take back only the text this call wrote, as the classic backend does.
            if let Ok(current) = self.composer_text(chat.hwnd) {
                if composer_text_normalized(&current) == wanted {
                    let _ = self
                        .qt
                        .api
                        .set_value(chat.hwnd, COMPOSER_DEPTH, &is_composer, "");
                }
            }
            return Err(err);
        }
        *attempted = true;
        self.qt
            .api
            .invoke(chat.hwnd, SEND_BUTTON_DEPTH, &is_send_button)?;
        // The emptied composer is the first sign the app took the message; confirmation
        // decides the outcome, so a composer that stays full is not an error here.
        let _ = until(
            || self.composer_text(chat.hwnd).ok().filter(|t| t.is_empty()),
            COMPOSER_CLEAR_WAIT_SECS,
            POLL_SECS,
        );
        Ok(())
    }

    fn confirmation_read(&self, record: &Map<String, Value>) -> Result<Value> {
        let baseline = strings(record, BASELINE_SIGS_KEY);
        let Some(count) = record.get(BASELINE_COUNT_KEY).and_then(Value::as_u64) else {
            // The engine's baseline read, before sending: the rows `prepare` read.
            let sigs: Vec<RowSig> = baseline
                .into_iter()
                .map(|sig| RowSig { sig, own: true })
                .collect();
            let hashes = engine_hashes(&sigs);
            let count = hashes.len();
            return Ok(hashes_result(hashes, count));
        };
        let chat = self.bound_chat(record)?;
        let read = self
            .qt
            .newest_rows(&chat.name, BASELINE_ROWS + CONFIRM_MARGIN_ROWS)?;
        let after = row_sigs(&read);
        let Some(new) = new_rows(&baseline, &after) else {
            return Ok(hashes_result(Vec::new(), count as usize));
        };
        let base_sigs: Vec<RowSig> = baseline
            .into_iter()
            .map(|sig| RowSig { sig, own: true })
            .collect();
        let mut hashes = engine_hashes(&base_sigs);
        let added = engine_hashes(new);
        let total = count as usize + added.len();
        hashes.extend(added);
        Ok(hashes_result(hashes, total))
    }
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

    fn text_hash(&self, text: &str) -> String {
        qt_text_hash(text)
    }

    fn body_hashes(&self, read_result: &Value) -> Vec<String> {
        read_result
            .get("items")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|r| r.get("textHash").and_then(Value::as_str))
                    .map(ToString::to_string)
                    .collect()
            })
            .unwrap_or_default()
    }

    fn prepare(
        &self,
        window_title: &str,
        require_self: bool,
    ) -> Result<(Value, Map<String, Value>)> {
        match self.prepare_inner(window_title, require_self) {
            Err(KaxError::Blocked(reason)) => Ok((blocked_value(&reason), Map::new())),
            other => other,
        }
    }

    fn dispatch(&self, record: &Map<String, Value>, text: &str) -> Result<Value> {
        let mut attempted = false;
        match self.dispatch_inner(record, text, &mut attempted) {
            Ok(()) => {
                let mut m = Map::new();
                m.insert("dispatchAttempted".to_string(), json!(true));
                Ok(response("dispatch_requested", m))
            }
            Err(KaxError::Blocked(reason)) => {
                let mut m = Map::new();
                m.insert("reason".to_string(), json!(reason));
                m.insert("dispatchAttempted".to_string(), json!(attempted));
                let status = if attempted {
                    "dispatch_result_unknown"
                } else {
                    "blocked"
                };
                Ok(response(status, m))
            }
            Err(err) => Err(err),
        }
    }

    fn read_for_confirmation(&self, record: &Map<String, Value>) -> Result<Value> {
        match self.confirmation_read(record) {
            Err(KaxError::Blocked(reason)) => Ok(blocked_value(&reason)),
            other => other,
        }
    }

    fn inspect_for_confirmation(&self, record: &Map<String, Value>) -> Result<Value> {
        let res: Result<Value> = (|| {
            let chat = self.bound_chat(record)?;
            let status = if self.composer_text(chat.hwnd)?.is_empty() {
                "ready"
            } else {
                "blocked"
            };
            Ok(response(status, Map::new()))
        })();
        match res {
            Err(KaxError::Blocked(reason)) => Ok(blocked_value(&reason)),
            other => other,
        }
    }
}
