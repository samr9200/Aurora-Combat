//! Temporary limits shared by the background renderer and network dispatcher.
use super::*;
use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::Ordering::Relaxed;

#[derive(Default)]
pub(super) struct Resources {
    away: Option<Instant>,
    sample: Option<Instant>,
    healthy: Option<Instant>,
    retry: Option<Instant>,
    release: Option<Instant>,
    ramp: Option<Instant>,
    level: u8,
    ceiling: u32,
    failures: u32,
    previous_failures: u32,
    restarts: u32,
    pub(super) slow: bool,
    pub(super) paused: bool,
}

fn pressure(pc: crate::sys_probe::SystemMemory) -> u8 {
    let low = |available: u64, committed: u64| {
        (pc.total > 0 && pc.available * 100 < pc.total * available)
            || (pc.commit_limit > 0 && pc.committed * 100 >= pc.commit_limit * committed)
    };
    if low(5, 95) {
        2
    } else if low(10, 85) {
        1
    } else {
        0
    }
}

impl Resources {
    pub(super) fn retrying(&self) -> bool {
        self.retry.is_some()
    }

    pub(super) fn pressed(&self) -> bool {
        self.level > 0
    }

    // Tighten immediately. Require 20 healthy seconds before easing memory limits.
    fn update(&mut self, now: Instant, away: bool, hidden: bool, manual: bool, sample: Option<u8>) -> bool {
        let was_idle = self.paused;
        let old_level = self.level;
        if let Some(level) = sample {
            if level >= self.level {
                self.level = level;
                self.healthy = None;
            } else if now.duration_since(*self.healthy.get_or_insert(now)) >= Duration::from_secs(20) {
                self.level = level;
                self.healthy = None;
            }
        }
        if !away {
            self.away = None;
        }
        let seconds = if away {
            now.duration_since(*self.away.get_or_insert(now)).as_secs()
        } else {
            0
        };
        self.paused = away && (hidden || seconds >= 60 || self.level == 2);
        self.slow = self.paused || seconds >= 30;
        if (self.paused && !was_idle) || self.level > old_level {
            self.release = Some(now + Duration::from_secs(if self.level == 2 { 0 } else { 3 }));
        }
        if !self.paused && !self.pressed() {
            self.release = None;
        }
        let background = if self.paused || manual {
            4
        } else if self.slow {
            12
        } else if away {
            24
        } else {
            u32::MAX
        };
        let target = background.min(match self.level {
            2 => 2,
            1 => 8,
            _ => u32::MAX,
        });
        let previous = self.ceiling;
        if self.ceiling == 0 || target <= self.ceiling {
            self.ceiling = target;
            self.ramp = None;
        } else if self.ramp.is_none_or(|at| now >= at) {
            self.ceiling = (self.ceiling + 8).min(target);
            if self.ceiling >= 192 {
                self.ceiling = u32::MAX;
            }
            self.ramp = Some(now + Duration::from_millis(500));
        }
        self.ceiling != previous
    }
}

impl App {
    pub(super) fn apply_resource_limits(&self) {
        let limit = self.resources.ceiling;
        let stats = &self.net.stats;
        stats.resource_limit.store(limit, Relaxed);
        stats.resource_changed.notify_one();
        let bandwidth = bandwidth_kbps(&self.settings);
        self.net.set_bandwidth(match limit {
            1..=4 => bandwidth.min(750.0),
            5..=12 => bandwidth.min(1500.0),
            _ => bandwidth,
        });
    }

    pub(super) fn resource_frame(&mut self, focused: bool, hidden: bool, presenting: bool) {
        let now = Instant::now();
        if self.net.stats.pressure.restart.load(Relaxed) && self.resources.retry.is_none_or(|at| now >= at) {
            self.restart_network(now);
        }
        let enabled = self.settings.background_saving
            && matches!(self.screen, Screen::World)
            && !presenting
            && !self.demo
            && self.capture.is_none()
            && !self.frame_profile.enabled()
            && !self.snapshots.drawing();
        let away = enabled && !self.outside.focused() && (!focused || hidden);
        let poll = &self.net.stats.pressure;
        let failures = poll.failures.load(Relaxed);
        let due = self.resources.sample.is_none_or(|at| now >= at);
        let pc = due.then(crate::sys_probe::system_memory).flatten();
        let sample = if poll.stalled() || failures != self.resources.failures {
            Some(2)
        } else {
            pc.map(pressure)
        };
        self.resources.failures = failures;
        if self.resources.update(now, away, hidden, self.gaming_mode.on, sample) {
            self.apply_resource_limits();
        }
        self.scene.textures.ram_pressure = self.resources.pressed();
        if self.resources.release.is_some_and(|at| now >= at) && !self.snapshots.drawing() {
            self.resources.release = Some(now + Duration::from_secs(120));
            self.scene.meshes.reclaim_unused(&self.scene.jobs);
            self.reclaim_idle_memory();
        }
        if due {
            self.resources.sample = Some(now + Duration::from_secs(5));
            self.record_resources(now, pc);
        }
    }

    fn restart_network(&mut self, now: Instant) {
        let Ok(net) = NetClient::new(crate::net_adapters::mode(&self.settings)) else {
            self.resources.retry = Some(now + Duration::from_secs(5));
            if !matches!(self.screen, Screen::Login) {
                self.on_disconnected(aurora_i18n::tr!("network-pressure-wait"), true);
            } else {
                self.login_progress = None;
                self.login_form.busy = false;
                self.login_form.error = Some(aurora_i18n::tr!("network-pressure-wait").to_owned());
            }
            log::warn!("Network runtime unavailable, retrying in five seconds");
            return;
        };
        self.resources.previous_failures += self.net.stats.pressure.failures.load(Relaxed);
        self.resources.failures = 0;
        self.resources.retry = None;
        self.resources.release = Some(now);
        self.resources.level = 2;
        self.resources.healthy = None;
        self.resources.ceiling = 2;
        let reason = aurora_i18n::tr!("network-pressure-lost");
        if matches!(self.screen, Screen::Login) {
            self.login_form.busy = false;
            self.login_progress = None;
            self.login_form.error = Some(reason.to_string());
        } else {
            self.on_disconnected(reason, true);
        }
        net.set_agent_language(aurora_i18n::grid_language(), self.settings.language_is_public);
        net.set_object_cache_dir(Some(crate::settings::asset_cache_dir().join("objects")));
        self.voice_http =
            aurora_voice::VoiceHttp::shared(net.caps_http(), net.runtime().clone()).with_connectivity(net.stats.connectivity.subscribe());
        self.map_tiles = ui::map_tiles::MapTiles::new();
        self.login_info = ui::news::LoginInfo::start(net.runtime());
        self.updater = crate::updater::Updater::new(net.runtime(), self.settings.update_channel);
        std::mem::replace(&mut self.net, net).retire();
        self.resources.restarts += 1;
        self.apply_resource_limits();
        log::warn!("Network runtime replaced after repeated Windows error 1450");
    }

    fn record_resources(&self, now: Instant, pc: Option<crate::sys_probe::SystemMemory>) {
        let memory = crate::sys_probe::process_memory().unwrap_or_default();
        let pc = pc.unwrap_or_default();
        let (handles, paged, nonpaged) = kernel_usage();
        let video = self.gfx.as_ref().and_then(|g| g.renderer.video_memory.read(&g.renderer.device));
        let mesh = self.scene.meshes.held_bytes();
        let stats = &self.net.stats;
        let idle = self.resources.away.map_or(0, |at| now.duration_since(at).as_secs());
        let line = format!(
            "{}  {}/{}  {}/{}  {}  {}/{}  {}  {}/{}  {}/{}/{}  {}  {}/{}",
            idle,
            pc.available >> 20,
            pc.committed >> 20,
            memory.private >> 20,
            memory.working_set >> 20,
            video.map_or(0, |v| v.usage >> 20),
            mesh.bytes >> 20,
            mesh.unused >> 20,
            handles,
            paged,
            nonpaged,
            stats.http_in_flight.load(Relaxed),
            stats.http_queued.load(Relaxed),
            stats.asset_limit.load(Relaxed),
            self.resources.level,
            self.resources.previous_failures + self.resources.failures,
            self.resources.restarts
        );
        if let Ok(mut history) = HISTORY.lock() {
            if history.len() >= 180 {
                history.pop_front();
            }
            history.push_back((now, line));
        }
    }
}

static HISTORY: Mutex<VecDeque<(Instant, String)>> = Mutex::new(VecDeque::new());

pub(crate) fn write_history(out: &mut String) {
    use std::fmt::Write;
    if let Ok(history) = HISTORY.try_lock() {
        for (i, (at, line)) in history.iter().rev().enumerate() {
            let _ = writeln!(out, "resources_{i}={} {line}", at.elapsed().as_secs());
        }
    }
}

pub(crate) fn show_history(ui: &mut egui::Ui) {
    ui.collapsing(aurora_i18n::tr!("monitor-resource-history"), |ui| {
        ui.small(aurora_i18n::tr!("monitor-resource-columns"));
        egui::ScrollArea::both().max_height(160.0).show(ui, |ui| {
            if let Ok(history) = HISTORY.try_lock() {
                for (at, line) in history.iter().rev() {
                    ui.monospace(format!("{:4}  {line}", at.elapsed().as_secs()));
                }
            }
        });
    });
}

#[cfg(windows)]
fn kernel_usage() -> (u32, usize, usize) {
    use windows_sys::Win32::System::{ProcessStatus::*, Threading::*};
    let mut handles = 0;
    // SAFETY: both calls write only into these local output buffers.
    unsafe {
        let mut info: PERFORMANCE_INFORMATION = std::mem::zeroed();
        GetProcessHandleCount(GetCurrentProcess(), &mut handles);
        K32GetPerformanceInfo(&mut info, std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32);
        (
            handles,
            (info.KernelPaged * info.PageSize) >> 20,
            (info.KernelNonpaged * info.PageSize) >> 20,
        )
    }
}

#[cfg(not(windows))]
fn kernel_usage() -> (u32, usize, usize) {
    (0, 0, 0)
}

#[test]
fn resource_pressure_background_soak_and_recovery() {
    let mut state = Resources::default();
    assert_eq!(pressure(crate::sys_probe::SystemMemory::default()), 0);
    assert_eq!(
        pressure(crate::sys_probe::SystemMemory {
            committed: 86,
            commit_limit: 100,
            ..Default::default()
        }),
        1
    );
    let start = Instant::now();
    for seconds in 0..18000 {
        state.update(start + Duration::from_secs(seconds), true, false, false, Some(0));
        assert_eq!(state.paused, seconds >= 60);
        assert_eq!(
            state.ceiling,
            if seconds < 30 {
                24
            } else if seconds < 60 {
                12
            } else {
                4
            }
        );
    }
    let now = start + Duration::from_secs(18000);
    state.update(now, false, false, false, Some(0));
    assert!(!state.paused && state.ceiling == 12);
    let pc = crate::sys_probe::SystemMemory {
        total: 15556,
        available: 302,
        committed: 38287,
        commit_limit: 44228,
    };
    state.update(now, false, false, false, Some(pressure(pc)));
    assert_eq!(state.ceiling, 2);
    for seconds in 1..40 {
        state.update(now + Duration::from_secs(seconds), false, false, false, Some(0));
        if seconds <= 20 {
            assert_eq!(state.ceiling, 2);
        }
    }
    assert!(state.ceiling > 2);
    state.update(now + Duration::from_secs(41), true, true, false, Some(0));
    assert!(state.paused);
}
