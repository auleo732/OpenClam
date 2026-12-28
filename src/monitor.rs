use std::{
    sync::{Arc, Mutex, PoisonError},
    thread,
    time::{Duration, Instant},
};

use sysinfo::{Components, ProcessRefreshKind, ProcessesToUpdate, System};

use crate::platform::{MonitorInfo, Rect};

const SAMPLE_INTERVAL: Duration = Duration::from_secs(1);

/// 한 번의 주기 점검에 필요한 정보.
#[derive(Debug, Clone)]
pub struct SystemSnapshot {
    pub taken_at: Instant,
    pub monitors: Vec<MonitorInfo>,
    pub rustdesk_running: bool,
    pub cpu_temp: Option<f32>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Reading {
    rustdesk_running: bool,
    cpu_temp: Option<f32>,
}

/// 온도 센서 조회가 오래 걸릴 수 있어 별도 스레드에서 수집하고, UI는 최신 값만 읽는다.
pub struct SystemMonitor {
    latest: Arc<Mutex<Reading>>,
}

impl SystemMonitor {
    pub fn start() -> Result<Self, String> {
        let latest = Arc::new(Mutex::new(Reading::default()));
        let shared = Arc::downgrade(&latest);
        thread::Builder::new()
            .name("system-monitor".into())
            .spawn(move || {
                let mut sampler = Sampler::new();
                loop {
                    let reading = sampler.sample();
                    let Some(latest) = shared.upgrade() else {
                        return;
                    };
                    *latest.lock().unwrap_or_else(PoisonError::into_inner) = reading;
                    drop(latest);
                    thread::sleep(SAMPLE_INTERVAL);
                }
            })
            .map_err(|e| format!("시스템 감시 시작 실패: {e}"))?;
        Ok(Self { latest })
    }

    pub fn snapshot(&self, monitors: Vec<MonitorInfo>) -> SystemSnapshot {
        let reading = *self.latest.lock().unwrap_or_else(PoisonError::into_inner);
        SystemSnapshot {
            taken_at: Instant::now(),
            monitors,
            rustdesk_running: reading.rustdesk_running,
            cpu_temp: reading.cpu_temp,
        }
    }
}

struct Sampler {
    system: System,
    components: Components,
}

impl Sampler {
    fn new() -> Self {
        Self {
            system: System::new(),
            components: Components::new(),
        }
    }

    fn sample(&mut self) -> Reading {
        self.system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing(),
        );
        let rustdesk_running = has_rustdesk(
            self.system
                .processes()
                .values()
                .map(|process| process.name().to_string_lossy()),
        );
        self.components.refresh(true);
        let cpu_temp = pick_cpu_temp(
            self.components
                .iter()
                .map(|component| (component.label(), component.temperature())),
        );
        Reading {
            rustdesk_running,
            cpu_temp,
        }
    }
}

fn has_rustdesk(names: impl IntoIterator<Item = impl AsRef<str>>) -> bool {
    names
        .into_iter()
        .any(|name| name.as_ref().to_lowercase().contains("rustdesk"))
}

/// CPU 관련 센서 중 가장 높은 온도. Windows의 sysinfo는 "Computer" 하나만 제공한다.
fn pick_cpu_temp<'a>(sensors: impl IntoIterator<Item = (&'a str, Option<f32>)>) -> Option<f32> {
    const CPU_LABELS: [&str; 6] = ["cpu", "core", "package", "tctl", "tdie", "computer"];
    sensors
        .into_iter()
        .filter(|(label, _)| {
            let label = label.to_lowercase();
            CPU_LABELS.iter().any(|key| label.contains(key))
        })
        .filter_map(|(_, temp)| temp)
        .filter(|temp| temp.is_finite() && (1.0..=150.0).contains(temp))
        .reduce(f32::max)
}

pub fn format_cpu_temp(temp: Option<f32>) -> String {
    match temp {
        Some(temp) => format!("CPU: {temp:.1}°C"),
        None => "CPU: 미지원".into(),
    }
}

pub fn has_external_monitor(monitors: &[MonitorInfo]) -> bool {
    monitors.len() >= 2
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonitorLayout {
    /// 검게 가릴 영역.
    pub cover: Rect,
    /// 마우스를 가둘 영역.
    pub active: Rect,
    /// 모니터 연결만으로 모니터 모드에 자동 진입해도 되는지(노트북만 해당).
    pub auto_trigger: bool,
}

/// 노트북은 내장 패널을, 데스크탑은 보조 모니터를 가린다.
pub fn plan_monitors(monitors: &[MonitorInfo]) -> Option<MonitorLayout> {
    if !has_external_monitor(monitors) {
        return None;
    }
    match monitors.iter().position(|m| m.is_internal) {
        Some(internal) => plan_laptop(monitors, internal),
        None => plan_desktop(monitors),
    }
}

fn others(monitors: &[MonitorInfo], index: usize) -> impl Iterator<Item = &MonitorInfo> {
    monitors
        .iter()
        .enumerate()
        .filter(move |(i, _)| *i != index)
        .map(|(_, m)| m)
}

fn plan_laptop(monitors: &[MonitorInfo], internal: usize) -> Option<MonitorLayout> {
    let cover = monitors[internal].rect;
    let externals = || others(monitors, internal);
    // 외부 모니터가 여러 대면 모두 쓰되, 내장 화면과 겹치면 한 대로 제한한다.
    let all = externals().map(|m| m.rect).reduce(Rect::union)?;
    let active = if all.intersects(cover) {
        externals()
            .find(|m| m.is_primary)
            .or_else(|| externals().next())?
            .rect
    } else {
        all
    };
    Some(MonitorLayout {
        cover,
        active,
        auto_trigger: true,
    })
}

fn plan_desktop(monitors: &[MonitorInfo]) -> Option<MonitorLayout> {
    let primary = monitors.iter().position(|m| m.is_primary).unwrap_or(0);
    let active = monitors[primary].rect;
    // 주 모니터는 어떤 경우에도 가리지 않는다.
    let secondaries = || {
        others(monitors, primary)
            .map(|m| m.rect)
            .filter(move |rect| !rect.intersects(active))
    };
    let all = secondaries().reduce(Rect::union)?;
    let cover = if all.intersects(active) {
        secondaries()
            .max_by_key(|r| i64::from(r.right - r.left) * i64::from(r.bottom - r.top))?
    } else {
        all
    };
    Some(MonitorLayout {
        cover,
        active,
        auto_trigger: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor(left: i32, is_primary: bool, is_internal: bool) -> MonitorInfo {
        MonitorInfo {
            rect: Rect {
                left,
                top: 0,
                right: left + 100,
                bottom: 100,
            },
            is_primary,
            is_internal,
        }
    }

    #[test]
    fn detects_rustdesk_ignoring_case() {
        assert!(has_rustdesk(["explorer.exe", "RustDesk.exe"]));
        assert!(has_rustdesk(["rustdesk"]));
        assert!(!has_rustdesk(["explorer.exe", "mstsc.exe"]));
        assert!(!has_rustdesk(Vec::<String>::new()));
    }

    #[test]
    fn picks_hottest_valid_cpu_sensor() {
        let sensors = [
            ("GPU", Some(90.0)),
            ("CPU Core 1", Some(50.0)),
            ("Package id 0", Some(62.5)),
            ("CPU broken", Some(f32::NAN)),
            ("CPU none", None),
        ];
        assert_eq!(pick_cpu_temp(sensors), Some(62.5));
        assert_eq!(pick_cpu_temp([("Computer", Some(45.0))]), Some(45.0));
        assert_eq!(pick_cpu_temp([("GPU", Some(90.0))]), None);
        assert_eq!(pick_cpu_temp([]), None);
    }

    #[test]
    fn formats_cpu_temp() {
        assert_eq!(format_cpu_temp(Some(52.0)), "CPU: 52.0°C");
        assert_eq!(format_cpu_temp(Some(67.89)), "CPU: 67.9°C");
        assert_eq!(format_cpu_temp(None), "CPU: 미지원");
    }

    #[test]
    fn external_monitor_needs_two_screens() {
        let one = [monitor(0, true, true)];
        let two = [monitor(0, true, true), monitor(100, false, false)];
        assert!(!has_external_monitor(&[]));
        assert!(!has_external_monitor(&one));
        assert!(has_external_monitor(&two));
        assert_eq!(plan_monitors(&one), None);
    }

    #[test]
    fn layout_uses_internal_panel_even_when_external_is_primary() {
        let internal = monitor(100, false, true);
        let external = monitor(0, true, false);
        let layout = plan_monitors(&[external, internal]).unwrap();
        assert_eq!(layout.cover, internal.rect);
        assert_eq!(layout.active, external.rect);
        assert!(layout.auto_trigger);
    }

    #[test]
    fn desktop_covers_secondary_and_never_auto_triggers() {
        let primary = monitor(0, true, false);
        let secondary = monitor(100, false, false);
        let layout = plan_monitors(&[secondary, primary]).unwrap();
        assert_eq!(layout.cover, secondary.rect);
        assert_eq!(layout.active, primary.rect);
        assert!(!layout.auto_trigger);
    }

    #[test]
    fn desktop_never_covers_primary_between_secondaries() {
        let left = monitor(0, false, false);
        let primary = monitor(100, true, false);
        let mut right = monitor(200, false, false);
        right.rect.right = 500;
        let layout = plan_monitors(&[left, primary, right]).unwrap();
        assert_eq!(layout.active, primary.rect);
        assert_eq!(layout.cover, right.rect);
        assert!(!layout.cover.intersects(primary.rect));
    }

    #[test]
    fn desktop_mirrored_screens_are_not_covered() {
        let monitors = [monitor(0, true, false), monitor(0, false, false)];
        assert_eq!(plan_monitors(&monitors), None);
    }

    #[test]
    fn layout_joins_externals_only_when_internal_is_not_between() {
        let side = [
            monitor(0, true, true),
            monitor(100, false, false),
            monitor(200, false, false),
        ];
        let external = plan_monitors(&side).unwrap().active;
        assert_eq!((external.left, external.right), (100, 300));

        let between = [
            monitor(0, true, false),
            monitor(100, false, true),
            monitor(200, false, false),
        ];
        let external = plan_monitors(&between).unwrap().active;
        assert_eq!((external.left, external.right), (0, 100));
    }

    #[test]
    fn sampler_runs_on_this_machine() {
        let reading = Sampler::new().sample();
        assert!(reading.cpu_temp.is_none_or(f32::is_finite));
    }
}
