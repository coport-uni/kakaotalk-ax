# kakaotalk-ax

[![CI](https://github.com/HyunSeob/kakaotalk-ax/actions/workflows/ci.yml/badge.svg)](https://github.com/HyunSeob/kakaotalk-ax/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/HyunSeob/kakaotalk-ax)](https://github.com/HyunSeob/kakaotalk-ax/releases/latest)
[![crates.io](https://img.shields.io/crates/v/kakaotalk-ax)](https://crates.io/crates/kakaotalk-ax)
![Platform](https://img.shields.io/badge/platform-macOS%20%7C%20Windows-lightgrey)
![MCP](https://img.shields.io/badge/MCP-server-blue)
[![License: MIT](https://img.shields.io/github/license/HyunSeob/kakaotalk-ax)](LICENSE)

`kax` is a single native binary, used as a command-line tool (CLI) or as an MCP server, that
browses chat rooms, reads messages and photos, searches, and sends messages through the
official KakaoTalk app on macOS and Windows.

The one `kax` executable calls the operating system directly: Accessibility (AX),
ScreenCaptureKit and Vision OCR on macOS, and the Win32 API and WinRT OCR on Windows. The
release binary needs no Python, Xcode or Rust toolchain. `kax` never reads KakaoTalk's
database, process memory or network traffic.

## Quick Start: this fork on Windows, connected to Claude

This fork (`coport-uni/kakaotalk-ax`) adds Windows fixes that the original release does not
have yet, among them reliable photo reading. The install scripts below download the original
release, so build this fork from source instead. What the fork changed, and how each change
was checked, is recorded in [`docs/fork_worklog.md`](docs/fork_worklog.md).

`kax` is an **MCP server**: a small program that Claude starts on your PC and calls as a set
of tools (the Model Context Protocol is the standard way to do that). `kax` drives the
KakaoTalk window on the same PC, so it must run on the computer where KakaoTalk is open.

![Quick Start output: kax finds KakaoTalk and Claude Code reports the server as connected](docs/media/quickstart_terminal.png)

*Output of the commands below from a fresh clone. The user folder is shown as `C:\Users\<user>`.*

**You need**

- Windows 10 or 11, with the official KakaoTalk PC app open and logged in, in the same
  desktop session.
- The optical character recognition (OCR) part of the Korean language pack, in Windows
  Settings under language and region. `kax` uses it to read the room list and photos.
- [Rust](https://rustup.rs) (stable) and the Visual Studio 2022 Build Tools with the C++
  workload, which provide the linker. To install the Build Tools, run this in an
  administrator PowerShell:
  ```powershell
  winget install --id Microsoft.VisualStudio.2022.BuildTools -e --override "--passive --wait --norestart --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
  ```
- Claude Code, or the Claude Desktop app, on the same PC.

**1. Build and install `kax`**

```powershell
git clone --recurse-submodules https://github.com/coport-uni/kakaotalk-ax.git
cd kakaotalk-ax
cargo install --path . --locked
kax build
kax status
```

`cargo install` puts `kax.exe` in `%USERPROFILE%\.cargo\bin`, which `rustup` adds to `PATH`.
`kax build` should report `"status": "built"`, and `kax status` should report
`"status": "ok"` with the KakaoTalk process id. `items` lists the open chat windows.

**2a. Connect it to Claude Code** (the CLI and the VS Code extension)

If the `claude` command is missing, install the CLI first with
`irm https://claude.ai/install.ps1 | iex` and open a new terminal. Then, from the
`kakaotalk-ax` folder:

```powershell
claude mcp add --scope user --transport stdio kakaotalk-ax -- "$env:USERPROFILE\.cargo\bin\kax.exe" mcp
claude mcp list
New-Item -ItemType Directory -Force "$env:USERPROFILE\.claude\skills" | Out-Null
Copy-Item -Recurse skills\kakaotalk-ax "$env:USERPROFILE\.claude\skills\kakaotalk-ax"
```

- `claude mcp add` registers the server for all your projects (`--scope user`).
  `claude mcp list` should end with `√ Connected`, and `/mcp` inside a session shows the
  same.
- The copied folder is the **skill**: instructions that teach Claude how to use the tools
  safely. It covers stopping on rooms with the same name, giving each send an
  `operation_id`, and never working around a blocked call. Claude Code watches
  `%USERPROFILE%\.claude\skills`; if a running session does not show the skill, run
  `/reload-skills`.
- Try it with a request such as "Read the last 5 messages of my own chat in KakaoTalk."
  KakaoTalk labels that chat `나와의 채팅` ("chat with myself").

**2b. Or connect it to Claude Desktop**

In Claude Desktop, open Settings, then Developer, then **Edit Config**. This opens
`%APPDATA%\Claude\claude_desktop_config.json`. Add the server with the full path, then quit
Claude Desktop completely and start it again:

```json
{
  "mcpServers": {
    "kakaotalk-ax": {
      "command": "C:\\Users\\<user>\\.cargo\\bin\\kax.exe",
      "args": ["mcp"]
    }
  }
}
```

To add the skill there, zip the `skills\kakaotalk-ax` folder and upload it as described in
[Use skills in Claude](https://support.claude.com/en/articles/12512180-use-skills-in-claude).

**Not on claude.ai in the browser.** Its custom connectors reach a server over the internet
from Anthropic's cloud. `kax` is a local program that controls your desktop. Exposing it to
the internet would let anyone who reaches it read and send your KakaoTalk messages.

**Before you use it**

- Opening a room marks its messages as read. Try things in your own chat first.
- Keep your hands off the keyboard and mouse while a call runs. Your input stops the call
  with `user_input_active`, which is a safety check, not a fault.
- Approve each `kakaotalk_ax_send` call yourself. Do not choose "always allow" for it in
  Claude's permission prompt.
- Keep the KakaoTalk main window open, not minimized, when Claude lists, searches or opens
  rooms. Otherwise the call stops with `main_window_not_visible`.

## Install the Original Release

The scripts and commands in this section install the original project's release
(`HyunSeob/kakaotalk-ax`), which does not have this fork's Windows fixes. To use the fork,
follow the Quick Start above.

### macOS (Apple Silicon and Intel, Universal Binary)

In System Settings, give the terminal or agent that runs `kax` the **Accessibility**
permission. Reading photos (`read_attachment`) and friend profile thumbnails
(`friend_avatar`) also need macOS 14.2 or later and the **Screen Recording** permission.

```bash
curl -fsSL https://raw.githubusercontent.com/hyunseob/kakaotalk-ax/main/install.sh | bash
```

Open a new terminal window after the install and check it:

```bash
kax status
```

- `install.sh` downloads the Universal binary and `checksums.txt` from GitHub Releases,
  checks the SHA-256 hash, and installs `kax` to `~/.local/bin/kax`. If needed, it adds
  that folder to `PATH` in `~/.zshrc` or `~/.bash_profile`.
- To run `kax` in the current terminal right away, run
  `export PATH="$HOME/.local/bin:$PATH"`.
- To keep the installer from editing your shell startup files, set `KAX_NO_MODIFY_PATH=1`:
  ```bash
  curl -fsSL https://raw.githubusercontent.com/hyunseob/kakaotalk-ax/main/install.sh | KAX_NO_MODIFY_PATH=1 bash
  ```

### Windows (x64)

You need Windows 10 or 11 with the official KakaoTalk PC app running in the same desktop
session. To browse the room list and read text in photos, install the **optical character
recognition** feature of the Korean language pack in Windows Settings.

```powershell
irm https://raw.githubusercontent.com/hyunseob/kakaotalk-ax/main/install.ps1 | iex
kax build
kax status
```

`install.ps1` checks the SHA-256 hash and installs `kax` to
`%LOCALAPPDATA%\kakaotalk-ax\bin\kax.exe`.

### With Cargo

```bash
cargo install --locked --git https://github.com/HyunSeob/kakaotalk-ax.git
# or the version published on crates.io:
cargo install --locked kakaotalk-ax
```

### Moving the Send Journal from the Old Python Version

Stop the old CLI and MCP server first. The first time the Rust version runs `send_message`
or `send_result`, it moves the old send records over once, automatically. The old records
are in `~/.config/kakaotalk-reader/ax-send-operations` or
`%LOCALAPPDATA%\kakaotalk-ax\ax-send-operations`. To move them by hand, run:

```bash
kax migrate-journal
```

If the result is `partial`, restore the damaged original records from a backup and run the
command again. Sends and lookups for the affected `operation_id` values resume only after
that.

## CLI

```bash
kax status
kax ax-windows
kax ax-read --window-title 'Exact room name' --limit 50
kax ax-call read_many --args-file /absolute/path/arguments.json
kax ax-call send_message --args-file /absolute/path/send.json
kax ax-call send_result --args-file /absolute/path/result.json
```

`ax-call` takes its arguments from a file that holds one UTF-8 JSON object. Put user text in
that JSON file, not in shell arguments. The arguments, return fields and error codes of all
18 methods are in the [AX API reference](skills/kakaotalk-ax/references/ax-api.md), which is
written in Korean.

## MCP Server

`kax mcp` runs a stdio MCP server from the same executable. If a desktop client cannot find
`kax`, set `command` to its absolute path. Find the path with `command -v kax` on macOS or
`(Get-Command kax).Source` on Windows.

```json
{
  "mcpServers": {
    "kakaotalk-ax": {
      "command": "kax",
      "args": ["mcp"]
    }
  }
}
```

| Area | What it does | MCP tool | Platform |
|---|---|---|---|
| Windows and rooms | List the open chat windows | `kakaotalk_ax_windows` | Both |
| Windows and rooms | List chat rooms, with `scroll` and `folder` | `kakaotalk_ax_rooms` | Both (`scroll` and `folder`: macOS) |
| Windows and rooms | List chat room folders | `kakaotalk_ax_folders` | macOS |
| Windows and rooms | Search rooms in the app, or clear the search | `kakaotalk_ax_search_rooms` | Both |
| Windows and rooms | Open a room, or close a window | `kakaotalk_ax_open` / `kakaotalk_ax_close` | Both |
| Windows and rooms | List the members of a group room | `kakaotalk_ax_members` | macOS |
| Friends | Read and search the friend list, or get a profile thumbnail | `kakaotalk_ax_friends` / `kakaotalk_ax_friend_avatar` | macOS |
| Friends | Open a one-to-one chat from the friend list | `kakaotalk_ax_open_friend` | macOS |
| Reading and search | Read one room, or several rooms | `kakaotalk_ax_read` / `kakaotalk_ax_read_many` | Both |
| Reading and search | Load earlier messages | `kakaotalk_ax_load_more` | Both |
| Reading and search | Read an image attachment | `kakaotalk_ax_read_attachment` | Both |
| Reading and search | Search messages, or close the search | `kakaotalk_ax_search` / `kakaotalk_ax_close_search` | Both |
| Sending | Send a message, or check the result | `kakaotalk_ax_send` / `kakaotalk_ax_send_result` | Both |

There are 18 AX tools in all. The rules an agent should follow are in the
[KakaoTalk agent skill](skills/kakaotalk-ax/SKILL.md), which is written in Korean.

## Sending Messages Safely

- **Explicit target and idempotency.** Choose one `operation_id` per request (1 to 128
  letters, digits or `_.:-`) and keep it. Just before sending, `kax` records it with a hash
  of the text in a file only you can read (`0600`). A message is never sent twice with the
  same ID. Reusing an ID for another room or another text is rejected.
- **Exact target check.** Rooms with the same name, an existing draft, or an unclear target
  stop the call at once. For your own chat, use `require_self=true` in both `open_room` and
  `send_message`. On Windows, `kax` needs the exact title of a window that is already open
  (`GetWindowTextW`). It also checks for login, a locked screen, modal dialogs and user
  input (`user_input_active`).
- **A friend you have never messaged one to one (macOS).** If the room is not in the chat
  list, `open_room` stops with `room_not_in_exposed_list`. Open the one-to-one window with
  `open_friend_chat`, then call `send_message` right away with the `windowTitle` it returns.
- **What a result means.** `observed_in_ax` means the window showed a new message row and an
  empty input box. It does not confirm the sender, delivery to the server, or that anyone
  read it. After `outcome_unknown` or a timeout, do not send again with a new ID. Look up the
  original ID with `send_result` instead.
- **Not supported.** Sending files, editing or deleting messages, and leaving rooms.

## Behaviour and Limits

- **Read range and pages.** By default `read_messages` takes a snapshot of up to the latest
  1000 rows and returns `limit` rows (1 to 500) at a time. For the next page, pass
  `nextOffset` and `snapshotId`. On `snapshot_changed`, read again from the first page. On
  macOS, `from="oldest"` reads in order without the 1000-row limit.
- **Earlier messages and search.** `load_more` and `search_messages` explore a limited part
  of the window and do not promise the whole history (`historyComplete: false`,
  `endOfHistory: null`). On macOS, `search_messages` searches up to the latest 5000 rows.
- **Restoring the macOS window, and sheets.** Room search, folder changes, friend search and
  scrolling are put back as they were when a call ends. If the chat window shows a notice
  sheet, the tool does not press anything on it. It stops with `modal_dialog_present`, and
  the sheet is dismissed only through `close_room(dismiss_modal=...)` when needed.
- **Room lists and the clipboard on Windows.** On Windows, `rooms` and `search_rooms` read
  the list with `PrintWindow` and Korean OCR without opening any room, so they report
  `textExact: false`. Reading and sending use the clipboard and the keyboard focus briefly,
  then restore both.
- **Time limits on macOS.** `KAX_READ_TIMEOUT_SECS` (default 8 seconds) detects a stalled
  read, and `KAX_CALL_TIMEOUT_SECS` (default 120 seconds) limits a whole call. Each row
  outside the visible area takes tens of milliseconds, because macOS has to create its
  accessibility cell.

The [AX API reference](skills/kakaotalk-ax/references/ax-api.md) covers the details. These
include room type prefixes, one-way channel windows, message metadata, `load_more` options,
the rules of `friends`, `open_friend_chat` and `friend_avatar`, and every `reason` error
code.

## Development and Testing

```bash
cargo test
```

The unit tests need no logged-in app. They check the behaviour on both operating systems with
a mock Win32 API and clipboard, a synthetic accessibility tree, and journal migration tests.
This fork's lint and live-test rules are in [`CLAUDE.md`](CLAUDE.md).

## License

[MIT](LICENSE). You are responsible for following KakaoTalk's terms of use and for how you
handle other people's conversations.
