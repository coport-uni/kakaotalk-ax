# KakaoTalk Qt6 build: UI Automation survey

Issue #12. Read-only survey of what the Qt6 KakaoTalk build exposes through Windows UI
Automation (UIA), to decide how `kax` can support it. Done on 2026-12-21 against the operator's
own PC. Only the self chat ("나와의 채팅") was opened. Room names, friend names and message
text are not recorded here; where a label matters, only its shape is given (`H` Hangul
syllable, `L` Latin letter, `9` digit).

## 1. The app

| Item            | Value                                                                 |
|-----------------|-----------------------------------------------------------------------|
| Version         | 26.11.0.552 (`ProductName` KakaoTalk)                                 |
| Executable      | `%LOCALAPPDATA%\Programs\Kakao\KakaoTalk\bin\KakaoTalkUI.exe`          |
| UI toolkit      | Qt 6.10.3 Qt Quick (`Qt6Core.dll` 6.10.3.0 beside the executable)      |
| UIA framework   | `FrameworkId = Qt`, served by Qt's own UIA provider                   |
| Top windows     | `Qt6103QWindowIcon` (Win32 class); UIA class `MainWindow_QMLTYPE_171`, chat windows `NormalChatWindow_QMLTYPE_358` |

While logged out the process shows a top-level `LoginWindow_QMLTYPE_0` instead of the main
window: account and password fields, `로그인`, `QR코드 로그인` and `자동로그인`. When another
device's login ended the session, a `TalkMsgBox` with `확인` sits inside it. `kax` reports this
window as `not_logged_in` (live, 2026-12-22).

There are no child HWNDs. The classic backend (`src/win32_engine.rs`) looks for the process
`kakaotalk.exe` and the classes `EVA_Window_Dblclk`, `EVA_VH_ListControl_Dblclk` and
`RICHEDIT50W`. None of them exist in this build, so no part of the classic backend can run.

UIA class names carry Qt's generated suffix (`_QMLTYPE_<n>`, `_QML_<n>`). The numbers come
from the order QML types are registered and can change with any app update, so a driver must
match the prefix before the first `_QMLTYPE_` or `_QML_`.

## 2. Main window (`MainWindow`)

UIA `Name` is `카카오톡`. Patterns: Window, Value, Transform.

| Element                                  | UIA type / class prefix                         | Patterns                | Notes |
|------------------------------------------|-------------------------------------------------|-------------------------|-------|
| Side tabs `친구`, `채팅`, `더보기`       | TabItem / `TabMenuButton`                       | Invoke, SelectionItem, Toggle | Invoke switches the tab, no input needed |
| Chat list header tab `채팅`              | TabItem / `AbstractButton`                      | Invoke                  | Child button `채팅 목록 메뉴` |
| `통합검색 Ctrl+F`, `오픈채팅`, `새로운 채팅 Ctrl+N` | Button / `BlackIconButton`           | Invoke                  | |
| Folder chips                             | TabItem or Button / `TabChip` in Tab `ChatRoomFolderView` (`채팅방 폴더`) | Invoke, SelectionItem | Names such as `전체, 선택됨`, `안읽음, 새로운 메시지 15개`, user folders; `폴더 편집하기` |
| Room list                                | List / `ChatRoomList`, name `전체 채팅방`        | Invoke, Selection, Value (no Scroll) | Virtualized: about 12 delegates exist at a time |
| Room row                                 | ListItem / `ChatRoomItemDelegate`               | Invoke, Value, SelectionItem | No children. `Name` joins with `, `: title, `<n>명` for group rooms only, last message, time (`오전/오후 h:mm` on all 11 rows seen); the self chat starts with `나와의 채팅,` |
| Window buttons                           | Button / `ControlButton` `최소화`, `최대화`, `닫기` | Invoke              | |
| Bottom buttons                           | Button / `BottomIconButton` (`카카오 이모티콘샵`, `알림 켜짐`, `설정`) | Invoke | |
| Ad banner                                | Window / `QQuickWindowQmlImpl` `KakaoTalkUI`, child of the main window | Window | Seen on the second look only, across the bottom 200 px; holds a `Chrome_WidgetWin_0` web view |

Friends tab, after Invoke on `친구`:

| Element              | UIA type / class prefix                           | Notes |
|----------------------|---------------------------------------------------|-------|
| Friend list          | List / `ContactList`, name `친구`                  | |
| Own profile row      | ListItem / `ContactMeDelegate`                     | Child Button `TalkProfile` `프로필` |
| Section headers      | Button / `ContactSectionHeaderDelegate`            | e.g. `업데이트한 친구, 15명, 확장됨`, `즐겨찾는 친구, 1명, 확장됨` |
| Friend rows          | ListItem / `ContactFriendDelegate`, `ContactBirthdayFriendDelegate`, `ContactUpdatedFriendSlotDelegate` | `Name` is the friend name (birthday rows add the date) |
| `통합검색`, `친구 추가` | Button / `BlackIconButton`                     | |

Room search, probed in phase 5 of #12 (#22; only KakaoTalk's search field was typed into, names
printed as shapes):

- Invoke on `통합검색 Ctrl+F` in the chat list header shows, without opening a window, an Edit
  `TextField` named `채팅방, 참여자 검색` as a direct child of the `StackView` pane, with a
  Button `ExtraButton` `통합검색` and a Button `GrayIconButton` `닫기` beside it. The main
  window's own `닫기` is a `ControlButton`.
- `ValuePattern.SetValue` on the field filters `ChatRoomList` in place; the rows read 1.5 s
  later were the results. A query for a friend's name showed 7 rows: the 1:1 room titled
  exactly that name and six group rooms whose titles do not start with it (by the field's
  name, rooms that have that member). A query for `나와의 채팅` showed no row; the self
  chat's room is titled with the user's name.
- Setting the field to the empty string shows the whole list again; Invoke on the field's
  `닫기` hides the field.

### What does not work without input

- Invoke and `SelectionItem.Select` on a room row do nothing: the row is neither opened nor
  selected. Opening a room takes a real double-click on the row.
- The double-click opens the room only when the main window is in the foreground and the
  cursor has moved over the row first. A cursor set straight onto the row and clicked, or a
  first click that only brings the window to the front, opened nothing in two tries; moving
  the cursor across the list onto the row, waiting 300 ms and double-clicking (press 40 ms,
  gap 90 ms) opened it, as did the first open that followed wheel scrolling over the list.
  `AutomationElement.SetFocus()` on the main window brought it to the front; between two
  tool calls the foreground went back to another window.
- The room list has no Scroll pattern. It scrolls with the mouse wheel over the list.
- Posted mouse messages work without moving the cursor (checked in phase 2, 2026-12-21):
  `WM_MOUSEMOVE`, then `WM_LBUTTONDOWN`/`UP`, then `WM_LBUTTONDBLCLK`/`UP` at the row's
  client point, posted to the main window, opened the self chat; `WM_MOUSEWHEEL` posted with
  the list centre scrolled the list 120 px per notch, animated over about 190 ms. The wheel
  point is in physical pixels and must be posted from a per-monitor DPI-aware thread: from a
  thread that is not DPI aware the same message did not move the list
  (`claude_test/diag_qt_wheel`), because Windows scales the point for the DPI-aware window.
- A room row's name has optional parts between the title and the last message:
  `<n>명` (group rooms), `새로운 메시지 <n>개` (unread) and `알림 꺼짐` (muted). The self
  chat's row reads `나와의 채팅, <own profile name>, <last message>, <time>`; the second part
  matched the self chat window's title on this host.
- While the main window is minimized, UIA still serves the tree, but every
  `BoundingRectangle` is stale, and hit tests land on whatever window is on top. The window
  must be restored (`WindowPattern.SetWindowVisualState(Normal)`) before rows are located or
  clicked. Room order changes while the list is live, so a row's position must be read again
  right before a click.
- The last message in a room row can contain `, ` itself (one row split into 11 parts), so
  a row name cannot be split on commas alone. The title, the `<n>명` part and the trailing time
  have to be matched from the ends.
- `IsOffscreen` is `False` for delegates that Qt keeps in its cache outside the viewport, so
  visibility must be computed from the row and list rectangles.

## 3. Chat window (`NormalChatWindow`)

The self chat opened from a double-click as a separate top-level window. UIA `Name` is the
room title; for the self chat that is the user's own profile name, not `나와의 채팅`.

| Element                       | UIA type / class prefix                          | Patterns          | Notes |
|-------------------------------|--------------------------------------------------|-------------------|-------|
| Room profile                  | Button / `TalkProfile`                           | Invoke            | Name `나와의 채팅, 채팅방 프로필` in the self chat: this identifies the self chat |
| Title                         | Text / `BaseText`                                | Text              | Same as the window name |
| `검색`, `채팅방 서랍`, `더보기` | Button / `IconButton`                          | Invoke            | |
| Message row                   | Text / `CommonChatItemDelegate`                  | Invoke, Text      | Direct child of the window. `Name` = comma-joined summary: sender for others, body, time (`오전/오후 h:mm`) |
| Balloon                       | Group / `ChatLogContentBalloonFactory`           | Invoke, Value     | Child of a row |
| Body text                     | Edit / `TextArea`                                | Value, Text       | Read-only; `Value` equals `TextPattern.DocumentRange.GetText(-1)` |
| Images (sent together)        | Group / `ChatLogContentImages`                   | Invoke, Value     | Row `Name` `사진, 묶어보내기 <n>장, <time>` |
| Single photo                  | Group / `ChatLogContentPhoto`                    | Invoke, Value     | Row `Name` `사진, <time>` |
| Date separator                | Group / `Control` with a `BaseText` child         |                   | The text is the date, e.g. `2026년 12월 21일 월요일`; the row's `Name` puts a word before it |
| Scroll-down button            | Button / `ScrollDownButton`                      | Invoke            | Shown while the list is scrolled up |
| Time label                    | Text / `BaseText` `오전/오후 h:mm`                | Text              | |
| Bot label                     | Text / `BaseText` `Kakao Tools`                  | Text              | Under balloons from a bot |
| Footer                        | Pane / `ChatViewFooterNormal`                    |                   | |
| Composer                      | Edit / `TextObjectTextArea` in Group `ChatInput` | Value (not read-only), Text | Placeholder is a sibling `BaseText` |
| `전송` (send)                 | Button / `AbstractButton`                        | Invoke            | |
| `추가 기능`, `이모티콘`, `파일 전송` | Button / `GrayIconButton`                 | Invoke            | |
| Opacity slider                | Slider / `OpacitySlider`                         | RangeValue        | |

The message list is virtualized like the room list: only the rows near the viewport exist, and
some cached balloons appear without their row delegate. No element in the window has the
Scroll pattern.

Phase 3 of #12 (`claude_test/diag_qt_history`, self chat, text masked) added:

- The raw view lists the rows newest first. A row's `Name` for the user's own message is
  `<body>, <time>`; the time label appears only on the last row of a group, but the name
  carries the time on every row.
- Whether a row has its delegate node changes between sightings of the same row: one frame
  shows the delegate, the next only its balloon or image group as a direct child of the
  window, with the time label beside it when the row has one. The content group keeps its
  rectangle either way, so rows are matched by it and not by the delegate.
- A posted wheel notch moves the rows 120 px, as in the room list.
- A row far out of view can keep a rectangle that no longer follows the scroll (seen several
  thousand pixels below the window), so only rows inside the message viewport, between the
  room profile button and the footer, are read.
- Reading the tree of the chat window to depth 3 and settling after a wheel step took about
  0.85 s per step on this host.
- In a team chat (group room, read with the operator's leave), the bodies are not in balloons:
  each row holds a read-only Edit `TalkObjectText` with the body as its value, next to its
  time label. Others' rows are named `<sender>, <body>, <time>`, and the first row of a
  sender's group also has the sender as a `BaseText` child. Others' bodies start 123 px from
  the window's left edge (room for the profile picture); own bodies end 43 px from its right
  edge. A loose `TalkObjectText` stands for a row without its delegate, like the loose
  balloons of the self chat.
- A team chat's room row is named `팀채팅, <title>, <n>명, ...`; its chat window's title is
  `<title>` alone.

Phase 4 of #12 (`claude_test/diag_qt_send`, self chat, one test message sent) added:

- The footer holds the `ChatInput` group with the composer, the three `GrayIconButton`s, the
  opacity slider and `전송`. `전송` is disabled while the composer is empty.
- `ValuePattern.SetValue` on the composer sets its text exactly, a line break included, and
  enables `전송` within 300 ms; setting it to the empty string disables `전송` again. Nothing
  is typed and the foreground window does not change.
- `InvokePattern.Invoke` on `전송` sends the composer text and empties the composer within
  300 ms. The message then shows as the newest row in `read_messages`, laid out as the user's
  own. The first delegate in the raw view stayed the same for the 1.5 s the probe watched, so
  the raw order is not a reliable sign of a new row; rows are compared by position instead.

`WindowPattern.Close()` closes a chat window without input.

## 4. Consequences for `kax`

1. A new Windows backend is needed. It reads the UIA tree instead of HWNDs, the clipboard
   and OCR. Message text comes from UIA directly, so `read` needs neither Ctrl+A nor OCR.
2. Matching rules: process `KakaoTalkUI.exe`; window class prefix `MainWindow` or
   `NormalChatWindow`; element class prefixes from the tables above; self chat by the profile
   button `나와의 채팅, 채팅방 프로필` in the chat window and the row prefix `나와의 채팅,`
   in the room list.
3. Actions that UIA can do: tab switching, folder chips, window close, minimize and restore,
   reading rows and message bodies, setting the composer text, and pressing `전송`.
4. Actions that still need synthetic input and therefore the `user_input_active` guard:
   opening a room (double-click), scrolling the room list and the message list (wheel).
5. Still to check when each feature is built: the in-room search UI, loading older
   messages, the member list, photos (`ChatLogContentImages`), and how a sent message shows
   up for send confirmation.
