use keepawake::KeepAwake;

pub trait PowerControl {
    fn set_enabled(&mut self, enabled: bool) -> Result<(), String>;
}

/// 시스템 절전 차단기. 핸들이 Drop되면 차단이 해제된다.
#[derive(Default)]
pub struct PowerManager {
    handle: Option<KeepAwake>,
}

impl PowerControl for PowerManager {
    fn set_enabled(&mut self, enabled: bool) -> Result<(), String> {
        if !enabled {
            self.handle = None;
        } else if self.handle.is_none() {
            // display(false): 화면 소등은 막지 않고 시스템 절전만 차단
            let handle = keepawake::Builder::default()
                .display(false)
                .idle(true)
                .reason("OpenClam keep awake")
                .app_name("OpenClam")
                .app_reverse_domain("io.github.openclam")
                .create()
                .map_err(|e| format!("절전 방지 설정 실패: {e}"))?;
            self.handle = Some(handle);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enable_and_disable_are_idempotent() {
        let mut power = PowerManager::default();
        assert!(power.handle.is_none());
        for enabled in [true, true, false, false] {
            power.set_enabled(enabled).unwrap();
            assert_eq!(power.handle.is_some(), enabled);
        }
    }
}
