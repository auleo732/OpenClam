use global_hotkey::{
    hotkey::{Code, HotKey, Modifiers},
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
};

use crate::app::Command;

pub struct Hotkeys {
    // Drop되면 단축키가 해제되므로 보관
    _manager: Option<GlobalHotKeyManager>,
    restore_id: u32,
    toggle_id: u32,
}

impl Hotkeys {
    /// 등록에 실패해도 경고만 남기고 계속 실행한다.
    pub fn register() -> Self {
        let modifiers = Modifiers::CONTROL | Modifiers::ALT | Modifiers::SHIFT;
        let restore = HotKey::new(Some(modifiers), Code::KeyR);
        let toggle = HotKey::new(Some(modifiers), Code::KeyD);

        let manager = match GlobalHotKeyManager::new() {
            Ok(manager) => {
                for (name, hotkey) in [("비상 복구(R)", restore), ("화면 토글(D)", toggle)] {
                    if let Err(e) = manager.register(hotkey) {
                        eprintln!("[경고] {name} 단축키 등록 실패: {e}");
                    }
                }
                Some(manager)
            }
            Err(e) => {
                eprintln!("[경고] 전역 단축키를 사용할 수 없습니다: {e}");
                None
            }
        };

        Self {
            _manager: manager,
            restore_id: restore.id(),
            toggle_id: toggle.id(),
        }
    }

    pub fn poll(&self) -> Option<Command> {
        while let Ok(event) = GlobalHotKeyEvent::receiver().try_recv() {
            let command = self.command_for(event.id, event.state);
            if command.is_some() {
                return command;
            }
        }
        None
    }

    fn command_for(&self, id: u32, state: HotKeyState) -> Option<Command> {
        if state != HotKeyState::Pressed {
            None
        } else if id == self.restore_id {
            Some(Command::EmergencyRestore)
        } else if id == self.toggle_id {
            Some(Command::ToggleDisplay)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_only_known_pressed_hotkeys() {
        let keys = Hotkeys {
            _manager: None,
            restore_id: 1,
            toggle_id: 2,
        };
        let pressed = HotKeyState::Pressed;
        assert_eq!(
            keys.command_for(1, pressed),
            Some(Command::EmergencyRestore)
        );
        assert_eq!(keys.command_for(2, pressed), Some(Command::ToggleDisplay));
        assert_eq!(keys.command_for(3, pressed), None);
        assert_eq!(keys.command_for(1, HotKeyState::Released), None);
    }
}
