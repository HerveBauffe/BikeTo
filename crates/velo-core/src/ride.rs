//! The ride engine: a pure state machine that plays a [`Program`].
//!
//! No clocks, no I/O: the caller passes the time (`now_ms`, any monotonic
//! millisecond clock) and the latest sensor values on every [`RideEngine::tick`]
//! (every 250 ms in the app) and on every [`RideEngine::apply`] of a user
//! [`Command`]. Each call returns a [`TickOutput`]: the state for the UI, the
//! trainer command to send (only when it changed), the text cues that fired
//! and the 1 Hz samples for the recorder.
//!
//! Ride logic (intensity, skip, auto-pause, auto-start, 1 Hz samples, virtual
//! shifting in free segments) adapted from steffenr/zwo-trainer
//! `ui/js/ride/ride.js` (MIT). ERG soft start and anti-stall ("death spiral")
//! protection follow the formulas of dacronje-quant/Apex-Velo-Lab
//! `js/velo-erg.js` (MIT). See NOTICE.

use serde::{Deserialize, Serialize};

use crate::program::Program;
use crate::vshift::{self, Gearbox, ShiftingConfig};

/// Intensity bounds and step, in % of the programmed power.
pub const INTENSITY_MIN: u16 = 50;
pub const INTENSITY_MAX: u16 = 150;
pub const INTENSITY_STEP: i16 = 1;
/// Skip back restarts the current segment when more than this far into it.
pub const SKIP_BACK_RESTART_S: f64 = 3.0;
/// Skip back within this much workout time of a forward skip undoes it exactly.
pub const SKIP_UNDO_WINDOW_S: f64 = 15.0;
/// Power (W) or cadence (rpm) above this counts as pedalling (auto-pause).
pub const PEDAL_THRESHOLD: f64 = 15.0;
/// Auto-pause after this long without pedalling.
pub const AUTO_PAUSE_MS: u64 = 3000;
/// Auto-resume after this long of pedalling.
pub const AUTO_RESUME_MS: u64 = 1000;
/// Auto-start: power or cadence above this...
pub const AUTO_START_THRESHOLD: f64 = 20.0;
/// ...for this long.
pub const AUTO_START_MS: u64 = 2000;
/// Virtual-shifting targets go out at most this often.
pub const VSHIFT_SEND_INTERVAL_MS: u64 = 900;

/// ERG soft start and anti-stall settings (Apex-Velo-Lab defaults).
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ErgGuardConfig {
    pub soft_start: bool,
    pub anti_stall: bool,
    /// Soft start begins at this share of the target (or current power, if higher).
    pub soft_start_pct: f64,
    /// Seconds to ramp to the target once spinning.
    pub soft_start_s: f64,
    /// rpm that counts as spinning for a soft start. 50 rather than Apex's 70:
    /// the trainer reacts with some latency, so the ramp must begin early (D-21).
    pub spin_cadence: f64,
    /// rpm below which a hard step starts to stall.
    pub stall_cadence: f64,
    /// Seconds of low cadence (and missing watts) before easing off.
    pub stall_s: f64,
    /// "Missing watts" means under this share of the target.
    pub stall_power_pct: f64,
    /// Below this the cranks have nearly stopped: ease regardless of power.
    pub stop_cadence: f64,
    /// Eased load as a share of the target.
    pub stall_load_pct: f64,
    /// Spin this many rpm above the stall threshold to ramp back.
    pub recover_rpm: f64,
    /// Seconds to ramp back to the target after a stall.
    pub recover_s: f64,
    /// The anti-stall guard only acts at or above this % of FTP.
    pub stall_min_pct_ftp: f64,
}

impl Default for ErgGuardConfig {
    fn default() -> Self {
        Self {
            soft_start: true,
            anti_stall: true,
            soft_start_pct: 0.5,
            soft_start_s: 8.0,
            spin_cadence: 50.0,
            stall_cadence: 60.0,
            stall_s: 3.0,
            stall_power_pct: 0.85,
            stop_cadence: 40.0,
            stall_load_pct: 0.6,
            recover_rpm: 15.0,
            recover_s: 6.0,
            stall_min_pct_ftp: 76.0,
        }
    }
}

/// Rider and ride settings.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RideConfig {
    pub ftp_w: f64,
    pub weight_kg: f64,
    pub shifting: ShiftingConfig,
    /// Free-ride segments use virtual gears (ERG targets from cadence × gear)
    /// rather than the trainer's flat-road simulation. A shift turns it on.
    pub virtual_shifting: bool,
    pub auto_pause: bool,
    /// Start by itself once the rider pedals (`AUTO_START_*`).
    pub auto_start: bool,
    pub erg_guard: ErgGuardConfig,
}

impl Default for RideConfig {
    fn default() -> Self {
        Self {
            ftp_w: 200.0,
            weight_kg: 75.0,
            shifting: ShiftingConfig::default(),
            virtual_shifting: false,
            auto_pause: true,
            auto_start: true,
            erg_guard: ErgGuardConfig::default(),
        }
    }
}

/// Latest sensor values; `None` when unknown or stale.
#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Inputs {
    pub power_w: Option<f64>,
    pub cadence_rpm: Option<f64>,
    pub speed_kmh: Option<f64>,
    pub hr_bpm: Option<u8>,
}

/// User actions (buttons, keys, controller).
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Command {
    Start,
    Pause,
    Resume,
    /// Start when ready, pause when running, resume when paused.
    TogglePause,
    /// End the ride now.
    Stop,
    /// Next segment; finishes the ride from the last one. Remembers the position
    /// it left so an immediate `SkipBack` can undo it.
    SkipForward,
    /// Within `SKIP_UNDO_WINDOW_S` of workout time after a `SkipForward` (and with no
    /// other seek since), returns to the exact position before that skip. Otherwise
    /// restarts the segment if more than `SKIP_BACK_RESTART_S` into it, else goes to
    /// the previous segment.
    SkipBack,
    /// Jump by this many seconds (±60 for the ±1 min buttons).
    SeekBy(f64),
    /// Jump to this workout time in seconds.
    SeekTo(f64),
    IntensityUp,
    IntensityDown,
    /// Change intensity by this many % (e.g. ±10 with Shift).
    AdjustIntensity(i16),
    /// Free ride: next harder virtual gear. ERG: intensity +1 % (controller shift buttons).
    ShiftUp,
    /// Free ride: next easier virtual gear. ERG: intensity −1 %.
    ShiftDown,
    /// Free-ride segments: virtual gears (true) or the trainer's own resistance (false).
    SetVirtualShifting(bool),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Ready,
    Running,
    Paused,
    AutoPaused,
    Finished,
}

/// How the trainer is driven at the current position.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    /// ERG: the trainer holds the program's target.
    Erg,
    /// Free-ride segment, trainer flat-road simulation (real gears).
    FreeRide,
    /// Free-ride segment with virtual gears (ERG target from cadence × gear).
    VirtualGears,
}

/// What the ERG guard is doing to the target.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GuardState {
    /// Target applied as is.
    Normal,
    /// Reduced load until the rider spins up (after start, resume or a skip).
    SoftStart,
    /// Cadence collapsed on a hard step: reduced load until the rider spins up.
    Stall,
    /// Ramping back up to the target.
    Ramp,
}

/// Trainer command; maps onto `velo_ble::ftms::Target` (`Watts` / `Free`).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TrainerCommand {
    SetTargetPower(i32),
    /// Flat-road simulation (releases ERG).
    FreeRide,
}

/// A text cue that fired this tick.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cue {
    pub time_s: f64,
    pub message: String,
}

/// One second of recording.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sample {
    /// Workout second.
    pub t_s: u32,
    pub power_w: Option<f64>,
    pub cadence_rpm: Option<f64>,
    pub hr_bpm: Option<u8>,
    /// Virtual speed in virtual gears, else the trainer's speed.
    pub speed_kmh: Option<f64>,
    pub target_w: Option<i32>,
    pub segment: Option<usize>,
}

/// Snapshot for the UI (`ride:state` event).
#[derive(Clone, Copy, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RideState {
    pub status: Status,
    pub mode: Mode,
    /// Position in the workout (s).
    pub elapsed_s: f64,
    pub duration_s: f64,
    pub workout_remaining_s: f64,
    /// Time spent riding (running), unaffected by skips (s).
    pub moving_s: f64,
    /// Wall time since the start, pauses included (s).
    pub total_s: f64,
    pub segment_index: Option<usize>,
    pub segment_count: usize,
    pub segment_elapsed_s: f64,
    pub segment_remaining_s: f64,
    /// Target sent to the trainer (after soft start / anti-stall, or the virtual-gear target).
    pub target_power_w: Option<i32>,
    /// Program power × intensity × FTP, before the guard.
    pub base_target_power_w: Option<i32>,
    pub target_cadence_rpm: Option<u16>,
    pub intensity_pct: u16,
    pub guard: GuardState,
    /// Virtual gear, 1-based.
    pub gear: u8,
    pub gear_count: u8,
    pub gear_ratio: f64,
    /// Virtual speed, in virtual gears only.
    pub virtual_speed_kmh: Option<f64>,
    pub virtual_shifting: bool,
}

/// Where an interrupted ride stood, to continue it later (crash recovery).
/// Taken from a [`RideState`] with [`Snapshot::of`]; restored with [`RideEngine::restore`].
#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    /// Workout position (s).
    pub elapsed_s: f64,
    /// Time spent riding so far (s).
    pub moving_s: f64,
    /// Wall time since the start, pauses included (s).
    pub total_s: f64,
    pub intensity_pct: u16,
    /// Virtual gear, 1-based.
    pub gear: u8,
    pub virtual_shifting: bool,
}

impl Snapshot {
    pub fn of(s: &RideState) -> Self {
        Self {
            elapsed_s: s.elapsed_s,
            moving_s: s.moving_s,
            total_s: s.total_s,
            intensity_pct: s.intensity_pct,
            gear: s.gear,
            virtual_shifting: s.virtual_shifting,
        }
    }
}

/// Result of a tick or a command.
#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TickOutput {
    pub state: RideState,
    /// Send this to the trainer; `None` when nothing changed.
    pub command: Option<TrainerCommand>,
    pub cues: Vec<Cue>,
    pub samples: Vec<Sample>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Ramp {
    from: f64,
    dur_ms: f64,
    t_ms: f64,
    waiting: bool,
    spin_at: f64,
    stall: bool,
}

/// Soft start and anti-stall (Apex-Velo-Lab `VeloErg`, reduced to those two).
/// A ramp only ever lowers the load below the target.
#[derive(Clone, Debug, Default)]
struct ErgGuard {
    ramp: Option<Ramp>,
    low_cad_ms: f64,
    last_seg: Option<usize>,
}

impl ErgGuard {
    fn stall_threshold(cfg: &ErgGuardConfig, target_cadence: Option<u16>) -> f64 {
        match target_cadence {
            Some(c) => cfg.stall_cadence.min(c as f64 - 15.0),
            None => cfg.stall_cadence,
        }
    }

    /// From a standstill, start at a reduced load and ramp up once spinning.
    fn soft_start(
        &mut self,
        cfg: &ErgGuardConfig,
        target: Option<f64>,
        inp: &Inputs,
        target_cadence: Option<u16>,
    ) {
        self.ramp = None;
        let Some(target) = target.filter(|&t| t > 0.0 && cfg.soft_start) else {
            return;
        };
        let spin_at = cfg
            .spin_cadence
            .min(Self::stall_threshold(cfg, target_cadence) + 10.0);
        let power = inp.power_w.unwrap_or(0.0);
        let spinning = match inp.cadence_rpm {
            Some(c) => c >= spin_at,
            None => power >= target * 0.8,
        };
        if spinning {
            return;
        }
        let from = target.min((target * cfg.soft_start_pct).round().max(power.round()));
        if target - from < 10.0 {
            return;
        }
        self.ramp = Some(Ramp {
            from,
            dur_ms: cfg.soft_start_s * 1000.0,
            t_ms: 0.0,
            waiting: true,
            spin_at,
            stall: false,
        });
        self.low_cad_ms = 0.0;
    }

    /// Guarded target for `base` W; advances timers only while `running`.
    #[allow(clippy::too_many_arguments)]
    fn step(
        &mut self,
        cfg: &ErgGuardConfig,
        base: f64,
        seg: Option<usize>,
        inp: &Inputs,
        target_cadence: Option<u16>,
        ftp: f64,
        dt_ms: f64,
        running: bool,
    ) -> (f64, GuardState) {
        if seg != self.last_seg {
            self.last_seg = seg;
            self.low_cad_ms = 0.0;
            // a standstill/stall ramp must not hold down an easy recovery
            if self.ramp.is_some_and(|r| base <= r.from) {
                self.ramp = None;
            }
        }
        let stall_at = Self::stall_threshold(cfg, target_cadence);
        let mut stalled = false;
        if running && cfg.anti_stall {
            let hard = if ftp > 0.0 {
                base >= ftp * cfg.stall_min_pct_ftp / 100.0
            } else {
                base >= 150.0
            };
            let waiting = self.ramp.is_some_and(|r| r.waiting);
            let low = match inp.cadence_rpm {
                Some(c) => {
                    let failing = c < cfg.stop_cadence
                        || inp.power_w.is_none_or(|p| p < base * cfg.stall_power_pct);
                    c < stall_at && failing
                }
                None => false,
            };
            if hard && !waiting && low {
                self.low_cad_ms += dt_ms;
            } else {
                self.low_cad_ms = 0.0;
            }
            if self.low_cad_ms >= cfg.stall_s * 1000.0 {
                self.ramp = Some(Ramp {
                    from: (base * cfg.stall_load_pct).round(),
                    dur_ms: cfg.recover_s * 1000.0,
                    t_ms: 0.0,
                    waiting: true,
                    spin_at: stall_at + cfg.recover_rpm,
                    stall: true,
                });
                self.low_cad_ms = 0.0;
                stalled = true;
            }
        }
        let Some(r) = self.ramp.as_mut() else {
            return (base, GuardState::Normal);
        };
        if running {
            let spin_at = if r.stall {
                r.spin_at
            } else {
                r.spin_at.min(stall_at + 10.0)
            };
            if r.waiting && inp.cadence_rpm.is_none_or(|c| c >= spin_at) {
                r.waiting = false;
            }
            if !r.waiting && !stalled {
                r.t_ms += dt_ms;
            }
        }
        if r.t_ms >= r.dur_ms {
            self.ramp = None;
            return (base, GuardState::Normal);
        }
        let cap = r.from + (base - r.from) * (r.t_ms / r.dur_ms).min(1.0);
        let state = match (r.waiting, r.stall) {
            (true, true) => GuardState::Stall,
            (true, false) => GuardState::SoftStart,
            (false, _) => GuardState::Ramp,
        };
        (base.min(cap), state)
    }
}

/// Plays a [`Program`] over time. See the module docs.
pub struct RideEngine<P: Program> {
    program: P,
    cfg: RideConfig,
    status: Status,
    /// Workout position (s).
    t: f64,
    /// (position before, landing position) of the last forward skip, for undo.
    skip_undo: Option<(f64, f64)>,
    moving_ms: f64,
    started_at: Option<u64>,
    finished_at: Option<u64>,
    now_ms: Option<u64>,
    intensity: u16,
    gearbox: Gearbox,
    vs_on: bool,
    vs_watts: Option<f64>,
    vs_sent_at: Option<u64>,
    last_sent: Option<TrainerCommand>,
    /// Last recorded workout second.
    last_sec: i64,
    cue_from: f64,
    idle_ms: u64,
    pedal_ms: u64,
    auto_start_ms: u64,
    guard: ErgGuard,
    inputs: Inputs,
    /// Wall time before a [`RideEngine::restore`] (ms), added to `total_s`.
    prior_total_ms: u64,
    /// Restored ride: paused, and pedalling resumes it like an auto-start.
    resume_on_pedal: bool,
}

impl<P: Program> RideEngine<P> {
    pub fn new(program: P, cfg: RideConfig) -> Self {
        Self {
            program,
            gearbox: Gearbox::new(&cfg.shifting),
            vs_on: cfg.virtual_shifting,
            cfg,
            status: Status::Ready,
            t: 0.0,
            skip_undo: None,
            moving_ms: 0.0,
            started_at: None,
            finished_at: None,
            now_ms: None,
            intensity: 100,
            vs_watts: None,
            vs_sent_at: None,
            last_sent: None,
            last_sec: -1,
            cue_from: 0.0,
            idle_ms: 0,
            pedal_ms: 0,
            auto_start_ms: 0,
            guard: ErgGuard::default(),
            inputs: Inputs::default(),
            prior_total_ms: 0,
            resume_on_pedal: false,
        }
    }

    /// Continue an interrupted ride from `snap`: the engine starts `Paused` at the
    /// snapshot's position, intensity and gear, with its moving and total time going on
    /// from the snapshot's. It resumes on `Resume`/`TogglePause` or, with `auto_start`,
    /// after pedalling like an auto-start (soft start as on any resume).
    ///
    /// `recorded` = the second at `elapsed_s` was already recorded (the journal has
    /// samples): the next sample is then the following second, so no second repeats.
    pub fn restore(program: P, cfg: RideConfig, snap: &Snapshot, recorded: bool) -> Self {
        let mut e = Self::new(program, cfg);
        let max = (e.program.duration_s() - 0.01).max(0.0);
        e.t = if snap.elapsed_s.is_finite() {
            snap.elapsed_s.clamp(0.0, max)
        } else {
            0.0
        };
        e.cue_from = e.t;
        let sec = e.t.floor() as i64;
        e.last_sec = if recorded { sec } else { sec - 1 };
        e.moving_ms = (snap.moving_s.max(0.0) * 1000.0).round();
        e.prior_total_ms = (snap.total_s.max(0.0) * 1000.0).round() as u64;
        e.intensity = snap.intensity_pct.clamp(INTENSITY_MIN, INTENSITY_MAX);
        e.gearbox.set_gear(snap.gear);
        e.vs_on = snap.virtual_shifting;
        e.status = Status::Paused;
        e.resume_on_pedal = true;
        e
    }

    pub fn program(&self) -> &P {
        &self.program
    }

    pub fn status(&self) -> Status {
        self.status
    }

    /// Advance to `now_ms` with the latest sensor values.
    pub fn tick(&mut self, now_ms: u64, inputs: &Inputs) -> TickOutput {
        let dt = self.now_ms.map_or(0, |l| now_ms.saturating_sub(l));
        self.now_ms = Some(now_ms.max(self.now_ms.unwrap_or(0)));
        self.inputs = *inputs;

        if self.status != Status::Ready && self.started_at.is_none() {
            self.started_at = self.now_ms; // restored ride: its clock starts now
        }
        self.auto_start(dt);
        self.auto_pause(dt);

        if self.status == Status::Running {
            self.t += dt as f64 / 1000.0;
            self.moving_ms += dt as f64;
        }
        let duration = self.program.duration_s();
        let mut cues = Vec::new();
        if self.status == Status::Running {
            let to = self.t.min(duration);
            if to > self.cue_from {
                cues = self
                    .program
                    .cues_between(self.cue_from, to)
                    .into_iter()
                    .map(|(time_s, message)| Cue { time_s, message })
                    .collect();
                self.cue_from = to;
            }
            if self.t >= duration {
                self.t = duration;
                self.finish();
            }
        }

        let (state, desired) = self.drive(dt as f64);
        let command = self.send(desired);

        let mut samples = Vec::new();
        let sec = self.t.floor() as i64;
        if self.status != Status::Ready && sec > self.last_sec {
            for ts in self.last_sec + 1..=sec {
                if (ts as f64) < duration {
                    samples.push(Sample {
                        t_s: ts as u32,
                        power_w: inputs.power_w,
                        cadence_rpm: inputs.cadence_rpm,
                        hr_bpm: inputs.hr_bpm,
                        speed_kmh: state.virtual_speed_kmh.or(inputs.speed_kmh),
                        target_w: state.target_power_w,
                        segment: self.program.segment_at(ts as f64),
                    });
                }
            }
            self.last_sec = sec;
        }

        TickOutput {
            state,
            command,
            cues,
            samples,
        }
    }

    /// Apply a user command at `now_ms`. Time up to `now_ms` is accounted
    /// under the previous status first (with the last inputs), so the output
    /// merges that advance and the command's effect.
    pub fn apply(&mut self, cmd: Command, now_ms: u64) -> TickOutput {
        let inputs = self.inputs;
        let mut first = self.tick(now_ms, &inputs);
        self.command(cmd);
        let mut out = self.tick(now_ms, &inputs);
        first.cues.append(&mut out.cues);
        first.samples.append(&mut out.samples);
        out.cues = first.cues;
        out.samples = first.samples;
        out.command = out.command.or(first.command);
        out
    }

    fn command(&mut self, cmd: Command) {
        if self.status == Status::Finished {
            return;
        }
        match cmd {
            Command::Start => {
                if self.status == Status::Ready {
                    self.start();
                }
            }
            Command::Pause => {
                if matches!(self.status, Status::Running | Status::AutoPaused) {
                    self.status = Status::Paused;
                }
            }
            Command::Resume => {
                if matches!(self.status, Status::Paused | Status::AutoPaused) {
                    self.resume();
                }
            }
            Command::TogglePause => match self.status {
                Status::Ready => self.start(),
                Status::Running => self.status = Status::Paused,
                Status::Paused | Status::AutoPaused => self.resume(),
                Status::Finished => {}
            },
            Command::Stop => self.finish(),
            Command::SkipForward => match self.segment_index() {
                Some(i) if i + 1 < self.program.segment_count() => {
                    let from = self.t;
                    self.seek(self.program.segment_start_s(i + 1));
                    self.skip_undo = Some((from, self.t));
                }
                _ => self.finish(),
            },
            Command::SkipBack => {
                // The window is measured in workout time since landing (not wall
                // clock): it freezes while paused, so a pause after a mistaken skip
                // does not forfeit the undo. Any seek clears the memory.
                if let Some((from, landed)) = self.skip_undo.take()
                    && (0.0..=SKIP_UNDO_WINDOW_S).contains(&(self.t - landed))
                {
                    self.seek(from);
                    return;
                }
                if let Some(i) = self.segment_index() {
                    let start = self.program.segment_start_s(i);
                    let to = if self.t - start > SKIP_BACK_RESTART_S || i == 0 {
                        start
                    } else {
                        self.program.segment_start_s(i - 1)
                    };
                    self.seek(to);
                }
            }
            Command::SeekBy(d) => self.seek(self.t + d),
            Command::SeekTo(t) => self.seek(t),
            Command::IntensityUp => self.adjust(INTENSITY_STEP),
            Command::IntensityDown => self.adjust(-INTENSITY_STEP),
            Command::AdjustIntensity(d) => self.adjust(d),
            Command::ShiftUp => self.shift(1),
            Command::ShiftDown => self.shift(-1),
            Command::SetVirtualShifting(on) => self.vs_on = on,
        }
    }

    fn start(&mut self) {
        self.started_at = self.now_ms;
        self.resume();
    }

    fn resume(&mut self) {
        self.resume_on_pedal = false;
        self.status = Status::Running;
        self.idle_ms = 0;
        self.pedal_ms = 0;
        self.arm_soft_start();
    }

    fn finish(&mut self) {
        if self.status != Status::Finished {
            self.status = Status::Finished;
            self.finished_at = self.now_ms;
            self.guard.ramp = None;
        }
    }

    fn adjust(&mut self, d: i16) {
        self.intensity = (self.intensity as i32 + d as i32)
            .clamp(INTENSITY_MIN as i32, INTENSITY_MAX as i32) as u16;
    }

    fn shift(&mut self, dir: i32) {
        if self.mode() == Mode::Erg {
            self.adjust(dir as i16 * INTENSITY_STEP);
        } else if self.gearbox.shift(dir) {
            self.vs_on = true; // shifting implies virtual gears
        }
    }

    /// Jump to a workout time; the next sample is the landing second, never the skipped ones.
    fn seek(&mut self, to: f64) {
        let max = (self.program.duration_s() - 0.01).max(0.0);
        self.t = to.clamp(0.0, max);
        self.skip_undo = None;
        self.last_sec = self.t.floor() as i64 - 1;
        self.cue_from = self.t;
        if self.status == Status::Running {
            self.arm_soft_start();
        }
    }

    fn arm_soft_start(&mut self) {
        let base = self.base_target();
        let tc = self.program.cadence_at(self.pos());
        self.guard
            .soft_start(&self.cfg.erg_guard, base, &self.inputs, tc);
        self.guard.last_seg = self.segment_index();
    }

    fn auto_start(&mut self, dt: u64) {
        let restored = self.status == Status::Paused && self.resume_on_pedal;
        if !(self.status == Status::Ready || restored) || !self.cfg.auto_start {
            return;
        }
        let i = &self.inputs;
        let moving = i.power_w.is_some_and(|p| p > AUTO_START_THRESHOLD)
            || i.cadence_rpm.is_some_and(|c| c > AUTO_START_THRESHOLD);
        self.auto_start_ms = if moving { self.auto_start_ms + dt } else { 0 };
        if self.auto_start_ms >= AUTO_START_MS {
            self.auto_start_ms = 0;
            if restored {
                self.resume();
            } else {
                self.start();
            }
        }
    }

    /// Pause after a few seconds without pedalling, resume once pedalling
    /// again. Does nothing without power or cadence data.
    fn auto_pause(&mut self, dt: u64) {
        if !self.cfg.auto_pause {
            return;
        }
        let i = &self.inputs;
        if i.power_w.is_none() && i.cadence_rpm.is_none() {
            self.idle_ms = 0;
            self.pedal_ms = 0;
            return;
        }
        let pedalling = i.power_w.is_some_and(|p| p > PEDAL_THRESHOLD)
            || i.cadence_rpm.is_some_and(|c| c > PEDAL_THRESHOLD);
        match self.status {
            Status::Running => {
                self.idle_ms = if pedalling { 0 } else { self.idle_ms + dt };
                if self.idle_ms >= AUTO_PAUSE_MS {
                    self.status = Status::AutoPaused;
                    self.idle_ms = 0;
                    self.pedal_ms = 0;
                }
            }
            Status::AutoPaused => {
                self.pedal_ms = if pedalling { self.pedal_ms + dt } else { 0 };
                if self.pedal_ms >= AUTO_RESUME_MS {
                    self.resume();
                }
            }
            _ => {}
        }
    }

    /// Position used for program lookups (inside the workout).
    fn pos(&self) -> f64 {
        let d = self.program.duration_s();
        if self.t >= d {
            (d - 1e-6).max(0.0)
        } else {
            self.t
        }
    }

    fn segment_index(&self) -> Option<usize> {
        self.program.segment_at(self.pos())
    }

    fn mode(&self) -> Mode {
        match self.program.power_at(self.pos()) {
            Some(_) => Mode::Erg,
            None if self.vs_on => Mode::VirtualGears,
            None => Mode::FreeRide,
        }
    }

    /// Program power × intensity × FTP, in W (`None` in free ride).
    fn base_target(&self) -> Option<f64> {
        self.program
            .power_at(self.pos())
            .map(|f| f * self.intensity as f64 / 100.0 * self.cfg.ftp_w)
    }

    /// Compute the state and the command the trainer should have.
    fn drive(&mut self, dt_ms: f64) -> (RideState, Option<TrainerCommand>) {
        let pos = self.pos();
        let seg = self.segment_index();
        let mode = self.mode();
        let base = self.base_target();
        let tc = self.program.cadence_at(pos);
        let active = !matches!(self.status, Status::Ready | Status::Finished);
        let running = self.status == Status::Running;

        let mut guard = GuardState::Normal;
        let mut target = None;
        let mut vspeed = None;
        let mut desired = None;
        match mode {
            Mode::Erg => {
                self.vs_watts = None;
                let b = base.unwrap_or(0.0);
                let (w, g) = self.guard.step(
                    &self.cfg.erg_guard,
                    b,
                    seg,
                    &self.inputs,
                    tc,
                    self.cfg.ftp_w,
                    dt_ms,
                    running,
                );
                guard = g;
                let w = w.round() as i32;
                target = Some(w);
                desired = Some(TrainerCommand::SetTargetPower(w));
            }
            Mode::VirtualGears => {
                self.guard.ramp = None;
                self.guard.last_seg = seg;
                let cad = self.inputs.cadence_rpm;
                let ratio = self.gearbox.ratio();
                vspeed = Some(vshift::virtual_speed_kmh(cad.unwrap_or(0.0), ratio));
                if active {
                    let raw = vshift::target_watts(
                        cad,
                        ratio,
                        self.cfg.weight_kg,
                        self.cfg.shifting.difficulty,
                    ) as f64;
                    // smoothed unrounded (rounding each step would stall half a watt off)
                    let smooth = self.vs_watts.map_or(raw, |old| old * 0.5 + raw * 0.5);
                    self.vs_watts = Some(smooth);
                    let w = smooth.round() as i32;
                    target = Some(w);
                    let now = self.now_ms.unwrap_or(0);
                    if self
                        .vs_sent_at
                        .is_none_or(|s| now.saturating_sub(s) >= VSHIFT_SEND_INTERVAL_MS)
                    {
                        desired = Some(TrainerCommand::SetTargetPower(w));
                    }
                }
            }
            Mode::FreeRide => {
                self.vs_watts = None;
                self.guard.ramp = None;
                self.guard.last_seg = seg;
                desired = Some(TrainerCommand::FreeRide);
            }
        }
        if mode != Mode::VirtualGears {
            self.vs_sent_at = None;
        }
        if !active {
            // nothing before the start; release ERG once finished
            desired = (self.status == Status::Finished).then_some(TrainerCommand::FreeRide);
        }

        let duration = self.program.duration_s();
        let (seg_start, seg_end) = match seg {
            Some(i) => (
                self.program.segment_start_s(i),
                self.program.segment_start_s(i + 1),
            ),
            None => (0.0, duration),
        };
        let now = self.now_ms.unwrap_or(0);
        let total_ms = self.prior_total_ms
            + match self.started_at {
                Some(s) => self.finished_at.unwrap_or(now).saturating_sub(s),
                None => 0,
            };
        let state = RideState {
            status: self.status,
            mode,
            elapsed_s: self.t,
            duration_s: duration,
            workout_remaining_s: (duration - self.t).max(0.0),
            moving_s: self.moving_ms / 1000.0,
            total_s: total_ms as f64 / 1000.0,
            segment_index: seg,
            segment_count: self.program.segment_count(),
            segment_elapsed_s: (self.t - seg_start).max(0.0),
            segment_remaining_s: (seg_end - self.t).max(0.0),
            target_power_w: target,
            base_target_power_w: base.map(|b| b.round() as i32),
            target_cadence_rpm: tc,
            intensity_pct: self.intensity,
            guard,
            gear: self.gearbox.gear(),
            gear_count: self.gearbox.gear_count(),
            gear_ratio: self.gearbox.ratio(),
            virtual_speed_kmh: vspeed,
            virtual_shifting: self.vs_on,
        };
        (state, desired)
    }

    /// Deduplicate: only a changed command goes out.
    fn send(&mut self, desired: Option<TrainerCommand>) -> Option<TrainerCommand> {
        let c = desired?;
        if self.last_sent == Some(c) {
            return None;
        }
        self.last_sent = Some(c);
        if matches!(c, TrainerCommand::SetTargetPower(_)) && self.mode() == Mode::VirtualGears {
            self.vs_sent_at = self.now_ms;
        }
        Some(c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::workout::{Block, RampRole, Timeline, Workout};

    fn program(blocks: Vec<Block>) -> Timeline {
        Workout {
            blocks,
            ..Default::default()
        }
        .timeline()
    }

    /// Steady segments (seconds, share of FTP).
    fn steady(segs: &[(u32, f64)]) -> Timeline {
        program(segs.iter().map(|&(d, p)| Block::steady(d, p)).collect())
    }

    /// 0.5 → 1.0 of FTP over 100 s.
    fn ramp() -> Timeline {
        program(vec![Block::ramp(RampRole::Ramp, 100, 0.5, 1.0)])
    }

    /// No guard, no auto features: plain timing tests.
    fn plain() -> RideConfig {
        RideConfig {
            auto_pause: false,
            auto_start: false,
            erg_guard: ErgGuardConfig {
                soft_start: false,
                anti_stall: false,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn riding() -> Inputs {
        Inputs {
            power_w: Some(200.0),
            cadence_rpm: Some(90.0),
            speed_kmh: Some(30.0),
            hr_bpm: Some(140),
        }
    }

    fn stopped() -> Inputs {
        Inputs {
            power_w: Some(0.0),
            cadence_rpm: Some(0.0),
            ..Default::default()
        }
    }

    /// Ticks every 250 ms from `from` (exclusive) to `to` (inclusive); returns all outputs.
    fn run<P: Program>(e: &mut RideEngine<P>, from: u64, to: u64, i: &Inputs) -> Vec<TickOutput> {
        (1..=(to - from) / 250)
            .map(|k| e.tick(from + k * 250, i))
            .collect()
    }

    fn started(p: Timeline, cfg: RideConfig) -> RideEngine<Timeline> {
        started_from(p, cfg, &riding())
    }

    /// Started while the sensors read `i`.
    fn started_from(p: Timeline, cfg: RideConfig, i: &Inputs) -> RideEngine<Timeline> {
        let mut e = RideEngine::new(p, cfg);
        e.tick(0, i);
        e.apply(Command::Start, 0);
        e
    }

    /// Time of the first output matching `pred`, for a `run` that began at `from`.
    fn first_at(outs: &[TickOutput], from: u64, pred: impl Fn(&RideState) -> bool) -> u64 {
        from + (outs.iter().position(|o| pred(&o.state)).unwrap() as u64 + 1) * 250
    }

    fn commands(outs: &[TickOutput]) -> Vec<TrainerCommand> {
        outs.iter().filter_map(|o| o.command).collect()
    }

    /// Seconds of the recorded samples.
    fn seconds(outs: &[TickOutput]) -> Vec<u32> {
        outs.iter()
            .flat_map(|o| o.samples.iter().map(|s| s.t_s))
            .collect()
    }

    #[test]
    fn ready_sends_nothing_and_does_not_advance() {
        let mut e = RideEngine::new(steady(&[(60, 0.5)]), plain());
        let outs = run(&mut e, 0, 5000, &riding());
        assert!(
            outs.iter()
                .all(|o| o.command.is_none() && o.samples.is_empty())
        );
        let s = outs.last().unwrap().state;
        assert_eq!(s.status, Status::Ready);
        assert_eq!(s.elapsed_s, 0.0);
        assert_eq!(s.base_target_power_w, Some(100));
    }

    #[test]
    fn progression_over_ticks() {
        let mut e = started(steady(&[(10, 0.5), (20, 1.0)]), plain());
        let outs = run(&mut e, 0, 12_000, &riding());
        let s = outs.last().unwrap().state;
        assert_eq!(s.status, Status::Running);
        assert!((s.elapsed_s - 12.0).abs() < 1e-9);
        assert_eq!(s.segment_index, Some(1));
        assert!((s.segment_elapsed_s - 2.0).abs() < 1e-9);
        assert!((s.segment_remaining_s - 18.0).abs() < 1e-9);
        assert!((s.workout_remaining_s - 18.0).abs() < 1e-9);
        assert_eq!(s.target_power_w, Some(200));
        assert_eq!(s.mode, Mode::Erg);
        assert!((s.moving_s - 12.0).abs() < 1e-9);
        assert!((s.total_s - 12.0).abs() < 1e-9);
    }

    #[test]
    fn each_step_sends_its_target_once() {
        let mut e = RideEngine::new(steady(&[(10, 0.5), (20, 1.0)]), plain());
        e.tick(0, &riding());
        let o = e.apply(Command::Start, 0);
        assert_eq!(o.command, Some(TrainerCommand::SetTargetPower(100)));
        let outs = run(&mut e, 0, 12_000, &riding());
        assert_eq!(commands(&outs), [TrainerCommand::SetTargetPower(200)]);
        // a no-op intensity change sends nothing either
        let o = e.apply(Command::AdjustIntensity(0), 12_000);
        assert_eq!(o.command, None);
    }

    #[test]
    fn pause_resume_does_not_advance_workout_time() {
        let mut e = started(steady(&[(60, 0.5)]), plain());
        run(&mut e, 0, 5000, &riding());
        let o = e.apply(Command::Pause, 5000);
        assert_eq!(o.state.status, Status::Paused);
        let outs = run(&mut e, 5000, 15_000, &riding());
        let s = outs.last().unwrap().state;
        assert!((s.elapsed_s - 5.0).abs() < 1e-9);
        assert!(outs.iter().all(|o| o.samples.is_empty()));
        let o = e.apply(Command::TogglePause, 15_000);
        assert_eq!(o.state.status, Status::Running);
        let s = run(&mut e, 15_000, 17_000, &riding()).pop().unwrap().state;
        assert!((s.elapsed_s - 7.0).abs() < 1e-9);
        assert!((s.moving_s - 7.0).abs() < 1e-9);
        assert!((s.total_s - 17.0).abs() < 1e-9);
    }

    #[test]
    fn apply_accounts_time_before_the_command() {
        let mut e = started(steady(&[(60, 0.5)]), plain());
        e.tick(1000, &riding());
        // pause 200 ms after the last tick: those 200 ms count
        let o = e.apply(Command::Pause, 1200);
        assert!((o.state.elapsed_s - 1.2).abs() < 1e-9);
    }

    #[test]
    fn skip_forward_and_back() {
        let mut e = started(
            steady(&[(10, 0.5), (20, 1.0), (30, 0.6)]),
            plain(),
        );
        run(&mut e, 0, 2000, &riding());
        let o = e.apply(Command::SkipForward, 2000);
        assert_eq!(o.state.segment_index, Some(1));
        assert_eq!(o.state.elapsed_s, 10.0);
        assert_eq!(o.command, Some(TrainerCommand::SetTargetPower(200)));
        e.apply(Command::SeekTo(10.0), 2000); // clears the skip undo
        // within 3 s of the start: back to the previous segment
        run(&mut e, 2000, 4000, &riding());
        let o = e.apply(Command::SkipBack, 4000);
        assert_eq!(o.state.segment_index, Some(0));
        assert_eq!(o.state.elapsed_s, 0.0);
        // first segment: restart it
        let o = e.apply(Command::SkipBack, 4000);
        assert_eq!(o.state.elapsed_s, 0.0);
        // more than 3 s in: restart the current segment
        e.apply(Command::SkipForward, 4000);
        e.apply(Command::SeekTo(10.0), 4000); // clears the skip undo
        run(&mut e, 4000, 9000, &riding());
        let o = e.apply(Command::SkipBack, 9000);
        assert_eq!(o.state.segment_index, Some(1));
        assert_eq!(o.state.elapsed_s, 10.0);
        // past the last segment: finish
        e.apply(Command::SkipForward, 9000);
        let o = e.apply(Command::SkipForward, 9000);
        assert_eq!(o.state.status, Status::Finished);
        assert_eq!(o.command, Some(TrainerCommand::FreeRide));
    }

    #[test]
    fn skips_do_not_change_moving_time() {
        let mut e = started(
            steady(&[(60, 0.5), (120, 1.0), (60, 0.6)]),
            plain(),
        );
        run(&mut e, 0, 30_000, &riding());
        let o = e.apply(Command::SkipForward, 30_000);
        assert_eq!(o.state.elapsed_s, 60.0);
        assert!((o.state.moving_s - 30.0).abs() < 1e-9);
        let o = run(&mut e, 30_000, 40_000, &riding()).pop().unwrap();
        assert!((o.state.moving_s - 40.0).abs() < 1e-9);
        e.apply(Command::SkipBack, 40_000); // undo, back to ~30 s
        let o = run(&mut e, 40_000, 45_000, &riding()).pop().unwrap();
        assert!((o.state.moving_s - 45.0).abs() < 1e-9);
        e.apply(Command::Pause, 45_000);
        e.apply(Command::SkipForward, 45_000);
        let o = run(&mut e, 45_000, 65_000, &riding()).pop().unwrap();
        assert!((o.state.moving_s - 45.0).abs() < 1e-9);
    }

    /// Skipped from 12 s to the second segment (at 30 s).
    fn after_a_skip() -> RideEngine<Timeline> {
        let mut e = started(steady(&[(30, 0.5), (60, 1.0)]), plain());
        run(&mut e, 0, 12_000, &riding());
        e.apply(Command::SkipForward, 12_000);
        e
    }

    #[test]
    fn skip_back_undoes_recent_skip_exactly() {
        let mut e = after_a_skip();
        run(&mut e, 12_000, 20_000, &riding()); // 8 s after landing
        let o = e.apply(Command::SkipBack, 20_000);
        assert!((o.state.elapsed_s - 12.0).abs() < 0.5);
        assert_eq!(o.state.segment_index, Some(0));
        // memory consumed: next skip back restarts the segment
        let o = e.apply(Command::SkipBack, 20_000);
        assert_eq!(o.state.elapsed_s, 0.0);
    }

    #[test]
    fn skip_back_restarts_the_segment_once_the_undo_is_gone() {
        // 18 s after landing: too late
        let mut e = after_a_skip();
        run(&mut e, 12_000, 30_000, &riding());
        let o = e.apply(Command::SkipBack, 30_000);
        assert_eq!(o.state.elapsed_s, 30.0);
        // a seek in between
        let mut e = after_a_skip();
        e.apply(Command::SeekBy(5.0), 12_000);
        run(&mut e, 12_000, 16_000, &riding());
        let o = e.apply(Command::SkipBack, 16_000);
        assert_eq!(o.state.elapsed_s, 30.0);
    }

    #[test]
    fn seek_clamps_and_records_from_landing_second() {
        let mut e = started(steady(&[(100, 0.5)]), plain());
        run(&mut e, 0, 2000, &riding());
        let o = e.apply(Command::SeekBy(60.0), 2000);
        assert!((o.state.elapsed_s - 62.0).abs() < 1e-9);
        // second 2 was recorded by the last tick; 3..=61 are skipped
        assert_eq!(seconds(&[o]), [62]);
        let o = e.apply(Command::SeekBy(-600.0), 2000);
        assert_eq!(o.state.elapsed_s, 0.0);
        let o = e.apply(Command::SeekTo(1e6), 2000);
        assert!((o.state.elapsed_s - 99.99).abs() < 1e-9);
        assert_eq!(o.state.status, Status::Running);
    }

    #[test]
    fn intensity_scales_and_clamps() {
        let mut e = started(steady(&[(600, 1.0)]), plain());
        let o = e.apply(Command::IntensityUp, 0);
        assert_eq!(o.state.intensity_pct, 101);
        assert_eq!(o.command, Some(TrainerCommand::SetTargetPower(202)));
        let o = e.apply(Command::AdjustIntensity(100), 0);
        assert_eq!(o.state.intensity_pct, 150);
        assert_eq!(o.state.target_power_w, Some(300));
        let o = e.apply(Command::IntensityUp, 0);
        assert_eq!(o.state.intensity_pct, 150);
        assert_eq!(o.command, None);
        let o = e.apply(Command::AdjustIntensity(-200), 0);
        assert_eq!(o.state.intensity_pct, 50);
        assert_eq!(o.state.target_power_w, Some(100));
        let o = e.apply(Command::IntensityDown, 0);
        assert_eq!(o.state.intensity_pct, 50);
    }

    #[test]
    fn ramps_are_scaled_by_intensity() {
        // FTP 200: 100 W → 200 W
        let mut e = started(ramp(), plain());
        let s = run(&mut e, 0, 50_000, &riding()).pop().unwrap().state;
        assert_eq!(s.target_power_w, Some(150));
        let o = e.apply(Command::AdjustIntensity(10), 50_000);
        assert_eq!(o.state.target_power_w, Some(165));
        assert_eq!(o.state.base_target_power_w, Some(165));
    }

    #[test]
    fn ramp_sends_changes_only() {
        let mut e = started(ramp(), plain());
        let cmds = commands(&run(&mut e, 0, 10_000, &riding()));
        // 1 W/s: ~10 distinct targets in 10 s, never the same twice in a row
        assert!((9..=11).contains(&cmds.len()), "{cmds:?}");
        assert!(cmds.windows(2).all(|w| w[0] != w[1]));
    }

    #[test]
    fn finishes_at_the_end_and_releases_erg() {
        let mut e = started(steady(&[(5, 0.5)]), plain());
        let outs = run(&mut e, 0, 6000, &riding());
        let fin = outs
            .iter()
            .position(|o| o.state.status == Status::Finished)
            .unwrap();
        assert_eq!(outs[fin].command, Some(TrainerCommand::FreeRide));
        assert_eq!(outs[fin].state.elapsed_s, 5.0);
        assert_eq!(outs[fin].state.workout_remaining_s, 0.0);
        assert!(
            outs[fin + 1..]
                .iter()
                .all(|o| o.command.is_none() && o.samples.is_empty())
        );
        assert_eq!(seconds(&outs), [1, 2, 3, 4]); // second 0 came with Start
        // commands after the finish are ignored
        let o = e.apply(Command::Resume, 7000);
        assert_eq!(o.state.status, Status::Finished);
        assert!((o.state.total_s - 5.0).abs() < 1e-9);
    }

    #[test]
    fn stop_finishes() {
        let mut e = started(steady(&[(60, 0.5)]), plain());
        let o = e.apply(Command::Stop, 1000);
        assert_eq!(o.state.status, Status::Finished);
        assert_eq!(o.command, Some(TrainerCommand::FreeRide));
    }

    #[test]
    fn empty_program_finishes_at_once() {
        let mut e = RideEngine::new(steady(&[]), plain());
        let o = e.apply(Command::Start, 0);
        assert_eq!(o.state.status, Status::Finished);
        assert_eq!(o.state.segment_index, None);
        assert!(o.samples.is_empty());
    }

    #[test]
    fn cues_fire_once() {
        let p = program(vec![
            Block::steady(60, 0.5)
                .with_cue(0.0, "go")
                .with_cue(5.0, "five")
                .with_cue(30.0, "thirty"),
        ]);
        let mut e = RideEngine::new(p, plain());
        e.tick(0, &riding());
        let mut fired = e.apply(Command::Start, 0).cues;
        for o in run(&mut e, 0, 10_000, &riding()) {
            fired.extend(o.cues);
        }
        assert_eq!(
            fired.iter().map(|c| c.message.as_str()).collect::<Vec<_>>(),
            vec!["go", "five"]
        );
        // skipping over a cue doesn't fire it
        e.apply(Command::SeekTo(40.0), 10_000);
        let later: Vec<Cue> = run(&mut e, 10_000, 20_000, &riding())
            .into_iter()
            .flat_map(|o| o.cues)
            .collect();
        assert!(later.is_empty());
    }

    #[test]
    fn samples_at_1hz_with_250ms_ticks() {
        let mut e = started(steady(&[(10, 0.5), (20, 1.0)]), plain());
        let outs = run(&mut e, 0, 12_000, &riding());
        assert_eq!(seconds(&outs), (1..=12).collect::<Vec<_>>());
        // one sample per whole second: every 4th tick
        assert_eq!(outs.iter().filter(|o| !o.samples.is_empty()).count(), 12);
        let s = outs.iter().flat_map(|o| &o.samples).nth(10).unwrap(); // t = 11 s, segment 1
        assert_eq!(s.segment, Some(1));
        assert_eq!(s.target_w, Some(200));
        assert_eq!(s.power_w, Some(200.0));
        assert_eq!(s.cadence_rpm, Some(90.0));
        assert_eq!(s.hr_bpm, Some(140));
        assert_eq!(s.speed_kmh, Some(30.0));
    }

    #[test]
    fn samples_start_at_second_zero_and_a_late_tick_fills_the_rest() {
        let mut e = RideEngine::new(steady(&[(60, 0.5)]), plain());
        e.tick(0, &riding());
        let start = e.apply(Command::Start, 0);
        let late = e.tick(5300, &riding());
        assert_eq!(seconds(&[start]), [0]);
        assert_eq!(seconds(&[late]), [1, 2, 3, 4, 5]);
    }

    #[test]
    fn auto_pause_and_resume() {
        let cfg = RideConfig {
            auto_pause: true,
            ..plain()
        };
        let mut e = started(steady(&[(600, 0.5)]), cfg);
        run(&mut e, 0, 10_000, &riding());
        // stopping: paused after 3 s, time keeps running until then
        let outs = run(&mut e, 10_000, 15_000, &stopped());
        assert_eq!(first_at(&outs, 10_000, |s| s.status == Status::AutoPaused), 13_000);
        let s = outs.last().unwrap().state;
        assert!((s.elapsed_s - 12.75).abs() < 1e-9, "{}", s.elapsed_s);
        // pedalling again: resumes after 1 s
        let outs = run(&mut e, 15_000, 17_000, &riding());
        assert_eq!(first_at(&outs, 15_000, |s| s.status == Status::Running), 16_000);
        // a short stop doesn't pause
        run(&mut e, 17_000, 19_500, &stopped());
        assert_eq!(e.status(), Status::Running);
    }

    #[test]
    fn auto_pause_needs_data_and_manual_pause_stays() {
        let cfg = RideConfig {
            auto_pause: true,
            ..plain()
        };
        let mut e = started(steady(&[(600, 0.5)]), cfg);
        run(&mut e, 0, 10_000, &Inputs::default());
        assert_eq!(e.status(), Status::Running);
        e.apply(Command::Pause, 10_000);
        run(&mut e, 10_000, 15_000, &riding());
        assert_eq!(e.status(), Status::Paused);
    }

    #[test]
    fn auto_start_after_two_seconds_of_pedalling() {
        let cfg = RideConfig {
            auto_start: true,
            ..plain()
        };
        let mut e = RideEngine::new(steady(&[(600, 0.5)]), cfg);
        e.tick(0, &stopped());
        run(&mut e, 0, 5000, &stopped());
        assert_eq!(e.status(), Status::Ready);
        let outs = run(&mut e, 5000, 8000, &riding());
        assert_eq!(first_at(&outs, 5000, |s| s.status == Status::Running), 7000);
        assert_eq!(commands(&outs), [TrainerCommand::SetTargetPower(100)]);
    }

    fn guarded() -> RideConfig {
        RideConfig {
            erg_guard: ErgGuardConfig::default(),
            ..plain()
        }
    }

    fn at(c: f64, p: f64) -> Inputs {
        Inputs {
            power_w: Some(p),
            cadence_rpm: Some(c),
            ..Default::default()
        }
    }

    #[test]
    fn soft_start_from_standstill() {
        // 1.0 × 200 W
        let mut e = RideEngine::new(steady(&[(600, 1.0)]), guarded());
        e.tick(0, &stopped());
        let o = e.apply(Command::Start, 0);
        assert_eq!(o.state.guard, GuardState::SoftStart);
        assert_eq!(o.command, Some(TrainerCommand::SetTargetPower(100)));
        // held at half until spinning (40 rpm is below the 50 rpm threshold)
        let o = run(&mut e, 0, 3000, &at(40.0, 90.0)).pop().unwrap();
        assert_eq!(o.state.target_power_w, Some(100));
        assert_eq!(o.state.base_target_power_w, Some(200));
        // then a linear ramp over 8 s
        let outs = run(&mut e, 3000, 7000, &at(85.0, 150.0));
        assert_eq!(outs.last().unwrap().state.guard, GuardState::Ramp);
        assert_eq!(outs.last().unwrap().state.target_power_w, Some(150));
        let outs = run(&mut e, 7000, 12_000, &at(85.0, 150.0));
        let s = outs.last().unwrap().state;
        assert_eq!(s.guard, GuardState::Normal);
        assert_eq!(s.target_power_w, Some(200));
        let w: Vec<i32> = outs.iter().filter_map(|o| o.state.target_power_w).collect();
        assert!(w.windows(2).all(|p| p[1] >= p[0]));
    }

    #[test]
    fn soft_start_only_from_a_standstill() {
        let spinning = at(90.0, 200.0);
        let mut e = RideEngine::new(steady(&[(600, 1.0)]), guarded());
        e.tick(0, &spinning);
        let o = e.apply(Command::Start, 0);
        assert_eq!(o.state.guard, GuardState::Normal, "already spinning");
        assert_eq!(o.command, Some(TrainerCommand::SetTargetPower(200)));
        run(&mut e, 0, 5000, &spinning);
        e.apply(Command::Pause, 5000);
        run(&mut e, 5000, 8000, &stopped());
        let o = e.apply(Command::Resume, 8000);
        assert_eq!(o.state.guard, GuardState::SoftStart);
        assert_eq!(o.command, Some(TrainerCommand::SetTargetPower(100)));
    }

    #[test]
    fn anti_stall_eases_hard_step() {
        let mut e = started_from(steady(&[(600, 1.2)]), guarded(), &at(90.0, 240.0)); // 240 W
        run(&mut e, 0, 5000, &at(90.0, 240.0));
        // cadence collapses and watts are missing: after 3 s, 60 % load
        let outs = run(&mut e, 5000, 9000, &at(50.0, 180.0));
        assert_eq!(first_at(&outs, 5000, |s| s.guard == GuardState::Stall), 8000);
        assert_eq!(commands(&outs), [TrainerCommand::SetTargetPower(144)]);
        // must spin above 60 + 15 rpm to ramp back
        run(&mut e, 9000, 11_000, &at(70.0, 144.0));
        assert_eq!(
            e.tick(11_000, &at(70.0, 144.0)).state.guard,
            GuardState::Stall
        );
        let o = run(&mut e, 11_000, 14_000, &at(80.0, 180.0)).pop().unwrap();
        assert_eq!(o.state.guard, GuardState::Ramp);
        let o = run(&mut e, 14_000, 18_000, &at(85.0, 240.0)).pop().unwrap();
        assert_eq!(o.state.guard, GuardState::Normal);
        assert_eq!(o.state.target_power_w, Some(240));
    }

    #[test]
    fn anti_stall_ignores_easy_steps_and_held_power() {
        // easy step (50 % FTP): no stall
        let mut e = started_from(steady(&[(600, 0.5)]), guarded(), &at(90.0, 100.0));
        let o = run(&mut e, 0, 10_000, &at(45.0, 50.0)).pop().unwrap();
        assert_eq!(o.state.guard, GuardState::Normal);
        // hard step, low cadence but holding the watts (torque work): no stall
        let mut e = started_from(steady(&[(600, 1.2)]), guarded(), &at(90.0, 240.0));
        let o = run(&mut e, 0, 10_000, &at(55.0, 235.0)).pop().unwrap();
        assert_eq!(o.state.guard, GuardState::Normal);
    }

    #[test]
    fn stall_ramp_dropped_on_easy_next_step() {
        let mut e = started_from(steady(&[(10, 1.2), (60, 0.5)]), guarded(), &at(90.0, 240.0));
        run(&mut e, 0, 9000, &at(30.0, 50.0));
        assert_eq!(e.tick(9000, &at(30.0, 50.0)).state.guard, GuardState::Stall);
        let o = run(&mut e, 9000, 11_000, &at(30.0, 50.0)).pop().unwrap();
        // recovery 100 W is below the eased 144 W: the ramp is dropped
        assert_eq!(o.state.guard, GuardState::Normal);
        assert_eq!(o.state.target_power_w, Some(100));
    }

    fn free_ride(vs: bool) -> RideEngine<Timeline> {
        let cfg = RideConfig {
            virtual_shifting: vs,
            ..plain()
        };
        started(
            program(vec![Block::steady(10, 0.5), Block::free_ride(600)]),
            cfg,
        )
    }

    #[test]
    fn free_segment_without_virtual_gears() {
        let mut e = free_ride(false);
        let outs = run(&mut e, 0, 12_000, &riding());
        assert_eq!(commands(&outs), [TrainerCommand::FreeRide]);
        let s = outs.last().unwrap().state;
        assert_eq!(s.mode, Mode::FreeRide);
        assert_eq!(s.target_power_w, None);
        assert_eq!(s.base_target_power_w, None);
    }

    #[test]
    fn shift_in_erg_adjusts_intensity() {
        let mut e = free_ride(false);
        let o = e.apply(Command::ShiftUp, 0);
        assert_eq!(o.state.intensity_pct, 101);
        assert_eq!(o.state.gear, 16);
        let o = e.apply(Command::ShiftDown, 0);
        assert_eq!(o.state.intensity_pct, 100);
    }

    #[test]
    fn shift_in_free_ride_turns_on_virtual_gears() {
        let mut e = free_ride(false);
        run(&mut e, 0, 11_000, &riding());
        let o = e.apply(Command::ShiftUp, 11_000);
        assert_eq!(o.state.mode, Mode::VirtualGears);
        assert_eq!(o.state.gear, 17);
        assert!(o.state.virtual_shifting);
        let ratio = gear_ratio(17);
        let expect = vshift::target_watts(Some(90.0), ratio, 75.0, vshift::Difficulty::Medium);
        assert_eq!(o.command, Some(TrainerCommand::SetTargetPower(expect)));
        assert!(
            (o.state.virtual_speed_kmh.unwrap() - vshift::virtual_speed_kmh(90.0, ratio)).abs()
                < 1e-9
        );
        // samples carry the virtual speed
        let s = run(&mut e, 11_000, 12_000, &riding())
            .into_iter()
            .flat_map(|o| o.samples)
            .last()
            .unwrap();
        assert!((s.speed_kmh.unwrap() - vshift::virtual_speed_kmh(90.0, ratio)).abs() < 1e-9);
        e.apply(Command::SetVirtualShifting(false), 12_000);
        assert_eq!(e.tick(12_250, &riding()).state.mode, Mode::FreeRide);
    }

    fn gear_ratio(gear: usize) -> f64 {
        vshift::gear_table(&ShiftingConfig::default())[gear - 1]
    }

    #[test]
    fn gear_bounds() {
        let mut e = free_ride(true);
        e.apply(Command::SeekTo(20.0), 0);
        for _ in 0..30 {
            e.apply(Command::ShiftUp, 0);
        }
        let o = e.apply(Command::ShiftUp, 0);
        assert_eq!((o.state.gear, o.state.gear_count), (24, 24));
        assert_eq!(o.state.gear_ratio, 5.0);
        for _ in 0..30 {
            e.apply(Command::ShiftDown, 0);
        }
        let o = e.apply(Command::ShiftDown, 0);
        assert_eq!(o.state.gear, 1);
        assert_eq!(o.state.gear_ratio, 0.75);
    }

    #[test]
    fn virtual_gears_smoothed_and_rate_limited() {
        let mut e = free_ride(true);
        e.apply(Command::SeekTo(20.0), 0);
        // steady cadence: target settles, commands at most every 900 ms
        let outs = run(&mut e, 0, 10_000, &riding());
        let times: Vec<u64> = outs
            .iter()
            .enumerate()
            .filter(|(_, o)| o.command.is_some())
            .map(|(k, _)| (k as u64 + 1) * 250)
            .collect();
        assert!(
            times
                .windows(2)
                .all(|w| w[1] - w[0] >= VSHIFT_SEND_INTERVAL_MS),
            "{times:?}"
        );
        // a big jump in gear is reached in a few steps (50/50 smoothing)
        let before = outs.last().unwrap().state.target_power_w.unwrap();
        for _ in 0..8 {
            e.apply(Command::ShiftUp, 10_000);
        }
        let raw = vshift::target_watts(
            Some(90.0),
            e.gearbox.ratio(),
            75.0,
            vshift::Difficulty::Medium,
        );
        let w: Vec<i32> = run(&mut e, 10_000, 15_000, &riding())
            .iter()
            .map(|o| o.state.target_power_w.unwrap())
            .collect();
        assert!(w[0] > before && w[0] < raw);
        assert!((w.last().unwrap() - raw).abs() <= 1);
    }

    #[test]
    fn virtual_gears_floor_without_cadence() {
        let mut e = free_ride(true);
        e.apply(Command::SeekTo(20.0), 0);
        let o = run(&mut e, 0, 5000, &stopped()).pop().unwrap();
        assert_eq!(o.state.target_power_w, Some(vshift::MIN_WATTS));
    }

    #[test]
    fn state_serializes_camel_case() {
        let mut e = started(steady(&[(60, 0.5)]), plain());
        let o = e.tick(1000, &riding());
        let j = serde_json::to_value(&o).unwrap();
        assert_eq!(j["state"]["status"], "running");
        assert_eq!(j["state"]["targetPowerW"], 100);
        assert_eq!(j["state"]["segmentIndex"], 0);
        let c: Command = serde_json::from_str(r#"{"seekBy":60.0}"#).unwrap();
        assert_eq!(c, Command::SeekBy(60.0));
        let c: Command = serde_json::from_str(r#""togglePause""#).unwrap();
        assert_eq!(c, Command::TogglePause);
    }

    fn snap(elapsed_s: f64) -> Snapshot {
        Snapshot {
            elapsed_s,
            moving_s: 100.0,
            total_s: 130.0,
            intensity_pct: 95,
            gear: 18,
            virtual_shifting: true,
        }
    }

    #[test]
    fn snapshot_round_trips_a_state() {
        let mut e = started(steady(&[(600, 0.5)]), plain());
        e.apply(Command::AdjustIntensity(-5), 0);
        e.apply(Command::ShiftUp, 0); // ERG: +1 %
        let s = run(&mut e, 0, 10_000, &riding()).pop().unwrap().state;
        let sn = Snapshot::of(&s);
        assert_eq!(sn.intensity_pct, 96);
        assert_eq!(sn.elapsed_s, 10.0);
        let j = serde_json::to_value(sn).unwrap();
        assert_eq!(j["elapsedS"], 10.0);
        assert_eq!(serde_json::from_value::<Snapshot>(j).unwrap(), sn);
    }

    #[test]
    fn restore_is_paused_at_the_snapshot() {
        let mut e = RideEngine::restore(steady(&[(600, 0.5)]), plain(), &snap(42.6), true);
        assert_eq!(e.status(), Status::Paused);
        let o = e.tick(0, &riding());
        assert_eq!(o.state.status, Status::Paused);
        assert_eq!(o.state.elapsed_s, 42.6);
        assert_eq!(o.state.moving_s, 100.0);
        assert_eq!(o.state.total_s, 130.0);
        assert_eq!(o.state.intensity_pct, 95);
        assert_eq!(o.state.gear, 18);
        assert!(o.state.virtual_shifting);
        assert_eq!(o.state.base_target_power_w, Some(95));
        assert!(o.samples.is_empty(), "second 42 was already recorded");
        // paused: no progress, but the wall clock runs
        let o = run(&mut e, 0, 5000, &Inputs::default()).pop().unwrap();
        assert_eq!((o.state.elapsed_s, o.state.moving_s), (42.6, 100.0));
        assert_eq!(o.state.total_s, 135.0);
        // resume: times go on from the snapshot; next sample is second 43
        e.apply(Command::TogglePause, 5000);
        let outs = run(&mut e, 5000, 7000, &riding());
        assert_eq!(seconds(&outs), [43, 44]);
        let s = outs.last().unwrap().state;
        assert_eq!(s.status, Status::Running);
        assert!((s.elapsed_s - 44.6).abs() < 1e-9);
        assert_eq!(s.moving_s, 102.0);
        assert_eq!(s.total_s, 137.0);
    }

    #[test]
    fn restore_without_samples_records_the_landing_second() {
        let mut e = RideEngine::restore(steady(&[(600, 0.5)]), plain(), &snap(42.6), false);
        let o = e.tick(0, &riding());
        assert_eq!(seconds(&[o]), [42]);
    }

    #[test]
    fn restored_ride_resumes_on_pedalling_with_a_soft_start() {
        let cfg = RideConfig {
            auto_start: true,
            ..Default::default()
        };
        let mut e = RideEngine::restore(steady(&[(600, 1.0)]), cfg, &snap(30.0), true);
        // not pedalling: stays paused
        let o = run(&mut e, 0, 5000, &stopped()).pop().unwrap();
        assert_eq!(o.state.status, Status::Paused);
        // pedalling slowly: auto-start rule (2 s over the threshold), soft start armed
        let outs = run(&mut e, 5000, 7500, &at(30.0, 30.0));
        let first_running = outs
            .iter()
            .position(|o| o.state.status == Status::Running)
            .unwrap();
        assert!(first_running > 0);
        assert_eq!(outs[first_running].state.guard, GuardState::SoftStart);
        assert!(outs[first_running].state.target_power_w.unwrap() < 190);
    }

    #[test]
    fn restored_ride_without_auto_start_waits_for_a_button() {
        let mut e = RideEngine::restore(steady(&[(600, 1.0)]), plain(), &snap(30.0), true);
        let o = run(&mut e, 0, 5000, &riding()).pop().unwrap();
        assert_eq!(o.state.status, Status::Paused);
        // a later manual pause is a normal pause: pedalling does not resume it
        let cfg = RideConfig {
            auto_start: true,
            ..plain()
        };
        let mut e = RideEngine::restore(steady(&[(600, 1.0)]), cfg, &snap(30.0), true);
        e.apply(Command::Resume, 0);
        e.apply(Command::Pause, 1000);
        let o = run(&mut e, 1000, 6000, &riding()).pop().unwrap();
        assert_eq!(o.state.status, Status::Paused);
    }

    #[test]
    fn restore_at_the_end_finishes_on_resume() {
        let mut e = RideEngine::restore(steady(&[(60, 0.5)]), plain(), &snap(75.0), true);
        let o = e.tick(0, &riding());
        assert_eq!(o.state.status, Status::Paused);
        assert!(o.state.workout_remaining_s < 0.1);
        e.apply(Command::Resume, 0);
        let o = e.tick(250, &riding());
        assert_eq!(o.state.status, Status::Finished);
        assert!(o.samples.is_empty());
        assert_eq!(o.state.total_s, 130.25);
    }

    #[test]
    fn restore_clamps_bad_values() {
        let bad = Snapshot {
            elapsed_s: f64::NAN,
            intensity_pct: 500,
            gear: 0,
            ..snap(0.0)
        };
        let mut e = RideEngine::restore(steady(&[(60, 0.5)]), plain(), &bad, false);
        let s = e.tick(0, &riding()).state;
        assert_eq!(s.elapsed_s, 0.0);
        assert_eq!(s.intensity_pct, INTENSITY_MAX);
        assert_eq!(s.gear, 1);
    }
}
