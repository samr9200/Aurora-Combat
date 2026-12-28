//! AURORA_DEMO_FIREFIGHT: synthetic, already decoded region reports.
//! The schedule follows elapsed time even if the viewer misses frames.

use super::{HANDLE, crowd_avatar, prim, shape, te};
use crate::build::edits::{FLAGS_TEMPORARY_ON_REZ, FLAGS_USE_PHYSICS};
use crate::ui::context::flags::{OBJECT_ANY_OWNER, SCRIPTED};
use crate::world::{World, objects::ObjKey};
use aurora_net::{NetEvent, objects::TerseUpdate};
use aurora_prim::params::{LL_PCODE_PATH_LINE, LL_PCODE_PROFILE_SQUARE};
use crossbeam_channel::{Receiver, TryRecvError};
use glam::{Quat, Vec3};
use std::time::{Duration, Instant};

const HZ: u32 = 45;
const FIRST_ID: u32 = 0xf100_0000;
const LAST_AGE: u32 = 11;
const GRAVITY: Vec3 = Vec3::new(0.0, 0.0, -9.81);

#[derive(Clone, Copy, Debug)]
struct Config {
    rate: u32,
    seconds: u32,
    volley: bool,
}

impl Config {
    fn parse(value: &str) -> Option<Self> {
        let mut parts = value.split(',').map(str::trim);
        let rate = parts.next()?.parse().ok()?;
        let seconds = parts.next().unwrap_or("15").parse().ok()?;
        let volley = match parts.next() {
            None => false,
            Some("volley") => true,
            _ => return None,
        };
        (parts.next().is_none() && rate <= 30 && (1..=60).contains(&seconds)).then_some(Self { rate, seconds, volley })
    }

    // Integer phases give exactly rate rounds per second per avatar, even
    // at rates that don't divide the simulated region step.
    fn fires(self, tick: u32, shooter: u32, count: u32) -> bool {
        let offset = if self.volley { 0 } else { shooter * HZ / count };
        tick < self.seconds * HZ && (tick * self.rate + offset) % HZ < self.rate
    }
}

struct Shot {
    id: u32,
    born: u32,
    origin: Vec3,
    rotation: Quat,
    velocity: Vec3,
}

impl Shot {
    fn lifetime(id: u32) -> u32 {
        if (id - FIRST_ID) % 7 < 4 { LAST_AGE } else { LAST_AGE - 2 }
    }

    fn update(&self, age: u32) -> TerseUpdate {
        let t = age as f32 / HZ as f32;
        TerseUpdate {
            local_id: self.id,
            state: 0,
            is_avatar: false,
            foot_plane: None,
            position: self.origin + self.velocity * t + GRAVITY * (0.5 * t * t),
            // Terse position is full precision, velocity is limited per axis.
            velocity: (self.velocity + GRAVITY * t).clamp(Vec3::splat(-128.0), Vec3::splat(128.0)),
            acceleration: GRAVITY,
            rotation: self.rotation,
            angular_velocity: Vec3::ZERO,
            texture_entry: None,
        }
    }
}

#[derive(Default)]
struct Salvo {
    serial: u32,
    flying: Vec<Shot>,
}

impl Salvo {
    fn step(&mut self, config: Config, origins: &[Vec3], tick: u32, mut emit: impl FnMut(NetEvent)) {
        let mut local_ids = Vec::new();
        let mut updates = Vec::new();
        self.flying.retain(|s| {
            let age = tick - s.born;
            // Roughly 3.6 terse reports per tracer, about 44 ms apart.
            if age >= Shot::lifetime(s.id) {
                local_ids.push(s.id);
                return false;
            }
            if age >= 3 && age % 2 == 1 {
                updates.push(s.update(age));
            }
            true
        });
        for ids in local_ids.chunks(64) {
            emit(NetEvent::ObjectsKilled {
                handle: HANDLE,
                local_ids: ids.to_vec(),
            });
        }
        for batch in updates.chunks(16) {
            emit(NetEvent::TerseUpdates {
                handle: HANDLE,
                updates: batch.to_vec(),
            });
        }

        let mut objects = Vec::new();
        for (i, &muzzle) in origins.iter().enumerate() {
            if !config.fires(tick, i as u32, origins.len() as u32) {
                continue;
            }
            let id = FIRST_ID + self.serial;
            self.serial += 1;
            // Opposing lines of fire across the camera, slightly different
            // bearings. The long axis of the captured tracer was local X.
            let side = if i.is_multiple_of(2) { 1.0 } else { -1.0 };
            let yaw = side * (1.24 + 0.035 * ((i as u32 + tick) % 6) as f32);
            let rotation = Quat::from_rotation_z(yaw);
            let direction = rotation * Vec3::X;
            let shot = Shot {
                id,
                born: tick,
                origin: muzzle + direction * 4.5,
                rotation,
                velocity: direction * 202.8,
            };
            let mut o = prim(
                id,
                shot.origin,
                rotation,
                Vec3::new(9.0, 0.05, 0.05),
                shape(LL_PCODE_PATH_LINE, LL_PCODE_PROFILE_SQUARE, 100, 0, 0),
                te([1.0, 0.80, 0.40, 1.0], 0, true, 0.0),
                Default::default(),
                "",
            );
            o.owner_id = crowd_avatar(i as u32);
            o.update_flags = FLAGS_USE_PHYSICS | FLAGS_TEMPORARY_ON_REZ | OBJECT_ANY_OWNER | SCRIPTED;
            // Most full arrivals in the capture looked stationary until the
            // first movement report, the rest already had full velocity.
            if self.serial.is_multiple_of(7) {
                o.velocity = shot.velocity;
                o.acceleration = GRAVITY;
            }
            objects.push(o);
            self.flying.push(shot);
            if objects.len() == 4 {
                emit(NetEvent::ObjectUpdates {
                    handle: HANDLE,
                    objects: std::mem::take(&mut objects),
                });
            }
        }
        if !objects.is_empty() {
            emit(NetEvent::ObjectUpdates { handle: HANDLE, objects });
        }
    }
}

type Message = (Instant, NetEvent);

/// A separate bounded source for the ordinary event pump. Only the offline
/// demo constructs it. Closing the viewer also releases a blocked producer.
pub(crate) struct Firefight {
    rx: Receiver<Message>,
    start: Instant,
    stop: Instant,
    previous: Option<Instant>,
    frames: Vec<f32>,
    expected: usize,
    spawned: usize,
    moved: usize,
    killed: usize,
    missing: usize,
    stale: usize,
    unsynced: usize,
    peak: usize,
    backlog: usize,
    worst_wait: Duration,
    drained: bool,
}

impl Firefight {
    pub(crate) fn start(world: &World) -> Option<Box<Self>> {
        let value = std::env::var("AURORA_DEMO_FIREFIGHT").ok()?;
        let Some(cfg) = Config::parse(&value) else {
            log::warn!("firefight: expected rounds/s (0..30), optional seconds (1..60), optional volley");
            return None;
        };
        let Some(n @ 1..=128) = super::crowd_count() else {
            log::warn!("firefight: set AURORA_DEMO_CROWD to 1..128 avatars");
            return None;
        };
        // Sample actual demo avatars after warm-up. Small idle movements of
        // the crowd continue independently of these fixed firing points.
        let mut origins = Vec::new();
        for i in 0..n {
            let Some(o) = world.objects.index_of_uuid(&crowd_avatar(i)).and_then(|idx| world.objects.get(idx)) else {
                log::warn!("firefight: crowd avatar {i} missing");
                return None;
            };
            origins.push(o.position + Vec3::Z * 0.55);
        }
        let (tx, rx) = crossbeam_channel::bounded::<Message>(4096);
        let start = Instant::now() + Duration::from_millis(500);
        let stop = start + Duration::from_secs(cfg.seconds.into());
        let expected = (cfg.seconds * cfg.rate * n) as usize;
        let worker = std::thread::Builder::new().name("demo-firefight".into()).spawn(move || {
            let mut salvo = Salvo::default();
            let mut max_late = Duration::ZERO;
            let mut closed = false;
            for tick in 0..cfg.seconds * HZ + LAST_AGE {
                let due = start + Duration::from_secs_f64(tick as f64 / HZ as f64);
                std::thread::sleep(due.saturating_duration_since(Instant::now()));
                max_late = max_late.max(due.elapsed());
                if tick == 0 {
                    log::info!(
                        "firefight: begin shooters={n} rate={} seconds={} volley={} expected={expected}",
                        cfg.rate,
                        cfg.seconds,
                        cfg.volley
                    );
                } else if tick == cfg.seconds * HZ {
                    log::info!("firefight: cease fire, draining");
                }
                salvo.step(cfg, &origins, tick, |ev| {
                    if !closed && tx.send((due, ev)).is_err() {
                        closed = true;
                    }
                });
                if closed {
                    return;
                }
            }
            log::info!(
                "firefight: producer sent={} in_flight={} late_max_ms={:.2}",
                salvo.serial,
                salvo.flying.len(),
                max_late.as_secs_f64() * 1000.0
            );
        });
        if let Err(e) = worker {
            log::warn!("firefight: producer failed: {e}");
            return None;
        }
        Some(Box::new(Self {
            rx,
            start,
            stop,
            previous: None,
            frames: Vec::new(),
            expected,
            spawned: 0,
            moved: 0,
            killed: 0,
            missing: 0,
            stale: 0,
            unsynced: 0,
            peak: 0,
            backlog: 0,
            worst_wait: Duration::ZERO,
            drained: false,
        }))
    }

    pub(crate) fn pop(&mut self, world: &World) -> Option<Message> {
        let (sent, ev) = match self.rx.try_recv() {
            Ok(item) => item,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => {
                self.drained = true;
                return None;
            }
        };
        self.worst_wait = self.worst_wait.max(sent.elapsed());
        match &ev {
            NetEvent::ObjectUpdates { objects, .. } => {
                self.spawned += objects.len();
                self.peak = self.peak.max(self.spawned - self.killed);
            }
            NetEvent::TerseUpdates { updates, .. } => self.moved += updates.len(),
            NetEvent::ObjectsKilled { local_ids, .. } => {
                self.killed += local_ids.len();
                // Before removing each bullet, did the scene have a first
                // sync? This is not a visibility or on-screen pixel test.
                for &local_id in local_ids {
                    let Some(i) = world.objects.index_of(&ObjKey { region: HANDLE, local_id }) else {
                        self.missing += 1;
                        continue;
                    };
                    self.unsynced += usize::from(world.objects.is_arrival(i));
                    // The vertical speed identifies the final terse report,
                    // unlike the clipped horizontal component.
                    let last = (Shot::lifetime(local_id) - 2) as f32 / HZ as f32;
                    let current = world
                        .objects
                        .get(i)
                        .is_some_and(|o| (o.velocity.z - last * GRAVITY.z).abs() < 0.001);
                    self.stale += usize::from(!current);
                }
            }
            _ => unreachable!("only object events in the firefight queue"),
        }
        Some((sent, ev))
    }

    pub(crate) fn end_frame(&mut self, world: &World) -> bool {
        let now = Instant::now();
        self.backlog = self.backlog.max(self.rx.len());
        if (self.start..self.stop).contains(&now)
            && let Some(last) = self.previous.replace(now)
        {
            self.frames.push((now - last).as_secs_f32() * 1000.0);
        }
        if !self.drained {
            return false;
        }
        // Check after the timed interval, once even the last kill was applied.
        let remaining = (0..self.spawned as u32)
            .filter(|&i| {
                world
                    .objects
                    .index_of(&ObjKey {
                        region: HANDLE,
                        local_id: FIRST_ID + i,
                    })
                    .is_some()
            })
            .count();
        log::info!(
            "firefight: drained expected={} rez={} moves={} derez={} peak={} missing={} stale={} unsynced={} remaining={remaining} left_max={} wait_max_ms={:.2}",
            self.expected,
            self.spawned,
            self.moved,
            self.killed,
            self.peak,
            self.missing,
            self.stale,
            self.unsynced,
            self.backlog,
            self.worst_wait.as_secs_f64() * 1000.0
        );
        self.frames.sort_unstable_by(f32::total_cmp);
        let n = self.frames.len();
        if n > 0 {
            let pct = |p: usize| self.frames[(n * p).div_ceil(100) - 1];
            let mean = self.frames.iter().sum::<f32>() / n as f32;
            log::info!(
                "firefight: frame intervals n={n} fps={:.2} mean_ms={mean:.3} p50_ms={:.3} p95_ms={:.3} p99_ms={:.3} max_ms={:.3} over_16ms7={}",
                1000.0 / mean,
                pct(50),
                pct(95),
                pct(99),
                pct(100),
                self.frames.iter().filter(|&&t| t > 1000.0 / 60.0).count()
            );
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn firefight_validates_bounds_and_control() {
        for bad in ["", "31", "1,0", "1,61", "12,3,unknown", "12,3,volley,extra"] {
            assert!(Config::parse(bad).is_none());
        }
        let cfg = Config::parse("0,10").unwrap();
        let mut salvo = Salvo::default();
        for tick in 0..HZ {
            salvo.step(cfg, &[Vec3::ZERO; 8], tick, |_| panic!("control emitted a projectile"));
        }
    }

    #[test]
    fn firefight_keeps_ids_live_for_moves_and_kills() {
        for mode in ["12,2", "12,2,volley"] {
            let cfg = Config::parse(mode).unwrap();
            let mut salvo = Salvo::default();
            let mut active = HashMap::new();
            let mut owners = HashMap::new();
            let mut moves = 0;
            let mut biggest = 0;
            for tick in 0..cfg.seconds * HZ + LAST_AGE {
                let mut fired = 0;
                salvo.step(cfg, &[Vec3::ZERO; 32], tick, |event| match event {
                    NetEvent::ObjectUpdates { objects, .. } => {
                        assert!(objects.len() <= 4);
                        fired += objects.len();
                        for o in objects {
                            assert_ne!(o.update_flags & FLAGS_TEMPORARY_ON_REZ, 0);
                            assert_ne!(o.update_flags & FLAGS_USE_PHYSICS, 0);
                            *owners.entry(o.owner_id).or_insert(0) += 1;
                            assert_eq!(active.insert(o.local_id, 0), None);
                        }
                    }
                    NetEvent::TerseUpdates { updates, .. } => {
                        assert!(updates.len() <= 16);
                        for t in updates {
                            assert!(!t.is_avatar);
                            assert_eq!(t.velocity.abs().max_element(), 128.0);
                            *active.get_mut(&t.local_id).unwrap() += 1;
                            moves += 1;
                        }
                    }
                    NetEvent::ObjectsKilled { local_ids, .. } => {
                        for id in local_ids {
                            assert!(matches!(active.remove(&id), Some(3 | 4)));
                        }
                    }
                    _ => unreachable!(),
                });
                biggest = biggest.max(fired);
            }
            assert_eq!(biggest == 32, cfg.volley);
            assert_eq!(salvo.serial, 32 * 12 * 2);
            assert!(active.is_empty());
            assert_eq!(owners.len(), 32);
            assert!(owners.values().all(|&n| n == 24));
            assert_eq!(moves, 2744);
        }
    }
}
