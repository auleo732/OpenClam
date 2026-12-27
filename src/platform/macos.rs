use super::PlatformController;

/// 컴파일용 스텁. Phase 3에서 CoreGraphics/IOKit으로 구현 예정.
pub struct MacosController;

impl PlatformController for MacosController {
    fn turn_off_display(&self) -> Result<(), String> {
        Err("macOS 화면 끄기는 Phase 3에서 구현 예정입니다.".into())
    }

    fn restore_display(&self) -> Result<(), String> {
        Err("macOS 화면 복구는 Phase 3에서 구현 예정입니다.".into())
    }
}
