use tray_icon::{
    menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem},
    Icon, TrayIcon, TrayIconBuilder,
};

use crate::app::{AppState, Command};

const ICON_SIZE: u32 = 32;

pub struct Tray {
    // Drop되면 아이콘이 사라지므로 보관
    _icon: TrayIcon,
    display: MenuItem,
    keepawake: CheckMenuItem,
    quit: MenuItem,
}

impl Tray {
    pub fn new() -> Result<Self, String> {
        let display = MenuItem::new("화면 끄기 / 켜기", true, None);
        let keepawake = CheckMenuItem::new("절전 방지 (Keep Awake)", true, false, None);
        let quit = MenuItem::new("종료 (Quit)", true, None);

        let menu = Menu::new();
        menu.append_items(&[
            &display,
            &keepawake,
            &PredefinedMenuItem::separator(),
            &quit,
        ])
        .map_err(|e| format!("트레이 메뉴 생성 실패: {e}"))?;

        let image = Icon::from_rgba(icon_rgba(), ICON_SIZE, ICON_SIZE)
            .map_err(|e| format!("아이콘 생성 실패: {e}"))?;
        let icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("OpenClam")
            .with_icon(image)
            .build()
            .map_err(|e| format!("트레이 아이콘 생성 실패: {e}"))?;

        Ok(Self {
            _icon: icon,
            display,
            keepawake,
            quit,
        })
    }

    pub fn poll(&self) -> Option<Command> {
        while let Ok(event) = MenuEvent::receiver().try_recv() {
            if event.id == *self.display.id() {
                return Some(Command::ToggleDisplay);
            } else if event.id == *self.keepawake.id() {
                return Some(Command::ToggleKeepAwake);
            } else if event.id == *self.quit.id() {
                return Some(Command::Quit);
            }
        }
        None
    }

    /// 체크 표시를 실제 상태와 맞춘다(클릭 시 자동으로 바뀌므로 실패 시 되돌림).
    pub fn sync(&self, state: AppState) {
        self.keepawake.set_checked(state.is_keepawake_enabled);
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
    fn generated_icon_is_valid() {
        let rgba = icon_rgba();
        assert_eq!(rgba.len(), (ICON_SIZE * ICON_SIZE * 4) as usize);
        assert_eq!(rgba[3], 0);
        assert!(Icon::from_rgba(rgba, ICON_SIZE, ICON_SIZE).is_ok());
    }
}
