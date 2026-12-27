use global_hotkey::{
    hotkey::{Code, HotKey, Modifiers},
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
};

use crate::{
    app::Command,
    config::{DEFAULT_RESTORE_HOTKEY, DEFAULT_TOGGLE_HOTKEY},
    platform::{MOD_ALT, MOD_CONTROL, MOD_SHIFT, MOD_WIN},
};

pub struct Hotkeys {
    // Drop되면 단축키가 해제되므로 보관
    manager: Option<GlobalHotKeyManager>,
    registered: Vec<HotKey>,
    restore_id: u32,
    toggle_id: u32,
    can_restore: bool,
    toggle_label: Option<String>,
    restore_label: Option<String>,
    restore_win: Option<(u32, u32)>,
}

/// 단축키를 (`MOD_*` 조합, Windows VK)로 바꾼다.
fn to_win_vk(hotkey: &HotKey) -> Option<(u32, u32)> {
    let vk = (b'A'..=b'Z')
        .chain(b'0'..=b'9')
        .find(|&c| parse_key(&char::from(c).to_string()) == Some(hotkey.key))
        .map(u32::from)
        .or_else(|| {
            (1..=12)
                .find(|n| parse_key(&format!("F{n}")) == Some(hotkey.key))
                .map(|n| 0x6F + n)
        })
        .or(match hotkey.key {
            Code::Space => Some(0x20),
            Code::Escape => Some(0x1B),
            Code::Tab => Some(0x09),
            Code::Backquote => Some(0xC0),
            _ => None,
        })?;
    let modifiers = [
        (Modifiers::ALT, MOD_ALT),
        (Modifiers::CONTROL, MOD_CONTROL),
        (Modifiers::SHIFT, MOD_SHIFT),
        (Modifiers::SUPER, MOD_WIN),
    ]
    .into_iter()
    .filter(|&(modifier, _)| hotkey.mods.contains(modifier))
    .fold(0, |mask, (_, bit)| mask | bit);
    Some((modifiers, vk))
}

/// `"Ctrl+Alt+Q"` 형식의 문자열을 단축키로 바꾼다.
pub fn parse_hotkey(spec: &str) -> Result<HotKey, String> {
    let mut modifiers = Modifiers::empty();
    let mut key = None;
    for part in spec.split('+') {
        let name = part.trim().to_ascii_uppercase();
        match name.as_str() {
            "CTRL" | "CONTROL" => modifiers |= Modifiers::CONTROL,
            "ALT" | "OPTION" => modifiers |= Modifiers::ALT,
            "SHIFT" => modifiers |= Modifiers::SHIFT,
            "SUPER" | "WIN" | "CMD" | "META" => modifiers |= Modifiers::SUPER,
            "" => return Err(format!("빈 항목이 있습니다: \"{spec}\"")),
            _ => {
                let code = parse_key(&name)
                    .ok_or_else(|| format!("지원하지 않는 키입니다: \"{}\"", part.trim()))?;
                if key.replace(code).is_some() {
                    return Err(format!("일반 키는 하나만 지정할 수 있습니다: \"{spec}\""));
                }
            }
        }
    }
    let key = key.ok_or_else(|| format!("일반 키가 없습니다: \"{spec}\""))?;
    if modifiers.is_empty() {
        return Err(format!("조합키(Ctrl, Alt 등)가 필요합니다: \"{spec}\""));
    }
    Ok(HotKey::new(Some(modifiers), key))
}

/// 단축키 녹화에서 받는 Windows VK의 키 이름.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn win_vk_to_key_name(vk: u32) -> Option<&'static str> {
    const LETTERS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    const DIGITS: &str = "0123456789";
    const FUNCTIONS: [&str; 12] = [
        "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12",
    ];
    let one = |names: &'static str, index: u32| {
        let index = index as usize;
        &names[index..=index]
    };
    match vk {
        0x41..=0x5A => Some(one(LETTERS, vk - 0x41)),
        0x30..=0x39 => Some(one(DIGITS, vk - 0x30)),
        0x70..=0x7B => Some(FUNCTIONS[(vk - 0x70) as usize]),
        0x20 => Some("Space"),
        0x09 => Some("Tab"),
        0xC0 => Some("~"),
        _ => None,
    }
}

/// 눌린 조합키와 키 이름을 `"Ctrl+Alt+Q"` 형식으로 만든다.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn format_hotkey_spec(
    ctrl: bool,
    alt: bool,
    shift: bool,
    win: bool,
    key_name: &str,
) -> Result<String, String> {
    let mut parts: Vec<&str> = [(ctrl, "Ctrl"), (alt, "Alt"), (shift, "Shift"), (win, "Win")]
        .into_iter()
        .filter_map(|(held, name)| held.then_some(name))
        .collect();
    parts.push(key_name);
    let spec = parts.join("+");
    parse_hotkey(&spec)?;
    Ok(spec)
}

/// 표기가 달라도 같은 단축키인지. 해석할 수 없으면 `false`.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn same_hotkey(a: &str, b: &str) -> bool {
    matches!((parse_hotkey(a), parse_hotkey(b)), (Ok(a), Ok(b)) if a == b)
}

/// `name`은 대문자여야 한다.
fn parse_key(name: &str) -> Option<Code> {
    use Code::*;
    const LETTERS: [Code; 26] = [
        KeyA, KeyB, KeyC, KeyD, KeyE, KeyF, KeyG, KeyH, KeyI, KeyJ, KeyK, KeyL, KeyM, KeyN, KeyO,
        KeyP, KeyQ, KeyR, KeyS, KeyT, KeyU, KeyV, KeyW, KeyX, KeyY, KeyZ,
    ];
    const DIGITS: [Code; 10] = [
        Digit0, Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9,
    ];
    const FUNCTIONS: [Code; 12] = [F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12];

    match name.as_bytes() {
        [c @ b'A'..=b'Z'] => return Some(LETTERS[usize::from(c - b'A')]),
        [c @ b'0'..=b'9'] => return Some(DIGITS[usize::from(c - b'0')]),
        _ => {}
    }
    match name {
        "SPACE" => Some(Space),
        "ESCAPE" | "ESC" => Some(Escape),
        "TAB" => Some(Tab),
        "BACKQUOTE" | "~" => Some(Backquote),
        _ => (1..=12)
            .zip(FUNCTIONS)
            .find(|(n, _)| name == format!("F{n}"))
            .map(|(_, code)| code),
    }
}

/// 설정값을 해석하지 못하면 경고 후 기본값을 쓴다.
fn parse_or_default(name: &str, spec: &str, default: &str) -> (HotKey, String) {
    match parse_hotkey(spec) {
        Ok(hotkey) => (hotkey, spec.split_whitespace().collect()),
        Err(e) => {
            eprintln!("[경고] {name} 단축키 설정 오류, 기본값 {default} 사용: {e}");
            (default_hotkey(default), default.to_string())
        }
    }
}

fn default_hotkey(spec: &str) -> HotKey {
    parse_hotkey(spec).expect("기본 단축키는 항상 유효해야 합니다")
}

/// (화면 토글, 비상 복구) 순서로, 각각 단축키와 표시용 문자열을 돌려준다.
fn resolve(toggle_spec: &str, restore_spec: &str) -> [(HotKey, String); 2] {
    let toggle = parse_or_default("화면 토글", toggle_spec, DEFAULT_TOGGLE_HOTKEY);
    let restore = parse_or_default("비상 복구", restore_spec, DEFAULT_RESTORE_HOTKEY);
    if toggle.0 != restore.0 {
        return [toggle, restore];
    }
    eprintln!("[경고] 화면 토글과 비상 복구 단축키가 같아 기본값을 사용합니다.");
    [DEFAULT_TOGGLE_HOTKEY, DEFAULT_RESTORE_HOTKEY]
        .map(|spec| (default_hotkey(spec), spec.to_string()))
}

impl Hotkeys {
    /// 등록에 실패해도 경고만 남기고 계속 실행한다.
    pub fn register(toggle_spec: &str, restore_spec: &str) -> Self {
        let [(toggle, toggle_name), (restore, restore_name)] = resolve(toggle_spec, restore_spec);

        let mut registered = Vec::new();
        let mut restore_label = None;
        let mut toggle_label = None;
        let manager = match GlobalHotKeyManager::new() {
            Ok(manager) => {
                match manager.register(restore) {
                    Ok(()) => {
                        registered.push(restore);
                        restore_label = Some(restore_name);
                    }
                    Err(e) => {
                        eprintln!("[경고] 비상 복구({restore_name}) 단축키 등록 실패: {e}")
                    }
                }
                match manager.register(toggle) {
                    Ok(()) => {
                        registered.push(toggle);
                        toggle_label = Some(toggle_name);
                    }
                    Err(e) => eprintln!("[경고] 화면 토글({toggle_name}) 단축키 등록 실패: {e}"),
                }
                Some(manager)
            }
            Err(e) => {
                eprintln!("[경고] 전역 단축키를 사용할 수 없습니다: {e}");
                None
            }
        };

        Self {
            manager,
            registered,
            restore_id: restore.id(),
            toggle_id: toggle.id(),
            can_restore: restore_label.is_some(),
            toggle_label,
            restore_label,
            restore_win: to_win_vk(&restore),
        }
    }

    /// macOS는 관리자를 Drop해도 단축키가 남으므로 직접 해제한다.
    fn release(&mut self) {
        if let Some(manager) = self.manager.take() {
            for hotkey in self.registered.drain(..) {
                if let Err(e) = manager.unregister(hotkey) {
                    eprintln!("[경고] 단축키 해제 실패: {e}");
                }
            }
        }
    }

    /// 적용 중인 비상 복구 단축키의 (`MOD_*` 조합, Windows VK).
    pub fn restore_hotkey_win_vk(&self) -> Option<(u32, u32)> {
        self.restore_win
    }

    /// 등록에 성공한 화면 토글 단축키의 표시 문자열.
    pub fn toggle_label(&self) -> Option<&str> {
        self.toggle_label.as_deref()
    }

    /// 등록에 성공한 비상 복구 단축키의 표시 문자열.
    pub fn restore_label(&self) -> Option<&str> {
        self.restore_label.as_deref()
    }

    /// 화면 토글 단축키를 쓸 수 있는지.
    pub fn can_toggle(&self) -> bool {
        self.toggle_label.is_some()
    }

    /// 비상 복구 단축키를 쓸 수 있는지.
    pub fn can_restore(&self) -> bool {
        self.can_restore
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

impl Drop for Hotkeys {
    fn drop(&mut self) {
        self.release();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_only_known_pressed_hotkeys() {
        let keys = Hotkeys {
            manager: None,
            registered: Vec::new(),
            restore_id: 1,
            toggle_id: 2,
            can_restore: true,
            toggle_label: None,
            restore_label: None,
            restore_win: None,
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

    #[test]
    fn parses_valid_specs() {
        let ctrl_alt = Modifiers::CONTROL | Modifiers::ALT;
        for (spec, modifiers, code) in [
            ("Ctrl+Alt+Q", ctrl_alt, Code::KeyQ),
            ("ctrl + alt + 1", ctrl_alt, Code::Digit1),
            ("  Control+Option+W ", ctrl_alt, Code::KeyW),
            ("Alt+F2", Modifiers::ALT, Code::F2),
            ("Alt+F12", Modifiers::ALT, Code::F12),
            (
                "Option+Shift+W",
                Modifiers::ALT | Modifiers::SHIFT,
                Code::KeyW,
            ),
            ("Win+Space", Modifiers::SUPER, Code::Space),
            ("Cmd+Esc", Modifiers::SUPER, Code::Escape),
            ("Meta+Tab", Modifiers::SUPER, Code::Tab),
            ("Super+~", Modifiers::SUPER, Code::Backquote),
            ("Ctrl+Backquote", Modifiers::CONTROL, Code::Backquote),
        ] {
            assert_eq!(
                parse_hotkey(spec),
                Ok(HotKey::new(Some(modifiers), code)),
                "{spec}"
            );
        }
    }

    #[test]
    fn rejects_invalid_specs() {
        for spec in [
            "",
            "Q",
            "F5",
            "Ctrl",
            "Ctrl+",
            "Ctrl++Q",
            "Ctrl+Unknown",
            "Ctrl+F13",
            "Ctrl+F01",
            "Ctrl+Q+W",
        ] {
            assert!(parse_hotkey(spec).is_err(), "{spec}");
        }
    }

    #[test]
    fn maps_hotkeys_to_windows_keys() {
        let map = |spec| to_win_vk(&parse_hotkey(spec).unwrap());
        assert_eq!(map("Ctrl+Alt+W"), Some((MOD_CONTROL | MOD_ALT, 0x57)));
        assert_eq!(map("Win+Shift+1"), Some((MOD_WIN | MOD_SHIFT, 0x31)));
        assert_eq!(map("Alt+F12"), Some((MOD_ALT, 0x7B)));
        assert_eq!(map("Ctrl+~"), Some((MOD_CONTROL, 0xC0)));
    }

    #[test]
    fn names_supported_windows_keys() {
        for (vk, name) in [
            (0x41, "A"),
            (0x5A, "Z"),
            (0x30, "0"),
            (0x39, "9"),
            (0x70, "F1"),
            (0x7B, "F12"),
            (0x20, "Space"),
            (0x09, "Tab"),
            (0xC0, "~"),
        ] {
            assert_eq!(win_vk_to_key_name(vk), Some(name));
            assert!(parse_hotkey(&format!("Ctrl+{name}")).is_ok(), "{name}");
        }
        for vk in [0x1B, 0x10, 0x7C, 0x0D] {
            assert_eq!(win_vk_to_key_name(vk), None);
        }
    }

    #[test]
    fn formats_specs_in_fixed_order() {
        assert_eq!(
            format_hotkey_spec(true, true, true, true, "Q"),
            Ok("Ctrl+Alt+Shift+Win+Q".to_string())
        );
        assert_eq!(
            format_hotkey_spec(false, true, false, false, "F2"),
            Ok("Alt+F2".to_string())
        );
        assert!(format_hotkey_spec(false, false, false, false, "Q").is_err());
        assert!(format_hotkey_spec(true, false, false, false, "Enter").is_err());
    }

    #[test]
    fn compares_hotkeys_ignoring_notation() {
        assert!(same_hotkey("Ctrl+Alt+Q", "option+control+q"));
        assert!(!same_hotkey("Ctrl+Alt+Q", "Ctrl+Alt+W"));
        assert!(!same_hotkey("bad", "bad"));
    }

    #[test]
    fn resolve_falls_back_safely() {
        let names = |toggle, restore| resolve(toggle, restore).map(|(_, name)| name);
        let defaults = ["Ctrl+Alt+Q", "Ctrl+Alt+W"];

        assert_eq!(
            names("Alt + Q", "Ctrl+Shift+D"),
            ["Alt+Q", "Ctrl+Shift+D"]
        );
        assert_eq!(names("Q", ""), defaults);
        assert_eq!(names("Alt+1", "option+1"), defaults);
        // 폴백한 기본값이 다른 쪽 설정과 겹치는 경우
        assert_eq!(names("Ctrl+Alt+W", "bad"), defaults);
    }
}
