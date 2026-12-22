//! UI Automation model of the Qt6 KakaoTalk build (`KakaoTalkUI.exe`, 26.x): element trees
//! and the [`UiaApi`] trait that the live COM client (`uia_live`) and test fakes implement.
//!
//! The element names and class prefixes used here come from the survey in
//! `docs/design/qt6_uia_survey.md`.

use std::collections::HashSet;

use crate::error::Result;
use crate::win32_api::Win32Api;

/// Executable of the Qt6 build, lower case as [`crate::win32_api::Win32Api::process`] reports it.
pub const QT_PROCESS_NAME: &str = "kakaotalkui.exe";

/// UIA control type ids, from `UIA_*ControlTypeId` in the Windows SDK's `UIAutomationClient.h`.
pub mod control_type {
    pub const BUTTON: i32 = 50000;
    pub const EDIT: i32 = 50004;
    pub const LIST_ITEM: i32 = 50007;
    pub const LIST: i32 = 50008;
    pub const TAB: i32 = 50018;
    pub const TAB_ITEM: i32 = 50019;
    pub const TEXT: i32 = 50020;
    pub const GROUP: i32 = 50026;
    pub const WINDOW: i32 = 50032;
    pub const PANE: i32 = 50033;
}

/// QML class prefix of the main window.
pub const MAIN_WINDOW_CLASS: &str = "MainWindow";
/// QML class prefix of a chat room window.
pub const CHAT_WINDOW_CLASS: &str = "NormalChatWindow";
/// QML class prefix of the side tab buttons (`친구`, `채팅`, `더보기`), present once logged in.
pub const SIDE_TAB_CLASS: &str = "TabMenuButton";

/// Suffixes Qt appends to a QML type's name when it registers the type. The numbers follow
/// the registration order and can change with any app update.
const QML_SUFFIXES: [&str; 2] = ["_QMLTYPE_", "_QML_"];

/// Returns the QML type name of a UIA class name without Qt's generated suffix, for example
/// `NormalChatWindow` for `NormalChatWindow_QMLTYPE_358`, so that matching survives updates.
pub fn qml_class(class_name: &str) -> &str {
    let cut = QML_SUFFIXES
        .iter()
        .filter_map(|suffix| class_name.find(suffix))
        .min()
        .unwrap_or(class_name.len());
    &class_name[..cut]
}

/// Returns whether a lower-case executable name belongs to the Qt6 build.
pub fn is_qt_process(exe: &str) -> bool {
    exe.eq_ignore_ascii_case(QT_PROCESS_NAME)
}

/// A screen rectangle in physical pixels, as UIA's `CurrentBoundingRectangle` reports it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UiaRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl UiaRect {
    /// Width in pixels, zero for an inverted rectangle.
    pub fn width(&self) -> i32 {
        (self.right - self.left).max(0)
    }

    /// Height in pixels, zero for an inverted rectangle.
    pub fn height(&self) -> i32 {
        (self.bottom - self.top).max(0)
    }
}

/// The visual state of a top-level window, from UIA's `WindowVisualState`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowState {
    Normal,
    Maximized,
    Minimized,
}

impl WindowState {
    /// Maps a `WindowVisualState` value (0 normal, 1 maximized, 2 minimized) to the enum.
    pub fn from_uia(value: i32) -> Option<Self> {
        match value {
            0 => Some(Self::Normal),
            1 => Some(Self::Maximized),
            2 => Some(Self::Minimized),
            _ => None,
        }
    }
}

/// One UIA element with the properties `kax` reads, and its children when a tree was read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UiaNode {
    /// UIA control type id, see [`control_type`].
    pub control_type: i32,
    /// UIA class name as Qt reports it, with its generated suffix.
    pub class_name: String,
    /// UIA `Name`.
    pub name: String,
    /// Bounding rectangle. Stale while the window is minimized (see the survey).
    pub rect: UiaRect,
    /// UIA `IsEnabled`.
    pub enabled: bool,
    /// Native window handle; zero for Qt Quick items inside a window.
    pub hwnd: usize,
    /// Child elements in UIA's raw view order; empty when not read.
    pub children: Vec<UiaNode>,
}

impl UiaNode {
    /// The QML type name of this element, see [`qml_class`].
    pub fn qml_class(&self) -> &str {
        qml_class(&self.class_name)
    }

    /// Returns every element of this tree, depth first and this element first, for which
    /// `pred` holds.
    pub fn find_all<'a>(&'a self, pred: &dyn Fn(&UiaNode) -> bool) -> Vec<&'a UiaNode> {
        let mut found = Vec::new();
        let mut stack = vec![self];
        while let Some(node) = stack.pop() {
            if pred(node) {
                found.push(node);
            }
            stack.extend(node.children.iter().rev());
        }
        found
    }

    /// Returns whether any element of this tree has the QML class `class`.
    pub fn contains_class(&self, class: &str) -> bool {
        !self.find_all(&|n| n.qml_class() == class).is_empty()
    }
}

/// Access to the UIA tree of the Qt6 KakaoTalk build. Implemented by the live COM client and
/// by test fakes, so that the backend logic can be tested without the app.
pub trait UiaApi: Send + Sync {
    /// Process ids and creation times of every running `KakaoTalkUI.exe`.
    fn qt_processes(&self) -> Vec<(u32, u64)>;

    /// The top-level UIA elements of process `pid` (children of the desktop root), without
    /// their children.
    ///
    /// # Errors
    ///
    /// Returns `uia_unavailable` (blocked) when UIA cannot be reached.
    fn top_level(&self, pid: u32) -> Result<Vec<UiaNode>>;

    /// The element tree of the top-level window `hwnd`, read `depth` levels below it (0 reads
    /// the window alone).
    ///
    /// # Errors
    ///
    /// Returns `uia_element_unavailable` (blocked) when the window is gone, or
    /// `uia_unavailable` (blocked) when UIA cannot be reached.
    fn tree(&self, hwnd: usize, depth: usize) -> Result<UiaNode>;

    /// The visual state of the top-level window `hwnd`.
    ///
    /// # Errors
    ///
    /// Returns `uia_element_unavailable` (blocked) when the window is gone or has no Window
    /// pattern.
    fn window_state(&self, hwnd: usize) -> Result<WindowState>;
}

/// Process ids and creation times of every running `KakaoTalkUI.exe`, found from the owners
/// of the top-level windows.
pub fn qt_processes<A: Win32Api + ?Sized>(api: &A) -> Vec<(u32, u64)> {
    let mut seen = HashSet::new();
    let mut found = Vec::new();
    for hwnd in api.handles(None) {
        let pid = api.pid(hwnd);
        if pid == 0 || !seen.insert(pid) {
            continue;
        }
        let (exe, created) = api.process(pid);
        if is_qt_process(&exe) {
            found.push((pid, created));
        }
    }
    found
}
