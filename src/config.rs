use std::{
    fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

pub const MIN_GRACE_SECS: u64 = 3;
pub const MAX_GRACE_SECS: u64 = 5;
pub const DEFAULT_TOGGLE_HOTKEY: &str = "Ctrl+Alt+Q";
pub const DEFAULT_RESTORE_HOTKEY: &str = "Ctrl+Alt+W";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub auto_detect: bool,
    pub grace_period_secs: u64,
    pub start_keepawake: bool,
    pub toggle_hotkey: String,
    pub restore_hotkey: String,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            auto_detect: true,
            grace_period_secs: MIN_GRACE_SECS,
            start_keepawake: false,
            toggle_hotkey: DEFAULT_TOGGLE_HOTKEY.to_string(),
            restore_hotkey: DEFAULT_RESTORE_HOTKEY.to_string(),
        }
    }
}

impl AppConfig {
    /// 읽기나 해석에 실패하면 경고를 남기고 기본값을 쓴다.
    pub fn load_or_default(path: &Path) -> Self {
        match Self::load(path) {
            Ok(config) => config,
            Err(e) => {
                eprintln!(
                    "[경고] 설정 파일을 읽지 못해 기본값을 사용합니다({}): {e}",
                    path.display()
                );
                Self::default()
            }
        }
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
        toml::from_str::<Self>(&text)
            .map(Self::clamped)
            .map_err(|e| e.to_string())
    }

    /// 임시 파일에 쓴 뒤 교체해, 도중에 끊겨도 기존 설정이 남게 한다.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let fail = |e: std::io::Error| format!("설정 저장 실패({}): {e}", path.display());
        let text = toml::to_string_pretty(self).map_err(|e| format!("설정 변환 실패: {e}"))?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(fail)?;
        }
        let temp = path.with_extension("toml.tmp");
        fs::write(&temp, text).map_err(fail)?;
        fs::rename(&temp, path).map_err(fail)
    }

    fn clamped(mut self) -> Self {
        self.grace_period_secs = self
            .grace_period_secs
            .clamp(MIN_GRACE_SECS, MAX_GRACE_SECS);
        self
    }
}

/// OS별 기본 설정 파일 경로. 기준 환경 변수가 없으면 `None`.
pub fn default_path() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("APPDATA").map(PathBuf::from);
    #[cfg(target_os = "macos")]
    let base = std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join("Library/Application Support"));
    base.map(|dir| dir.join("OpenClam").join("config.toml"))
}

/// 설정 파일을 텍스트 편집기로 연다. 파일이 없으면 현재 설정으로 먼저 만든다.
pub fn open_config_file(path: &Path, current: &AppConfig) -> Result<(), String> {
    if !path.exists() {
        current.save(path)?;
    }
    #[cfg(target_os = "windows")]
    let mut editor = std::process::Command::new("notepad.exe");
    #[cfg(target_os = "macos")]
    let mut editor = {
        let mut command = std::process::Command::new("open");
        command.args(["-t"]);
        command
    };
    editor
        .arg(path)
        .spawn()
        .map(drop)
        .map_err(|e| format!("설정 파일 열기 실패({}): {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("openclam-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            Self(dir)
        }

        fn file(&self) -> PathBuf {
            self.0.join("nested").join("config.toml")
        }

        fn write(&self, text: &str) -> PathBuf {
            let path = self.file();
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, text).unwrap();
            path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn default_values() {
        let config = AppConfig::default();
        assert!(config.auto_detect);
        assert_eq!(config.grace_period_secs, 3);
        assert!(!config.start_keepawake);
        assert_eq!(config.toggle_hotkey, "Ctrl+Alt+Q");
        assert_eq!(config.restore_hotkey, "Ctrl+Alt+W");
    }

    #[test]
    fn toml_round_trip_and_partial_input() {
        let config = AppConfig {
            auto_detect: false,
            grace_period_secs: 4,
            start_keepawake: true,
            toggle_hotkey: "Alt+Q".into(),
            restore_hotkey: "Ctrl+Shift+D".into(),
        };
        let text = toml::to_string(&config).unwrap();
        assert_eq!(toml::from_str::<AppConfig>(&text).unwrap(), config);

        let partial: AppConfig = toml::from_str("start_keepawake = true").unwrap();
        assert!(partial.auto_detect && partial.start_keepawake);
        assert_eq!(partial.toggle_hotkey, DEFAULT_TOGGLE_HOTKEY);
        assert_eq!(partial.restore_hotkey, DEFAULT_RESTORE_HOTKEY);
    }

    #[test]
    fn grace_period_is_clamped_on_load() {
        let dir = TempDir::new("clamp");
        for (input, expected) in [(1, 3), (4, 4), (99, 5)] {
            let path = dir.write(&format!("grace_period_secs = {input}"));
            assert_eq!(
                AppConfig::load_or_default(&path).grace_period_secs,
                expected
            );
        }
    }

    #[test]
    fn missing_or_broken_file_falls_back_to_default() {
        let dir = TempDir::new("broken");
        assert_eq!(
            AppConfig::load_or_default(&dir.file()),
            AppConfig::default()
        );
        for text in ["auto_detect = ???", "grace_period_secs = -1"] {
            let path = dir.write(text);
            assert_eq!(AppConfig::load_or_default(&path), AppConfig::default());
        }
    }

    #[test]
    fn load_reports_errors() {
        let dir = TempDir::new("load");
        assert!(AppConfig::load(&dir.file()).is_err());
        let path = dir.write("auto_detect = ???");
        assert!(AppConfig::load(&path).is_err());
    }

    #[test]
    fn saves_and_loads_from_new_directory() {
        let dir = TempDir::new("roundtrip");
        let mut config = AppConfig {
            auto_detect: false,
            grace_period_secs: 5,
            start_keepawake: true,
            toggle_hotkey: "Ctrl+Alt+1".into(),
            restore_hotkey: "Alt+F2".into(),
        };
        config.save(&dir.file()).unwrap();
        assert_eq!(AppConfig::load_or_default(&dir.file()), config);

        config.auto_detect = true;
        config.save(&dir.file()).unwrap();
        assert_eq!(AppConfig::load_or_default(&dir.file()), config);
    }
}
