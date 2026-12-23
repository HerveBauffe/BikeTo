//! Workout model: metadata plus a list of blocks, flattened into a timeline of
//! segments for the ride engine.
//!
//! Power values are fractions of FTP (1.0 = 100 % FTP); durations are whole
//! seconds. Intensity helpers (TSS, IF, time in zones) are adapted from
//! steffenr/zwo-trainer (MIT, see NOTICE).

use serde::{Deserialize, Serialize};

use crate::generator::WorkoutKind;
use crate::program::Program;

/// Sport the workout is written for (`<sportType>` in ZWO).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sport {
    #[default]
    Bike,
    Run,
}

/// A structured workout.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Workout {
    pub name: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub sport: Sport,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub blocks: Vec<Block>,
}

/// One block of a workout, with the text cues shown while it plays.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Block {
    #[serde(flatten)]
    pub kind: BlockKind,
    /// Cues, with offsets relative to the start of the block (for intervals,
    /// relative to the start of the whole repeated block).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cues: Vec<Cue>,
}

/// What a block asks the rider to do.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BlockKind {
    /// Constant power.
    Steady {
        duration_s: u32,
        power: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cadence: Option<u16>,
    },
    /// Linear power ramp from `power_start` to `power_end` (warm-up,
    /// cool-down or a plain ramp; either direction).
    Ramp {
        #[serde(default)]
        role: RampRole,
        duration_s: u32,
        power_start: f64,
        power_end: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cadence: Option<u16>,
    },
    /// `repeat` × (on, off).
    Intervals {
        repeat: u32,
        on_duration_s: u32,
        off_duration_s: u32,
        on_power: f64,
        off_power: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        on_cadence: Option<u16>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        off_cadence: Option<u16>,
    },
    /// No ERG target: the rider sets the effort (virtual shifting).
    FreeRide {
        duration_s: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cadence: Option<u16>,
    },
    /// All-out effort; no ERG target.
    MaxEffort {
        duration_s: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cadence: Option<u16>,
    },
}

/// The ZWO element a ramp comes from; it changes labels, not behavior.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RampRole {
    #[default]
    Ramp,
    Warmup,
    Cooldown,
}

/// A text message shown at `offset_s` seconds into its block.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cue {
    pub offset_s: f64,
    pub message: String,
}

impl Block {
    pub fn new(kind: BlockKind) -> Self {
        Block {
            kind,
            cues: Vec::new(),
        }
    }

    pub fn steady(duration_s: u32, power: f64) -> Self {
        Self::new(BlockKind::Steady {
            duration_s,
            power,
            cadence: None,
        })
    }

    pub fn ramp(role: RampRole, duration_s: u32, power_start: f64, power_end: f64) -> Self {
        Self::new(BlockKind::Ramp {
            role,
            duration_s,
            power_start,
            power_end,
            cadence: None,
        })
    }

    pub fn intervals(
        repeat: u32,
        on_duration_s: u32,
        on_power: f64,
        off_duration_s: u32,
        off_power: f64,
    ) -> Self {
        Self::new(BlockKind::Intervals {
            repeat,
            on_duration_s,
            off_duration_s,
            on_power,
            off_power,
            on_cadence: None,
            off_cadence: None,
        })
    }

    pub fn free_ride(duration_s: u32) -> Self {
        Self::new(BlockKind::FreeRide {
            duration_s,
            cadence: None,
        })
    }

    pub fn max_effort(duration_s: u32) -> Self {
        Self::new(BlockKind::MaxEffort {
            duration_s,
            cadence: None,
        })
    }

    /// Adds a cue (builder style).
    pub fn with_cue(mut self, offset_s: f64, message: impl Into<String>) -> Self {
        self.cues.push(Cue {
            offset_s,
            message: message.into(),
        });
        self
    }

    /// Sets the block's target cadence (for intervals, the "on" cadence).
    pub fn with_cadence(mut self, rpm: u16) -> Self {
        match &mut self.kind {
            BlockKind::Steady { cadence, .. }
            | BlockKind::Ramp { cadence, .. }
            | BlockKind::FreeRide { cadence, .. }
            | BlockKind::MaxEffort { cadence, .. }
            | BlockKind::Intervals {
                on_cadence: cadence,
                ..
            } => *cadence = Some(rpm),
        }
        self
    }

    /// Total duration of the block in seconds (repeats included).
    pub fn duration_s(&self) -> u32 {
        match self.kind {
            BlockKind::Steady { duration_s, .. }
            | BlockKind::Ramp { duration_s, .. }
            | BlockKind::FreeRide { duration_s, .. }
            | BlockKind::MaxEffort { duration_s, .. } => duration_s,
            BlockKind::Intervals {
                repeat,
                on_duration_s,
                off_duration_s,
                ..
            } => repeat.saturating_mul(on_duration_s.saturating_add(off_duration_s)),
        }
    }
}

/// Kind of a flattened segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SegmentKind {
    Steady,
    Warmup,
    Cooldown,
    Ramp,
    IntervalOn,
    IntervalOff,
    FreeRide,
    MaxEffort,
}

/// Position of an interval segment within its repeated block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rep {
    /// 1-based repetition number.
    pub index: u32,
    pub count: u32,
}

/// One flattened segment of the timeline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Segment {
    /// Index of the source block in `Workout::blocks`.
    pub block: usize,
    pub kind: SegmentKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rep: Option<Rep>,
    pub start_s: u32,
    pub duration_s: u32,
    /// Power at the start of the segment; `None` = no ERG target.
    pub power_start: Option<f64>,
    /// Power at the end of the segment (equal to `power_start` unless a ramp).
    pub power_end: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cadence: Option<u16>,
}

impl Segment {
    pub fn end_s(&self) -> u32 {
        self.start_s + self.duration_s
    }

    /// Target power at `t` seconds from the start of the workout (clamped to
    /// the segment).
    pub fn power_at(&self, t: f64) -> Option<f64> {
        let (p0, p1) = (
            self.power_start?,
            self.power_end.unwrap_or(self.power_start?),
        );
        if p0 == p1 || self.duration_s == 0 {
            return Some(p0);
        }
        let f = ((t - self.start_s as f64) / self.duration_s as f64).clamp(0.0, 1.0);
        Some(p0 + (p1 - p0) * f)
    }
}

/// A workout flattened for playback: segments sorted by start time and cues at
/// absolute times. Build it once with [`Workout::timeline`] and hand it to the
/// ride engine; lookups are binary searches.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Timeline {
    segments: Vec<Segment>,
    /// (absolute time in seconds, message), sorted by time.
    cues: Vec<(f64, String)>,
    duration_s: u32,
}

impl Timeline {
    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }

    pub fn cues(&self) -> &[(f64, String)] {
        &self.cues
    }
}

/// What a display step asks of the rider. Powers are fractions of FTP.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum StepTarget {
    /// A constant target (steady blocks, interval on/off, flat warm-ups).
    Steady { power: f64 },
    /// A linear ramp (ramp, warm-up and cool-down blocks whose ends differ).
    Ramp { from: f64, to: f64 },
    /// No ERG target.
    FreeRide,
    /// All-out effort, no ERG target.
    MaxEffort,
}

/// One step of the workout as the rider reads it ("3 min @ 274 W, 1 of 6").
/// Steps map one-to-one onto the timeline's segments (same order and index, so
/// `RideState::segment_index` is also the current step); nothing is merged.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    pub start_s: u32,
    pub duration_s: u32,
    pub target: StepTarget,
    pub cadence: Option<u16>,
    /// Repeat counter, only on the "on" part of an interval block.
    pub rep: Option<Rep>,
}

impl Timeline {
    /// The segments as display steps (see [`Step`]).
    pub fn steps(&self) -> Vec<Step> {
        self.segments
            .iter()
            .map(|s| {
                let target = match (s.kind, s.power_start) {
                    (SegmentKind::MaxEffort, _) => StepTarget::MaxEffort,
                    (_, None) => StepTarget::FreeRide,
                    (_, Some(p0)) => match s.power_end {
                        Some(p1) if (p1 - p0).abs() > 1e-9 => StepTarget::Ramp { from: p0, to: p1 },
                        _ => StepTarget::Steady { power: p0 },
                    },
                };
                Step {
                    start_s: s.start_s,
                    duration_s: s.duration_s,
                    target,
                    cadence: s.cadence,
                    rep: if s.kind == SegmentKind::IntervalOn {
                        s.rep
                    } else {
                        None
                    },
                }
            })
            .collect()
    }
}

impl Workout {
    /// Flattens the blocks into segments. Repeats are expanded (each on and
    /// off is its own segment); zero-length segments are dropped.
    pub fn timeline(&self) -> Timeline {
        let mut segments = Vec::new();
        let mut cues = Vec::new();
        let mut t: u32 = 0;
        for (bi, block) in self.blocks.iter().enumerate() {
            let mut push =
                |kind, rep, d: u32, p0: Option<f64>, p1: Option<f64>, cadence, t: &mut u32| {
                    if d > 0 {
                        segments.push(Segment {
                            block: bi,
                            kind,
                            rep,
                            start_s: *t,
                            duration_s: d,
                            power_start: p0,
                            power_end: p1,
                            cadence,
                        });
                    }
                    *t = t.saturating_add(d);
                };
            let block_start = t;
            match block.kind {
                BlockKind::Steady {
                    duration_s,
                    power,
                    cadence,
                } => push(
                    SegmentKind::Steady,
                    None,
                    duration_s,
                    Some(power),
                    Some(power),
                    cadence,
                    &mut t,
                ),
                BlockKind::Ramp {
                    role,
                    duration_s,
                    power_start,
                    power_end,
                    cadence,
                } => {
                    let kind = match role {
                        RampRole::Ramp => SegmentKind::Ramp,
                        RampRole::Warmup => SegmentKind::Warmup,
                        RampRole::Cooldown => SegmentKind::Cooldown,
                    };
                    push(
                        kind,
                        None,
                        duration_s,
                        Some(power_start),
                        Some(power_end),
                        cadence,
                        &mut t,
                    )
                }
                BlockKind::Intervals {
                    repeat,
                    on_duration_s,
                    off_duration_s,
                    on_power,
                    off_power,
                    on_cadence,
                    off_cadence,
                } => {
                    for r in 0..repeat {
                        let rep = Some(Rep {
                            index: r + 1,
                            count: repeat,
                        });
                        push(
                            SegmentKind::IntervalOn,
                            rep,
                            on_duration_s,
                            Some(on_power),
                            Some(on_power),
                            on_cadence,
                            &mut t,
                        );
                        push(
                            SegmentKind::IntervalOff,
                            rep,
                            off_duration_s,
                            Some(off_power),
                            Some(off_power),
                            off_cadence,
                            &mut t,
                        );
                    }
                }
                BlockKind::FreeRide {
                    duration_s,
                    cadence,
                } => push(
                    SegmentKind::FreeRide,
                    None,
                    duration_s,
                    None,
                    None,
                    cadence,
                    &mut t,
                ),
                BlockKind::MaxEffort {
                    duration_s,
                    cadence,
                } => push(
                    SegmentKind::MaxEffort,
                    None,
                    duration_s,
                    None,
                    None,
                    cadence,
                    &mut t,
                ),
            }
            let block_end = t;
            for c in &block.cues {
                let at = block_start as f64 + c.offset_s.max(0.0);
                if at < block_end as f64 {
                    cues.push((at, c.message.clone()));
                }
            }
        }
        // Stable sort keeps the authored order for cues at the same time.
        cues.sort_by(|a, b| a.0.total_cmp(&b.0));
        Timeline {
            segments,
            cues,
            duration_s: t,
        }
    }

    /// Total duration in whole seconds.
    pub fn total_duration_s(&self) -> u32 {
        self.blocks
            .iter()
            .fold(0u32, |a, b| a.saturating_add(b.duration_s()))
    }
}

impl Program for Timeline {
    fn duration_s(&self) -> f64 {
        self.duration_s as f64
    }

    fn segment_count(&self) -> usize {
        self.segments.len()
    }

    /// Indexes past the end are clamped to `duration_s()`.
    fn segment_start_s(&self, index: usize) -> f64 {
        self.segments
            .get(index)
            .map_or(self.duration_s as f64, |s| s.start_s as f64)
    }

    fn segment_at(&self, t: f64) -> Option<usize> {
        if self.segments.is_empty() {
            return None;
        }
        // First segment whose start is after t, minus one; NaN and t < 0 give 0.
        let i = self.segments.partition_point(|s| (s.start_s as f64) <= t);
        Some(i.saturating_sub(1).min(self.segments.len() - 1))
    }

    fn power_at(&self, t: f64) -> Option<f64> {
        self.segments[self.segment_at(t)?].power_at(t)
    }

    fn cadence_at(&self, t: f64) -> Option<u16> {
        self.segments[self.segment_at(t)?].cadence
    }

    fn cues_between(&self, from: f64, to: f64) -> Vec<(f64, String)> {
        let start = self.cues.partition_point(|c| c.0 < from);
        self.cues[start..]
            .iter()
            .take_while(|c| c.0 < to)
            .cloned()
            .collect()
    }
}

/// Convenience implementation: every call flattens the workout again (O(blocks)).
/// The ride engine should play a [`Timeline`] built once with [`Workout::timeline`].
impl Program for Workout {
    fn duration_s(&self) -> f64 {
        self.total_duration_s() as f64
    }

    fn segment_count(&self) -> usize {
        self.timeline().segment_count()
    }

    fn segment_start_s(&self, index: usize) -> f64 {
        self.timeline().segment_start_s(index)
    }

    fn segment_at(&self, t: f64) -> Option<usize> {
        self.timeline().segment_at(t)
    }

    fn power_at(&self, t: f64) -> Option<f64> {
        self.timeline().power_at(t)
    }

    fn cadence_at(&self, t: f64) -> Option<u16> {
        self.timeline().cadence_at(t)
    }

    fn cues_between(&self, from: f64, to: f64) -> Vec<(f64, String)> {
        self.timeline().cues_between(from, to)
    }
}

// ---------------------------------------------------------------------------
// Intensity estimates (adapted from zwo-trainer's zwo.rs / zwo.js)
// ---------------------------------------------------------------------------

/// Power assumed for free-ride and max-effort segments in the estimates.
pub const FREE_RIDE_ASSUMED_POWER: f64 = 0.6;

pub use crate::zones::{ZONE_COUNT, ZONE_LIMITS};
use crate::zones::{add_to_bands, ZONE_LIMITS as LIMITS};

/// ∫ p⁴ dt over a linear ramp from `a` to `b` lasting `d` seconds.
fn p4_integral(a: f64, b: f64, d: f64) -> f64 {
    if (b - a).abs() < 1e-12 {
        a.powi(4) * d
    } else {
        d * (b.powi(5) - a.powi(5)) / (5.0 * (b - a))
    }
}

/// Estimated intensity factor of the planned workout: the fourth-power mean of
/// the target power (an NP-like weighting), with free rides at
/// [`FREE_RIDE_ASSUMED_POWER`]. 0 for an empty workout.
pub fn estimate_if(w: &Workout) -> f64 {
    let (mut sum, mut total) = (0.0, 0.0);
    for s in w.timeline().segments() {
        let a = s.power_start.unwrap_or(FREE_RIDE_ASSUMED_POWER);
        let b = s.power_end.unwrap_or(a);
        let d = s.duration_s as f64;
        sum += p4_integral(a, b, d);
        total += d;
    }
    if total == 0.0 {
        0.0
    } else {
        (sum / total).powf(0.25)
    }
}

/// Estimated training stress score: IF² × hours × 100 (1 h at FTP = 100).
pub fn estimate_tss(w: &Workout) -> f64 {
    let i = estimate_if(w);
    i * i * (w.total_duration_s() as f64 / 3600.0) * 100.0
}

/// Seconds spent in each of the six zones ([`crate::zones`]). Free-ride and
/// max-effort time is not counted. Ramps are split exactly at the zone limits.
pub fn zone_seconds(w: &Workout) -> [f64; ZONE_COUNT] {
    let mut out = [0.0; ZONE_COUNT];
    for s in w.timeline().segments() {
        if s.kind == SegmentKind::MaxEffort {
            continue;
        }
        let Some(a) = s.power_start else {
            continue;
        };
        let b = s.power_end.unwrap_or(a);
        add_to_bands(&mut out, &LIMITS, a, b, s.duration_s as f64);
    }
    out
}

/// The main training zone (1–6): the highest zone with real time in it, at
/// least 60 s and 8 % of the structured time. A VO2max session with 5×3 min at
/// 115 % is zone 5 even though most of it is warm-up and recovery. A workout
/// with no structured time is zone 2.
pub fn main_zone(zone_time: &[f64; ZONE_COUNT]) -> u8 {
    let work: f64 = zone_time.iter().sum();
    if work <= 0.0 {
        return 2;
    }
    let need = (work * 0.08).max(60.0);
    (1..ZONE_COUNT)
        .rev()
        .find(|&z| zone_time[z] >= need)
        .map_or(1, |z| z as u8 + 1)
}

/// Main zone of a workout, counting free-ride time as endurance (zone 2) and
/// max efforts as anaerobic (zone 6), as the library categories do.
pub fn classify(w: &Workout) -> u8 {
    let mut zt = zone_seconds(w);
    for s in w.timeline().segments() {
        if s.kind == SegmentKind::MaxEffort {
            zt[ZONE_COUNT - 1] += s.duration_s as f64;
        } else if s.power_start.is_none() {
            zt[1] += s.duration_s as f64;
        }
    }
    main_zone(&zt)
}

// ---------------------------------------------------------------------------
// Garmin form (D-46): the neutral, outdoor-ready workout
// ---------------------------------------------------------------------------

/// Highest steady power (fraction of FTP) folded into the open warm-up and cool-down of
/// the Garmin form: the top of Z2 (D-29, inclusive).
pub const OPEN_EASY_MAX: f64 = 0.75;

/// Highest cadence target kept in the Garmin form (inclusive): low-cadence force work stays,
/// faster targets are dropped, except those of spin drills ([`SPIN_CADENCE_MIN`]).
pub const GARMIN_CADENCE_MAX: u16 = 75;
/// An equal-power interval block at this cadence or faster is a spin drill, kept in the
/// Garmin form.
pub const SPIN_CADENCE_MIN: u16 = 95;

/// Where a block of the Garmin form came from.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Warmup,
    Cooldown,
    /// A spin drill (equal on/off power): easy, but a block of its own.
    Drill,
    Other,
}

/// Power rounded to 0.1 % FTP (no float noise in the Garmin form).
fn round_power(p: f64) -> f64 {
    (p * 1000.0).round() / 1000.0
}

fn mean(a: f64, b: f64) -> f64 {
    round_power((a + b) / 2.0)
}

/// A cadence target kept in the Garmin form (≤ [`GARMIN_CADENCE_MAX`]).
fn garmin_cadence(c: Option<u16>) -> Option<u16> {
    c.filter(|&c| c <= GARMIN_CADENCE_MAX)
}

/// The workout as sent to Garmin and ridden outdoors (D-46; pure, never stored):
/// - structured blocks are never merged: intervals stay intervals, whatever their power;
/// - cadence: targets ≤ [`GARMIN_CADENCE_MAX`] (force work) are kept, faster ones
///   dropped. An interval block with equal on and off power is a spin drill when its
///   cadence is ≥ [`SPIN_CADENCE_MIN`]: it stays as it is. At a cadence in between it
///   becomes one steady block of `repeat × (on + off)`, without its cues;
/// - "open-able" blocks: warm-up/cool-down ramps, free rides and plain steady blocks ≤
///   [`OPEN_EASY_MAX`] without a kept cadence. When the workout has a harder or
///   structured block (anything but open-able blocks and former drills), the open-able
///   blocks before the first other block become **one open free-ride step** (open
///   warm-up), and those after the last other block another (open cool-down);
/// - a workout without one (pure endurance) keeps its middle as steady endurance; only
///   its leading warm-up and trailing cool-down ramps (and free rides next to them)
///   become open steps;
/// - other ramps become a steady block at their mean power;
/// - cues stay on the blocks that survive (merged warm-up/cool-down blocks lose theirs);
///   zero-length blocks are dropped. Name, description and tags are kept.
///
/// Idempotent, except that a former drill next to an open step merges into it on a
/// second pass (the form is applied once, when shown, ridden or sent).
pub fn garmin_form(w: &Workout) -> Workout {
    // 1. Normalise: Garmin cadences, plain ramps and spin drills as steady blocks.
    let mut parts: Vec<(Block, Part)> = Vec::new();
    for b in &w.blocks {
        if b.duration_s() == 0 {
            continue;
        }
        let mut cues = b.cues.clone();
        let (kind, part) = match b.kind {
            BlockKind::Steady {
                duration_s,
                power,
                cadence,
            } => (
                BlockKind::Steady {
                    duration_s,
                    power,
                    cadence: garmin_cadence(cadence),
                },
                Part::Other,
            ),
            BlockKind::Ramp {
                role,
                duration_s,
                power_start,
                power_end,
                cadence,
            } => match role {
                RampRole::Ramp => (
                    BlockKind::Steady {
                        duration_s,
                        power: mean(power_start, power_end),
                        cadence: garmin_cadence(cadence),
                    },
                    Part::Other,
                ),
                RampRole::Warmup | RampRole::Cooldown => (
                    BlockKind::Ramp {
                        role,
                        duration_s,
                        power_start,
                        power_end,
                        cadence: garmin_cadence(cadence),
                    },
                    if role == RampRole::Warmup {
                        Part::Warmup
                    } else {
                        Part::Cooldown
                    },
                ),
            },
            BlockKind::Intervals {
                repeat,
                on_duration_s,
                off_duration_s,
                on_power,
                off_power,
                on_cadence,
                off_cadence,
            } => {
                let (on_c, off_c) = (garmin_cadence(on_cadence), garmin_cadence(off_cadence));
                let dropped = on_cadence.is_some() || off_cadence.is_some();
                let equal = (on_power - off_power).abs() < 1e-9;
                if equal && on_cadence.is_some_and(|c| c >= SPIN_CADENCE_MIN) {
                    (
                        BlockKind::Intervals {
                            repeat,
                            on_duration_s,
                            off_duration_s,
                            on_power,
                            off_power,
                            on_cadence,
                            off_cadence: off_c,
                        },
                        Part::Drill,
                    )
                } else if dropped && on_c.is_none() && off_c.is_none() && equal {
                    cues.clear();
                    (
                        BlockKind::Steady {
                            duration_s: repeat * (on_duration_s + off_duration_s),
                            power: round_power(on_power),
                            cadence: None,
                        },
                        Part::Drill,
                    )
                } else {
                    (
                        BlockKind::Intervals {
                            repeat,
                            on_duration_s,
                            off_duration_s,
                            on_power,
                            off_power,
                            on_cadence: on_c,
                            off_cadence: off_c,
                        },
                        Part::Other,
                    )
                }
            }
            BlockKind::FreeRide {
                duration_s,
                cadence,
            } => (
                BlockKind::FreeRide {
                    duration_s,
                    cadence: garmin_cadence(cadence),
                },
                Part::Other,
            ),
            BlockKind::MaxEffort {
                duration_s,
                cadence,
            } => (
                BlockKind::MaxEffort {
                    duration_s,
                    cadence: garmin_cadence(cadence),
                },
                Part::Other,
            ),
        };
        parts.push((Block { kind, cues }, part));
    }

    // 2. Open-able blocks; the open warm-up and cool-down.
    let free = |b: &Block| matches!(b.kind, BlockKind::FreeRide { cadence: None, .. });
    let openable = |(b, p): &(Block, Part)| match p {
        Part::Warmup | Part::Cooldown => true,
        Part::Drill => false,
        Part::Other => {
            free(b)
                || matches!(b.kind, BlockKind::Steady { power, cadence: None, .. }
                    if power <= OPEN_EASY_MAX + 1e-9)
        }
    };
    let structured = parts.iter().any(|x| x.1 != Part::Drill && !openable(x));
    let n = parts.len();
    let (lead, tail) = if structured {
        let lead = parts.iter().take_while(|x| openable(x)).count();
        let tail = parts.iter().rev().take_while(|x| openable(x)).count();
        (lead, tail)
    } else {
        let lead = parts
            .iter()
            .take_while(|(b, p)| *p == Part::Warmup || free(b))
            .count();
        let tail = parts[lead..]
            .iter()
            .rev()
            .take_while(|(b, p)| *p == Part::Cooldown || free(b))
            .count();
        (lead, tail)
    };
    let span = |r: &[(Block, Part)]| r.iter().map(|(b, _)| b.duration_s()).sum::<u32>();

    // 3. Assemble.
    let mut blocks = Vec::new();
    if lead > 0 {
        blocks.push(Block::free_ride(span(&parts[..lead])));
    }
    for (b, _) in &parts[lead..n - tail] {
        let kind = match b.kind {
            BlockKind::Ramp {
                duration_s,
                power_start,
                power_end,
                cadence,
                ..
            } => BlockKind::Steady {
                duration_s,
                power: mean(power_start, power_end),
                cadence,
            },
            ref k => k.clone(),
        };
        blocks.push(Block {
            kind,
            cues: b.cues.clone(),
        });
    }
    if tail > 0 {
        blocks.push(Block::free_ride(span(&parts[n - tail..])));
    }
    Workout {
        blocks,
        ..w.clone()
    }
}

// ---------------------------------------------------------------------------
// Indoor form (D-46)
// ---------------------------------------------------------------------------

/// What [`indoor_form`] needs besides the workout.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndoorCtx {
    /// The training profile's cadence-drills switch.
    pub drills: bool,
    /// What the workout trains, when known: a plan session's kind, a library workout's
    /// category, a generated workout's kind tag ([`WorkoutKind::from_tags`]).
    pub kind: Option<WorkoutKind>,
    /// Where the spin drills go (e.g. a hash of the session or workout id).
    pub seed: u64,
}

/// An ERG effort shorter than this (s) above [`SPRINT_MIN_POWER`] is an ERG sprint.
pub const SPRINT_MAX_S: u32 = 30;
/// Sprint power: strictly above the top of Z5 (fraction of FTP).
pub const SPRINT_MIN_POWER: f64 = 1.20;
/// Highest power of a converted sprint (fraction of FTP).
pub const ERG_SPRINT_MAX: f64 = 1.50;
/// Lowest power of a converted sprint: the bottom of Z5 (it stays a hard effort).
pub const ERG_SPRINT_MIN: f64 = 1.06;
/// Longest converted sprint (s).
pub const ERG_SPRINT_MAX_S: u32 = 60;
/// Recovery power assumed around a steady sprint without an easy neighbour.
const SPRINT_RECOVERY: f64 = 0.50;

/// Warm-up ramp start; it ends at the next block's power within
/// [`WARMUP_END`]. Recovery rides (D-49): [`RECOVERY_RAMP`].
const WARMUP_START: f64 = 0.45;
const WARMUP_END: (f64, f64) = (0.55, 0.70);
/// Cool-down ramp: from the previous block's power within [`COOLDOWN_START`] down to
/// [`WARMUP_START`] (recovery rides: [`RECOVERY_RAMP`] reversed).
const COOLDOWN_START: (f64, f64) = (0.55, 0.65);
/// (low, high) ends of a recovery ride's ramps.
const RECOVERY_RAMP: (f64, f64) = (0.50, 0.55);

fn r2(p: f64) -> f64 {
    (p * 100.0).round() / 100.0
}

fn first_power(b: &Block) -> Option<f64> {
    match b.kind {
        BlockKind::Steady { power, .. } => Some(power),
        BlockKind::Ramp { power_start, .. } => Some(power_start),
        BlockKind::Intervals { on_power, .. } => Some(on_power),
        _ => None,
    }
}

fn last_power(b: &Block) -> Option<f64> {
    match b.kind {
        BlockKind::Steady { power, .. } => Some(power),
        BlockKind::Ramp { power_end, .. } => Some(power_end),
        BlockKind::Intervals { off_power, .. } => Some(off_power),
        _ => None,
    }
}

fn has_cadence(b: &Block) -> bool {
    match b.kind {
        BlockKind::Steady { cadence, .. }
        | BlockKind::Ramp { cadence, .. }
        | BlockKind::FreeRide { cadence, .. }
        | BlockKind::MaxEffort { cadence, .. } => cadence.is_some(),
        BlockKind::Intervals { on_cadence, off_cadence, .. } => on_cadence.is_some() || off_cadence.is_some(),
    }
}

fn open_step(b: &Block) -> bool {
    matches!(b.kind, BlockKind::FreeRide { cadence: None, .. })
}

/// An easy steady block (≤ [`OPEN_EASY_MAX`], no cadence): its power.
fn easy_steady(b: Option<&Block>) -> Option<f64> {
    match b?.kind {
        BlockKind::Steady { power, cadence: None, .. } if power <= OPEN_EASY_MAX + 1e-9 => Some(power),
        _ => None,
    }
}

/// An ERG sprint of `d` s at `p` with recovery power `r`, as an ERG-friendly effort:
/// the shortest of 30, 35 … 60 s whose power keeps the same work above `r`
/// (`(p − r) × d`) at most [`ERG_SPRINT_MAX`] (60 s at that cap when none does), never
/// below [`ERG_SPRINT_MIN`]. Power rounded to 1 % FTP.
pub fn erg_sprint(d: u32, p: f64, r: f64) -> (u32, f64) {
    let work = (p - r).max(0.0) * f64::from(d);
    let (mut d2, mut p2) = (ERG_SPRINT_MAX_S, ERG_SPRINT_MAX);
    for dd in (SPRINT_MAX_S..=ERG_SPRINT_MAX_S).step_by(5) {
        let pp = r + work / f64::from(dd);
        if pp <= ERG_SPRINT_MAX + 1e-9 {
            (d2, p2) = (dd, pp);
            break;
        }
    }
    (d2, r2(p2.max(ERG_SPRINT_MIN)))
}

fn is_sprint(d: u32, p: f64) -> bool {
    d > 0 && d < SPRINT_MAX_S && p > SPRINT_MIN_POWER + 1e-9
}

/// Cue texts of a converted sprint: "15 s" → "30 s", "150 %" → "125 %".
fn sprint_cue(m: &str, d: u32, p: f64, d2: u32, p2: f64) -> String {
    use crate::generator::pct;
    m.replace(&format!("{d} s"), &format!("{d2} s"))
        .replace(&format!("{} %", pct(p)), &format!("{} %", pct(p2)))
}

fn push_note(notes: &mut Vec<String>, n: String) {
    if !notes.contains(&n) {
        notes.push(n);
    }
}

/// The workout as ridden in BikeTo, on an ERG trainer (D-46; pure, deterministic, never
/// stored). Returns the indoor workout and one short note per kind of change (empty when
/// nothing changed). Name, description and tags are kept; zero-length blocks are dropped.
///
/// 1. **ERG sprints:** a steady block or an interval "on" shorter than
///    [`SPRINT_MAX_S`] above [`SPRINT_MIN_POWER`] becomes [`erg_sprint`] of it (30–60 s,
///    same work above the recovery power, 106–150 %). The recovery power is the
///    interval's "off" power, or for a steady block an easy steady neighbour (else 50 %).
///    Intervals keep their repeats; their "off" gives back the added time while it stays
///    at least 30 s (or its length, when shorter). A steady sprint takes the added time
///    from an easy steady neighbour that keeps at least 60 s; otherwise the ride grows.
///    The block's cue texts follow ("15 s" → "30 s", "150 %" → "125 %"). Max efforts (no
///    ERG target) are left alone.
/// 2. **Warm-up and cool-down:** when the workout has anything but open steps, its
///    leading open free-ride steps (no cadence) become one ERG warm-up ramp from 45 % to
///    the next block's power within 55–70 %, and its trailing ones one cool-down ramp
///    from the previous block's power within 55–65 % down to 45 %. Recovery rides
///    (kind, or every target ≤ 57 %): 50 → 55 % and 55 → 50 % (D-49). Cues are kept.
/// 3. **Spin drills:** on one easy ride in three (recovery, endurance; by the seed) with `ctx.drills` and no
///    cadence target anywhere (force drills are kept as they are), the longest easy
///    steady block (≤ 75 %, no cadence) takes 1-min 100–110 rpm spin drills at its own
///    power (2 to 5 by the ride's length, fewer when the block is short; it keeps
///    5 min besides), at its start or its middle by `ctx.seed`.
pub fn indoor_form(w: &Workout, ctx: &IndoorCtx) -> (Workout, Vec<String>) {
    use crate::generator::{DRILL_OFF_S, DRILL_ON_S, dur_label, pct, spin_drill_reps, spin_drills};
    let mut notes = Vec::new();
    let mut blocks: Vec<Block> = w.blocks.iter().filter(|b| b.duration_s() > 0).cloned().collect();

    // 1. ERG sprints.
    let mut i = 0;
    while i < blocks.len() {
        match blocks[i].kind {
            BlockKind::Steady { duration_s: d, power: p, cadence } if is_sprint(d, p) => {
                let prev = i.checked_sub(1).and_then(|j| easy_steady(blocks.get(j)));
                let next = easy_steady(blocks.get(i + 1));
                let r = prev.or(next).unwrap_or(SPRINT_RECOVERY);
                let (d2, p2) = erg_sprint(d, p, r);
                let extra = d2 - d;
                let take = |b: &mut Block| match &mut b.kind {
                    BlockKind::Steady { duration_s, .. } if *duration_s >= extra + 60 => {
                        *duration_s -= extra;
                        true
                    }
                    _ => false,
                };
                if !(next.is_some() && take(&mut blocks[i + 1])) && prev.is_some() {
                    take(&mut blocks[i - 1]);
                }
                let b = &mut blocks[i];
                b.kind = BlockKind::Steady { duration_s: d2, power: p2, cadence };
                for c in &mut b.cues {
                    c.offset_s = c.offset_s.min(f64::from(d2));
                    c.message = sprint_cue(&c.message, d, p, d2, p2);
                }
                push_note(&mut notes, format!("{d} s at {} % → {d2} s at {} %", pct(p), pct(p2)));
            }
            BlockKind::Intervals {
                repeat,
                on_duration_s: on,
                off_duration_s: off,
                on_power,
                off_power,
                on_cadence,
                off_cadence,
            } if is_sprint(on, on_power) => {
                let (d2, p2) = erg_sprint(on, on_power, off_power);
                let off2 = off.saturating_sub(d2 - on).max(off.min(30));
                let (rep, rep2) = (f64::from(on + off), f64::from(d2 + off2));
                let b = &mut blocks[i];
                b.kind = BlockKind::Intervals {
                    repeat,
                    on_duration_s: d2,
                    off_duration_s: off2,
                    on_power: p2,
                    off_power,
                    on_cadence,
                    off_cadence,
                };
                for c in &mut b.cues {
                    let k = (c.offset_s / rep).floor();
                    let rem = c.offset_s - k * rep;
                    let within = if rem < f64::from(on) {
                        rem * f64::from(d2) / f64::from(on)
                    } else {
                        f64::from(d2) + (rem - f64::from(on)).min(f64::from(off2))
                    };
                    c.offset_s = k * rep2 + within;
                    c.message = sprint_cue(&c.message, on, on_power, d2, p2);
                }
                push_note(
                    &mut notes,
                    format!("{repeat} × {on} s at {} % → {repeat} × {d2} s at {} %", pct(on_power), pct(p2)),
                );
            }
            _ => {}
        }
        i += 1;
    }

    // 2. Open warm-up and cool-down → ERG ramps.
    let recovery = ctx.kind == Some(WorkoutKind::Recovery)
        || blocks
            .iter()
            .flat_map(|b| [first_power(b), last_power(b)])
            .flatten()
            .all(|p| p <= RECOVERY_RAMP.1 + 0.02 + 1e-9);
    if blocks.iter().any(|b| !open_step(b)) {
        let lead = blocks.iter().take_while(|b| open_step(b)).count();
        let tail = blocks.iter().rev().take_while(|b| open_step(b)).count();
        let merge = |r: &[Block]| {
            let mut cues = Vec::new();
            let mut t = 0u32;
            for b in r {
                cues.extend(b.cues.iter().map(|c| Cue { offset_s: c.offset_s + f64::from(t), message: c.message.clone() }));
                t += b.duration_s();
            }
            (t, cues)
        };
        let n = blocks.len();
        if tail > 0 {
            let (d, cues) = merge(&blocks[n - tail..]);
            let (from, to) = if recovery {
                (RECOVERY_RAMP.1, RECOVERY_RAMP.0)
            } else {
                let prev = last_power(&blocks[n - tail - 1]).unwrap_or(0.60);
                (r2(prev.clamp(COOLDOWN_START.0, COOLDOWN_START.1)), WARMUP_START)
            };
            blocks.truncate(n - tail);
            blocks.push(Block { kind: Block::ramp(RampRole::Cooldown, d, from, to).kind, cues });
            push_note(&mut notes, format!("Cool-down: ERG ramp {} → {} %", pct(from), pct(to)));
        }
        if lead > 0 {
            let (d, cues) = merge(&blocks[..lead]);
            let (from, to) = if recovery {
                RECOVERY_RAMP
            } else {
                let next = first_power(&blocks[lead]).unwrap_or(0.65);
                (WARMUP_START, r2(next.clamp(WARMUP_END.0, WARMUP_END.1)))
            };
            blocks.splice(..lead, [Block { kind: Block::ramp(RampRole::Warmup, d, from, to).kind, cues }]);
            notes.insert(0, format!("Warm-up: ERG ramp {} → {} %", pct(from), pct(to)));
        }
    }

    // 3. Spin drills on easy rides.
    let easy = matches!(ctx.kind, Some(WorkoutKind::Recovery | WorkoutKind::Endurance));
    if ctx.drills && easy && (ctx.seed / 2).is_multiple_of(3) && !blocks.iter().any(has_cadence) {
        let total_min = blocks.iter().map(Block::duration_s).sum::<u32>() / 60;
        let best = blocks
            .iter()
            .enumerate()
            .filter_map(|(i, b)| easy_steady(Some(b)).map(|p| (i, b.duration_s(), p)))
            .fold(None::<(usize, u32, f64)>, |acc, x| match acc {
                Some(a) if a.1 >= x.1 => Some(a),
                _ => Some(x),
            });
        if let Some((i, d, p)) = best {
            let rep_s = DRILL_ON_S + DRILL_OFF_S;
            let mut reps = spin_drill_reps(total_min);
            while reps > 0 && reps * rep_s + 300 > d {
                reps -= 1;
            }
            if reps > 0 {
                let drill_s = reps * rep_s;
                let pre = if ctx.seed.is_multiple_of(2) { 0 } else { (d - drill_s) / 2 / 60 * 60 };
                let post = d - drill_s - pre;
                let old = blocks.remove(i);
                // the block's cues follow their time: before, during or after the drills
                let cues_in = |a: u32, b: u32| -> Vec<Cue> {
                    old.cues
                        .iter()
                        .filter(|c| c.offset_s >= f64::from(a) && c.offset_s < f64::from(b))
                        .map(|c| Cue { offset_s: c.offset_s - f64::from(a), message: c.message.clone() })
                        .collect()
                };
                let mut new = Vec::new();
                if pre > 0 {
                    new.push(Block { cues: cues_in(0, pre), ..Block::steady(pre, p) });
                }
                let mut drills = spin_drills(reps, p);
                drills.cues.splice(0..0, cues_in(pre, pre + drill_s));
                new.push(drills);
                new.push(Block { cues: cues_in(pre + drill_s, u32::MAX), ..Block::steady(post, p) });
                blocks.splice(i..i, new);
                push_note(&mut notes, format!("Spin drills added: {reps} × {} at 100–110 rpm", dur_label(DRILL_ON_S)));
            }
        }
    }

    (Workout { blocks, ..w.clone() }, notes)
}

// ---------------------------------------------------------------------------
// Main-set summary (library glance, D-49)
// ---------------------------------------------------------------------------

/// A warm-up/cool-down ramp or an open free-ride step.
fn edge(b: &Block) -> bool {
    open_step(b) || matches!(b.kind, BlockKind::Ramp { role: RampRole::Warmup | RampRole::Cooldown, .. })
}

/// One line for the main set, e.g. "4 × 8 min @ 105 %", "2 × 6 × 30 s @ 120 %",
/// "60 min @ 65 %", "Free ride · 60 min". The core is the workout without its leading and
/// trailing warm-ups/cool-downs and open steps (all of it when nothing else is left).
/// Its efforts are grouped by shape (steady: power; intervals: "on" length and power;
/// ramps: ends; max efforts: length); the group with the most stress (Σ time × power⁴,
/// max efforts at 150 %) is the main set. Spin drills (equal on/off power) count as
/// steady riding at their power.
pub fn main_set_summary(w: &Workout) -> String {
    main_set(w).0
}

/// [`main_set_summary`] and the main set's target power (fraction of FTP; start and end,
/// equal unless it is a ramp), `None` for free rides and max efforts (watts for the
/// session sheet, D-49).
pub fn main_set(w: &Workout) -> (String, Option<(f64, f64)>) {
    use crate::generator::dur_label;
    let blocks: Vec<&Block> = w.blocks.iter().filter(|b| b.duration_s() > 0).collect();
    if blocks.is_empty() {
        return (String::new(), None);
    }
    let lead = blocks.iter().take_while(|b| edge(b)).count();
    let tail = blocks[lead..].iter().rev().take_while(|b| edge(b)).count();
    let core: &[&Block] = if lead + tail < blocks.len() { &blocks[lead..blocks.len() - tail] } else { &blocks };
    if core.iter().all(|b| matches!(b.kind, BlockKind::FreeRide { .. })) {
        let d: u32 = blocks.iter().map(|b| b.duration_s()).sum();
        return (format!("Free ride · {}", dur_label(d)), None);
    }
    #[derive(PartialEq, Clone, Copy)]
    enum Shape {
        Steady(i64),
        Intervals(u32, i64),
        Ramp(i64, i64),
        Max(u32),
    }
    let key = |p: f64| (p * 100.0).round() as i64;
    // (shape, sets, reps, durations of each set, stress)
    let mut groups: Vec<(Shape, u32, u32, Vec<u32>, f64)> = Vec::new();
    for b in core {
        let (shape, reps, d, stress) = match b.kind {
            BlockKind::Steady { duration_s, power, .. } => (Shape::Steady(key(power)), 1, duration_s, f64::from(duration_s) * power.powi(4)),
            BlockKind::Intervals { repeat, on_duration_s, off_duration_s, on_power, off_power, .. }
                if (on_power - off_power).abs() < 1e-9 =>
            {
                let d = repeat * (on_duration_s + off_duration_s);
                (Shape::Steady(key(on_power)), 1, d, f64::from(d) * on_power.powi(4))
            }
            BlockKind::Intervals { repeat, on_duration_s, on_power, .. } => (
                Shape::Intervals(on_duration_s, key(on_power)),
                repeat,
                on_duration_s,
                f64::from(repeat * on_duration_s) * on_power.powi(4),
            ),
            BlockKind::Ramp { duration_s, power_start, power_end, .. } => (
                Shape::Ramp(key(power_start), key(power_end)),
                1,
                duration_s,
                f64::from(duration_s) * ((power_start + power_end) / 2.0).powi(4),
            ),
            BlockKind::MaxEffort { duration_s, .. } => (Shape::Max(duration_s), 1, duration_s, f64::from(duration_s) * 1.5f64.powi(4)),
            BlockKind::FreeRide { .. } => continue,
        };
        match groups.iter_mut().find(|g| g.0 == shape) {
            Some(g) => {
                g.1 += 1;
                g.2 += reps;
                g.3.push(d);
                g.4 += stress;
            }
            None => groups.push((shape, 1, reps, vec![d], stress)),
        }
    }
    let Some((shape, sets, reps, durs, _)) = groups.into_iter().fold(None, |best: Option<(Shape, u32, u32, Vec<u32>, f64)>, g| match best {
        Some(b) if b.4 >= g.4 => Some(b),
        _ => Some(g),
    }) else {
        return (String::new(), None);
    };
    let p = |k: i64| format!("{k} %");
    let f = |k: i64| k as f64 / 100.0;
    let power = match shape {
        Shape::Steady(k) | Shape::Intervals(_, k) => Some((f(k), f(k))),
        Shape::Ramp(a, b) => Some((f(a), f(b))),
        Shape::Max(_) => None,
    };
    let text = match shape {
        Shape::Steady(k) => {
            if sets > 1 && durs.iter().all(|d| *d == durs[0]) {
                format!("{sets} × {} @ {}", dur_label(durs[0]), p(k))
            } else {
                format!("{} @ {}", dur_label(durs.iter().sum()), p(k))
            }
        }
        Shape::Intervals(on, k) => {
            let per_set = reps / sets;
            if sets > 1 && per_set * sets == reps && per_set > 1 {
                format!("{sets} × {per_set} × {} @ {}", dur_label(on), p(k))
            } else {
                format!("{reps} × {} @ {}", dur_label(on), p(k))
            }
        }
        Shape::Ramp(a, b) => format!("Ramp {} → {} % · {}", a, b, dur_label(durs.iter().sum())),
        Shape::Max(d) if sets > 1 => format!("{sets} × {} all-out", dur_label(d)),
        Shape::Max(d) => format!("{} all-out", dur_label(d)),
    };
    (text, power)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wk(blocks: Vec<Block>) -> Workout {
        Workout {
            name: "t".into(),
            blocks,
            ..Default::default()
        }
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn empty_workout() {
        let w = wk(vec![]);
        let tl = w.timeline();
        assert_eq!(tl.segment_count(), 0);
        assert_eq!(tl.duration_s(), 0.0);
        assert_eq!(tl.segment_at(0.0), None);
        assert_eq!(tl.power_at(0.0), None);
        assert_eq!(tl.cadence_at(0.0), None);
        assert_eq!(tl.segment_start_s(0), 0.0);
        assert!(tl.cues_between(0.0, 100.0).is_empty());
        assert_eq!(estimate_tss(&w), 0.0);
        assert_eq!(classify(&w), 2);
    }

    #[test]
    fn steady_block() {
        let w = wk(vec![Block::steady(60, 0.8).with_cadence(95)]);
        assert_eq!(w.duration_s(), 60.0);
        assert_eq!(w.segment_count(), 1);
        assert_eq!(w.power_at(0.0), Some(0.8));
        assert_eq!(w.power_at(59.9), Some(0.8));
        assert_eq!(w.cadence_at(30.0), Some(95));
        assert_eq!(w.timeline().segments()[0].kind, SegmentKind::Steady);
    }

    #[test]
    fn ramp_is_linear() {
        let w = wk(vec![Block::ramp(RampRole::Warmup, 100, 0.5, 0.7)]);
        for (t, power) in [
            (0.0, 0.5),
            (25.0, 0.55),
            (50.0, 0.6),
            // Past the end: clamped to the last segment, end power.
            (100.0, 0.7),
            (1e6, 0.7),
            // Before the start: start power.
            (-5.0, 0.5),
        ] {
            assert!(close(w.power_at(t).unwrap(), power), "{t}");
        }
        assert_eq!(w.timeline().segments()[0].kind, SegmentKind::Warmup);

        let cd = wk(vec![Block::ramp(RampRole::Cooldown, 60, 0.75, 0.45)]);
        assert!(close(cd.power_at(30.0).unwrap(), 0.6));
        assert_eq!(cd.timeline().segments()[0].kind, SegmentKind::Cooldown);
    }

    #[test]
    fn steps_follow_segments() {
        let w = wk(vec![
            Block::ramp(RampRole::Warmup, 300, 0.5, 0.75),
            Block::ramp(RampRole::Cooldown, 60, 0.6, 0.6),
            Block::intervals(2, 180, 1.1, 60, 0.5).with_cadence(95),
            Block::new(BlockKind::FreeRide {
                duration_s: 120,
                cadence: None,
            }),
            Block::new(BlockKind::MaxEffort {
                duration_s: 30,
                cadence: None,
            }),
        ]);
        let tl = w.timeline();
        let steps = tl.steps();
        assert_eq!(steps.len(), tl.segment_count());
        for (st, sg) in steps.iter().zip(tl.segments()) {
            assert_eq!((st.start_s, st.duration_s), (sg.start_s, sg.duration_s));
        }
        assert_eq!(
            steps[0].target,
            StepTarget::Ramp {
                from: 0.5,
                to: 0.75
            }
        );
        assert_eq!(steps[1].target, StepTarget::Steady { power: 0.6 });
        assert_eq!(steps[2].target, StepTarget::Steady { power: 1.1 });
        assert_eq!(steps[2].rep, Some(Rep { index: 1, count: 2 }));
        assert_eq!(steps[2].cadence, Some(95));
        // the counter is on the "on" part only
        assert_eq!(steps[3].target, StepTarget::Steady { power: 0.5 });
        assert_eq!(steps[3].rep, None);
        assert_eq!(steps[4].rep, Some(Rep { index: 2, count: 2 }));
        assert_eq!(steps[6].target, StepTarget::FreeRide);
        assert_eq!(steps[7].target, StepTarget::MaxEffort);
        assert_eq!(steps[1].rep, None);

        let j = serde_json::to_value(&steps[0]).unwrap();
        assert_eq!(j["startS"], 0);
        assert_eq!(
            j["target"],
            serde_json::json!({ "kind": "ramp", "from": 0.5, "to": 0.75 })
        );
        let j = serde_json::to_value(&steps[2]).unwrap();
        assert_eq!(j["rep"], serde_json::json!({ "index": 1, "count": 2 }));
        let j = serde_json::to_value(&steps[6]).unwrap();
        assert_eq!(j["target"], serde_json::json!({ "kind": "freeRide" }));
    }

    #[test]
    fn intervals_are_flattened() {
        let mut b = Block::intervals(3, 30, 1.2, 15, 0.5).with_cadence(100);
        if let BlockKind::Intervals { off_cadence, .. } = &mut b.kind {
            *off_cadence = Some(80);
        }
        let w = wk(vec![Block::steady(60, 0.6), b, Block::steady(60, 0.6)]);
        let tl = w.timeline();
        assert_eq!(tl.segment_count(), 1 + 6 + 1);
        assert_eq!(tl.duration_s(), 60.0 + 3.0 * 45.0 + 60.0);
        let segs = tl.segments();
        for r in 0..3u32 {
            let on = &segs[1 + 2 * r as usize];
            let off = &segs[2 + 2 * r as usize];
            assert_eq!(on.kind, SegmentKind::IntervalOn);
            assert_eq!(off.kind, SegmentKind::IntervalOff);
            assert_eq!(
                on.rep,
                Some(Rep {
                    index: r + 1,
                    count: 3
                })
            );
            assert_eq!(on.start_s, 60 + 45 * r);
            assert_eq!(off.start_s, 90 + 45 * r);
            assert_eq!(on.block, 1);
            assert_eq!((on.cadence, off.cadence), (Some(100), Some(80)));
        }
        assert_eq!(tl.segment_start_s(8), tl.duration_s());
        // Boundaries: a segment owns its start instant.
        assert_eq!(tl.power_at(59.999), Some(0.6));
        assert_eq!(tl.power_at(60.0), Some(1.2));
        assert_eq!(tl.power_at(90.0), Some(0.5));
        assert_eq!(tl.power_at(105.0), Some(1.2));
        assert_eq!(tl.cadence_at(91.0), Some(80));
        assert_eq!(tl.segment_at(195.0), Some(7));
    }

    #[test]
    fn zero_length_parts_are_dropped() {
        let w = wk(vec![
            Block::intervals(2, 30, 1.0, 0, 0.5),
            Block::steady(0, 0.9),
            Block::steady(10, 0.4),
        ]);
        let tl = w.timeline();
        assert_eq!(tl.segment_count(), 3);
        assert!(
            tl.segments()
                .iter()
                .all(|s| s.kind != SegmentKind::IntervalOff)
        );
        assert_eq!(tl.power_at(60.0), Some(0.4));
    }

    #[test]
    fn segment_at_clamps() {
        let w = wk(vec![Block::steady(10, 0.5), Block::steady(10, 0.6)]);
        let tl = w.timeline();
        for (t, segment) in [
            (-1.0, 0),
            (0.0, 0),
            (9.99, 0),
            (10.0, 1),
            (20.0, 1),
            (1e9, 1),
            (f64::NAN, 0),
        ] {
            assert_eq!(tl.segment_at(t), Some(segment), "{t}");
        }
        let starts = [0, 1, 2, 99].map(|i| tl.segment_start_s(i));
        assert_eq!(starts, [0.0, 10.0, 20.0, 20.0]);
    }

    #[test]
    fn free_ride_and_max_effort_have_no_target() {
        let w = wk(vec![
            Block::free_ride(60).with_cadence(85),
            Block::max_effort(20),
            Block::steady(10, 0.5),
        ]);
        assert_eq!(w.power_at(30.0), None);
        assert_eq!(w.cadence_at(30.0), Some(85));
        assert_eq!(w.power_at(70.0), None);
        assert_eq!(w.cadence_at(70.0), None);
        assert_eq!(w.power_at(80.0), Some(0.5));
        let kinds: Vec<_> = w.timeline().segments().iter().map(|s| s.kind).collect();
        assert_eq!(
            kinds,
            vec![
                SegmentKind::FreeRide,
                SegmentKind::MaxEffort,
                SegmentKind::Steady
            ]
        );
    }

    #[test]
    fn cues_are_absolute_and_half_open() {
        let w = wk(vec![
            Block::steady(60, 0.5)
                .with_cue(0.0, "start")
                .with_cue(30.0, "half"),
            Block::intervals(2, 20, 1.1, 10, 0.5)
                .with_cue(0.0, "go")
                .with_cue(30.0, "again")
                .with_cue(500.0, "lost"),
            Block::free_ride(30).with_cue(29.5, "end"),
        ]);
        let tl = w.timeline();
        assert_eq!(
            tl.cues(),
            &[
                (0.0, "start".to_string()),
                (30.0, "half".to_string()),
                (60.0, "go".to_string()),
                (90.0, "again".to_string()),
                (149.5, "end".to_string()),
            ]
        );
        assert_eq!(tl.cues_between(0.0, 30.0), vec![(0.0, "start".to_string())]);
        assert_eq!(tl.cues_between(30.0, 30.0), vec![]);
        assert_eq!(tl.cues_between(30.0, 60.000_001).len(), 2);
        assert_eq!(
            tl.cues_between(61.0, 149.5),
            vec![(90.0, "again".to_string())]
        );
        assert_eq!(
            w.cues_between(149.0, 200.0),
            vec![(149.5, "end".to_string())]
        );
    }

    #[test]
    fn tss_of_known_workouts() {
        for (blocks, tss) in [
            // One hour at FTP is 100 TSS by definition, split into blocks or not.
            (vec![Block::steady(3600, 1.0)], 100.0),
            (vec![Block::steady(1800, 1.0), Block::intervals(3, 300, 1.0, 300, 1.0)], 100.0),
            // One hour at 75 %: 56.25.
            (vec![Block::steady(3600, 0.75)], 56.25),
            // Free ride counts at 60 %.
            (vec![Block::free_ride(3600)], 36.0),
        ] {
            assert!(close(estimate_tss(&wk(blocks)), tss), "{tss}");
        }
        assert!(close(estimate_if(&wk(vec![Block::steady(3600, 1.0)])), 1.0));
        // Ramp 0→1 over an hour: mean p⁴ = 1/5.
        let r = wk(vec![Block::ramp(RampRole::Ramp, 3600, 0.0, 1.0)]);
        assert!(close(estimate_if(&r), 0.2f64.powf(0.25)));
    }

    #[test]
    fn zones_and_main_zone() {
        // 10' warm-up 50→70 %, 5×3' @ 115 % / 3' @ 50 %, 10' cool-down 60→45 %.
        let w = wk(vec![
            Block::ramp(RampRole::Warmup, 600, 0.5, 0.7),
            Block::intervals(5, 180, 1.15, 180, 0.5),
            Block::ramp(RampRole::Cooldown, 600, 0.6, 0.45),
        ]);
        let z = zone_seconds(&w);
        assert!(close(z[4], 900.0));
        assert!(close(
            z[0],
            600.0 * 0.05 / 0.2 + 900.0 + 600.0 * 0.10 / 0.15
        ));
        assert!(close(z.iter().sum::<f64>(), 600.0 + 1800.0 + 600.0));
        assert_eq!(main_zone(&z), 5);
        assert_eq!(classify(&w), 5);
        // A steady block exactly on a limit belongs to the lower zone.
        assert!(close(
            zone_seconds(&wk(vec![Block::steady(60, 0.75)]))[1],
            60.0
        ));
    }

    #[test]
    fn classify_by_main_zone() {
        let easy = Block::steady(600, 0.6);
        for (blocks, zone) in [
            (vec![Block::steady(1800, 0.5)], 1),
            (vec![Block::steady(3600, 0.65)], 2),
            (vec![Block::ramp(RampRole::Ramp, 300, 0.4, 0.5), Block::free_ride(3600)], 2),
            (vec![easy.clone(), Block::steady(1800, 0.85)], 3),
            (vec![easy.clone(), Block::steady(2400, 0.95)], 4),
            (vec![easy.clone(), Block::intervals(6, 60, 1.5, 240, 0.5)], 6),
            (vec![easy, Block::max_effort(300)], 6),
        ] {
            let w = wk(blocks);
            assert_eq!(classify(&w), zone, "{:?}", w.blocks);
        }
    }

    #[test]
    fn json_round_trip() {
        let w = Workout {
            name: "Sweet spot".into(),
            author: "me".into(),
            description: "desc".into(),
            sport: Sport::Bike,
            tags: vec!["sst".into()],
            blocks: vec![
                Block::ramp(RampRole::Warmup, 600, 0.5, 0.75).with_cue(10.0, "hi"),
                Block::intervals(3, 600, 0.9, 300, 0.55).with_cadence(90),
                Block::free_ride(300),
                Block::max_effort(30),
                Block::steady(120, 0.6),
            ],
        };
        let json = serde_json::to_string(&w).unwrap();
        assert!(json.contains(r#""type":"intervals""#));
        let back: Workout = serde_json::from_str(&json).unwrap();
        assert_eq!(back, w);
        // Integer power and missing optional fields are accepted.
        let min: Workout = serde_json::from_str(
            r#"{"name":"x","blocks":[{"type":"steady","duration_s":60,"power":1}]}"#,
        )
        .unwrap();
        assert_eq!(min.blocks, vec![Block::steady(60, 1.0)]);
    }

    // ---- Garmin form (D-46) ----

    fn free(d: u32) -> Block {
        Block::free_ride(d)
    }

    /// Checks the Garmin form of `blocks`. Whatever the workout, it keeps the name and
    /// the duration, and changes nothing more when applied twice.
    #[track_caller]
    fn assert_garmin(blocks: Vec<Block>, expected: Vec<Block>) {
        let w = wk(blocks);
        let o = garmin_form(&w);
        assert_eq!(o.blocks, expected);
        assert_eq!(o.total_duration_s(), w.total_duration_s());
        assert_eq!(o.name, w.name);
        assert_eq!(garmin_form(&o), o);
    }

    #[test]
    fn garmin_form_opens_warmup_and_cooldown_around_the_main_set() {
        let iv = Block::intervals(3, 480, 0.95, 240, 0.55).with_cue(0.0, "go");
        assert_garmin(
            vec![
                Block::ramp(RampRole::Warmup, 600, 0.45, 0.70).with_cadence(90),
                Block::steady(300, 0.65).with_cue(10.0, "settle in"),
                Block::steady(60, 0.75),
                Block::intervals(3, 480, 0.95, 240, 0.55).with_cadence(85).with_cue(0.0, "go"),
                Block::steady(300, 0.60),
                Block::ramp(RampRole::Cooldown, 600, 0.65, 0.40),
            ],
            vec![free(960), iv, free(900)],
        );
    }

    #[test]
    fn garmin_form_keeps_the_middle_and_flattens_ramps() {
        assert_garmin(
            vec![
                Block::ramp(RampRole::Warmup, 600, 0.5, 0.8),
                Block::steady(300, 0.9),
                Block::steady(120, 0.6).with_cue(5.0, "easy"),
                Block::ramp(RampRole::Ramp, 300, 0.8, 1.2).with_cue(0.0, "build"),
                Block::max_effort(20).with_cadence(110),
                Block::steady(600, 0.8),
                Block::ramp(RampRole::Cooldown, 300, 0.7, 0.4),
            ],
            vec![
                free(600),
                Block::steady(300, 0.9),
                Block::steady(120, 0.6).with_cue(5.0, "easy"),
                Block::steady(300, 1.0).with_cue(0.0, "build"),
                Block::max_effort(20),
                Block::steady(600, 0.8),
                free(300),
            ],
        );
    }

    #[test]
    fn garmin_form_easy_limit_is_inclusive_and_free_rides_merge() {
        assert_garmin(
            vec![
                free(120),
                Block::steady(300, 0.75),
                Block::steady(300, 0.76),
                free(60),
                Block::steady(200, 0.5),
            ],
            vec![free(420), Block::steady(300, 0.76), free(260)],
        );
    }

    #[test]
    fn garmin_form_pure_endurance_keeps_its_steady_middle() {
        assert_garmin(
            vec![
                Block::ramp(RampRole::Warmup, 600, 0.45, 0.65),
                Block::steady(1800, 0.68),
                // a spin drill: equal on and off power
                Block::intervals(4, 60, 0.68, 120, 0.68).with_cadence(105).with_cue(0.0, "spin"),
                Block::ramp(RampRole::Ramp, 600, 0.6, 0.7),
                Block::steady(1200, 0.70).with_cadence(95).with_cue(0.0, "smooth"),
                Block::ramp(RampRole::Cooldown, 300, 0.6, 0.4),
            ],
            vec![
                free(600),
                Block::steady(1800, 0.68),
                Block::intervals(4, 60, 0.68, 120, 0.68).with_cadence(105).with_cue(0.0, "spin"),
                Block::steady(600, 0.65),
                Block::steady(1200, 0.70).with_cue(0.0, "smooth"),
                free(300),
            ],
        );
    }

    /// Regression: "Endurance · 4×10 min upper Z2" with spin drills (the 4×10 min stays
    /// intervals, it never becomes one block of 1 h).
    #[test]
    fn garmin_form_keeps_upper_z2_intervals_and_the_spin_drill() {
        assert_garmin(
            vec![
                Block::ramp(RampRole::Warmup, 960, 0.45, 0.62).with_cue(0.0, "Warm-up"),
                Block::intervals(5, 60, 0.58, 120, 0.58)
                    .with_cadence(105)
                    .with_cue(0.0, "Cadence drill 1/5"),
                Block::intervals(4, 600, 0.71, 300, 0.61).with_cue(0.0, "Interval 1/4"),
                Block::steady(1140, 0.58),
                Block::ramp(RampRole::Cooldown, 600, 0.57, 0.40),
            ],
            vec![
                free(960),
                Block::intervals(5, 60, 0.58, 120, 0.58)
                    .with_cadence(105)
                    .with_cue(0.0, "Cadence drill 1/5"),
                Block::intervals(4, 600, 0.71, 300, 0.61).with_cue(0.0, "Interval 1/4"),
                free(1740),
            ],
        );
    }

    #[test]
    fn garmin_form_keeps_force_cadence_and_easy_intervals() {
        assert_garmin(
            vec![
                Block::ramp(RampRole::Warmup, 600, 0.45, 0.65),
                Block::steady(600, 0.62),
                Block::intervals(3, 300, 0.72, 180, 0.62).with_cadence(65),
                Block::steady(600, 0.62).with_cadence(80),
                // easy but unequal: stays intervals, cadence dropped
                Block::intervals(4, 60, 0.70, 120, 0.64).with_cadence(105),
                Block::steady(300, 0.70).with_cadence(75),
                Block::steady(300, 0.60),
                Block::ramp(RampRole::Cooldown, 300, 0.6, 0.4).with_cadence(60),
            ],
            vec![
                free(1200),
                Block::intervals(3, 300, 0.72, 180, 0.62).with_cadence(65),
                Block::steady(600, 0.62),
                Block::intervals(4, 60, 0.70, 120, 0.64),
                Block::steady(300, 0.70).with_cadence(75),
                free(600),
            ],
        );
    }

    #[test]
    fn garmin_form_pure_endurance_without_ramps_is_unchanged_but_cadence() {
        assert_garmin(
            vec![Block::steady(3600, 0.65).with_cadence(90)],
            vec![Block::steady(3600, 0.65)],
        );
        assert_garmin(vec![], vec![]);
        assert_garmin(vec![free(600), free(300)], vec![free(900)]);
    }

    #[test]
    fn garmin_form_hard_intervals_lose_cadence_and_zero_blocks_go() {
        assert_garmin(
            vec![
                Block::steady(0, 0.5),
                Block::intervals(5, 30, 1.5, 30, 0.5).with_cadence(110),
                Block::intervals(0, 30, 1.5, 30, 0.5),
            ],
            vec![Block::intervals(5, 30, 1.5, 30, 0.5)],
        );
    }

    // ---- indoor form (D-46) ----

    fn ctx(kind: Option<WorkoutKind>, drills: bool, seed: u64) -> IndoorCtx {
        IndoorCtx { drills, kind, seed }
    }

    #[test]
    fn indoor_form_ramps_the_open_warmup_and_cooldown() {
        let w = wk(vec![
            free(600).with_cue(0.0, "Warm-up"),
            free(120),
            Block::intervals(3, 480, 0.95, 240, 0.55).with_cue(0.0, "go"),
            free(600).with_cue(0.0, "Cool-down"),
        ]);
        let (o, notes) = indoor_form(&w, &ctx(Some(WorkoutKind::Threshold), true, 0));
        assert_eq!(
            o.blocks,
            vec![
                Block::ramp(RampRole::Warmup, 720, 0.45, 0.70).with_cue(0.0, "Warm-up"),
                Block::intervals(3, 480, 0.95, 240, 0.55).with_cue(0.0, "go"),
                Block::ramp(RampRole::Cooldown, 600, 0.55, 0.45).with_cue(0.0, "Cool-down"),
            ]
        );
        assert_eq!(notes, vec!["Warm-up: ERG ramp 45 → 70 %", "Cool-down: ERG ramp 55 → 45 %"]);
        assert_eq!(o.total_duration_s(), w.total_duration_s());
        // A pure free ride, and a workout without open steps, stay as they are.
        let f = wk(vec![free(3600)]);
        assert_eq!(indoor_form(&f, &IndoorCtx::default()), (f.clone(), vec![]));
        let plain = wk(vec![Block::ramp(RampRole::Warmup, 600, 0.5, 0.7), Block::steady(1200, 0.9)]);
        assert_eq!(indoor_form(&plain, &IndoorCtx::default()), (plain.clone(), vec![]));
    }

    #[test]
    fn indoor_form_recovery_ramps_stay_in_the_band() {
        let w = wk(vec![free(600), Block::steady(1800, 0.53), free(300)]);
        let (o, _) = indoor_form(&w, &ctx(None, false, 0));
        assert_eq!(o.blocks[0], Block::ramp(RampRole::Warmup, 600, 0.50, 0.55));
        assert_eq!(o.blocks[2], Block::ramp(RampRole::Cooldown, 300, 0.55, 0.50));
        // An endurance ride ramps up to its own power.
        let e = wk(vec![free(600), Block::steady(1800, 0.62), free(300)]);
        let (o, _) = indoor_form(&e, &ctx(Some(WorkoutKind::Endurance), false, 0));
        assert_eq!(o.blocks[0], Block::ramp(RampRole::Warmup, 600, 0.45, 0.62));
        assert_eq!(o.blocks[2], Block::ramp(RampRole::Cooldown, 300, 0.62, 0.45));
    }

    #[test]
    fn indoor_form_adds_spin_drills_to_easy_rides() {
        let w = wk(vec![free(600), Block::steady(3600, 0.65).with_cue(0.0, "steady"), free(600)]);
        let (o, notes) = indoor_form(&w, &ctx(Some(WorkoutKind::Endurance), true, 0));
        assert_eq!(o.total_duration_s(), w.total_duration_s());
        let drills = crate::generator::spin_drills(4, 0.65);
        assert_eq!(o.blocks[1].kind, drills.kind);
        assert_eq!(o.blocks[1].cues[0].message, "steady");
        assert_eq!(o.blocks[2], Block::steady(3600 - 720, 0.65));
        assert!(notes.contains(&"Spin drills added: 4 × 1 min at 100–110 rpm".to_string()), "{notes:?}");
        // Seed odd: in the middle of the block.
        let (o, _) = indoor_form(&w, &ctx(Some(WorkoutKind::Endurance), true, 1));
        assert_eq!(o.blocks[1], Block::steady(1440, 0.65).with_cue(0.0, "steady"));
        assert_eq!(o.blocks[2].kind, drills.kind);
        // Drills off, a hard kind, an unknown kind, another seed or force drills present: none.
        assert_eq!(indoor_form(&w, &ctx(Some(WorkoutKind::Endurance), true, 2)).0.blocks.len(), 3);
        for c in [
            ctx(Some(WorkoutKind::Endurance), false, 0),
            ctx(Some(WorkoutKind::Tempo), true, 0),
            ctx(None, true, 0),
        ] {
            assert_eq!(indoor_form(&w, &c).0.blocks.len(), 3);
        }
        let force = wk(vec![
            free(600),
            Block::intervals(3, 300, 0.72, 180, 0.65).with_cadence(60),
            Block::steady(2400, 0.65),
            free(600),
        ]);
        let (o, notes) = indoor_form(&force, &ctx(Some(WorkoutKind::Endurance), true, 0));
        assert_eq!(o.blocks[1], force.blocks[1]);
        assert_eq!(o.blocks.len(), 4);
        assert!(!notes.iter().any(|n| n.starts_with("Spin")));
        // A short ride: fewer drills, the block keeps 5 min.
        let short = wk(vec![free(300), Block::steady(900, 0.55), free(300)]);
        let (o, _) = indoor_form(&short, &ctx(Some(WorkoutKind::Recovery), true, 0));
        assert!(matches!(o.blocks[1].kind, BlockKind::Intervals { repeat: 2, .. }));
    }

    #[test]
    fn erg_sprints_keep_the_work_above_recovery() {
        // 15 s at 200 % over 50 %: 22.5 → 30 s at 125 %.
        assert_eq!(erg_sprint(15, 2.0, 0.5), (30, 1.25));
        // 20 s at 250 %: 40 → 30 s would be 183 %, 40 s is 150 %.
        assert_eq!(erg_sprint(20, 2.5, 0.5), (40, 1.5));
        // Too much work: 60 s at the cap.
        assert_eq!(erg_sprint(25, 4.0, 0.5), (60, 1.5));
        // Never below Z5.
        assert_eq!(erg_sprint(10, 1.3, 0.5), (30, 1.06));
    }

    #[test]
    fn indoor_form_turns_short_sprints_into_erg_efforts() {
        let w = wk(vec![
            Block::steady(600, 0.6),
            Block::intervals(6, 15, 2.0, 45, 0.5).with_cue(0.0, "Set 1/1 — 6×15 s at 200 %").with_cue(60.0, "rep 2"),
            Block::steady(300, 0.6),
            Block::steady(10, 1.5),
            Block::steady(300, 0.6),
            // 30 s or slower than Z6: kept.
            Block::intervals(3, 30, 1.5, 30, 0.5),
            Block::intervals(3, 20, 1.15, 40, 0.5),
            Block::max_effort(10),
        ]);
        let (o, notes) = indoor_form(&w, &IndoorCtx::default());
        assert_eq!(
            o.blocks[1],
            Block::intervals(6, 30, 1.25, 30, 0.5)
                .with_cue(0.0, "Set 1/1 — 6×30 s at 125 %")
                .with_cue(60.0, "rep 2")
        );
        // 10 s at 150 % over 60 %: 9 → 30 s at 106 % (the Z5 floor), taken from the next block.
        assert_eq!(o.blocks[2], Block::steady(300, 0.6));
        assert_eq!(o.blocks[3], Block::steady(30, 1.06));
        assert_eq!(o.blocks[4], Block::steady(280, 0.6));
        assert_eq!(o.blocks[5..], w.blocks[5..]);
        assert_eq!(o.total_duration_s(), w.total_duration_s());
        assert_eq!(notes, vec!["6 × 15 s at 200 % → 6 × 30 s at 125 %", "10 s at 150 % → 30 s at 106 %"]);
    }

    #[test]
    fn indoor_form_is_deterministic_and_keeps_metadata() {
        let w = Workout {
            name: "VO2".into(),
            tags: vec!["generated".into(), "vo2max".into()],
            ..wk(vec![free(600), Block::intervals(5, 180, 1.15, 180, 0.5), free(600)])
        };
        let c = ctx(WorkoutKind::from_tags(&w.tags), true, 7);
        assert_eq!(c.kind, Some(WorkoutKind::Vo2max));
        let a = indoor_form(&w, &c);
        assert_eq!(a, indoor_form(&w, &c));
        assert_eq!((a.0.name.as_str(), &a.0.tags), ("VO2", &w.tags));
    }

    #[test]
    fn main_set_summaries() {
        let wu = Block::ramp(RampRole::Warmup, 600, 0.45, 0.7);
        let cd = Block::ramp(RampRole::Cooldown, 300, 0.6, 0.45);
        let cruise = vec![
            wu.clone(),
            Block::intervals(3, 30, 1.1, 30, 0.5),
            Block::steady(300, 0.6),
            Block::intervals(4, 480, 1.05, 240, 0.55),
            cd.clone(),
        ];
        let sets = vec![
            free(600),
            Block::intervals(6, 30, 1.2, 30, 0.5),
            Block::steady(300, 0.5),
            Block::intervals(6, 30, 1.2, 30, 0.5),
            free(300),
        ];
        let tempo = vec![wu, Block::steady(1200, 0.85), Block::steady(300, 0.55), Block::steady(1200, 0.85), cd];
        // Force drills inside an endurance ride: the riding at 65 % is the main set.
        let force = vec![
            free(600),
            Block::steady(1200, 0.65),
            Block::intervals(3, 300, 0.72, 180, 0.65).with_cadence(60),
            Block::steady(1800, 0.65),
            free(300),
        ];
        for (blocks, summary) in [
            (cruise.clone(), "4 × 8 min @ 105 %"),
            (sets, "2 × 6 × 30 s @ 120 %"),
            (vec![free(600), Block::steady(3600, 0.65), free(300)], "60 min @ 65 %"),
            (tempo, "2 × 20 min @ 85 %"),
            (force, "50 min @ 65 %"),
            (vec![free(3600)], "Free ride · 60 min"),
            (vec![Block::steady(600, 0.6), Block::max_effort(20), Block::max_effort(20)], "2 × 20 s all-out"),
            (vec![], ""),
        ] {
            assert_eq!(main_set_summary(&wk(blocks)), summary);
        }
        assert_eq!(main_set(&wk(cruise)).1, Some((1.05, 1.05)), "the main set's power, for watts");
        assert_eq!(main_set(&wk(vec![free(3600)])).1, None);
    }
}
