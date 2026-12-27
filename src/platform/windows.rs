use std::{
    cell::{Cell, RefCell},
    io,
    mem::{size_of, zeroed},
    ptr::{null, null_mut},
    sync::atomic::{AtomicU32, Ordering},
    thread,
    time::Duration,
};

use windows_sys::{
    core::{w, PCWSTR},
    Win32::{
        Devices::Display::{
            DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QueryDisplayConfig,
            DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED,
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS,
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED, DISPLAYCONFIG_SOURCE_DEVICE_NAME,
            QDC_ONLY_ACTIVE_PATHS,
        },
        Foundation::{
            BOOL, ERROR_CLASS_ALREADY_EXISTS, HWND, LPARAM, LRESULT, RECT, TRUE, WPARAM,
        },
        Graphics::Gdi::{
            BeginPaint, DrawTextW, EndPaint, EnumDisplayMonitors, FillRect, GetMonitorInfoW,
            GetStockObject, InvalidateRect, SelectObject, SetBkMode, SetTextColor, BLACK_BRUSH,
            DEFAULT_GUI_FONT, DT_CENTER, DT_NOPREFIX, DT_WORDBREAK, HDC, HMONITOR, MONITORINFO,
            MONITORINFOEXW, PAINTSTRUCT, TRANSPARENT, WHITE_BRUSH,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2},
            Input::KeyboardAndMouse::{
                mouse_event, GetAsyncKeyState, GetKeyState, SetFocus, MOUSEEVENTF_MOVE,
                VIRTUAL_KEY, VK_CONTROL, VK_ESCAPE, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN,
                VK_MENU, VK_RCONTROL, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT,
            },
            WindowsAndMessaging::{
                CallNextHookEx, ClipCursor, CreateWindowExW, DefWindowProcW, DestroyWindow,
                DispatchMessageW, GetClientRect, GetMessageW, GetSystemMetrics, LoadCursorW,
                PostMessageW, PostQuitMessage, RegisterClassW, SetForegroundWindow,
                SetLayeredWindowAttributes, SetWindowDisplayAffinity, SetWindowPos,
                SetWindowsHookExW, ShowWindow, TranslateMessage, UnhookWindowsHookEx, HC_ACTION,
                HHOOK, HWND_BROADCAST, HWND_TOPMOST, IDC_ARROW, KBDLLHOOKSTRUCT, LLKHF_INJECTED,
                LLKHF_UP, LLMHF_INJECTED, LWA_ALPHA, MONITORINFOF_PRIMARY, MSG, MSLLHOOKSTRUCT,
                SC_KEYMENU, SC_MONITORPOWER, SM_CXSCREEN, SM_CXVIRTUALSCREEN, SM_CYSCREEN,
                SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SWP_NOACTIVATE,
                SWP_SHOWWINDOW, SW_SHOW, WDA_EXCLUDEFROMCAPTURE, WH_KEYBOARD_LL, WH_MOUSE_LL,
                WM_CLOSE, WM_KEYDOWN, WM_PAINT, WM_SYSCOMMAND, WM_SYSKEYDOWN, WNDCLASSW,
                WS_CAPTION, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
                WS_EX_TRANSPARENT, WS_OVERLAPPED, WS_POPUP, WS_SYSMENU,
            },
        },
    },
};

use super::{MonitorInfo, PlatformController, Rect, MOD_ALT, MOD_CONTROL, MOD_SHIFT, MOD_WIN};
use crate::hotkey::{format_hotkey_spec, same_hotkey, win_vk_to_key_name};

// 훅 콜백에는 사용자 데이터를 넘길 수 없어 전역에 보관한다.
static EMERGENCY_VK: AtomicU32 = AtomicU32::new(0);
static EMERGENCY_MODIFIERS: AtomicU32 = AtomicU32::new(0);

const MONITOR_OFF: LPARAM = 2;
const MONITOR_ON: LPARAM = -1;
/// 단축키/클릭의 잔여 입력으로 화면이 바로 켜지는 것을 방지.
const INPUT_SETTLE_DELAY: Duration = Duration::from_millis(400);
const OVERLAY_CLASS: PCWSTR = w!("OpenClamOverlay");

/// 오버레이 창은 만든 스레드에서만 없앨 수 있으므로 UI 스레드 전용이다.
pub struct WindowsController {
    curtain: Overlay,
    cover: Overlay,
    /// 설치된 (키보드, 마우스) 훅.
    hooks: Cell<Option<(HHOOK, HHOOK)>>,
}

impl WindowsController {
    pub fn new() -> Self {
        // 배율이 다른 모니터에서도 좌표가 실제 픽셀과 일치하도록 한다.
        if unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) } == 0
        {
            eprintln!("[경고] {}", last_error("화면 배율 인식 설정 실패"));
        }
        Self {
            curtain: Overlay::new(true),
            cover: Overlay::new(false),
            hooks: Cell::new(None),
        }
    }

    /// 훅 콜백은 설치한 스레드의 메시지 루프에서 호출된다.
    fn lock_input(&self) -> Result<(), String> {
        if self.hooks.get().is_some() {
            return Ok(());
        }
        unsafe {
            let instance = GetModuleHandleW(null());
            let keyboard = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook), instance, 0);
            if keyboard.is_null() {
                return Err(last_error("키보드 잠금 실패"));
            }
            let mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), instance, 0);
            if mouse.is_null() {
                let error = last_error("마우스 잠금 실패");
                UnhookWindowsHookEx(keyboard);
                return Err(error);
            }
            self.hooks.set(Some((keyboard, mouse)));
        }
        Ok(())
    }

    fn unlock_input(&self) -> Result<(), String> {
        let Some((keyboard, mouse)) = self.hooks.take() else {
            return Ok(());
        };
        // 하나가 실패해도 다른 하나는 반드시 해제한다.
        let keyboard_ok = unsafe { UnhookWindowsHookEx(keyboard) } != 0;
        let mouse_ok = unsafe { UnhookWindowsHookEx(mouse) } != 0;
        if keyboard_ok && mouse_ok {
            Ok(())
        } else {
            Err(last_error("입력 잠금 해제 실패"))
        }
    }
}

impl Drop for WindowsController {
    fn drop(&mut self) {
        let _ = self.unlock_input();
    }
}

impl PlatformController for WindowsController {
    fn turn_off_display(&self) -> Result<(), String> {
        // 훅 설치 중 스레드를 멈추면 Windows가 훅을 조용히 제거할 수 있다.
        if self.hooks.get().is_none() {
            thread::sleep(INPUT_SETTLE_DELAY);
        }
        post_monitor_power(MONITOR_OFF)
    }

    fn restore_display(&self) -> Result<(), String> {
        let result = post_monitor_power(MONITOR_ON);
        // 최신 Windows는 -1 메시지를 무시할 수 있어 1px 왕복 입력으로도 깨운다.
        unsafe {
            mouse_event(MOUSEEVENTF_MOVE, 1, 0, 0, 0);
            mouse_event(MOUSEEVENTF_MOVE, -1, 0, 0, 0);
        }
        result
    }

    fn connected_monitors(&self) -> Vec<MonitorInfo> {
        let mut handles: Vec<HMONITOR> = Vec::new();
        let ok = unsafe {
            EnumDisplayMonitors(
                null_mut(),
                null(),
                Some(collect_monitor),
                &mut handles as *mut Vec<HMONITOR> as LPARAM,
            )
        };
        if ok == 0 {
            return Vec::new();
        }
        let internal = internal_device_names();
        handles
            .into_iter()
            .filter_map(|handle| monitor_info(handle, &internal))
            .collect()
    }

    fn confine_cursor(&self, rect: Option<Rect>) -> Result<(), String> {
        let native = rect.map(|r| RECT {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        });
        let pointer = native.as_ref().map_or(null(), |r| r as *const RECT);
        if unsafe { ClipCursor(pointer) } == 0 {
            return Err(last_error("마우스 가두기 설정 실패"));
        }
        Ok(())
    }

    fn cover_screen(&self, rect: Option<Rect>) -> Result<(), String> {
        self.cover.set(rect)
    }

    fn set_privacy_curtain(&self, enabled: bool) -> Result<(), String> {
        self.curtain.set(enabled.then(virtual_screen))
    }

    fn set_local_input_locked(&self, locked: bool) -> Result<(), String> {
        if locked {
            self.lock_input()
        } else {
            self.unlock_input()
        }
    }

    fn configure_emergency_hotkey(&self, modifiers: u32, vk: u32) {
        EMERGENCY_MODIFIERS.store(modifiers, Ordering::Relaxed);
        EMERGENCY_VK.store(vk, Ordering::Relaxed);
    }

    fn capture_hotkey(
        &self,
        title: &str,
        current_spec: &str,
        forbidden_spec: &str,
    ) -> Result<Option<String>, String> {
        run_capture_window(title, current_spec, forbidden_spec)
    }

    fn permission_notice(&self) -> Option<String> {
        Some("참고: 관리자 권한 창 위에서는 단축키/마우스 가두기가 제한될 수 있습니다.".into())
    }
}

const CAPTURE_CLASS: PCWSTR = w!("OpenClamHotkeyCapture");
const CAPTURE_WIDTH: i32 = 440;
const CAPTURE_HEIGHT: i32 = 170;

/// 단축키 입력 창의 안내 문구와 닫기 요청. 창 프로시저와 메시지 루프가 공유한다.
#[derive(Default)]
struct CaptureState {
    lines: [String; 3],
    closed: bool,
}

thread_local! {
    static CAPTURE: RefCell<CaptureState> = RefCell::default();
}

fn run_capture_window(
    title: &str,
    current_spec: &str,
    forbidden_spec: &str,
) -> Result<Option<String>, String> {
    CAPTURE.set(CaptureState {
        lines: [
            format!("\"{title}\"에 사용할 키 조합을 누르세요."),
            format!("현재: {current_spec}   |   취소: Esc"),
            "Ctrl, Alt, Shift, Win 중 하나 이상과 함께 키를 누르세요.".to_string(),
        ],
        closed: false,
    });
    let window = create_capture_window()?;
    let result = capture_loop(window, forbidden_spec);
    unsafe { DestroyWindow(window) };
    result
}

fn create_capture_window() -> Result<HWND, String> {
    unsafe {
        let instance = GetModuleHandleW(null());
        let class = WNDCLASSW {
            lpfnWndProc: Some(capture_proc),
            hInstance: instance,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: CAPTURE_CLASS,
            ..zeroed()
        };
        if RegisterClassW(&class) == 0
            && io::Error::last_os_error().raw_os_error() != Some(ERROR_CLASS_ALREADY_EXISTS as i32)
        {
            return Err(last_error("단축키 설정 창 등록 실패"));
        }
        let window = CreateWindowExW(
            WS_EX_TOPMOST,
            CAPTURE_CLASS,
            w!("OpenClam - 단축키 설정"),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU,
            (GetSystemMetrics(SM_CXSCREEN) - CAPTURE_WIDTH) / 2,
            (GetSystemMetrics(SM_CYSCREEN) - CAPTURE_HEIGHT) / 2,
            CAPTURE_WIDTH,
            CAPTURE_HEIGHT,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if window.is_null() {
            return Err(last_error("단축키 설정 창 생성 실패"));
        }
        ShowWindow(window, SW_SHOW);
        SetForegroundWindow(window);
        SetFocus(window);
        Ok(window)
    }
}

/// 유효한 단축키를 받거나 취소할 때까지 메시지를 처리한다.
fn capture_loop(window: HWND, forbidden_spec: &str) -> Result<Option<String>, String> {
    let mut message: MSG = unsafe { zeroed() };
    loop {
        match unsafe { GetMessageW(&mut message, null_mut(), 0, 0) } {
            -1 => return Err(last_error("단축키 입력 대기 실패")),
            0 => {
                // 앱 종료 요청은 바깥 루프에 다시 전달한다.
                unsafe { PostQuitMessage(message.wParam as i32) };
                return Ok(None);
            }
            _ => {}
        }

        let is_key_down = matches!(message.message, WM_KEYDOWN | WM_SYSKEYDOWN);
        if message.hwnd == window && is_key_down {
            let vk = message.wParam as u32;
            if is_modifier(vk) {
                continue;
            }
            let down = |key: VIRTUAL_KEY| unsafe { GetKeyState(i32::from(key)) } < 0;
            let ctrl = down(VK_CONTROL);
            let alt = down(VK_MENU);
            let shift = down(VK_SHIFT);
            let win = down(VK_LWIN) || down(VK_RWIN);
            if vk == u32::from(VK_ESCAPE) && !(ctrl || alt || shift || win) {
                return Ok(None);
            }
            let spec = win_vk_to_key_name(vk)
                .and_then(|key| format_hotkey_spec(ctrl, alt, shift, win, key).ok());
            let status = match spec {
                Some(spec) if !same_hotkey(&spec, forbidden_spec) => return Ok(Some(spec)),
                Some(_) => "이미 다른 기능에 사용 중인 단축키입니다.",
                None if win_vk_to_key_name(vk).is_some() => {
                    "Ctrl, Alt, Shift, Win 중 하나 이상을 함께 눌러 주세요."
                }
                None => "지원하지 않는 키입니다. 영문, 숫자, F1~F12, Space, Tab, ~ 를 사용하세요.",
            };
            CAPTURE.with_borrow_mut(|state| state.lines[2] = status.to_string());
            unsafe { InvalidateRect(window, null(), TRUE) };
            continue;
        }

        unsafe {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        if CAPTURE.with_borrow(|state| state.closed) {
            return Ok(None);
        }
    }
}

unsafe extern "system" fn capture_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_PAINT => {
            paint_capture_window(window);
            0
        }
        // 창은 메시지 루프를 빠져나간 뒤 없앤다.
        WM_CLOSE => {
            CAPTURE.with_borrow_mut(|state| state.closed = true);
            0
        }
        // Alt만 눌렀다 떼면 시스템 메뉴가 키 입력을 가로채는 것을 방지.
        WM_SYSCOMMAND if wparam & 0xFFF0 == SC_KEYMENU as WPARAM => 0,
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

fn paint_capture_window(window: HWND) {
    unsafe {
        let mut paint: PAINTSTRUCT = zeroed();
        let hdc = BeginPaint(window, &mut paint);
        if hdc.is_null() {
            return;
        }
        let mut client: RECT = zeroed();
        GetClientRect(window, &mut client);
        FillRect(hdc, &client, GetStockObject(WHITE_BRUSH));
        let previous_font = SelectObject(hdc, GetStockObject(DEFAULT_GUI_FONT));
        SetBkMode(hdc, TRANSPARENT as _);
        SetTextColor(hdc, 0);
        CAPTURE.with_borrow(|state| {
            for (line, top) in state.lines.iter().zip([18, 48, 82]) {
                let text: Vec<u16> = line.encode_utf16().collect();
                let mut area = RECT {
                    left: 12,
                    top,
                    right: client.right - 12,
                    bottom: client.bottom,
                };
                DrawTextW(
                    hdc,
                    text.as_ptr(),
                    text.len() as i32,
                    &mut area,
                    DT_CENTER | DT_WORDBREAK | DT_NOPREFIX,
                );
            }
        });
        SelectObject(hdc, previous_font);
        EndPaint(window, &paint);
    }
}

/// 원격 접속에서 주입한 입력은 통과시킨다.
fn should_block_mouse(flags: u32) -> bool {
    flags & LLMHF_INJECTED == 0
}

fn should_block_keyboard(
    vk: u32,
    flags: u32,
    is_key_up: bool,
    emergency_vk: u32,
    emergency_modifiers_held: bool,
) -> bool {
    // 키업을 막으면 잠금 직전에 눌려 있던 키가 고착된다.
    !(flags & LLKHF_INJECTED != 0
        || is_key_up
        || is_modifier(vk)
        || (vk == emergency_vk && emergency_modifiers_held))
}

fn is_modifier(vk: u32) -> bool {
    [
        VK_SHIFT, VK_LSHIFT, VK_RSHIFT, VK_CONTROL, VK_LCONTROL, VK_RCONTROL, VK_MENU, VK_LMENU,
        VK_RMENU, VK_LWIN, VK_RWIN,
    ]
    .iter()
    .any(|&key| u32::from(key) == vk)
}

fn modifiers_held(required: u32) -> bool {
    let down = |key: VIRTUAL_KEY| unsafe { GetAsyncKeyState(i32::from(key)) } < 0;
    let held = |bit: u32, pressed: bool| required & bit == 0 || pressed;
    held(MOD_ALT, down(VK_MENU))
        && held(MOD_CONTROL, down(VK_CONTROL))
        && held(MOD_SHIFT, down(VK_SHIFT))
        && held(MOD_WIN, down(VK_LWIN) || down(VK_RWIN))
}

unsafe extern "system" fn keyboard_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // HC_ACTION이면 lparam은 KBDLLHOOKSTRUCT를 가리킨다.
        let event = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
        let blocked = should_block_keyboard(
            event.vkCode,
            event.flags,
            event.flags & LLKHF_UP != 0,
            EMERGENCY_VK.load(Ordering::Relaxed),
            modifiers_held(EMERGENCY_MODIFIERS.load(Ordering::Relaxed)),
        );
        if blocked {
            return 1;
        }
    }
    unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) }
}

unsafe extern "system" fn mouse_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // HC_ACTION이면 lparam은 MSLLHOOKSTRUCT를 가리킨다.
        let event = unsafe { &*(lparam as *const MSLLHOOKSTRUCT) };
        if should_block_mouse(event.flags) {
            return 1;
        }
    }
    unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) }
}

/// 클릭이 통과하는 최상위 검은 창. 원격 조작이 막히지 않도록 입력은 받지 않는다.
struct Overlay {
    window: Cell<HWND>,
    hide_from_capture: bool,
}

impl Overlay {
    fn new(hide_from_capture: bool) -> Self {
        Self {
            window: Cell::new(null_mut()),
            hide_from_capture,
        }
    }

    /// 이미 떠 있으면 위치를 갱신하고 다시 맨 위로 올린다.
    fn set(&self, rect: Option<Rect>) -> Result<(), String> {
        let Some(rect) = rect else {
            return self.close();
        };
        if self.window.get().is_null() {
            self.window.set(create_overlay(self.hide_from_capture)?);
        }
        let shown = unsafe {
            SetWindowPos(
                self.window.get(),
                HWND_TOPMOST,
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
        };
        if shown == 0 {
            let error = last_error("가림막 표시 실패");
            // 다음 시도에서 새로 만들도록 정리
            let _ = self.close();
            return Err(error);
        }
        Ok(())
    }

    fn close(&self) -> Result<(), String> {
        let window = self.window.get();
        if !window.is_null() && unsafe { DestroyWindow(window) } == 0 {
            return Err(last_error("가림막 해제 실패"));
        }
        self.window.set(null_mut());
        Ok(())
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

/// 숨겨진 상태로 만든다. 캡처 제외에 실패하면 원격 화면까지 검게 되므로 창을 없앤다.
fn create_overlay(hide_from_capture: bool) -> Result<HWND, String> {
    unsafe {
        let instance = GetModuleHandleW(null());
        let class = WNDCLASSW {
            lpfnWndProc: Some(DefWindowProcW),
            hInstance: instance,
            hbrBackground: GetStockObject(BLACK_BRUSH),
            lpszClassName: OVERLAY_CLASS,
            ..zeroed()
        };
        if RegisterClassW(&class) == 0
            && io::Error::last_os_error().raw_os_error() != Some(ERROR_CLASS_ALREADY_EXISTS as i32)
        {
            return Err(last_error("가림막 창 등록 실패"));
        }

        let window = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT,
            OVERLAY_CLASS,
            w!("OpenClam"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if window.is_null() {
            return Err(last_error("가림막 창 생성 실패"));
        }

        let ready = if SetLayeredWindowAttributes(window, 0, 255, LWA_ALPHA) == 0 {
            Err(last_error("가림막 불투명 설정 실패"))
        } else if hide_from_capture && SetWindowDisplayAffinity(window, WDA_EXCLUDEFROMCAPTURE) == 0
        {
            Err(last_error(
                "원격 캡처 제외 설정 실패(Windows 10 2004 이상 필요)",
            ))
        } else {
            Ok(window)
        };
        if ready.is_err() {
            DestroyWindow(window);
        }
        ready
    }
}

fn virtual_screen() -> Rect {
    unsafe {
        let left = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let top = GetSystemMetrics(SM_YVIRTUALSCREEN);
        Rect {
            left,
            top,
            right: left + GetSystemMetrics(SM_CXVIRTUALSCREEN),
            bottom: top + GetSystemMetrics(SM_CYVIRTUALSCREEN),
        }
    }
}

unsafe extern "system" fn collect_monitor(
    monitor: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    data: LPARAM,
) -> BOOL {
    // data는 connected_monitors가 넘긴 Vec이며 열거가 끝날 때까지 유효하다.
    let handles = unsafe { &mut *(data as *mut Vec<HMONITOR>) };
    handles.push(monitor);
    TRUE
}

fn monitor_info(monitor: HMONITOR, internal: &[[u16; 32]]) -> Option<MonitorInfo> {
    let mut info: MONITORINFOEXW = unsafe { zeroed() };
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    let pointer = &mut info as *mut MONITORINFOEXW as *mut MONITORINFO;
    if unsafe { GetMonitorInfoW(monitor, pointer) } == 0 {
        return None;
    }
    let rect = info.monitorInfo.rcMonitor;
    Some(MonitorInfo {
        rect: Rect {
            left: rect.left,
            top: rect.top,
            right: rect.right,
            bottom: rect.bottom,
        },
        is_primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
        is_internal: internal
            .iter()
            .any(|name| device_name(name) == device_name(&info.szDevice)),
    })
}

fn device_name(raw: &[u16]) -> &[u16] {
    raw.split(|&c| c == 0).next().unwrap_or(raw)
}

/// 내장 패널에 연결된 디스플레이 이름(`\\.\DISPLAY1` 등). 실패 시 빈 목록.
fn internal_device_names() -> Vec<[u16; 32]> {
    let (mut path_count, mut mode_count) = (0u32, 0u32);
    let sized = unsafe {
        GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count)
    };
    if sized != 0 {
        return Vec::new();
    }
    let mut paths = vec![unsafe { zeroed() }; path_count as usize];
    let mut modes = vec![unsafe { zeroed() }; mode_count as usize];
    let queried = unsafe {
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut path_count,
            paths.as_mut_ptr(),
            &mut mode_count,
            modes.as_mut_ptr(),
            null_mut(),
        )
    };
    if queried != 0 {
        return Vec::new();
    }
    paths
        .iter()
        .take(path_count as usize)
        .filter(|path| {
            matches!(
                path.targetInfo.outputTechnology,
                DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL
                    | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS
                    | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED
                    | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED
            )
        })
        .filter_map(|path| {
            let mut source: DISPLAYCONFIG_SOURCE_DEVICE_NAME = unsafe { zeroed() };
            source.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
            source.header.size = size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
            source.header.adapterId = path.sourceInfo.adapterId;
            source.header.id = path.sourceInfo.id;
            let status = unsafe { DisplayConfigGetDeviceInfo(&mut source.header) };
            (status == 0).then_some(source.viewGdiDeviceName)
        })
        .collect()
}

// 응답 없는 창 때문에 멈추지 않도록 SendMessageW 대신 PostMessageW 사용.
fn post_monitor_power(power: LPARAM) -> Result<(), String> {
    let posted = unsafe {
        PostMessageW(
            HWND_BROADCAST,
            WM_SYSCOMMAND,
            SC_MONITORPOWER as WPARAM,
            power,
        )
    };
    if posted == 0 {
        return Err(last_error("모니터 전원 명령 실패"));
    }
    Ok(())
}

fn last_error(context: &str) -> String {
    format!("{context}: {}", io::Error::last_os_error())
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowDisplayAffinity, IsWindow};

    // 실제 훅은 설치하면 입력이 막히므로 판정 함수만 검사한다.
    const W: u32 = b'W' as u32;

    #[test]
    fn blocks_only_physical_mouse_input() {
        assert!(should_block_mouse(0));
        assert!(!should_block_mouse(LLMHF_INJECTED));
    }

    #[test]
    fn blocks_physical_keys() {
        assert!(should_block_keyboard(u32::from(b'A'), 0, false, W, false));
        assert!(should_block_keyboard(u32::from(b'A'), 0, false, W, true));
        assert!(should_block_keyboard(W, 0, false, W, false));
    }

    #[test]
    fn passes_remote_keyup_modifier_and_emergency_keys() {
        let a = u32::from(b'A');
        assert!(!should_block_keyboard(a, LLKHF_INJECTED, false, W, false));
        assert!(!should_block_keyboard(a, LLKHF_UP, true, W, false));
        assert!(!should_block_keyboard(W, 0, false, W, true));
        for key in [
            VK_SHIFT, VK_LSHIFT, VK_RSHIFT, VK_CONTROL, VK_LCONTROL, VK_RCONTROL, VK_MENU,
            VK_LMENU, VK_RMENU, VK_LWIN, VK_RWIN,
        ] {
            assert!(!should_block_keyboard(u32::from(key), 0, false, W, false));
        }
    }

    #[test]
    fn lists_monitors_with_valid_area() {
        let monitors = WindowsController::new().connected_monitors();
        for monitor in &monitors {
            assert!(monitor.rect.right > monitor.rect.left);
            assert!(monitor.rect.bottom > monitor.rect.top);
        }
        if !monitors.is_empty() {
            assert_eq!(monitors.iter().filter(|m| m.is_primary).count(), 1);
        }
    }

    /// 사용 중인 화면을 가리지 않도록 4x4 크기로만 확인한다.
    #[test]
    fn curtain_window_is_excluded_from_capture_and_destroyed() {
        let curtain = Overlay::new(true);
        let area = Rect {
            left: 0,
            top: 0,
            right: 4,
            bottom: 4,
        };
        curtain.set(Some(area)).unwrap();
        let window = curtain.window.get();
        let mut affinity = 0;
        assert_ne!(
            unsafe { GetWindowDisplayAffinity(window, &mut affinity) },
            0
        );
        assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE);

        curtain.set(Some(area)).unwrap();
        assert_eq!(curtain.window.get(), window);

        curtain.set(None).unwrap();
        assert_eq!(unsafe { IsWindow(window) }, 0);
        curtain.set(None).unwrap();
    }
}
