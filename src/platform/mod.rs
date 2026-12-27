#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;

/// OS별 액정 제어 공통 인터페이스.
pub trait PlatformController {
    fn turn_off_display(&self) -> Result<(), String>;
    fn restore_display(&self) -> Result<(), String>;
}

#[cfg(target_os = "windows")]
pub fn create_controller() -> Box<dyn PlatformController> {
    Box::new(windows::WindowsController)
}

#[cfg(target_os = "macos")]
pub fn create_controller() -> Box<dyn PlatformController> {
    Box::new(macos::MacosController)
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
compile_error!("OpenClam은 Windows와 macOS만 지원합니다.");
