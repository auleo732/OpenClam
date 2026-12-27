use crate::{platform::PlatformController, power::PowerControl};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    ToggleDisplay,
    ToggleKeepAwake,
    EmergencyRestore,
    Quit,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AppState {
    pub is_display_off: bool,
    pub is_keepawake_enabled: bool,
}

pub struct App {
    state: AppState,
    platform: Box<dyn PlatformController>,
    power: Box<dyn PowerControl>,
}

impl App {
    pub fn new(platform: Box<dyn PlatformController>, power: Box<dyn PowerControl>) -> Self {
        Self {
            state: AppState::default(),
            platform,
            power,
        }
    }

    pub fn state(&self) -> AppState {
        self.state
    }

    /// 상태는 OS 호출이 성공했을 때만 바뀐다.
    pub fn toggle_display(&mut self) -> Result<(), String> {
        if self.state.is_display_off {
            self.platform.restore_display()?;
        } else {
            self.platform.turn_off_display()?;
        }
        self.state.is_display_off = !self.state.is_display_off;
        Ok(())
    }

    pub fn toggle_keepawake(&mut self) -> Result<(), String> {
        let enabled = !self.state.is_keepawake_enabled;
        self.power.set_enabled(enabled)?;
        self.state.is_keepawake_enabled = enabled;
        Ok(())
    }

    /// 기록된 상태와 무관하게 항상 화면을 켜고 초기 상태로 되돌린다.
    pub fn emergency_restore(&mut self) -> Result<(), String> {
        let display = self.platform.restore_display();
        if display.is_ok() {
            self.state.is_display_off = false;
        }
        let power = self.power.set_enabled(false);
        if power.is_ok() {
            self.state.is_keepawake_enabled = false;
        }
        display.and(power)
    }
}

impl Drop for App {
    fn drop(&mut self) {
        if self.state.is_display_off {
            if let Err(e) = self.platform.restore_display() {
                eprintln!("[경고] 종료 중 화면 복구 실패: {e}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc};

    #[derive(Default)]
    struct Log {
        calls: Vec<&'static str>,
        fail: bool,
    }

    #[derive(Clone, Default)]
    struct Mock(Rc<RefCell<Log>>);

    impl Mock {
        fn call(&self, name: &'static str) -> Result<(), String> {
            let mut log = self.0.borrow_mut();
            log.calls.push(name);
            if log.fail {
                Err("mock failure".into())
            } else {
                Ok(())
            }
        }

        fn calls(&self) -> Vec<&'static str> {
            self.0.borrow().calls.clone()
        }

        fn set_fail(&self, fail: bool) {
            self.0.borrow_mut().fail = fail;
        }
    }

    impl PlatformController for Mock {
        fn turn_off_display(&self) -> Result<(), String> {
            self.call("off")
        }
        fn restore_display(&self) -> Result<(), String> {
            self.call("restore")
        }
    }

    impl PowerControl for Mock {
        fn set_enabled(&mut self, enabled: bool) -> Result<(), String> {
            self.call(if enabled { "awake_on" } else { "awake_off" })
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
        platform.set_fail(true);
        power.set_fail(true);
        assert!(app.toggle_display().is_err());
        assert!(app.toggle_keepawake().is_err());
        assert_eq!(app.state(), AppState::default());
    }

    #[test]
    fn emergency_restore_resets_state() {
        let (mut app, _, _) = setup();
        app.toggle_display().unwrap();
        app.toggle_keepawake().unwrap();
        app.emergency_restore().unwrap();
        assert_eq!(app.state(), AppState::default());
    }

    #[test]
    fn emergency_restore_calls_platform_even_when_display_is_on() {
        let (mut app, platform, _) = setup();
        app.emergency_restore().unwrap();
        assert_eq!(platform.calls(), ["restore"]);
    }

    #[test]
    fn failed_emergency_restore_can_be_retried() {
        let (mut app, platform, _) = setup();
        app.toggle_display().unwrap();
        platform.set_fail(true);
        assert!(app.emergency_restore().is_err());
        assert!(app.state().is_display_off);
        platform.set_fail(false);
        app.emergency_restore().unwrap();
        assert!(!app.state().is_display_off);
    }

    #[test]
    fn drop_restores_display_only_when_off() {
        let (app, platform, _) = setup();
        drop(app);
        assert!(platform.calls().is_empty());

        let (mut app, platform, _) = setup();
        app.toggle_display().unwrap();
        drop(app);
        assert_eq!(platform.calls(), ["off", "restore"]);
    }
}
