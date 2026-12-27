use std::{io, thread, time::Duration};

use windows_sys::Win32::{
    Foundation::{LPARAM, WPARAM},
    UI::{
        Input::KeyboardAndMouse::{mouse_event, MOUSEEVENTF_MOVE},
        WindowsAndMessaging::{PostMessageW, HWND_BROADCAST, SC_MONITORPOWER, WM_SYSCOMMAND},
    },
};

use super::PlatformController;

const MONITOR_OFF: LPARAM = 2;
const MONITOR_ON: LPARAM = -1;
/// 단축키/클릭의 잔여 입력으로 화면이 바로 켜지는 것을 방지.
const INPUT_SETTLE_DELAY: Duration = Duration::from_millis(400);

pub struct WindowsController;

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
        return Err(format!(
            "모니터 전원 명령 실패: {}",
            io::Error::last_os_error()
        ));
    }
    Ok(())
}
