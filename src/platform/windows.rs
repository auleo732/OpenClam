use std::{
    cell::Cell,
    io,
    mem::{size_of, zeroed},
    ptr::{null, null_mut},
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
        Foundation::{BOOL, ERROR_CLASS_ALREADY_EXISTS, HWND, LPARAM, RECT, TRUE, WPARAM},
        Graphics::Gdi::{
            EnumDisplayMonitors, GetMonitorInfoW, GetStockObject, BLACK_BRUSH, HDC, HMONITOR,
            MONITORINFO, MONITORINFOEXW,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2},
            Input::KeyboardAndMouse::{mouse_event, MOUSEEVENTF_MOVE},
            WindowsAndMessaging::{
                ClipCursor, CreateWindowExW, DefWindowProcW, DestroyWindow, GetSystemMetrics,
                PostMessageW, RegisterClassW, SetLayeredWindowAttributes, SetWindowDisplayAffinity,
                SetWindowPos, HWND_BROADCAST, HWND_TOPMOST, LWA_ALPHA, MONITORINFOF_PRIMARY,
                SC_MONITORPOWER, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
                SM_YVIRTUALSCREEN, SWP_NOACTIVATE, SWP_SHOWWINDOW, WDA_EXCLUDEFROMCAPTURE,
                WM_SYSCOMMAND, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
                WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
            },
        },
    },
};

use super::{MonitorInfo, PlatformController, Rect};

const MONITOR_OFF: LPARAM = 2;
const MONITOR_ON: LPARAM = -1;
/// 단축키/클릭의 잔여 입력으로 화면이 바로 켜지는 것을 방지.
const INPUT_SETTLE_DELAY: Duration = Duration::from_millis(400);
const OVERLAY_CLASS: PCWSTR = w!("OpenClamOverlay");

/// 오버레이 창은 만든 스레드에서만 없앨 수 있으므로 UI 스레드 전용이다.
pub struct WindowsController {
    curtain: Overlay,
    cover: Overlay,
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
        }
    }
}

impl PlatformController for WindowsController {
    fn turn_off_display(&self) -> Result<(), String> {
        thread::sleep(INPUT_SETTLE_DELAY);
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

    fn permission_notice(&self) -> Option<String> {
        Some("참고: 관리자 권한 창 위에서는 단축키/마우스 가두기가 제한될 수 있습니다.".into())
    }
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
