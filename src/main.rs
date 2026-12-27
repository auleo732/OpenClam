// 릴리즈 빌드에서는 콘솔 창을 띄우지 않는다.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod hotkey;
mod platform;
mod power;
mod tray;

use app::{App, Command};
use hotkey::Hotkeys;
use tray::Tray;

fn main() {
    if let Err(e) = run() {
        eprintln!("[오류] {e}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let mut app = App::new(
        platform::create_controller(),
        Box::new(power::PowerManager::default()),
    );
    let tray = Tray::new()?;
    let hotkeys = Hotkeys::register();
    run_event_loop(|| process_events(&mut app, &tray, &hotkeys))
}

/// 대기 중인 이벤트를 모두 처리하고, 계속 실행할지 여부를 반환한다.
fn process_events(app: &mut App, tray: &Tray, hotkeys: &Hotkeys) -> bool {
    while let Some(command) = hotkeys.poll().or_else(|| tray.poll()) {
        let result = match command {
            Command::ToggleDisplay => app.toggle_display(),
            Command::ToggleKeepAwake => app.toggle_keepawake(),
            Command::EmergencyRestore => app.emergency_restore(),
            Command::Quit => return false,
        };
        if let Err(e) = result {
            eprintln!("[경고] {e}");
        }
        tray.sync(app.state());
    }
    true
}

#[cfg(target_os = "windows")]
fn run_event_loop(mut on_event: impl FnMut() -> bool) -> Result<(), String> {
    use std::ptr::null_mut;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, GetMessageW, TranslateMessage, MSG,
    };

    let mut msg: MSG = unsafe { std::mem::zeroed() };
    loop {
        match unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } {
            0 => return Ok(()),
            -1 => {
                return Err(format!(
                    "메시지 루프 오류: {}",
                    std::io::Error::last_os_error()
                ))
            }
            _ => unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            },
        }
        if !on_event() {
            return Ok(());
        }
    }
}

// Phase 3에서 NSApplication 이벤트 루프로 구현 예정.
#[cfg(target_os = "macos")]
fn run_event_loop(_on_event: impl FnMut() -> bool) -> Result<(), String> {
    Err("macOS 이벤트 루프는 Phase 3에서 구현 예정입니다.".into())
}
