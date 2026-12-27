//! 화면 가리기는 감마 값을 0으로 만드는 방식이다. 원격 캡처에는 영향이 없고,
//! 프로세스가 끝나면 macOS가 자동으로 원래대로 되돌린다.

use std::{cell::Cell, ffi::c_void, process::Command, ptr::null, thread, time::Duration};

use super::{MonitorInfo, PlatformController, Rect};

type DisplayId = u32;

const MAX_DISPLAYS: usize = 16;
/// 단축키/클릭의 잔여 입력으로 화면이 바로 켜지는 것을 방지.
const INPUT_SETTLE_DELAY: Duration = Duration::from_millis(400);

#[repr(C)]
#[derive(Clone, Copy)]
struct CGPoint {
    x: f64,
    y: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CGSize {
    width: f64,
    height: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CGRect {
    origin: CGPoint,
    size: CGSize,
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGGetOnlineDisplayList(max: u32, displays: *mut DisplayId, count: *mut u32) -> i32;
    fn CGDisplayBounds(display: DisplayId) -> CGRect;
    fn CGDisplayIsBuiltin(display: DisplayId) -> u32;
    fn CGDisplayIsMain(display: DisplayId) -> u32;
    fn CGDisplayMirrorsDisplay(display: DisplayId) -> DisplayId;
    fn CGWarpMouseCursorPosition(point: CGPoint) -> i32;
    fn CGAssociateMouseAndMouseCursorPosition(connected: u32) -> i32;
    fn CGEventCreate(source: *const c_void) -> *const c_void;
    fn CGEventGetLocation(event: *const c_void) -> CGPoint;
    fn CGSetDisplayTransferByFormula(
        display: DisplayId,
        red_min: f32,
        red_max: f32,
        red_gamma: f32,
        green_min: f32,
        green_max: f32,
        green_gamma: f32,
        blue_min: f32,
        blue_max: f32,
        blue_gamma: f32,
    ) -> i32;
    fn CGDisplayRestoreColorSyncSettings();
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(object: *const c_void);
}

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> u8;
}

#[derive(Default)]
pub struct MacosController {
    curtain: Cell<bool>,
    covered: Cell<Option<Rect>>,
    mouse_locked: Cell<bool>,
}

impl Drop for MacosController {
    fn drop(&mut self) {
        if self.mouse_locked.get() {
            unsafe { CGAssociateMouseAndMouseCursorPosition(1) };
        }
    }
}

impl MacosController {
    /// 감마는 화면별로 해제할 수 없어, 모두 복원한 뒤 남아야 할 가림만 다시 적용한다.
    fn apply_gamma(&self) -> Result<(), String> {
        unsafe { CGDisplayRestoreColorSyncSettings() };
        let displays = online_displays();
        if self.curtain.get() {
            if displays.is_empty() {
                return Err("가릴 화면을 찾지 못했습니다.".into());
            }
            return displays.into_iter().try_for_each(blackout);
        }
        let Some(rect) = self.covered.get() else {
            return Ok(());
        };
        let target = displays
            .into_iter()
            .filter(|&id| bounds(id) == rect)
            .max_by_key(|&id| unsafe { CGDisplayIsBuiltin(id) })
            .ok_or("가릴 내장 화면을 찾지 못했습니다.")?;
        blackout(target)
    }
}

impl PlatformController for MacosController {
    fn turn_off_display(&self) -> Result<(), String> {
        thread::sleep(INPUT_SETTLE_DELAY);
        run("pmset", &["displaysleepnow"])
    }

    fn restore_display(&self) -> Result<(), String> {
        run("caffeinate", &["-u", "-t", "1"])
    }

    fn connected_monitors(&self) -> Vec<MonitorInfo> {
        online_displays()
            .into_iter()
            .map(|id| MonitorInfo {
                rect: bounds(id),
                is_primary: unsafe { CGDisplayIsMain(id) } != 0,
                is_internal: unsafe { CGDisplayIsBuiltin(id) } != 0,
            })
            .collect()
    }

    /// macOS에는 가두기 API가 없어, 주기 점검 때마다 벗어난 마우스를 되돌린다.
    fn confine_cursor(&self, rect: Option<Rect>) -> Result<(), String> {
        let Some(rect) = rect else {
            return Ok(());
        };
        let event = unsafe { CGEventCreate(null()) };
        if event.is_null() {
            return Err("마우스 위치를 확인하지 못했습니다.".into());
        }
        let point = unsafe { CGEventGetLocation(event) };
        unsafe { CFRelease(event) };

        let inside = CGPoint {
            x: point
                .x
                .clamp(f64::from(rect.left), f64::from(rect.right - 1)),
            y: point
                .y
                .clamp(f64::from(rect.top), f64::from(rect.bottom - 1)),
        };
        if inside.x != point.x || inside.y != point.y {
            if unsafe { CGWarpMouseCursorPosition(inside) } != 0 {
                return Err("마우스를 외부 모니터로 옮기지 못했습니다.".into());
            }
            unsafe { CGAssociateMouseAndMouseCursorPosition(1) };
        }
        Ok(())
    }

    fn cover_screen(&self, rect: Option<Rect>) -> Result<(), String> {
        // 가린 적이 없으면 색상 설정을 건드리지 않는다.
        if rect.is_none() && self.covered.get().is_none() {
            return Ok(());
        }
        let previous = self.covered.replace(rect);
        self.apply_gamma().inspect_err(|_| {
            self.covered.set(previous);
            let _ = self.apply_gamma();
        })
    }

    fn set_privacy_curtain(&self, enabled: bool) -> Result<(), String> {
        if !enabled && !self.curtain.get() {
            return Ok(());
        }
        let previous = self.curtain.replace(enabled);
        self.apply_gamma().inspect_err(|_| {
            self.curtain.set(previous);
            let _ = self.apply_gamma();
        })
    }

    /// 키보드 차단은 권한 제약이 커서 마우스만 분리한다.
    fn set_local_input_locked(&self, locked: bool) -> Result<(), String> {
        if locked == self.mouse_locked.get() {
            return Ok(());
        }
        let status = unsafe { CGAssociateMouseAndMouseCursorPosition(u32::from(!locked)) };
        if status != 0 {
            return Err(format!("마우스 잠금 설정 실패(CoreGraphics 오류 {status})."));
        }
        self.mouse_locked.set(locked);
        Ok(())
    }

    fn capture_hotkey(
        &self,
        _title: &str,
        _current_spec: &str,
        _forbidden_spec: &str,
    ) -> Result<Option<String>, String> {
        Err("macOS 키 입력 설정 창은 아직 지원하지 않습니다.".into())
    }

    fn permission_notice(&self) -> Option<String> {
        (unsafe { AXIsProcessTrusted() } == 0).then(|| {
            "macOS 손쉬운 사용 권한이 필요합니다: 시스템 설정 > 개인정보 보호 및 보안 > 손쉬운 사용에서 OpenClam을 허용해 주세요."
                .into()
        })
    }
}

fn online_displays() -> Vec<DisplayId> {
    let mut ids = [0; MAX_DISPLAYS];
    let mut count = 0;
    let status =
        unsafe { CGGetOnlineDisplayList(MAX_DISPLAYS as u32, ids.as_mut_ptr(), &mut count) };
    if status != 0 {
        return Vec::new();
    }
    ids.into_iter()
        .take(count as usize)
        // 화면 복제(미러링) 대상은 별도 모니터로 세지 않는다.
        .filter(|&id| unsafe { CGDisplayMirrorsDisplay(id) } == 0)
        .collect()
}

fn bounds(display: DisplayId) -> Rect {
    let area = unsafe { CGDisplayBounds(display) };
    Rect {
        left: area.origin.x as i32,
        top: area.origin.y as i32,
        right: (area.origin.x + area.size.width) as i32,
        bottom: (area.origin.y + area.size.height) as i32,
    }
}

fn blackout(display: DisplayId) -> Result<(), String> {
    let status = unsafe {
        CGSetDisplayTransferByFormula(display, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0)
    };
    if status != 0 {
        return Err(format!("화면 가리기에 실패했습니다(CoreGraphics 오류 {status})."));
    }
    Ok(())
}

fn run(program: &str, args: &[&str]) -> Result<(), String> {
    let status = Command::new(program)
        .args(args)
        .status()
        .map_err(|e| format!("{program} 실행 실패: {e}"))?;
    if !status.success() {
        return Err(format!("{program} 명령이 실패했습니다({status})."));
    }
    Ok(())
}
