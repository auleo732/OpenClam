// 릴리즈 빌드에서는 콘솔 창을 띄우지 않는다.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod config;
mod hotkey;
mod monitor;
mod platform;
mod power;
mod tray;

use std::path::PathBuf;

use app::{App, Command};
use config::{AppConfig, DEFAULT_RESTORE_HOTKEY, DEFAULT_TOGGLE_HOTKEY};
use hotkey::Hotkeys;
use monitor::SystemMonitor;
use tray::Tray;

fn main() {
    if let Err(e) = run() {
        eprintln!("[오류] {e}");
        std::process::exit(1);
    }
}

/// 사용자 설정과 저장 위치.
struct Settings {
    config: AppConfig,
    path: Option<PathBuf>,
}

impl Settings {
    fn load() -> Self {
        let path = config::default_path();
        if path.is_none() {
            eprintln!("[경고] 설정 경로를 찾지 못해 설정이 저장되지 않습니다.");
        }
        let config = path
            .as_deref()
            .map(AppConfig::load_or_default)
            .unwrap_or_default();
        Self { config, path }
    }

    fn save(&self) -> Result<(), String> {
        match &self.path {
            Some(path) => self.config.save(path),
            None => Ok(()),
        }
    }
}

fn run() -> Result<(), String> {
    init_platform()?;
    let platform = platform::create_controller();
    let notice = platform.permission_notice();
    if let Some(notice) = &notice {
        eprintln!("[안내] {notice}");
    }
    let mut settings = Settings::load();
    let mut app = App::new(platform, Box::new(power::PowerManager::default()));
    if let Err(e) = app.apply_config(&settings.config) {
        eprintln!("[경고] {e}");
    }
    let mut hotkeys = None;
    register_hotkeys(&mut app, &mut hotkeys, &settings.config);
    let tray = Tray::new(
        app.state(),
        notice.as_deref(),
        hotkeys.as_ref().and_then(Hotkeys::toggle_label),
        hotkeys.as_ref().and_then(Hotkeys::restore_label),
    )?;
    let monitor = SystemMonitor::start()?;
    run_event_loop(|is_tick| {
        if !process_events(&mut app, &tray, &mut hotkeys, &mut settings) {
            return false;
        }
        if is_tick {
            let snapshot = monitor.snapshot(app.connected_monitors());
            if let Err(e) = app.tick(&snapshot) {
                eprintln!("[경고] {e}");
            }
            sync_tray(&tray, &app, &hotkeys);
        }
        true
    })
}

fn sync_tray(tray: &Tray, app: &App, hotkeys: &Option<Hotkeys>) {
    tray.sync(
        app.state(),
        hotkeys.as_ref().and_then(Hotkeys::toggle_label),
        hotkeys.as_ref().and_then(Hotkeys::restore_label),
    );
}

/// 비상 복구 수단이 없으면 자동 감지를 끄고 입력을 잠그지 않는다.
fn apply_hotkeys(app: &mut App, hotkeys: &Hotkeys, auto_detect: bool) {
    match hotkeys.restore_hotkey_win_vk() {
        Some((modifiers, vk)) if hotkeys.can_restore() => {
            app.configure_emergency_hotkey(modifiers, vk);
            app.set_input_lock_allowed(true);
            app.set_auto_detect(auto_detect);
        }
        _ => {
            eprintln!("[경고] 비상 복구 단축키를 쓸 수 없어 자동 감지와 입력 잠금을 끕니다.");
            app.set_input_lock_allowed(false);
            app.disable_auto_detect();
        }
    }
}

/// 기존 단축키를 먼저 해제한 뒤 설정값으로 등록한다.
fn register_hotkeys(app: &mut App, hotkeys: &mut Option<Hotkeys>, config: &AppConfig) {
    *hotkeys = None;
    let registered = Hotkeys::register(&config.toggle_hotkey, &config.restore_hotkey);
    apply_hotkeys(app, &registered, config.auto_detect);
    *hotkeys = Some(registered);
}

#[derive(Clone, Copy)]
enum HotkeyTarget {
    Toggle,
    Restore,
}

/// 새 단축키를 입력받아 적용한다. 취소하거나 등록에 실패하면 기존 설정을 유지한다.
fn change_hotkey(
    app: &mut App,
    hotkeys: &mut Option<Hotkeys>,
    settings: &mut Settings,
    target: HotkeyTarget,
) -> Result<(), String> {
    // 전역 단축키가 살아 있으면 입력 창이 해당 키를 받지 못한다.
    *hotkeys = None;
    let mut config = settings.config.clone();
    let (title, current, forbidden) = match target {
        HotkeyTarget::Toggle => (
            "화면 끄기 / 켜기",
            &mut config.toggle_hotkey,
            &config.restore_hotkey,
        ),
        HotkeyTarget::Restore => (
            "비상 복구",
            &mut config.restore_hotkey,
            &config.toggle_hotkey,
        ),
    };
    let spec = match app.capture_hotkey(title, current, forbidden) {
        Ok(Some(spec)) => spec,
        other => {
            register_hotkeys(app, hotkeys, &settings.config);
            return other.map(drop);
        }
    };
    current.clone_from(&spec);

    let candidate = Hotkeys::register(&config.toggle_hotkey, &config.restore_hotkey);
    let registered = match target {
        HotkeyTarget::Toggle => candidate.can_toggle(),
        HotkeyTarget::Restore => candidate.can_restore(),
    };
    if !registered {
        drop(candidate);
        register_hotkeys(app, hotkeys, &settings.config);
        return Err(format!(
            "{spec} 단축키를 등록할 수 없어 기존 설정을 유지합니다."
        ));
    }
    apply_hotkeys(app, &candidate, config.auto_detect);
    *hotkeys = Some(candidate);
    settings.config = config;
    settings.save()
}

/// 대기 중인 이벤트를 모두 처리하고, 계속 실행할지 여부를 반환한다.
fn process_events(
    app: &mut App,
    tray: &Tray,
    hotkeys: &mut Option<Hotkeys>,
    settings: &mut Settings,
) -> bool {
    while let Some(command) = hotkeys
        .as_ref()
        .and_then(Hotkeys::poll)
        .or_else(|| tray.poll())
    {
        let result = match command {
            Command::SelectMode(mode) => app.select_mode(mode),
            Command::ToggleAutoDetect => {
                app.toggle_auto_detect();
                settings.config.auto_detect = app.state().is_auto_detect;
                settings.save()
            }
            Command::ToggleDisplay => app.toggle_display(),
            Command::ToggleKeepAwake => app.toggle_keepawake().and_then(|()| {
                settings.config.start_keepawake = app.state().is_keepawake_enabled;
                settings.save()
            }),
            Command::EmergencyRestore => app.emergency_restore(),
            Command::CaptureToggleHotkey => {
                change_hotkey(app, hotkeys, settings, HotkeyTarget::Toggle)
            }
            Command::CaptureRestoreHotkey => {
                change_hotkey(app, hotkeys, settings, HotkeyTarget::Restore)
            }
            Command::ResetHotkeys => {
                settings.config.toggle_hotkey = DEFAULT_TOGGLE_HOTKEY.to_string();
                settings.config.restore_hotkey = DEFAULT_RESTORE_HOTKEY.to_string();
                let saved = settings.save();
                register_hotkeys(app, hotkeys, &settings.config);
                saved
            }
            Command::SetGracePeriod(secs) => {
                app.set_grace_period(secs);
                settings.config.grace_period_secs = app.state().grace_period_secs;
                settings.save()
            }
            Command::Quit => return false,
        };
        if let Err(e) = result {
            eprintln!("[경고] {e}");
        }
        sync_tray(tray, app, hotkeys);
    }
    true
}

#[cfg(target_os = "windows")]
fn init_platform() -> Result<(), String> {
    Ok(())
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

/// 트레이 아이콘을 만들기 전에 NSApplication이 준비되어야 한다.
#[cfg(target_os = "macos")]
fn init_platform() -> Result<(), String> {
    cocoa::init()
}

/// 트레이 클릭과 단축키가 전달되도록 Cocoa 이벤트를 짧은 간격으로 꺼내 처리한다.
#[cfg(target_os = "macos")]
fn run_event_loop(mut on_event: impl FnMut(bool) -> bool) -> Result<(), String> {
    use std::time::{Duration, Instant};

    const TICK: Duration = Duration::from_secs(1);
    const WAIT_SECS: f64 = 0.1;

    let mut last_tick = Instant::now();
    loop {
        cocoa::pump(WAIT_SECS);
        let is_tick = last_tick.elapsed() >= TICK;
        if is_tick {
            last_tick = Instant::now();
        }
        if !on_event(is_tick) {
            return Ok(());
        }
    }
}

/// 추가 의존성 없이 Objective-C 런타임으로 최소한의 AppKit 호출만 한다.
#[cfg(target_os = "macos")]
mod cocoa {
    use std::{
        ffi::{c_char, c_void, CStr},
        mem::transmute,
    };

    type Id = *mut c_void;
    type Sel = *const c_void;

    const ACTIVATION_POLICY_ACCESSORY: isize = 1;

    #[link(name = "objc")]
    extern "C" {
        fn objc_getClass(name: *const c_char) -> Id;
        fn sel_registerName(name: *const c_char) -> Sel;
        fn objc_msgSend();
        fn objc_autoreleasePoolPush() -> *mut c_void;
        fn objc_autoreleasePoolPop(pool: *mut c_void);
    }

    #[link(name = "AppKit", kind = "framework")]
    extern "C" {}

    #[link(name = "Foundation", kind = "framework")]
    extern "C" {
        static NSDefaultRunLoopMode: Id;
    }

    fn selector(name: &CStr) -> Sel {
        unsafe { sel_registerName(name.as_ptr()) }
    }

    unsafe fn send(receiver: Id, name: &CStr) -> Id {
        let call: unsafe extern "C" fn(Id, Sel) -> Id =
            unsafe { transmute(objc_msgSend as unsafe extern "C" fn()) };
        unsafe { call(receiver, selector(name)) }
    }

    fn application() -> Id {
        unsafe {
            send(
                objc_getClass(c"NSApplication".as_ptr()),
                c"sharedApplication",
            )
        }
    }

    /// Dock에 아이콘이 없는 메뉴 막대 앱으로 초기화한다.
    pub fn init() -> Result<(), String> {
        let app = application();
        if app.is_null() {
            return Err("macOS 앱 초기화에 실패했습니다.".into());
        }
        unsafe {
            let set_policy: unsafe extern "C" fn(Id, Sel, isize) -> bool =
                transmute(objc_msgSend as unsafe extern "C" fn());
            set_policy(
                app,
                selector(c"setActivationPolicy:"),
                ACTIVATION_POLICY_ACCESSORY,
            );
            send(app, c"finishLaunching");
        }
        Ok(())
    }

    /// 최대 `wait_secs`초 기다렸다가 쌓인 이벤트를 모두 처리한다.
    pub fn pump(wait_secs: f64) {
        unsafe {
            let pool = objc_autoreleasePoolPush();
            let app = application();
            let date_after: unsafe extern "C" fn(Id, Sel, f64) -> Id =
                transmute(objc_msgSend as unsafe extern "C" fn());
            let next_event: unsafe extern "C" fn(Id, Sel, u64, Id, Id, bool) -> Id =
                transmute(objc_msgSend as unsafe extern "C" fn());
            let send_event: unsafe extern "C" fn(Id, Sel, Id) =
                transmute(objc_msgSend as unsafe extern "C" fn());

            let mut until = date_after(
                objc_getClass(c"NSDate".as_ptr()),
                selector(c"dateWithTimeIntervalSinceNow:"),
                wait_secs,
            );
            loop {
                let event = next_event(
                    app,
                    selector(c"nextEventMatchingMask:untilDate:inMode:dequeue:"),
                    u64::MAX,
                    until,
                    NSDefaultRunLoopMode,
                    true,
                );
                if event.is_null() {
                    break;
                }
                send_event(app, selector(c"sendEvent:"), event);
                // 남은 이벤트는 기다리지 않고 꺼낸다.
                until = std::ptr::null_mut();
            }
            objc_autoreleasePoolPop(pool);
        }
    }
}
