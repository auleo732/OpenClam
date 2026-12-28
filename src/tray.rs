use tray_icon::{
    menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu},
    Icon, TrayIcon, TrayIconBuilder,
};

use crate::{
    app::{AppMode, AppState, Command},
    config::{MAX_GRACE_SECS, MIN_GRACE_SECS},
};

const ICON_SIZE: u32 = 32;
const DISPLAY_LABEL: &str = "화면 끄기 / 켜기";
const CAPTURE_TOGGLE_LABEL: &str = "화면 끄기/켜기 키 변경...";
const CAPTURE_RESTORE_LABEL: &str = "비상 복구 키 변경...";

pub struct Tray {
    // Drop되면 아이콘이 사라지므로 보관
    _icon: TrayIcon,
    status: MenuItem,
    modes: [(AppMode, CheckMenuItem); 3],
    auto_detect: CheckMenuItem,
    display: MenuItem,
    keepawake: CheckMenuItem,
    capture_toggle: MenuItem,
    capture_restore: MenuItem,
    reset_hotkeys: MenuItem,
    grace: Vec<(u64, CheckMenuItem)>,
    quit: MenuItem,
}

impl Tray {
    pub fn new(
        state: AppState,
        notice: Option<&str>,
        toggle_hotkey: Option<&str>,
        restore_hotkey: Option<&str>,
    ) -> Result<Self, String> {
        let status = MenuItem::new(state.status_text(), false, None);
        let modes = [
            (AppMode::MonitorMode, "모니터 모드 (외부 모니터 / 집중)"),
            (AppMode::AgentMode, "에이전트 모드 (24h 무인 가동)"),
            (AppMode::RemotePrivacyMode, "원격 보안 모드 (커튼)"),
        ]
        .map(|(mode, label)| (mode, CheckMenuItem::new(label, true, false, None)));
        let auto_detect = CheckMenuItem::new("자동 감지 (모니터/RustDesk)", true, true, None);
        let display = MenuItem::new(with_key(DISPLAY_LABEL, toggle_hotkey), true, None);
        let keepawake = CheckMenuItem::new("절전 방지 (Keep Awake)", true, false, None);
        let quit = MenuItem::new("종료 (Quit)", true, None);

        let capture_toggle =
            MenuItem::new(with_key(CAPTURE_TOGGLE_LABEL, toggle_hotkey), true, None);
        let capture_restore =
            MenuItem::new(with_key(CAPTURE_RESTORE_LABEL, restore_hotkey), true, None);
        let reset_hotkeys = MenuItem::new("기본값으로 초기화 (Ctrl+Alt+Q / W)", true, None);
        let grace: Vec<_> = (MIN_GRACE_SECS..=MAX_GRACE_SECS)
            .map(|secs| {
                let item = CheckMenuItem::new(format!("{secs}초"), true, false, None);
                (secs, item)
            })
            .collect();

        let submenu_error = |e: tray_icon::menu::Error| format!("설정 메뉴 생성 실패: {e}");
        let hotkey_menu = Submenu::new("단축키 설정", true);
        hotkey_menu
            .append_items(&[
                &capture_toggle,
                &capture_restore,
                &PredefinedMenuItem::separator(),
                &reset_hotkeys,
            ])
            .map_err(submenu_error)?;
        let grace_menu = Submenu::new("자동 복구 시간", true);
        for (_, item) in &grace {
            grace_menu.append(item).map_err(submenu_error)?;
        }

        let menu = Menu::new();
        menu.append_items(&[
            &status,
            &PredefinedMenuItem::separator(),
            &modes[0].1,
            &modes[1].1,
            &modes[2].1,
            &auto_detect,
            &PredefinedMenuItem::separator(),
            &display,
            &keepawake,
            &PredefinedMenuItem::separator(),
            &hotkey_menu,
            &grace_menu,
            &PredefinedMenuItem::separator(),
            &quit,
        ])
        .map_err(|e| format!("트레이 메뉴 생성 실패: {e}"))?;
        if let Some(notice) = notice {
            menu.insert(&MenuItem::new(notice, false, None), 1)
                .map_err(|e| format!("권한 안내 표시 실패: {e}"))?;
        }

        let image = Icon::from_rgba(icon_rgba(), ICON_SIZE, ICON_SIZE)
            .map_err(|e| format!("아이콘 생성 실패: {e}"))?;
        let icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("OpenClam")
            .with_icon(image)
            .build()
            .map_err(|e| format!("트레이 아이콘 생성 실패: {e}"))?;

        let tray = Self {
            _icon: icon,
            status,
            modes,
            auto_detect,
            display,
            keepawake,
            capture_toggle,
            capture_restore,
            reset_hotkeys,
            grace,
            quit,
        };
        tray.sync(state, toggle_hotkey, restore_hotkey);
        Ok(tray)
    }

    pub fn poll(&self) -> Option<Command> {
        while let Ok(event) = MenuEvent::receiver().try_recv() {
            if let Some((mode, _)) = self.modes.iter().find(|(_, item)| event.id == *item.id()) {
                return Some(Command::SelectMode(*mode));
            } else if event.id == *self.auto_detect.id() {
                return Some(Command::ToggleAutoDetect);
            } else if event.id == *self.display.id() {
                return Some(Command::ToggleDisplay);
            } else if event.id == *self.keepawake.id() {
                return Some(Command::ToggleKeepAwake);
            } else if event.id == *self.capture_toggle.id() {
                return Some(Command::CaptureToggleHotkey);
            } else if event.id == *self.capture_restore.id() {
                return Some(Command::CaptureRestoreHotkey);
            } else if event.id == *self.reset_hotkeys.id() {
                return Some(Command::ResetHotkeys);
            } else if let Some((secs, _)) =
                self.grace.iter().find(|(_, item)| event.id == *item.id())
            {
                return Some(Command::SetGracePeriod(*secs));
            } else if event.id == *self.quit.id() {
                return Some(Command::Quit);
            }
        }
        None
    }

    /// 메뉴를 실제 상태와 맞춘다(체크는 클릭 시 자동으로 바뀌므로 실패 시 되돌림).
    /// 단축키는 등록에 성공한 것만 `Some`으로 넘긴다.
    pub fn sync(
        &self,
        state: AppState,
        toggle_hotkey: Option<&str>,
        restore_hotkey: Option<&str>,
    ) {
        let text = state.status_text();
        if self.status.text() != text {
            self.status.set_text(text);
        }
        for (mode, item) in &self.modes {
            item.set_checked(state.mode == *mode);
            // 켜져 있는 모드는 언제든 끌 수 있어야 한다.
            item.set_enabled(
                *mode != AppMode::MonitorMode || state.has_external || state.mode == *mode,
            );
        }
        self.auto_detect.set_checked(state.is_auto_detect);
        self.keepawake.set_checked(state.is_keepawake_enabled);
        self.keepawake.set_enabled(!state.mode.forces_keepawake());
        for (item, base, hotkey) in [
            (&self.display, DISPLAY_LABEL, toggle_hotkey),
            (&self.capture_toggle, CAPTURE_TOGGLE_LABEL, toggle_hotkey),
            (&self.capture_restore, CAPTURE_RESTORE_LABEL, restore_hotkey),
        ] {
            let label = with_key(base, hotkey);
            if item.text() != label {
                item.set_text(label);
            }
        }
        for (secs, item) in &self.grace {
            item.set_checked(state.grace_period_secs == *secs);
        }
    }
}

/// 등록된 단축키가 있으면 이름 뒤에 붙인다.
fn with_key(base: &str, hotkey: Option<&str>) -> String {
    match hotkey {
        Some(hotkey) => format!("{base} ({hotkey})"),
        None => base.to_string(),
    }
}

/// 청록색 원 안에 흰색 화면 모양.
fn icon_rgba() -> Vec<u8> {
    let center = (ICON_SIZE as f32 - 1.0) / 2.0;
    let radius = ICON_SIZE as f32 / 2.0;
    let mut rgba = Vec::with_capacity((ICON_SIZE * ICON_SIZE * 4) as usize);
    for y in 0..ICON_SIZE {
        for x in 0..ICON_SIZE {
            let (dx, dy) = (x as f32 - center, y as f32 - center);
            let screen = (8..24).contains(&x) && (10..20).contains(&y);
            let base = (6..26).contains(&x) && (21..23).contains(&y);
            let pixel = if screen || base {
                [255, 255, 255, 255]
            } else if dx * dx + dy * dy <= radius * radius {
                [0, 137, 150, 255]
            } else {
                [0, 0, 0, 0]
            };
            rgba.extend_from_slice(&pixel);
        }
    }
    rgba
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_label_shows_current_hotkey() {
        assert_eq!(
            with_key(DISPLAY_LABEL, Some("Alt+Q")),
            "화면 끄기 / 켜기 (Alt+Q)"
        );
        assert_eq!(with_key(DISPLAY_LABEL, None), "화면 끄기 / 켜기");
    }

    #[test]
    fn generated_icon_is_valid() {
        let rgba = icon_rgba();
        assert_eq!(rgba.len(), (ICON_SIZE * ICON_SIZE * 4) as usize);
        assert_eq!(rgba[3], 0);
        assert!(Icon::from_rgba(rgba, ICON_SIZE, ICON_SIZE).is_ok());
    }
}
