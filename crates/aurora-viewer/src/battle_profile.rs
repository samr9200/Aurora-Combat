//! Opt-in local battle recordings. The hot path increments counters, records
//! frame intervals in a fixed histogram and consumes existing NetProfile
//! periods. No packet requests, scene walks, per-object logs or file I/O.
use crate::build::edits::{FLAGS_TEMPORARY_ON_REZ, FLAGS_USE_PHYSICS};
use crate::net_profile::{NetPeriod, NetProfile, loss_percent};
use crate::scene::SceneStats;
use crate::settings::Settings;
use crate::world::{combat, objects::ObjectStore};
use aurora_net::estate::{EstateEvent, sim_stat};
use aurora_net::{NetEvent, RegionHandle};
use aurora_render::{GpuInfo, RenderStats};
use flate2::{Compression, write::GzEncoder};
use glam::Vec3;
use serde::Serialize;
use std::io::{self, BufWriter, Write};
use std::path::PathBuf;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const MAX_SECONDS: usize = 2 * 60 * 60;
const MAX_MARKERS_PER_SAMPLE: usize = 16;

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum MarkerKind {
    RegionCrossing,
    RegionTeleport,
    TeleportStarted,
    TeleportDestination,
    LocalTeleport,
    TeleportFailed,
    Arrival,
    LoadingStarted,
    LoadingEnded,
    SceneRecovered,
    CameraMovement,
    AvatarMovement,
}

#[derive(Serialize)]
struct Marker {
    at_ms: u64,
    kind: MarkerKind,
    region_visit: u32,
}

#[derive(Clone, Copy)]
pub(crate) struct ViewMotion {
    pub camera: Vec3,
    pub forward: Vec3,
    pub fov_y: f32,
    pub avatar: Vec3,
}

#[derive(Default, Serialize)]
struct MotionSummary {
    camera_distance_m: f32,
    camera_turn_deg: f32,
    camera_zoom_deg: f32,
    avatar_distance_m: f32,
    camera_speed_peak_m_s: f32,
    camera_turn_peak_deg_s: f32,
    avatar_speed_peak_m_s: f32,
    camera_significant: bool,
    avatar_significant: bool,
}

impl MotionSummary {
    fn update(&mut self, before: ViewMotion, after: ViewMotion, seconds: f32) {
        let distance = before.camera.distance(after.camera);
        let turn = before
            .forward
            .cross(after.forward)
            .length()
            .atan2(before.forward.dot(after.forward))
            .to_degrees();
        let zoom = (after.fov_y - before.fov_y).abs().to_degrees();
        let avatar = before.avatar.distance(after.avatar);
        if ![distance, turn, zoom, avatar].iter().all(|v| v.is_finite()) || seconds <= 0.0 {
            return;
        }
        self.camera_distance_m += distance;
        self.camera_turn_deg += turn;
        self.camera_zoom_deg += zoom;
        self.avatar_distance_m += avatar;
        self.camera_speed_peak_m_s = self.camera_speed_peak_m_s.max(distance / seconds);
        self.camera_turn_peak_deg_s = self.camera_turn_peak_deg_s.max(turn / seconds);
        self.avatar_speed_peak_m_s = self.avatar_speed_peak_m_s.max(avatar / seconds);
    }
}

struct ViewContext {
    region: Option<RegionHandle>,
    visit: u32,
    teleporting: bool,
    awaiting_arrival: bool,
    loading: bool,
    previous: Option<ViewMotion>,
    recovering: bool,
    settled_since: Option<Instant>,
}

impl ViewContext {
    fn new(f: &Frame<'_>) -> Self {
        Self {
            region: f.region,
            visit: u32::from(f.region.is_some()),
            teleporting: f.teleporting,
            awaiting_arrival: false,
            loading: f.loading,
            previous: Some(f.motion),
            recovering: false,
            settled_since: None,
        }
    }
}

#[derive(Default)]
pub(crate) enum Status {
    #[default]
    Ready,
    Recording(Instant),
    Saving,
    Saved(String),
    Failed,
}

#[derive(Default)]
pub(crate) struct Controls {
    pub status: Status,
    pub toggle: bool,
    pub folder_failed: bool,
}

pub(crate) fn folder() -> PathBuf {
    crate::logging::logs_dir().with_file_name("battle-profiles")
}

#[derive(Default, Serialize)]
pub(crate) struct ObjectCounts {
    pub new_root_volumes: u64,
    new_temporary: u64,
    pub new_temporary_physical: u64,
    pub clipped_projectile_updates: u64,
    pub corrected_updates: u64,
}

impl ObjectCounts {
    pub fn arrival(&mut self, flags: u32) {
        self.new_root_volumes += 1;
        if flags & FLAGS_TEMPORARY_ON_REZ != 0 {
            self.new_temporary += 1;
            self.new_temporary_physical += u64::from(flags & FLAGS_USE_PHYSICS != 0);
        }
    }
}

// An explicit allowlist. No account, region, avatar, object or machine IDs,
// content, paths, addresses, debug strings, raw events or settings dumps.
#[derive(Serialize)]
struct Graphics {
    width: u32,
    height: u32,
    render_scale_pct: u32,
    vsync: bool,
    fps_limit: Option<u32>,
    shadows: bool,
    draw_distance_m: f32,
    lod_factor: f32,
    max_avatars: u32,
}

#[derive(Serialize)]
struct Hardware {
    gpu: String,
    backend: String,
    driver: String,
    dedicated_mb: Option<u64>,
    integrated: bool,
    screen_hz: f32,
    cpu: String,
    threads: usize,
    memory_mb: u64,
    os: String,
}

#[derive(Serialize)]
struct Report {
    schema: u32,
    viewer: &'static str,
    offline_demo: bool,
    graphics_at_start: Graphics,
    #[serde(skip_serializing_if = "Option::is_none")]
    hardware: Option<Hardware>,
    samples: Vec<Sample>,
}

#[derive(Default, Serialize)]
struct Simulator {
    fps: Option<f32>,
    physics_fps: Option<f32>,
    time_dilation: Option<f32>,
    frame_ms: Option<f32>,
    physics_ms: Option<f32>,
    script_ms: Option<f32>,
    spare_ms: Option<f32>,
    agents: Option<f32>,
    pending_downloads: Option<f32>,
    pending_uploads: Option<f32>,
}

// One complete existing network period, even if the first frame window
// starts partway through that period. Never duplicate a period on stop.
#[derive(Serialize)]
struct Network {
    period_ms: f32,
    ping_ms: u32,
    packets_in_per_s: f32,
    packets_out_per_s: f32,
    received: u64,
    lost: u64,
    loss_pct: f32,
    resent: u64,
    late: u64,
    gaps: u64,
    kbps_in: f32,
    kbps_out: f32,
    event_wait_ms: f32,
    input_delay_ms: Option<f32>,
    http_queued: u32,
    http_failed: u64,
    cache_hits: u64,
    cache_misses: u64,
}

impl Network {
    fn sample(n: &NetPeriod, period_ms: f32) -> Self {
        Self {
            period_ms,
            ping_ms: n.ping_ms,
            packets_in_per_s: n.packets_in,
            packets_out_per_s: n.packets_out,
            received: n.received,
            lost: n.lost,
            loss_pct: loss_percent(n),
            resent: n.resent,
            late: n.late,
            gaps: n.gaps,
            kbps_in: n.kbps_in,
            kbps_out: n.kbps_out,
            event_wait_ms: n.event_wait_ms,
            input_delay_ms: n.input_delay_ms,
            http_queued: n.http_queued,
            http_failed: n.http_failed,
            cache_hits: n.cache_hits,
            cache_misses: n.cache_misses,
        }
    }
}

#[derive(Default, Serialize)]
struct Sample {
    region_visit: u32,
    markers: Vec<Marker>,
    dropped_markers: u32,
    motion: MotionSummary,
    loading_ms: f32,
    sync_backlog_end: usize,
    end_ms: u64,
    window_ms: f32,
    bullet_travel: bool,
    frames: u32,
    frame_p50_ms: f32,
    frame_p95_ms: f32,
    frame_p99_ms: f32,
    frame_max_ms: f32,
    worst_frame_end_ms: u64,
    over_16_7_ms: u32,
    over_33_3_ms: u32,
    over_50_ms: u32,
    render_thread_max_ms: f32,
    render_wait_max_ms: f32,
    pacing_max_ms: f32,
    gpu_max_ms: Option<f32>,
    input_max_ms: Option<f32>,
    event_pump_total_ms: f32,
    event_pump_max_ms: f32,
    scene_sync_total_ms: f32,
    scene_sync_max_ms: f32,
    backlog_peak: usize,
    sync_backlog_peak: usize,
    visible_peak: usize,
    movers_peak: usize,
    rebuilt: usize,
    events: u64,
    full_updates: u64,
    terse_updates: u64,
    kill_ids: u64,
    objects: ObjectCounts,
    network: Option<Network>,
    simulator_reports: u32,
    simulator_last: Option<Simulator>,
    pending_downloads_peak: Option<f32>,
}

fn peak(target: &mut Option<f32>, value: Option<f32>) {
    if let Some(v) = value.filter(|v| v.is_finite()) {
        *target = Some(target.map_or(v, |prev| prev.max(v)));
    }
}

impl Sample {
    fn event(&mut self, ev: &NetEvent, region: Option<RegionHandle>) {
        self.events += 1;
        match ev {
            NetEvent::ObjectUpdates { objects, .. } => self.full_updates += objects.len() as u64,
            NetEvent::TerseUpdates { updates, .. } => self.terse_updates += updates.len() as u64,
            NetEvent::ObjectsKilled { local_ids, .. } => self.kill_ids += local_ids.len() as u64,
            NetEvent::Estate(EstateEvent::Stats { handle, stats }) if Some(*handle) == region => {
                self.simulator_reports += 1;
                let downloads = stats.get(combat::PENDING_DOWNLOADS);
                peak(&mut self.pending_downloads_peak, downloads);
                self.simulator_last = Some(Simulator {
                    fps: stats.get(sim_stat::FPS),
                    physics_fps: stats.get(sim_stat::PHYSFPS),
                    time_dilation: stats.get(sim_stat::TIME_DILATION),
                    frame_ms: stats.get(sim_stat::FRAMEMS),
                    physics_ms: stats.get(sim_stat::SIMPHYSICSMS),
                    script_ms: stats.get(sim_stat::SCRIPTMS),
                    spare_ms: stats.get(sim_stat::SIMSPARETIME),
                    agents: stats.get(sim_stat::NUMAGENTMAIN),
                    pending_downloads: downloads,
                    pending_uploads: stats.get(combat::PENDING_UPLOADS),
                });
            }
            _ => {}
        }
    }
}

// Quarter-millisecond buckets up to 250 ms. Preserve the exact maximum
// and hitch counts even on frames outside the histogram range.
struct Intervals([u32; 1001]);

impl Intervals {
    fn record(&mut self, ms: f32) {
        self.0[((ms * 4.0).round() as usize).min(1000)] += 1;
    }

    fn finish(&mut self, row: &mut Sample) {
        let mut count = 0;
        let percentile = |p: u32| (row.frames * p).div_ceil(100);
        let (p50, p95, p99) = (percentile(50), percentile(95), percentile(99));
        for (i, n) in self.0.iter().copied().enumerate() {
            let ms = i as f32 * 0.25;
            if count < p50 && count + n >= p50 {
                row.frame_p50_ms = ms;
            }
            if count < p95 && count + n >= p95 {
                row.frame_p95_ms = ms;
            }
            if count < p99 && count + n >= p99 {
                row.frame_p99_ms = ms;
                break;
            }
            count += n;
        }
        self.0.fill(0);
    }
}

struct Recording {
    view: ViewContext,
    start: Instant,
    period: Instant,
    last_frame: Instant,
    net_start: Instant,
    histogram: Intervals,
    row: Sample,
    report: Report,
}

pub(crate) struct Frame<'a> {
    pub region: Option<RegionHandle>,
    pub teleporting: bool,
    pub movement_complete: bool,
    pub loading: bool,
    pub motion: ViewMotion,
    pub settings: &'a Settings,
    pub gpu: &'a GpuInfo,
    pub size: [u32; 2],
    pub hz: f32,
    pub offline: bool,
    pub in_world: bool,
    pub render: &'a RenderStats,
    pub scene: &'a SceneStats,
    pub net: &'a NetProfile,
}

fn ms(d: Duration) -> f32 {
    d.as_secs_f32() * 1000.0
}

impl Recording {
    fn marker(&mut self, now: Instant, kind: MarkerKind) {
        if self.row.markers.len() < MAX_MARKERS_PER_SAMPLE {
            self.row.markers.push(Marker {
                at_ms: now.saturating_duration_since(self.start).as_millis() as u64,
                kind,
                region_visit: self.view.visit,
            });
        } else {
            self.row.dropped_markers += 1;
        }
    }

    fn region_changed(&mut self, now: Instant, region: Option<RegionHandle>) {
        if self.view.region == region {
            return;
        }
        self.view.region = region;
        self.view.previous = None;
        if region.is_some() {
            self.view.visit += 1;
            self.view.awaiting_arrival = true;
            self.view.recovering = true;
            self.view.settled_since = None;
            let kind = if self.view.teleporting {
                MarkerKind::RegionTeleport
            } else {
                MarkerKind::RegionCrossing
            };
            self.marker(now, kind);
        }
    }

    fn transition_event(&mut self, ev: &NetEvent, now: Instant) {
        let kind = match ev {
            NetEvent::TeleportStarted { .. } => {
                self.view.teleporting = true;
                self.view.awaiting_arrival = true;
                self.view.previous = None;
                MarkerKind::TeleportStarted
            }
            NetEvent::TeleportFinished { .. } => {
                self.view.teleporting = true;
                self.view.awaiting_arrival = true;
                self.view.previous = None;
                MarkerKind::TeleportDestination
            }
            NetEvent::TeleportLocal { .. } => {
                self.view.teleporting = true;
                self.view.awaiting_arrival = true;
                self.view.previous = None;
                self.view.recovering = true;
                self.view.settled_since = None;
                MarkerKind::LocalTeleport
            }
            NetEvent::MainRegionChanged { handle } => {
                self.region_changed(now, Some(*handle));
                return;
            }
            NetEvent::AgentMovementComplete { handle, .. } if self.view.awaiting_arrival || self.view.region != Some(*handle) => {
                self.region_changed(now, Some(*handle));
                self.view.awaiting_arrival = false;
                self.view.teleporting = false;
                self.view.previous = None;
                MarkerKind::Arrival
            }
            NetEvent::TeleportFailed { .. } => {
                self.view.teleporting = false;
                self.view.awaiting_arrival = false;
                self.view.previous = None;
                MarkerKind::TeleportFailed
            }
            _ => return,
        };
        self.marker(now, kind);
    }

    fn view_frame(&mut self, now: Instant, f: &Frame<'_>, dt: f32) {
        // Frame sampling also covers region changes in offline scenarios.
        self.view.teleporting |= f.teleporting;
        if self.view.region != f.region {
            self.region_changed(now, f.region);
        }
        // Some offline and locally applied arrivals bypass the event pump.
        if self.view.awaiting_arrival && f.movement_complete && !f.teleporting {
            self.view.awaiting_arrival = false;
            self.view.previous = None;
            self.marker(now, MarkerKind::Arrival);
        }
        if !f.teleporting && !self.view.awaiting_arrival {
            self.view.teleporting = false;
        }
        self.row.region_visit = self.view.visit;
        if f.loading != self.view.loading {
            self.view.loading = f.loading;
            self.view.previous = None;
            self.marker(
                now,
                if f.loading {
                    MarkerKind::LoadingStarted
                } else {
                    MarkerKind::LoadingEnded
                },
            );
        }
        if f.loading {
            self.row.loading_ms += dt;
        }
        if self.view.recovering {
            // A second of low backlog provides an observable recovery point.
            // It does not measure asset or texture completion.
            if !f.loading && !f.teleporting && !self.view.awaiting_arrival && f.scene.sync_backlog <= 64 {
                let since = *self.view.settled_since.get_or_insert(now);
                if now.duration_since(since) >= Duration::from_secs(1) {
                    self.view.recovering = false;
                    self.marker(now, MarkerKind::SceneRecovered);
                }
            } else {
                self.view.settled_since = None;
            }
        }
        if f.loading || f.teleporting || self.view.awaiting_arrival {
            self.view.previous = None;
            return;
        }
        let Some(previous) = self.view.previous.replace(f.motion) else {
            return;
        };
        let motion = &mut self.row.motion;
        motion.update(previous, f.motion, dt / 1000.0);
        if !motion.camera_significant
            && (motion.camera_distance_m >= 2.0 || motion.camera_turn_deg >= 15.0 || motion.camera_zoom_deg >= 2.0)
        {
            motion.camera_significant = true;
            self.marker(now, MarkerKind::CameraMovement);
        }
        if !self.row.motion.avatar_significant && self.row.motion.avatar_distance_m >= 2.0 {
            self.row.motion.avatar_significant = true;
            self.marker(now, MarkerKind::AvatarMovement);
        }
    }

    fn start(now: Instant, f: &Frame<'_>) -> Self {
        let s = f.settings;
        Self {
            view: ViewContext::new(f),
            start: now,
            period: now,
            last_frame: now,
            net_start: f.net.period_start(),
            histogram: Intervals([0; 1001]),
            row: Sample::default(),
            report: Report {
                schema: 2,
                viewer: env!("CARGO_PKG_VERSION"),
                offline_demo: f.offline,
                graphics_at_start: Graphics {
                    width: f.size[0],
                    height: f.size[1],
                    render_scale_pct: s.render_scale_percent,
                    vsync: s.vsync,
                    fps_limit: s.fps_cap.then_some(s.fps_limit),
                    shadows: s.shadows,
                    draw_distance_m: s.draw_distance,
                    lod_factor: s.lod_factor,
                    max_avatars: s.max_avatars,
                },
                hardware: s.combat.battle_hardware.then(|| Hardware {
                    gpu: f.gpu.name.clone(),
                    backend: f.gpu.backend.clone(),
                    driver: f.gpu.driver.clone(),
                    dedicated_mb: f.gpu.dedicated_mb,
                    integrated: f.gpu.integrated,
                    screen_hz: f.hz,
                    cpu: String::new(),
                    threads: 0,
                    memory_mb: 0,
                    os: String::new(),
                }),
                samples: Vec::with_capacity(MAX_SECONDS + 1),
            },
        }
    }

    fn frame(&mut self, now: Instant, f: &Frame<'_>, objects: &mut ObjectStore) {
        let dt = ms(now.saturating_duration_since(self.last_frame));
        self.last_frame = now;
        self.view_frame(now, f, dt);
        self.histogram.record(dt);
        let row = &mut self.row;
        row.bullet_travel = f.settings.combat.bullet_travel;
        row.frames += 1;
        if dt > row.frame_max_ms {
            row.frame_max_ms = dt;
            row.worst_frame_end_ms = now.duration_since(self.start).as_millis() as u64;
        }
        row.over_16_7_ms += u32::from(dt > 1000.0 / 60.0);
        row.over_33_3_ms += u32::from(dt > 1000.0 / 30.0);
        row.over_50_ms += u32::from(dt > 50.0);
        row.render_thread_max_ms = row.render_thread_max_ms.max(f.render.thread_ms);
        row.render_wait_max_ms = row.render_wait_max_ms.max(f.render.wait_render_ms);
        row.pacing_max_ms = row.pacing_max_ms.max(f.render.pace_ms);
        peak(&mut row.gpu_max_ms, f.render.gpu_ms);
        peak(&mut row.input_max_ms, f.render.input_ms);
        row.sync_backlog_peak = row.sync_backlog_peak.max(f.scene.sync_backlog);
        row.sync_backlog_end = f.scene.sync_backlog;
        row.visible_peak = row.visible_peak.max(f.scene.visible_objects);
        row.movers_peak = row.movers_peak.max(f.scene.movers);
        row.rebuilt += f.scene.rebuilt;
        let boundary = f.net.period_start();
        if boundary != self.net_start {
            if !f.offline {
                row.network = Some(Network::sample(&f.net.last, ms(boundary.saturating_duration_since(self.net_start))));
            }
            self.net_start = boundary;
            self.flush(objects);
        }
    }

    fn flush(&mut self, objects: &mut ObjectStore) {
        if self.row.frames == 0 {
            return;
        }
        self.histogram.finish(&mut self.row);
        self.row.window_ms = ms(self.last_frame.duration_since(self.period));
        self.row.end_ms = self.last_frame.duration_since(self.start).as_millis() as u64;
        self.row.objects = std::mem::take(objects.battle_counts.get_or_insert_default());
        self.report.samples.push(std::mem::take(&mut self.row));
        self.period = self.last_frame;
    }
}

#[derive(Default)]
pub(crate) struct Profiler {
    run: Option<Box<Recording>>,
    worker: Option<JoinHandle<io::Result<String>>>,
}

impl Profiler {
    pub fn active(&self) -> bool {
        self.run.is_some()
    }

    pub fn event(&mut self, ev: &NetEvent, region: Option<RegionHandle>) {
        if let Some(run) = &mut self.run {
            run.row.event(ev, region);
            if matches!(
                ev,
                NetEvent::MainRegionChanged { .. }
                    | NetEvent::TeleportStarted { .. }
                    | NetEvent::TeleportFinished { .. }
                    | NetEvent::TeleportLocal { .. }
                    | NetEvent::TeleportFailed { .. }
                    | NetEvent::AgentMovementComplete { .. }
            ) {
                run.transition_event(ev, Instant::now());
            }
        }
    }

    pub fn pumped(&mut self, start: Instant, left: usize) {
        if let Some(run) = &mut self.run {
            let cost = ms(start.elapsed());
            run.row.event_pump_total_ms += cost;
            run.row.event_pump_max_ms = run.row.event_pump_max_ms.max(cost);
            run.row.backlog_peak = run.row.backlog_peak.max(left);
        }
    }

    pub fn synced(&mut self, start: Instant) {
        if let Some(run) = &mut self.run {
            let cost = ms(start.elapsed());
            run.row.scene_sync_total_ms += cost;
            run.row.scene_sync_max_ms = run.row.scene_sync_max_ms.max(cost);
        }
    }

    pub fn idle(&self) -> bool {
        self.run.is_none() && self.worker.is_none()
    }

    pub fn frame(&mut self, controls: &mut Controls, objects: &mut ObjectStore, f: Frame<'_>) {
        let toggle = std::mem::take(&mut controls.toggle);
        if let Some(worker) = &self.worker {
            if worker.is_finished() {
                self.join(controls);
            }
            return;
        }
        let now = Instant::now();
        if let Some(run) = &mut self.run {
            run.frame(now, &f, objects);
            if toggle
                || !f.in_world
                || now.duration_since(run.start).as_secs() >= MAX_SECONDS as u64
                || run.report.samples.len() >= MAX_SECONDS
            {
                self.stop(controls, objects);
            }
        } else if toggle && f.in_world {
            self.run = Some(Box::new(Recording::start(now, &f)));
            objects.battle_counts = Some(ObjectCounts::default());
            controls.status = Status::Recording(now);
        }
    }

    fn stop(&mut self, controls: &mut Controls, objects: &mut ObjectStore) {
        let Some(mut run) = self.run.take() else { return };
        run.flush(objects);
        objects.battle_counts = None;
        controls.status = Status::Saving;
        match std::thread::Builder::new()
            .name("battle-export".into())
            .spawn(move || save(run.report))
        {
            Ok(job) => self.worker = Some(job),
            Err(e) => {
                log::warn!("battle profile export could not start: {e}");
                controls.status = Status::Failed;
            }
        }
    }

    fn join(&mut self, controls: &mut Controls) {
        if let Some(job) = self.worker.take() {
            match job.join().unwrap_or_else(|_| Err(io::Error::other("battle export panicked"))) {
                Ok(name) => {
                    log::info!("battle profile saved: {name}");
                    controls.status = Status::Saved(name);
                }
                Err(e) => {
                    log::warn!("battle profile export failed: {e}");
                    controls.status = Status::Failed;
                }
            }
        }
    }

    pub fn shutdown(&mut self, controls: &mut Controls, objects: &mut ObjectStore) {
        self.stop(controls, objects);
        self.join(controls);
    }
}

fn encode(out: impl Write, report: &Report) -> io::Result<()> {
    let mut gzip = GzEncoder::new(out, Compression::fast());
    serde_json::to_writer(&mut gzip, report)?;
    gzip.finish()?.flush()
}

fn save(mut report: Report) -> io::Result<String> {
    if let Some(hw) = &mut report.hardware {
        let machine = crate::system_info::Machine::read();
        hw.cpu = machine.cpu;
        hw.threads = machine.threads;
        hw.memory_mb = machine.memory_mb;
        hw.os = machine.os;
    }
    let dir = folder();
    std::fs::create_dir_all(&dir)?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let name = format!("battle-{}.json.gz", stamp.as_millis());
    let path = dir.join(&name);
    let temp = path.with_extension("part");
    let file = std::fs::File::create_new(&temp)?;
    if let Err(e) = encode(BufWriter::new(file), &report).and_then(|()| std::fs::rename(&temp, &path)) {
        let _ = std::fs::remove_file(temp);
        return Err(e);
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn battle_motion_summary_measures_turn_zoom_and_travel() {
        let before = ViewMotion {
            camera: Vec3::ZERO,
            forward: Vec3::X,
            fov_y: 60_f32.to_radians(),
            avatar: Vec3::ZERO,
        };
        let after = ViewMotion {
            camera: Vec3::X * 3.0,
            forward: Vec3::Y,
            fov_y: 45_f32.to_radians(),
            avatar: Vec3::Y * 2.0,
        };
        let mut motion = MotionSummary::default();
        motion.update(before, after, 0.5);
        assert!((motion.camera_turn_deg - 90.0).abs() < 0.01);
        assert!((motion.camera_zoom_deg - 15.0).abs() < 0.01);
        assert_eq!(motion.camera_distance_m, 3.0);
        assert_eq!(motion.camera_speed_peak_m_s, 6.0);
        assert_eq!(motion.avatar_distance_m, 2.0);
        assert_eq!(motion.avatar_speed_peak_m_s, 4.0);
        motion.update(after, after, 0.5);
        assert_eq!(motion.camera_distance_m, 3.0);
    }

    #[test]
    fn frame_percentiles_clear_between_windows() {
        let mut intervals = Intervals([0; 1001]);
        let mut row = Sample {
            frames: 100,
            ..Default::default()
        };
        for i in 0..100 {
            intervals.record(if i < 94 {
                8.0
            } else if i < 99 {
                12.0
            } else {
                800.0
            });
        }
        intervals.finish(&mut row);
        assert_eq!((row.frame_p50_ms, row.frame_p95_ms, row.frame_p99_ms), (8.0, 12.0, 12.0));
        row.frames = 1;
        intervals.record(42.0);
        intervals.finish(&mut row);
        assert_eq!(row.frame_p50_ms, 42.0);
    }

    #[test]
    fn only_current_region_stats_and_actual_reports_are_counted() {
        let mut sample = Sample::default();
        let event = |pending| {
            NetEvent::Estate(EstateEvent::Stats {
                handle: 42,
                stats: std::sync::Arc::new(aurora_net::estate::SimStats {
                    values: vec![(sim_stat::FPS, 44.0), (combat::PENDING_DOWNLOADS, pending)],
                    object_capacity: 15000,
                }),
            })
        };
        sample.event(&event(99.0), Some(41));
        assert!(sample.simulator_last.is_none());
        sample.event(&event(5.0), Some(42));
        sample.event(&event(0.0), Some(42));
        assert_eq!(sample.simulator_reports, 2);
        assert_eq!(sample.pending_downloads_peak, Some(5.0));
        let last = sample.simulator_last.unwrap();
        assert_eq!(last.pending_downloads, Some(0.0));
        assert_eq!(last.pending_uploads, None);
    }

    #[test]
    fn defaults_and_gzip_export_omit_hardware_and_identifiers() {
        let settings: combat::Settings = serde_json::from_str("{}").unwrap();
        assert!(!settings.battle_hardware && settings.bullet_travel);
        let disabled: combat::Settings = serde_json::from_str(r#"{"bullet_travel":false}"#).unwrap();
        assert!(!disabled.bullet_travel);
        let mut row = Sample::default();
        row.objects.arrival(FLAGS_TEMPORARY_ON_REZ | FLAGS_USE_PHYSICS);
        row.event(
            &NetEvent::ObjectsKilled {
                handle: 224466,
                local_ids: vec![997755, 338899],
            },
            Some(224466),
        );
        let report = Report {
            schema: 2,
            viewer: "test",
            offline_demo: true,
            graphics_at_start: Graphics {
                width: 640,
                height: 480,
                render_scale_pct: 100,
                vsync: true,
                fps_limit: None,
                shadows: false,
                draw_distance_m: 128.0,
                lod_factor: 1.0,
                max_avatars: 8,
            },
            hardware: None,
            samples: Vec::new(),
        };
        let now = Instant::now();
        let mut recording = Recording {
            view: ViewContext {
                region: Some(224466),
                visit: 1,
                teleporting: false,
                awaiting_arrival: false,
                loading: false,
                previous: None,
                recovering: false,
                settled_since: None,
            },
            start: now,
            period: now,
            last_frame: now,
            net_start: now,
            histogram: Intervals([0; 1001]),
            row,
            report,
        };
        recording.transition_event(&NetEvent::MainRegionChanged { handle: 997755 }, now + Duration::from_millis(80));
        recording.transition_event(&NetEvent::MainRegionChanged { handle: 997755 }, now + Duration::from_millis(81));
        recording.transition_event(&NetEvent::TeleportStarted { flags: 0 }, now + Duration::from_millis(100));
        recording.transition_event(&NetEvent::MainRegionChanged { handle: 338899 }, now + Duration::from_millis(150));
        assert_eq!(recording.view.visit, 3);
        assert_eq!(recording.row.markers.len(), 3);
        recording.report.samples.push(recording.row);
        let report = recording.report;
        let mut data = Vec::new();
        encode(&mut data, &report).unwrap();
        let json: serde_json::Value = serde_json::from_reader(flate2::read::GzDecoder::new(&data[..])).unwrap();
        assert!(json.get("hardware").is_none());
        assert_eq!(json["samples"][0]["objects"]["new_temporary_physical"], 1);
        assert_eq!(json["samples"][0]["kill_ids"], 2);
        assert_eq!(json["samples"][0]["markers"][0]["kind"], "region_crossing");
        assert_eq!(json["samples"][0]["markers"][0]["at_ms"], 80);
        assert_eq!(json["samples"][0]["markers"][2]["kind"], "region_teleport");
        assert_eq!(json["samples"][0]["markers"][2]["region_visit"], 3);
        for identifier in ["224466", "997755", "338899"] {
            assert!(!json.to_string().contains(identifier));
        }
    }
}
