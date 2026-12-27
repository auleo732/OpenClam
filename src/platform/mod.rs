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

/// 비상 복구 단축키의 조합키 비트.
pub const MOD_ALT: u32 = 1;
pub const MOD_CONTROL: u32 = 2;
pub const MOD_SHIFT: u32 = 4;
pub const MOD_WIN: u32 = 8;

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
    /// 물리 키보드·마우스 입력 차단. 원격에서 주입된 입력은 통과한다.
    fn set_local_input_locked(&self, locked: bool) -> Result<(), String>;
    /// 입력 잠금 중에도 통과시켜야 하는 비상 복구 단축키(`MOD_*` 조합, Windows VK).
    fn configure_emergency_hotkey(&self, _modifiers: u32, _vk: u32) {}
    /// 입력 창을 띄워 새 단축키를 받는다. 창이 닫힐 때까지 반환하지 않으며, 취소하면 `None`.
    fn capture_hotkey(
        &self,
        title: &str,
        current_spec: &str,
        forbidden_spec: &str,
    ) -> Result<Option<String>, String>;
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
