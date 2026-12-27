#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn union(self, other: Rect) -> Rect {
        Rect {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    pub fn intersects(self, other: Rect) -> bool {
        self.left < other.right
            && other.left < self.right
            && self.top < other.bottom
            && other.top < self.bottom
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonitorInfo {
    pub rect: Rect,
    pub is_primary: bool,
    /// 노트북 내장 패널 여부. 외부 모니터가 주 모니터일 수 있어 `is_primary`와 별개다.
    pub is_internal: bool,
}

/// OS별 화면 제어 공통 인터페이스.
pub trait PlatformController {
    fn turn_off_display(&self) -> Result<(), String>;
    fn restore_display(&self) -> Result<(), String>;
    /// 조회에 실패하면 빈 목록을 반환한다.
    fn connected_monitors(&self) -> Vec<MonitorInfo>;
    /// 마우스를 영역 안에 가둔다. `None`이면 해제.
    fn confine_cursor(&self, rect: Option<Rect>) -> Result<(), String>;
    /// 특정 영역(내장 화면)만 검게 덮는다. `None`이면 해제.
    fn cover_screen(&self, rect: Option<Rect>) -> Result<(), String>;
    /// 물리 화면 전체를 가리되 원격 캡처에는 보이지 않는 커튼.
    fn set_privacy_curtain(&self, enabled: bool) -> Result<(), String>;
    /// 시작할 때 사용자에게 보여 줄 권한 안내. 없으면 `None`.
    fn permission_notice(&self) -> Option<String> {
        None
    }
}

#[cfg(target_os = "windows")]
pub fn create_controller() -> Box<dyn PlatformController> {
    Box::new(windows::WindowsController::new())
}

#[cfg(target_os = "macos")]
pub fn create_controller() -> Box<dyn PlatformController> {
    Box::new(macos::MacosController::default())
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
compile_error!("OpenClam은 Windows와 macOS만 지원합니다.");
