use super::{MonitorInfo, PlatformController, Rect};

/// 컴파일용 스텁. Phase 3에서 CoreGraphics/IOKit으로 구현 예정.
pub struct MacosController;

impl PlatformController for MacosController {
    fn turn_off_display(&self) -> Result<(), String> {
        Err("macOS 화면 끄기는 Phase 3에서 구현 예정입니다.".into())
    }

    fn restore_display(&self) -> Result<(), String> {
        Err("macOS 화면 복구는 Phase 3에서 구현 예정입니다.".into())
    }

    fn connected_monitors(&self) -> Vec<MonitorInfo> {
        Vec::new()
    }

    fn confine_cursor(&self, _rect: Option<Rect>) -> Result<(), String> {
        Err("macOS 마우스 가두기는 Phase 3에서 구현 예정입니다.".into())
    }

    fn cover_screen(&self, _rect: Option<Rect>) -> Result<(), String> {
        Err("macOS 내장 화면 가리기는 Phase 3에서 구현 예정입니다.".into())
    }

    fn set_privacy_curtain(&self, _enabled: bool) -> Result<(), String> {
        Err("macOS 커튼 모드는 Phase 3에서 구현 예정입니다.".into())
    }
}
