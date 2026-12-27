// 릴리즈 빌드에서는 콘솔 창을 띄우지 않는다.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod hotkey;
mod monitor;
mod platform;
mod power;
mod tray;

use app::{App, Command};
use hotkey::Hotkeys;
use monitor::SystemMonitor;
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
    let hotkeys = Hotkeys::register();
    if !hotkeys.can_restore() {
        eprintln!("[경고] 비상 복구 단축키를 쓸 수 없어 자동 감지를 끄고 시작합니다.");
        app.toggle_auto_detect();
    }
    let tray = Tray::new(app.state())?;
    let monitor = SystemMonitor::start()?;
    run_event_loop(|is_tick| {
        if !process_events(&mut app, &tray, &hotkeys) {
            return false;
        }
        if is_tick {
            let snapshot = monitor.snapshot(app.connected_monitors());
            if let Err(e) = app.tick(&snapshot) {
                eprintln!("[경고] {e}");
            }
            tray.sync(app.state());
        }
        true
    })
}

/// 대기 중인 이벤트를 모두 처리하고, 계속 실행할지 여부를 반환한다.
fn process_events(app: &mut App, tray: &Tray, hotkeys: &Hotkeys) -> bool {
    while let Some(command) = hotkeys.poll().or_else(|| tray.poll()) {
        let result = match command {
            Command::SelectMode(mode) => app.select_mode(mode),
            Command::ToggleAutoDetect => {
                app.toggle_auto_detect();
                Ok(())
            }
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

/// `on_event`의 인자는 주기 점검(1초) 시점인지 여부다.
#[cfg(target_os = "windows")]
fn run_event_loop(mut on_event: impl FnMut(bool) -> bool) -> Result<(), String> {
    use std::{io::Error, ptr::null_mut};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, GetMessageW, KillTimer, SetTimer, TranslateMessage, MSG, WM_TIMER,
    };

    const TICK_MS: u32 = 1000;

    let timer = unsafe { SetTimer(null_mut(), 0, TICK_MS, None) };
    if timer == 0 {
        return Err(format!("감시 타이머 시작 실패: {}", Error::last_os_error()));
    }
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    let result = loop {
        match unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } {
            0 => break Ok(()),
            -1 => break Err(format!("메시지 루프 오류: {}", Error::last_os_error())),
            _ => unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            },
        }
        let is_tick = msg.message == WM_TIMER && msg.hwnd.is_null() && msg.wParam == timer;
        if !on_event(is_tick) {
            break Ok(());
        }
    };
    unsafe { KillTimer(null_mut(), timer) };
    result
}

// Phase 3에서 NSApplication 이벤트 루프로 구현 예정.
#[cfg(target_os = "macos")]
fn run_event_loop(_on_event: impl FnMut(bool) -> bool) -> Result<(), String> {
    Err("macOS 이벤트 루프는 Phase 3에서 구현 예정입니다.".into())
}
