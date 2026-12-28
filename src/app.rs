use std::time::{Duration, Instant};

use crate::{
    config::{AppConfig, MAX_GRACE_SECS, MIN_GRACE_SECS},
    monitor::{self, MonitorLayout, SystemSnapshot},
    platform::{MonitorInfo, PlatformController},
    power::PowerControl,
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AppMode {
    #[default]
    Normal,
    MonitorMode,
    AgentMode,
    RemotePrivacyMode,
}

impl AppMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => "기본",
            Self::MonitorMode => "모니터 모드",
            Self::AgentMode => "에이전트 모드",
            Self::RemotePrivacyMode => "원격 보안 모드",
        }
    }

    /// 이 모드에서는 절전 방지가 항상 켜진다.
    pub fn forces_keepawake(self) -> bool {
        matches!(self, Self::AgentMode | Self::RemotePrivacyMode)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// 이미 선택된 모드를 다시 고르면 기본 모드로 돌아간다.
    SelectMode(AppMode),
    ToggleAutoDetect,
    ToggleDisplay,
    ToggleKeepAwake,
    EmergencyRestore,
    CaptureToggleHotkey,
    CaptureRestoreHotkey,
    ResetHotkeys,
    SetGracePeriod(u64),
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AppState {
    pub mode: AppMode,
    pub is_display_off: bool,
    pub is_keepawake_enabled: bool,
    pub is_curtain_on: bool,
    pub is_local_input_locked: bool,
    pub is_cursor_confined: bool,
    pub is_internal_covered: bool,
    pub is_auto_detect: bool,
    pub has_external: bool,
    pub cpu_temp: Option<f32>,
    /// 외부 모니터 분리 후 화면을 강제 복구하기까지의 유예 초.
    pub grace_period_secs: u64,
    /// 자동 복구까지 남은 초. 유예 중이 아니면 `None`.
    pub restore_in: Option<u64>,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            mode: AppMode::Normal,
            is_display_off: false,
            is_keepawake_enabled: false,
            is_curtain_on: false,
            is_local_input_locked: false,
            is_cursor_confined: false,
            is_internal_covered: false,
            is_auto_detect: true,
            has_external: false,
            cpu_temp: None,
            grace_period_secs: MIN_GRACE_SECS,
            restore_in: None,
        }
    }
}

impl AppState {
    pub fn status_text(&self) -> String {
        let mut text = format!(
            "상태: {} | {}",
            self.mode.label(),
            monitor::format_cpu_temp(self.cpu_temp)
        );
        if let Some(seconds) = self.restore_in {
            text.push_str(&format!(" | {seconds}초 후 화면 복구"));
        }
        text
    }
}

pub struct App {
    state: AppState,
    platform: Box<dyn PlatformController>,
    power: Box<dyn PowerControl>,
    /// 사용자가 직접 켠 절전 방지. 모드가 끝나도 유지한다.
    user_keepawake: bool,
    /// 직전 점검 때의 외부 모니터 유무. 첫 점검 전에는 `None`.
    had_external: Option<bool>,
    restore_deadline: Option<Instant>,
    /// RustDesk 실행 한 번당 자동 진입도 한 번만 한다(비상 복구 직후 재진입 방지).
    remote_armed: bool,
    /// 원격 보안 모드 중 RustDesk가 실제로 감지되었는지.
    remote_seen: bool,
    /// 원격 보안 모드가 자동으로 끝난 뒤 돌아갈 모드.
    resume_mode: AppMode,
    /// 비상 복구 단축키를 쓸 수 없으면 입력 잠금을 하지 않는다.
    input_lock_allowed: bool,
}

impl App {
    pub fn new(platform: Box<dyn PlatformController>, power: Box<dyn PowerControl>) -> Self {
        Self {
            state: AppState::default(),
            platform,
            power,
            user_keepawake: false,
            had_external: None,
            restore_deadline: None,
            remote_armed: true,
            remote_seen: false,
            resume_mode: AppMode::Normal,
            input_lock_allowed: true,
        }
    }

    pub fn set_input_lock_allowed(&mut self, allowed: bool) {
        self.input_lock_allowed = allowed;
        if !allowed {
            if let Err(e) = self.set_input_lock(false) {
                eprintln!("[경고] {e}");
            }
        }
    }

    pub fn configure_emergency_hotkey(&self, modifiers: u32, vk: u32) {
        self.platform.configure_emergency_hotkey(modifiers, vk);
    }

    /// 새 단축키를 입력받는다. 취소하면 `None`.
    pub fn capture_hotkey(
        &self,
        title: &str,
        current: &str,
        forbidden: &str,
    ) -> Result<Option<String>, String> {
        self.platform.capture_hotkey(title, current, forbidden)
    }

    /// 저장된 설정을 적용한다.
    pub fn apply_config(&mut self, config: &AppConfig) -> Result<(), String> {
        self.set_auto_detect(config.auto_detect);
        self.set_grace_period(config.grace_period_secs);
        let keepawake = config.start_keepawake;
        self.set_keepawake(keepawake || self.state.mode.forces_keepawake())?;
        self.user_keepawake = keepawake;
        Ok(())
    }

    /// 3~5초 범위를 벗어나면 가까운 값으로 맞춘다. 진행 중인 유예에는 영향이 없다.
    pub fn set_grace_period(&mut self, secs: u64) {
        self.state.grace_period_secs = secs.clamp(MIN_GRACE_SECS, MAX_GRACE_SECS);
    }

    pub fn disable_auto_detect(&mut self) {
        self.state.is_auto_detect = false;
    }

    pub fn state(&self) -> AppState {
        self.state
    }

    pub fn connected_monitors(&self) -> Vec<MonitorInfo> {
        self.platform.connected_monitors()
    }

    /// 상태는 OS 호출이 성공했을 때만 바뀐다.
    pub fn toggle_display(&mut self) -> Result<(), String> {
        if self.state.is_display_off {
            self.restore_display()
        } else {
            self.turn_off_display()
        }
    }

    pub fn toggle_keepawake(&mut self) -> Result<(), String> {
        if self.state.mode.forces_keepawake() {
            return Err(format!(
                "{}에서는 절전 방지를 끌 수 없습니다.",
                self.state.mode.label()
            ));
        }
        let enabled = !self.state.is_keepawake_enabled;
        self.set_keepawake(enabled)?;
        self.user_keepawake = enabled;
        Ok(())
    }

    pub fn toggle_auto_detect(&mut self) {
        self.set_auto_detect(!self.state.is_auto_detect);
    }

    pub fn set_auto_detect(&mut self, enabled: bool) {
        if enabled && !self.state.is_auto_detect {
            self.remote_armed = true;
        }
        self.state.is_auto_detect = enabled;
    }

    pub fn select_mode(&mut self, mode: AppMode) -> Result<(), String> {
        if self.state.mode == mode {
            self.set_mode(AppMode::Normal)
        } else {
            self.set_mode(mode)
        }
    }

    /// 모드에 진입하지 못하면 기존 모드를 유지하고, 전환 도중 실패하면 기본 모드로 되돌린다.
    fn set_mode(&mut self, target: AppMode) -> Result<(), String> {
        let layout = if target == AppMode::MonitorMode {
            Some(
                monitor::plan_monitors(&self.platform.connected_monitors())
                    .ok_or("보조 모니터가 없습니다(화면 복제가 아닌 확장 모드로 연결해 주세요).")?,
            )
        } else {
            None
        };
        if target == AppMode::RemotePrivacyMode {
            // 전환 중 화면이 노출되지 않도록 커튼을 가장 먼저 친다.
            self.set_curtain(true)?;
            self.remote_armed = false;
            self.remote_seen = false;
            self.resume_mode = self.state.mode;
        }

        let result = self.apply_mode(target, layout);
        self.state.mode = target;
        if result.is_err() {
            self.state.mode = AppMode::Normal;
            let screen = self.release_screen();
            let power = self.set_keepawake(self.user_keepawake);
            if let Err(e) = screen.and(power) {
                eprintln!("[경고] 모드 전환 실패 후 정리 실패: {e}");
            }
        }
        result
    }

    fn apply_mode(&mut self, target: AppMode, layout: Option<MonitorLayout>) -> Result<(), String> {
        if target != AppMode::RemotePrivacyMode {
            self.set_input_lock(false)?;
        }
        self.set_keepawake(self.user_keepawake || target.forces_keepawake())?;
        if target == AppMode::AgentMode {
            self.turn_off_display()?;
        } else if self.state.is_display_off {
            self.restore_display()?;
        }
        match layout {
            Some(layout) => self.apply_layout(layout)?,
            None => self.release_layout()?,
        }
        if target == AppMode::RemotePrivacyMode {
            self.set_input_lock(true)?;
        } else {
            self.set_curtain(false)?;
        }
        Ok(())
    }

    /// 주기적으로 호출된다. 자동 감지, 분리 시 자동 복구, 표시 정보를 갱신한다.
    pub fn tick(&mut self, snapshot: &SystemSnapshot) -> Result<(), String> {
        let external = monitor::has_external_monitor(&snapshot.monitors);
        let previous = self.had_external.replace(external);
        self.state.has_external = external;
        self.state.cpu_temp = snapshot.cpu_temp;

        let restore = self.update_auto_restore(snapshot.taken_at, external, previous == Some(true));
        let remote = self.update_remote(snapshot.rustdesk_running);
        let monitor = self.update_monitor(snapshot, external && previous == Some(false));
        let refresh = self.refresh_mode(snapshot);
        restore.and(remote).and(monitor).and(refresh)
    }

    fn update_auto_restore(
        &mut self,
        now: Instant,
        external: bool,
        had_external: bool,
    ) -> Result<(), String> {
        let in_monitor_mode = self.state.mode == AppMode::MonitorMode;
        if external || !(in_monitor_mode || self.state.is_display_off) {
            self.restore_deadline = None;
        } else if self.restore_deadline.is_none() && (in_monitor_mode || had_external) {
            let grace = Duration::from_secs(self.state.grace_period_secs);
            self.restore_deadline = Some(now + grace);
        }

        let remaining = self
            .restore_deadline
            .map(|deadline| deadline.saturating_duration_since(now));
        self.state.restore_in = remaining.map(|left| left.as_secs_f32().ceil() as u64);
        if remaining != Some(Duration::ZERO) {
            return Ok(());
        }
        // 실패하면 기한이 남아 있어 다음 점검 때 다시 시도한다.
        let layout = self.force_layout_release();
        let display = self.restore_display();
        layout.and(display)?;
        self.restore_deadline = None;
        self.state.restore_in = None;
        if in_monitor_mode {
            self.state.mode = AppMode::Normal;
        }
        Ok(())
    }

    fn update_remote(&mut self, rustdesk_running: bool) -> Result<(), String> {
        let in_remote_mode = self.state.mode == AppMode::RemotePrivacyMode;
        if !rustdesk_running {
            self.remote_armed = true;
            if in_remote_mode && self.remote_seen {
                return self.leave_remote();
            }
        } else if in_remote_mode {
            self.remote_armed = false;
            self.remote_seen = true;
        } else if self.state.is_auto_detect && self.remote_armed {
            self.remote_armed = false;
            self.set_mode(AppMode::RemotePrivacyMode)?;
            self.remote_seen = true;
        }
        Ok(())
    }

    /// 에이전트 작업이 끊기지 않도록 이전 모드로 돌아가고, 불가능하면 기본 모드로 간다.
    fn leave_remote(&mut self) -> Result<(), String> {
        let result = self.set_mode(self.resume_mode);
        if self.state.mode == AppMode::RemotePrivacyMode {
            return self.set_mode(AppMode::Normal);
        }
        result
    }

    fn update_monitor(
        &mut self,
        snapshot: &SystemSnapshot,
        newly_connected: bool,
    ) -> Result<(), String> {
        let auto_trigger =
            monitor::plan_monitors(&snapshot.monitors).is_some_and(|layout| layout.auto_trigger);
        if self.state.is_auto_detect
            && newly_connected
            && auto_trigger
            && self.state.mode == AppMode::Normal
            && !self.state.is_display_off
        {
            return self.set_mode(AppMode::MonitorMode);
        }
        Ok(())
    }

    /// Windows가 임의로 푸는 마우스 가두기와 가림막 순서를 다시 적용한다.
    fn refresh_mode(&mut self, snapshot: &SystemSnapshot) -> Result<(), String> {
        match self.state.mode {
            AppMode::MonitorMode => match monitor::plan_monitors(&snapshot.monitors) {
                Some(layout) => self.apply_layout(layout),
                None => Ok(()),
            },
            AppMode::RemotePrivacyMode => self.set_curtain(true),
            AppMode::Normal | AppMode::AgentMode => Ok(()),
        }
    }

    /// 기록된 상태와 무관하게 모든 제한을 즉시 풀고 초기 상태로 되돌린다.
    /// 하나가 실패해도 나머지는 계속 시도한다.
    pub fn emergency_restore(&mut self) -> Result<(), String> {
        let input = self.force_input_unlock();
        let display = self.restore_display();
        let curtain = self.force_curtain_off();
        let layout = self.force_layout_release();
        self.user_keepawake = false;
        let power = self.set_keepawake(false);

        self.state.mode = AppMode::Normal;
        self.state.restore_in = None;
        self.restore_deadline = None;
        self.remote_armed = false;
        self.remote_seen = false;
        self.resume_mode = AppMode::Normal;
        input.and(display).and(curtain).and(layout).and(power)
    }

    fn set_input_lock(&mut self, locked: bool) -> Result<(), String> {
        if locked {
            if self.input_lock_allowed {
                self.platform.set_local_input_locked(true)?;
                self.state.is_local_input_locked = true;
            }
            Ok(())
        } else if self.state.is_local_input_locked {
            self.force_input_unlock()
        } else {
            Ok(())
        }
    }

    fn force_input_unlock(&mut self) -> Result<(), String> {
        self.platform.set_local_input_locked(false)?;
        self.state.is_local_input_locked = false;
        Ok(())
    }

    fn turn_off_display(&mut self) -> Result<(), String> {
        self.platform.turn_off_display()?;
        self.state.is_display_off = true;
        Ok(())
    }

    fn restore_display(&mut self) -> Result<(), String> {
        self.platform.restore_display()?;
        self.state.is_display_off = false;
        Ok(())
    }

    fn set_keepawake(&mut self, enabled: bool) -> Result<(), String> {
        if self.state.is_keepawake_enabled != enabled {
            self.power.set_enabled(enabled)?;
            self.state.is_keepawake_enabled = enabled;
        }
        Ok(())
    }

    fn set_curtain(&mut self, enabled: bool) -> Result<(), String> {
        if enabled {
            self.platform.set_privacy_curtain(true)?;
            self.state.is_curtain_on = true;
            Ok(())
        } else if self.state.is_curtain_on {
            self.force_curtain_off()
        } else {
            Ok(())
        }
    }

    fn force_curtain_off(&mut self) -> Result<(), String> {
        self.platform.set_privacy_curtain(false)?;
        self.state.is_curtain_on = false;
        Ok(())
    }

    fn apply_layout(&mut self, layout: MonitorLayout) -> Result<(), String> {
        self.platform.confine_cursor(Some(layout.active))?;
        self.state.is_cursor_confined = true;
        self.platform.cover_screen(Some(layout.cover))?;
        self.state.is_internal_covered = true;
        Ok(())
    }

    fn release_layout(&mut self) -> Result<(), String> {
        if self.state.is_cursor_confined || self.state.is_internal_covered {
            self.force_layout_release()
        } else {
            Ok(())
        }
    }

    fn force_layout_release(&mut self) -> Result<(), String> {
        let cursor = self.platform.confine_cursor(None);
        if cursor.is_ok() {
            self.state.is_cursor_confined = false;
        }
        let cover = self.platform.cover_screen(None);
        if cover.is_ok() {
            self.state.is_internal_covered = false;
        }
        cursor.and(cover)
    }

    /// 적용 중인 화면 제한만 모두 푼다.
    fn release_screen(&mut self) -> Result<(), String> {
        let input = self.set_input_lock(false);
        let curtain = self.set_curtain(false);
        let layout = self.release_layout();
        let display = if self.state.is_display_off {
            self.restore_display()
        } else {
            Ok(())
        };
        input.and(curtain).and(layout).and(display)
    }
}

impl Drop for App {
    fn drop(&mut self) {
        if let Err(e) = self.release_screen() {
            eprintln!("[경고] 종료 중 화면 복구 실패: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::Rect;
    use std::{cell::RefCell, rc::Rc};

    const INTERNAL: MonitorInfo = MonitorInfo {
        rect: Rect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        },
        is_primary: true,
        is_internal: true,
    };
    const EXTERNAL: MonitorInfo = MonitorInfo {
        rect: Rect {
            left: 1920,
            top: 0,
            right: 4480,
            bottom: 1440,
        },
        is_primary: false,
        is_internal: false,
    };

    const DESKTOP_PRIMARY: MonitorInfo = MonitorInfo {
        is_internal: false,
        ..INTERNAL
    };

    #[derive(Default)]
    struct Log {
        calls: Vec<&'static str>,
        fail: Option<&'static str>,
        monitors: Vec<MonitorInfo>,
        confined_to: Option<Rect>,
        covered: Option<Rect>,
    }

    #[derive(Clone, Default)]
    struct Mock(Rc<RefCell<Log>>);

    impl Mock {
        fn call(&self, name: &'static str) -> Result<(), String> {
            let mut log = self.0.borrow_mut();
            log.calls.push(name);
            match log.fail {
                Some(target) if target == "*" || target == name => Err("mock failure".into()),
                _ => Ok(()),
            }
        }

        fn calls(&self) -> Vec<&'static str> {
            self.0.borrow().calls.clone()
        }

        fn clear_calls(&self) {
            self.0.borrow_mut().calls.clear();
        }

        /// `"*"`이면 모든 호출이 실패한다.
        fn fail_on(&self, target: Option<&'static str>) {
            self.0.borrow_mut().fail = target;
        }
    }

    impl PlatformController for Mock {
        fn turn_off_display(&self) -> Result<(), String> {
            self.call("off")
        }
        fn restore_display(&self) -> Result<(), String> {
            self.call("restore")
        }
        fn connected_monitors(&self) -> Vec<MonitorInfo> {
            self.0.borrow().monitors.clone()
        }
        fn confine_cursor(&self, rect: Option<Rect>) -> Result<(), String> {
            self.call(if rect.is_some() {
                "confine"
            } else {
                "unconfine"
            })?;
            self.0.borrow_mut().confined_to = rect;
            Ok(())
        }
        fn cover_screen(&self, rect: Option<Rect>) -> Result<(), String> {
            self.call(if rect.is_some() { "cover" } else { "uncover" })?;
            self.0.borrow_mut().covered = rect;
            Ok(())
        }
        fn set_privacy_curtain(&self, enabled: bool) -> Result<(), String> {
            self.call(if enabled { "curtain_on" } else { "curtain_off" })
        }
        fn set_local_input_locked(&self, locked: bool) -> Result<(), String> {
            self.call(if locked { "lock" } else { "unlock" })
        }
        fn capture_hotkey(
            &self,
            _title: &str,
            _current_spec: &str,
            _forbidden_spec: &str,
        ) -> Result<Option<String>, String> {
            self.call("capture")?;
            Ok(None)
        }
    }

    impl PowerControl for Mock {
        fn set_enabled(&mut self, enabled: bool) -> Result<(), String> {
            self.call(if enabled { "awake_on" } else { "awake_off" })
        }
    }

    struct Rig {
        app: App,
        platform: Mock,
        start: Instant,
    }

    impl Rig {
        fn new() -> Self {
            let (app, platform, _) = setup();
            Self {
                app,
                platform,
                start: Instant::now(),
            }
        }

        /// 시작 후 `millis` 시점의 점검을 흉내 낸다.
        fn tick(&mut self, millis: u64, external: bool, rustdesk_running: bool) -> AppState {
            let mut monitors = vec![INTERNAL];
            if external {
                monitors.push(EXTERNAL);
            }
            self.tick_with(millis, monitors, rustdesk_running)
        }

        /// 내장 패널이 없는 데스크탑의 점검.
        fn tick_desktop(&mut self, millis: u64, dual: bool, rustdesk_running: bool) -> AppState {
            let mut monitors = vec![DESKTOP_PRIMARY];
            if dual {
                monitors.push(EXTERNAL);
            }
            self.tick_with(millis, monitors, rustdesk_running)
        }

        fn tick_with(
            &mut self,
            millis: u64,
            monitors: Vec<MonitorInfo>,
            rustdesk_running: bool,
        ) -> AppState {
            self.platform.0.borrow_mut().monitors = monitors.clone();
            let _ = self.app.tick(&SystemSnapshot {
                taken_at: self.start + Duration::from_millis(millis),
                monitors,
                rustdesk_running,
                cpu_temp: Some(50.0),
            });
            self.app.state()
        }

        fn called(&self, name: &str) -> bool {
            self.platform.calls().contains(&name)
        }
    }

    fn setup() -> (App, Mock, Mock) {
        let (platform, power) = (Mock::default(), Mock::default());
        let app = App::new(Box::new(platform.clone()), Box::new(power.clone()));
        (app, platform, power)
    }

    #[test]
    fn starts_with_everything_off() {
        let (app, _, _) = setup();
        assert_eq!(app.state(), AppState::default());
        assert!(app.state().is_auto_detect);
    }

    #[test]
    fn display_toggles_off_then_on() {
        let (mut app, platform, _) = setup();
        app.toggle_display().unwrap();
        assert!(app.state().is_display_off);
        app.toggle_display().unwrap();
        assert!(!app.state().is_display_off);
        assert_eq!(platform.calls(), ["off", "restore"]);
    }

    #[test]
    fn keepawake_toggles_independently_of_display() {
        let (mut app, platform, power) = setup();
        app.toggle_keepawake().unwrap();
        assert!(app.state().is_keepawake_enabled);
        assert!(!app.state().is_display_off);
        app.toggle_keepawake().unwrap();
        assert!(!app.state().is_keepawake_enabled);
        assert_eq!(power.calls(), ["awake_on", "awake_off"]);
        assert!(platform.calls().is_empty());
    }

    #[test]
    fn failures_leave_state_unchanged() {
        let (mut app, platform, power) = setup();
        platform.fail_on(Some("*"));
        power.fail_on(Some("*"));
        assert!(app.toggle_display().is_err());
        assert!(app.toggle_keepawake().is_err());
        assert!(app.select_mode(AppMode::RemotePrivacyMode).is_err());
        assert_eq!(app.state(), AppState::default());
    }

    #[test]
    fn monitor_mode_confines_to_external_and_covers_internal() {
        let mut rig = Rig::new();
        rig.tick(0, true, false);
        rig.app.select_mode(AppMode::MonitorMode).unwrap();
        assert_eq!(rig.app.state().mode, AppMode::MonitorMode);
        assert_eq!(rig.platform.0.borrow().confined_to, Some(EXTERNAL.rect));
        assert_eq!(rig.platform.0.borrow().covered, Some(INTERNAL.rect));
        // 외부 모니터까지 꺼지는 소등 명령은 쓰지 않는다.
        assert!(!rig.called("off"));
    }

    #[test]
    fn monitor_mode_requires_external_monitor() {
        let mut rig = Rig::new();
        rig.tick(0, false, false);
        assert!(rig.app.select_mode(AppMode::MonitorMode).is_err());
        assert_eq!(rig.app.state().mode, AppMode::Normal);
        assert!(rig.platform.calls().is_empty());
    }

    #[test]
    fn modes_are_mutually_exclusive() {
        let mut rig = Rig::new();
        rig.tick(0, true, false);

        rig.app.select_mode(AppMode::MonitorMode).unwrap();
        rig.app.select_mode(AppMode::RemotePrivacyMode).unwrap();
        let state = rig.app.state();
        assert!(state.is_curtain_on && state.is_keepawake_enabled);
        assert!(!state.is_cursor_confined && !state.is_internal_covered);

        rig.app.select_mode(AppMode::AgentMode).unwrap();
        let state = rig.app.state();
        assert!(state.is_display_off && state.is_keepawake_enabled);
        assert!(!state.is_curtain_on);

        rig.app.select_mode(AppMode::MonitorMode).unwrap();
        let state = rig.app.state();
        assert!(state.is_cursor_confined && state.is_internal_covered);
        assert!(!state.is_display_off && !state.is_keepawake_enabled);

        // 같은 모드를 다시 고르면 기본 모드
        rig.app.select_mode(AppMode::MonitorMode).unwrap();
        let state = rig.app.state();
        assert_eq!(state.mode, AppMode::Normal);
        assert!(!state.is_cursor_confined && !state.is_internal_covered);
    }

    #[test]
    fn curtain_goes_up_before_display_wakes() {
        let (mut app, platform, _) = setup();
        app.select_mode(AppMode::AgentMode).unwrap();
        platform.clear_calls();
        app.select_mode(AppMode::RemotePrivacyMode).unwrap();
        assert_eq!(platform.calls(), ["curtain_on", "restore", "lock"]);
    }

    #[test]
    fn remote_mode_locks_and_unlocks_local_input() {
        let (mut app, platform, _) = setup();
        app.select_mode(AppMode::RemotePrivacyMode).unwrap();
        assert!(app.state().is_local_input_locked);
        app.select_mode(AppMode::RemotePrivacyMode).unwrap();
        assert!(!app.state().is_local_input_locked);
        assert_eq!(
            platform.calls(),
            ["curtain_on", "lock", "unlock", "curtain_off"]
        );

        // 화면 소등보다 잠금 해제가 먼저다.
        app.select_mode(AppMode::RemotePrivacyMode).unwrap();
        platform.clear_calls();
        app.select_mode(AppMode::AgentMode).unwrap();
        assert_eq!(platform.calls(), ["unlock", "off", "curtain_off"]);
        assert!(!app.state().is_local_input_locked);
    }

    #[test]
    fn failed_input_lock_rolls_back_remote_mode() {
        let (mut app, platform, _) = setup();
        platform.fail_on(Some("lock"));
        assert!(app.select_mode(AppMode::RemotePrivacyMode).is_err());
        assert_eq!(app.state(), AppState::default());
        assert_eq!(platform.calls(), ["curtain_on", "lock", "curtain_off"]);
    }

    #[test]
    fn input_is_not_locked_without_emergency_hotkey() {
        let (mut app, platform, _) = setup();
        app.set_input_lock_allowed(false);
        app.select_mode(AppMode::RemotePrivacyMode).unwrap();
        assert!(app.state().is_curtain_on && !app.state().is_local_input_locked);
        assert!(!platform.calls().contains(&"lock"));
    }

    #[test]
    fn user_keepawake_survives_mode_changes() {
        let (mut app, _, _) = setup();
        app.toggle_keepawake().unwrap();
        app.select_mode(AppMode::AgentMode).unwrap();
        assert!(app.toggle_keepawake().is_err());
        app.select_mode(AppMode::AgentMode).unwrap();
        assert_eq!(app.state().mode, AppMode::Normal);
        assert!(app.state().is_keepawake_enabled);
    }

    #[test]
    fn failed_mode_entry_rolls_back_to_normal() {
        let mut rig = Rig::new();
        rig.tick(0, true, false);
        rig.platform.fail_on(Some("cover"));
        assert!(rig.app.select_mode(AppMode::MonitorMode).is_err());
        let state = rig.app.state();
        assert_eq!(state.mode, AppMode::Normal);
        assert!(!state.is_cursor_confined);

        rig.platform.fail_on(Some("off"));
        assert!(rig.app.select_mode(AppMode::AgentMode).is_err());
        assert!(!rig.app.state().is_keepawake_enabled);
    }

    #[test]
    fn unplugging_restores_after_grace_period() {
        let mut rig = Rig::new();
        rig.tick(0, true, false);
        rig.app.select_mode(AppMode::MonitorMode).unwrap();

        assert_eq!(rig.tick(1000, false, false).restore_in, Some(3));
        let state = rig.tick(3900, false, false);
        assert_eq!(state.restore_in, Some(1));
        assert_eq!(state.mode, AppMode::MonitorMode);
        assert!(!rig.called("restore"));

        let state = rig.tick(4000, false, false);
        assert_eq!(state.mode, AppMode::Normal);
        assert_eq!(state.restore_in, None);
        assert!(!state.is_cursor_confined && !state.is_internal_covered);
        assert!(rig.called("restore") && rig.called("unconfine"));
    }

    #[test]
    fn replugging_during_grace_cancels_restore() {
        let mut rig = Rig::new();
        rig.tick(0, true, false);
        rig.app.select_mode(AppMode::MonitorMode).unwrap();
        rig.tick(1000, false, false);
        assert_eq!(rig.tick(2000, true, false).restore_in, None);
        assert_eq!(rig.tick(10_000, true, false).mode, AppMode::MonitorMode);
        assert!(!rig.called("restore"));

        // 다시 분리되면 유예는 처음부터 센다.
        assert_eq!(rig.tick(11_000, false, false).restore_in, Some(3));
        assert_eq!(rig.tick(13_000, false, false).mode, AppMode::MonitorMode);
        assert_eq!(rig.tick(14_000, false, false).mode, AppMode::Normal);
    }

    #[test]
    fn unplugging_wakes_display_but_keeps_agent_running() {
        let mut rig = Rig::new();
        rig.tick(0, true, false);
        rig.app.select_mode(AppMode::AgentMode).unwrap();
        rig.tick(1000, false, false);
        let state = rig.tick(4000, false, false);
        assert!(!state.is_display_off);
        assert_eq!(state.mode, AppMode::AgentMode);
        assert!(state.is_keepawake_enabled);
    }

    #[test]
    fn single_screen_agent_mode_stays_dark() {
        let mut rig = Rig::new();
        rig.tick(0, false, false);
        rig.app.select_mode(AppMode::AgentMode).unwrap();
        for second in 1..10 {
            let state = rig.tick(second * 1000, false, false);
            assert!(state.is_display_off);
            assert_eq!(state.restore_in, None);
        }
    }

    #[test]
    fn failed_auto_restore_is_retried() {
        let mut rig = Rig::new();
        rig.tick(0, true, false);
        rig.app.select_mode(AppMode::MonitorMode).unwrap();
        rig.tick(1000, false, false);
        rig.platform.fail_on(Some("restore"));
        assert_eq!(rig.tick(4000, false, false).mode, AppMode::MonitorMode);
        rig.platform.fail_on(None);
        assert_eq!(rig.tick(5000, false, false).mode, AppMode::Normal);
    }

    #[test]
    fn plugging_in_starts_monitor_mode_only_when_auto() {
        let mut rig = Rig::new();
        // 시작할 때 이미 연결된 모니터로는 전환하지 않는다.
        assert_eq!(rig.tick(0, true, false).mode, AppMode::Normal);
        rig.tick(1000, false, false);
        assert_eq!(rig.tick(2000, true, false).mode, AppMode::MonitorMode);

        let mut rig = Rig::new();
        rig.app.toggle_auto_detect();
        rig.tick(0, false, false);
        assert_eq!(rig.tick(1000, true, false).mode, AppMode::Normal);
    }

    #[test]
    fn desktop_plugging_in_does_not_start_monitor_mode() {
        let mut rig = Rig::new();
        assert!(rig.app.state().is_auto_detect);
        rig.tick_desktop(0, false, false);
        let state = rig.tick_desktop(1000, true, false);
        assert_eq!(state.mode, AppMode::Normal);
        assert!(!state.is_cursor_confined && !state.is_internal_covered);
    }

    #[test]
    fn desktop_rustdesk_still_starts_remote_mode() {
        let mut rig = Rig::new();
        rig.tick_desktop(0, true, false);
        let state = rig.tick_desktop(1000, true, true);
        assert_eq!(state.mode, AppMode::RemotePrivacyMode);
        assert!(state.is_curtain_on);
    }

    #[test]
    fn desktop_manual_monitor_mode_covers_secondary() {
        let mut rig = Rig::new();
        rig.tick_desktop(0, true, false);
        rig.app.select_mode(AppMode::MonitorMode).unwrap();
        assert_eq!(
            rig.platform.0.borrow().confined_to,
            Some(DESKTOP_PRIMARY.rect)
        );
        assert_eq!(rig.platform.0.borrow().covered, Some(EXTERNAL.rect));
        rig.app.select_mode(AppMode::MonitorMode).unwrap();
        let state = rig.app.state();
        assert_eq!(state.mode, AppMode::Normal);
        assert!(!state.is_cursor_confined && !state.is_internal_covered);
    }

    #[test]
    fn rustdesk_starts_and_ends_remote_mode() {
        let mut rig = Rig::new();
        rig.tick(0, false, false);
        let state = rig.tick(1000, false, true);
        assert_eq!(state.mode, AppMode::RemotePrivacyMode);
        assert!(state.is_curtain_on && state.is_keepawake_enabled);

        let state = rig.tick(2000, false, false);
        assert_eq!(state.mode, AppMode::Normal);
        assert!(!state.is_curtain_on && !state.is_keepawake_enabled);
    }

    #[test]
    fn rustdesk_is_ignored_when_auto_is_off() {
        let mut rig = Rig::new();
        rig.app.toggle_auto_detect();
        assert_eq!(rig.tick(0, false, true).mode, AppMode::Normal);
        rig.app.toggle_auto_detect();
        let state = rig.tick(1000, false, true);
        assert_eq!(state.mode, AppMode::RemotePrivacyMode);
    }

    #[test]
    fn agent_mode_resumes_after_rustdesk_exits() {
        let mut rig = Rig::new();
        rig.tick(0, false, false);
        rig.app.select_mode(AppMode::AgentMode).unwrap();
        let state = rig.tick(1000, false, true);
        assert_eq!(state.mode, AppMode::RemotePrivacyMode);
        let state = rig.tick(2000, false, false);
        assert_eq!(state.mode, AppMode::AgentMode);
        assert!(state.is_display_off && state.is_keepawake_enabled && !state.is_curtain_on);
    }

    #[test]
    fn resume_falls_back_to_normal_when_monitor_is_gone() {
        let mut rig = Rig::new();
        rig.tick(0, true, false);
        rig.app.select_mode(AppMode::MonitorMode).unwrap();
        let state = rig.tick(1000, true, true);
        assert_eq!(state.mode, AppMode::RemotePrivacyMode);
        let state = rig.tick(2000, false, false);
        assert_eq!(state.mode, AppMode::Normal);
        assert!(!state.is_curtain_on);
    }

    #[test]
    fn manual_remote_mode_stays_without_rustdesk() {
        let mut rig = Rig::new();
        rig.app.select_mode(AppMode::RemotePrivacyMode).unwrap();
        for second in 0..5 {
            let state = rig.tick(second * 1000, false, false);
            assert_eq!(state.mode, AppMode::RemotePrivacyMode);
        }
    }

    #[test]
    fn remote_mode_does_not_reenter_until_rustdesk_restarts() {
        for emergency in [true, false] {
            let mut rig = Rig::new();
            let state = rig.tick(0, false, true);
            assert_eq!(state.mode, AppMode::RemotePrivacyMode);
            if emergency {
                rig.app.emergency_restore().unwrap();
            } else {
                rig.app.select_mode(AppMode::RemotePrivacyMode).unwrap();
            }
            assert_eq!(rig.tick(1000, false, true).mode, AppMode::Normal);
            rig.tick(2000, false, false);
            let state = rig.tick(3000, false, true);
            assert_eq!(state.mode, AppMode::RemotePrivacyMode);
        }
    }

    #[test]
    fn emergency_restore_releases_everything() {
        for mode in [
            AppMode::MonitorMode,
            AppMode::AgentMode,
            AppMode::RemotePrivacyMode,
        ] {
            let mut rig = Rig::new();
            rig.tick(0, true, false);
            rig.app.toggle_keepawake().unwrap();
            rig.app.select_mode(mode).unwrap();
            rig.platform.clear_calls();
            rig.app.emergency_restore().unwrap();
            assert_eq!(
                rig.platform.calls(),
                ["unlock", "restore", "curtain_off", "unconfine", "uncover"]
            );
            let expected = AppState {
                has_external: true,
                cpu_temp: Some(50.0),
                ..AppState::default()
            };
            assert_eq!(rig.app.state(), expected);
        }
    }

    #[test]
    fn emergency_restore_continues_past_failures() {
        let mut rig = Rig::new();
        rig.app.select_mode(AppMode::RemotePrivacyMode).unwrap();
        rig.platform.fail_on(Some("restore"));
        assert!(rig.app.emergency_restore().is_err());
        assert!(!rig.app.state().is_curtain_on);
        assert!(rig.called("unconfine"));
    }

    #[test]
    fn failed_emergency_restore_can_be_retried() {
        let (mut app, platform, _) = setup();
        app.toggle_display().unwrap();
        platform.fail_on(Some("*"));
        assert!(app.emergency_restore().is_err());
        assert!(app.state().is_display_off);
        platform.fail_on(None);
        app.emergency_restore().unwrap();
        assert!(!app.state().is_display_off);
    }

    #[test]
    fn drop_releases_only_what_is_active() {
        let (app, platform, _) = setup();
        drop(app);
        assert!(platform.calls().is_empty());

        for (mode, expected) in [
            (AppMode::AgentMode, vec!["restore"]),
            (AppMode::RemotePrivacyMode, vec!["unlock", "curtain_off"]),
            (AppMode::MonitorMode, vec!["unconfine", "uncover"]),
        ] {
            let mut rig = Rig::new();
            rig.tick(0, true, false);
            rig.app.select_mode(mode).unwrap();
            rig.platform.clear_calls();
            drop(rig.app);
            assert_eq!(rig.platform.calls(), expected);
        }
    }

    #[test]
    fn config_sets_initial_state_and_grace_period() {
        let mut rig = Rig::new();
        rig.app
            .apply_config(&AppConfig {
                auto_detect: false,
                grace_period_secs: 99,
                start_keepawake: true,
                ..AppConfig::default()
            })
            .unwrap();
        let state = rig.app.state();
        assert!(!state.is_auto_detect && state.is_keepawake_enabled);

        rig.tick(0, true, false);
        rig.app.select_mode(AppMode::MonitorMode).unwrap();
        assert_eq!(rig.tick(1000, false, false).restore_in, Some(5));
        assert_eq!(rig.tick(5000, false, false).mode, AppMode::MonitorMode);
        let state = rig.tick(6000, false, false);
        assert_eq!(state.mode, AppMode::Normal);
        assert!(state.is_keepawake_enabled);
    }

    #[test]
    fn grace_period_is_clamped_and_applied() {
        let mut rig = Rig::new();
        for (input, expected) in [(0, 3), (3, 3), (5, 5), (60, 5), (4, 4)] {
            rig.app.set_grace_period(input);
            assert_eq!(rig.app.state().grace_period_secs, expected);
        }
        rig.tick(0, true, false);
        rig.app.select_mode(AppMode::MonitorMode).unwrap();
        assert_eq!(rig.tick(1000, false, false).restore_in, Some(4));
        assert_eq!(rig.tick(5000, false, false).mode, AppMode::Normal);
    }

    #[test]
    fn status_text_shows_mode_temperature_and_countdown() {
        let mut state = AppState::default();
        assert_eq!(state.status_text(), "상태: 기본 | CPU: 미지원");
        state.mode = AppMode::MonitorMode;
        state.cpu_temp = Some(52.0);
        state.restore_in = Some(3);
        assert_eq!(
            state.status_text(),
            "상태: 모니터 모드 | CPU: 52.0°C | 3초 후 화면 복구"
        );
    }
}
