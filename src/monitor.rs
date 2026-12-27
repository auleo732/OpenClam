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
pub struct ScreenLayout {
    pub internal: Rect,
    pub external: Rect,
}

/// 내장/외부 화면 영역을 나눈다. 내장 패널을 식별할 수 없으면 주 모니터를 내장으로 본다.
pub fn split_layout(monitors: &[MonitorInfo]) -> Option<ScreenLayout> {
    if !has_external_monitor(monitors) {
        return None;
    }
    let internal = monitors
        .iter()
        .position(|m| m.is_internal)
        .or_else(|| monitors.iter().position(|m| m.is_primary))
        .unwrap_or(0);
    let internal_rect = monitors[internal].rect;
    let externals = || {
        monitors
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != internal)
            .map(|(_, m)| m)
    };
    // 외부 모니터가 여러 대면 모두 쓰되, 내장 화면과 겹치면 한 대로 제한한다.
    let all = externals().map(|m| m.rect).reduce(Rect::union)?;
    let external = if all.intersects(internal_rect) {
        externals()
            .find(|m| m.is_primary)
            .or_else(|| externals().next())?
            .rect
    } else {
        all
    };
    Some(ScreenLayout {
        internal: internal_rect,
        external,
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
        assert_eq!(split_layout(&one), None);
    }

    #[test]
    fn layout_uses_internal_panel_even_when_external_is_primary() {
        let internal = monitor(100, false, true);
        let external = monitor(0, true, false);
        let layout = split_layout(&[external, internal]).unwrap();
        assert_eq!(layout.internal, internal.rect);
        assert_eq!(layout.external, external.rect);
    }

    #[test]
    fn layout_falls_back_to_primary_as_internal() {
        let layout = split_layout(&[monitor(0, true, false), monitor(100, false, false)]).unwrap();
        assert_eq!(layout.internal.left, 0);
        assert_eq!(layout.external.left, 100);
    }

    #[test]
    fn layout_joins_externals_only_when_internal_is_not_between() {
        let side = [
            monitor(0, true, true),
            monitor(100, false, false),
            monitor(200, false, false),
        ];
        let external = split_layout(&side).unwrap().external;
        assert_eq!((external.left, external.right), (100, 300));

        let between = [
            monitor(0, true, false),
            monitor(100, false, true),
            monitor(200, false, false),
        ];
        let external = split_layout(&between).unwrap().external;
        assert_eq!((external.left, external.right), (0, 100));
    }

    #[test]
    fn sampler_runs_on_this_machine() {
        let reading = Sampler::new().sample();
        assert!(reading.cpu_temp.is_none_or(f32::is_finite));
    }
}
