<p align="center">
  <strong>English</strong> | <a href="./README.ko.md">한국어</a>
</p>

# OpenClam

[![Latest Release](https://img.shields.io/github/v/release/auleo732/OpenClam?color=008996&label=Download)](https://github.com/auleo732/OpenClam/releases/latest)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](./LICENSE)
[![Built with Rust](https://img.shields.io/badge/Built%20with-Rust-orange.svg)](https://www.rust-lang.org/)
[![Platform](https://img.shields.io/badge/Platform-Windows%2010%2F11%20%7C%20macOS-lightgrey.svg)](#download--run)

**Keep your laptop lid open for better cooling while turning off only the screen.**  
OpenClam is an ultra-lightweight (~450 KB zipped, zero-install, no external DLLs) Rust system tray utility built for **open-clamshell setups**, **24/7 unattended AI agent runs**, and **remote desktop privacy (RustDesk)**.

> **[Download Latest Release (Windows x64 — ~450 KB, No Install)](https://github.com/auleo732/OpenClam/releases/latest)**

<p align="center">
  <img src="./assets/preview.svg" alt="OpenClam Preview" width="100%" />
</p>

---

## Why OpenClam?

- **Cooler than closed-lid clamshell mode:** Laptops vent heat through the keyboard deck. Keep the lid open and dim/turn off only the screen.
- **24/7 AI Agent unattended runs:** Prevent OS sleep (`keepawake`) while keeping the display off and monitoring live CPU temperature in the tray menu.
- **Remote privacy without breaking screen capture:** When **RustDesk** runs, OpenClam blacks out the physical display (`WDA_EXCLUDEFROMCAPTURE` on Windows) and locks local keyboard/mouse input while remote control continues normally.
- **Zero-config laptop & desktop auto-detection:** Automatically detects whether a built-in laptop panel exists — dual-monitor desktops are never blacked out unexpectedly, and manual Monitor Mode acts as a single-screen focus mode.

---

## 3 Core Modes

Right-click the system tray icon to toggle any mode (click again to return to normal):

| Mode | Best For | What It Does |
| --- | --- | --- |
| **Monitor Mode** | External monitor / Focus work | **Laptop:** Blacks out the built-in panel & confines cursor to external monitor(s).<br>**Dual-monitor Desktop:** Blacks out secondary monitor(s) & confines cursor to your primary display. |
| **Agent Mode** | 24/7 AI agents, servers, renders | Turns off the display, blocks system sleep (`keepawake`), and shows live CPU temperature. |
| **Remote Privacy Mode** | RustDesk / Remote access | Blacks out the physical screen (remote viewers still see the desktop) and locks local keyboard & mouse input. |

### Auto-Detection
When **Auto-Detect** is enabled:
- **Laptops:** Connecting an external monitor automatically enters **Monitor Mode**.
- **Desktops:** Never auto-blacks out screens when multiple monitors are connected, while **RustDesk auto-detection still works**.
- **RustDesk:** Launching RustDesk automatically enables **Remote Privacy Mode** and restores your previous state when RustDesk closes.

---

## One-Handed Hotkeys & Built-In Recorder

| Windows | macOS | Action |
| --- | --- | --- |
| `Ctrl + Alt + Q` | `Control + Option + Q` | Toggle Display Off / On |
| `Ctrl + Alt + W` | `Control + Option + W` | **Emergency Restore** — immediately releases curtain, cursor lock, input lock, and sleep block |

### Change Hotkeys Inside the App (No Config Editing Needed)
Right-click tray icon → **Hotkey Settings**:
1. Click **Change Display Toggle Key...** or **Change Emergency Restore Key...**
2. Press any key combination you want (`Ctrl`/`Alt`/`Shift`/`Win` + `A–Z`, `0–9`, `F1–F12`, `Space`, `Tab`, `~`) — applied and saved immediately without restart (`Esc` to cancel).
3. Click **Reset to Default (`Ctrl+Alt+Q / W`)** anytime.

---

## 4-Layer Safety Net (Never Get Locked Out)

1. **Emergency Hotkey Bypass:** Even while local keyboard & mouse are locked in Remote Privacy Mode, your emergency hotkey (`Ctrl+Alt+W`) always passes through to unlock everything in 1 second.
2. **Remote Input Always Allowed:** Injected remote inputs (RustDesk) pass through untouched so you can disable the mode from the remote tray menu.
3. **3–5s Auto-Restore Grace Period:** If an external monitor is unplugged while hidden/off, OpenClam automatically restores your internal display after 3–5 seconds (configurable in the tray menu).
4. **OS Kernel Escape:** `Ctrl+Alt+Del` on Windows is never blocked, and quitting OpenClam always restores display, cursor, and input hooks cleanly. If the emergency hotkey fails to register, auto-detect and local input lock are disabled automatically for safety.

---

## Download & Run

### Windows (Pre-built Binary — Recommended)
1. Download **`OpenClam-Windows-x64.zip`** from the **[Latest Release](https://github.com/auleo732/OpenClam/releases/latest)**.
2. Extract and run `openclam.exe` (no installation, no external DLLs required).
3. Look for the teal OpenClam icon in the system tray (bottom-right).
4. For a visual beginner guide (Korean), open `OpenClam_Guide.html` included in the zip.

> **About Windows SmartScreen:** Because this is a free, open-source personal build without a paid code-signing certificate, Windows may show *"Windows protected your PC"* on first launch. Click **More info → Run anyway**. All release binaries are built transparently by [GitHub Actions](./.github/workflows/release.yml) directly from this repository's source code.

### Build from Source (Windows / macOS)
Requires [Rust](https://rustup.rs) (Stable):

```bash
git clone https://github.com/auleo732/OpenClam.git
cd OpenClam
cargo build --release
```

- **Windows:** `target\release\openclam.exe` (Windows 10 2004+ / Windows 11)
- **macOS:** `target/release/openclam` (grant **System Settings → Privacy & Security → Accessibility** permission)

---

## Configuration File

Settings are saved automatically when changed from the tray menu:
- **Windows:** `%APPDATA%\OpenClam\config.toml`
- **macOS:** `~/Library/Application Support/OpenClam/config.toml`

```toml
auto_detect = true
grace_period_secs = 3
start_keepawake = false
toggle_hotkey = "Ctrl+Alt+Q"
restore_hotkey = "Ctrl+Alt+W"
```

---

## License

Released under the [MIT License](./LICENSE).
