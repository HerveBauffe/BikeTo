//! Plan generator: phases, weekly TSS, key days, sessions and their workouts.
//! Our own periodisation (D-35). [`generate`] lays out a whole plan; [`Live`] lays out
//! the rest of a running one around what was ridden and what the rider fixed (D-34).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::actions::kind_rank;
use super::load::{BlockRule, LIGHT_SHARE, Skeleton, WeekLoad, block_limits, label, loading, skeleton, taper_run_end};
use super::projection;
use super::{
    DaySlot, Phase, PlanAnchor, PlanError, PlanEvent, PlanLength, PlanRequest, PlanStyle, PlanWeek,
    PlannedSession, Role, SessionKind, round15, session_if_band, tss_at,
};
use crate::activity::Activity;
use crate::analytics::day::Day;
use crate::analytics::load::{Fitness, form_pct};
use crate::generator::{self, Drill, GenOption, GenRequest, RiderProfile, WorkoutKind as K, derive};
use crate::profile::{Experience, Goal, TrainingProfile, WeakSpot};
use crate::workout::{Block, RampRole, Workout, estimate_tss};

/// Weekly TSS per hour of "how much you ride now" (≈ IF 0.72).
pub const TSS_PER_HOUR: f64 = 52.0;
/// The same in recovery weeks: Z2 rides and one short key (≈ IF 0.68), so that
/// [`RECOVERY_SHARE`] of the load takes about 80 % of a loading week's time.
const RECOVERY_TSS_PER_HOUR: f64 = 47.0;
/// A taper week keeps this share of a loading week's rides at least (D-61).
const TAPER_RIDES: f64 = 0.8;
/// A recovery week's load, as a share of the loading level.
const RECOVERY_SHARE: f64 = 0.65;
/// And at most this share of the loading week before it (a week cut short by time or
/// rest days is lighter than the level).
const RECOVERY_MOST: f64 = 0.70;
/// A plan's loading weeks stop growing at this many times what the rider has held.
const LOAD_CEILING: f64 = 1.25;
/// For a rider who rides little, this much more (TSS) at least.
const LOAD_CEILING_STEP: f64 = 100.0;
/// Under this weekly TSS, one hard session is enough.
const ONE_KEY_TSS: f64 = 200.0;
/// Riding time never goes past the load ceiling at this many TSS an hour.
const CEILING_TSS_PER_HOUR: f64 = 57.0;
/// Days without a ride after which the first one back is easy.
const BREAK_DAYS: i32 = 7;
/// No FTP test this close before a race (days), nor in the week after one.
const TEST_BEFORE_RACE: i32 = 21;
/// Key days this close in score count as equally good: half an hour of time in all.
const TIE_SCORE: f64 = 0.5;
/// An easy ride this big tires like a long one (TSS).
const BIG_EASY_TSS: f64 = 120.0;
/// Largest "you ride now" the wizard offers (h/week).
pub const MAX_CURRENT_HOURS: f64 = 25.0;
/// Projected Form % going into every day of a loading week stays at or above this: the
/// bottom of intervals.icu's optimal zone, five points above the tired check's −35 %
/// (D-53, D-34). The search keeps [`FLOOR_MARGIN`] above it, so −29 % in effect.
const FORM_FLOOR_PCT: f64 = -30.0;
/// The projection keeps this much above the floor (Form % points): the workouts land a few
/// TSS off their targets.
const FLOOR_MARGIN: f64 = 1.0;
/// The load ceiling grows by this much after each loading block the rider absorbed.
const CEILING_GROWTH: f64 = 1.08;
/// And never past this many times the starting ceiling.
const CEILING_GROWTH_MAX: f64 = 1.5;
/// A loading week carries at most this much more than the one before (share).
const STEP_MAX: f64 = 0.10;
/// A week too heavy for the form floor or the ramp cap loses this share at a time…
const TARGET_STEP: f64 = 0.02;
/// …this many times at most (0.98^35 ≈ half).
const TARGET_STEPS: u32 = 35;
/// A past block counts as absorbed when ridden at this share of its target.
const ABSORBED: f64 = 0.9;

/// Last 4 weeks' training, `None` without data.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CurrentLoad {
    pub ctl: f64,
    /// ATL the same day as `ctl`.
    #[serde(default)]
    pub atl: f64,
    #[serde(default)]
    pub weekly_tss: Option<f64>,
    #[serde(default)]
    pub weekly_hours: Option<f64>,
    /// Most the rider has held over the last year ([`best_weekly_tss`]).
    #[serde(default)]
    pub best_weekly_tss: Option<f64>,
}

/// The weekly TSS a rider has shown they can hold: over four weeks in a row, the average
/// of the middle two, at its best. `weeks`: every week's TSS, in order, empty ones too. One
/// huge week (a tour) doesn't count by itself.
pub fn best_weekly_tss(weeks: &[f64]) -> Option<f64> {
    weeks
        .windows(4)
        .map(|w| {
            let mut w = w.to_vec();
            w.sort_by(f64::total_cmp);
            (w[1] + w[2]) / 2.0
        })
        .filter(|t| *t > 0.0)
        .max_by(f64::total_cmp)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GenInput {
    pub request: PlanRequest,
    /// D-32 (default when none is stored).
    pub profile: TrainingProfile,
    pub rider: RiderProfile,
    pub current: CurrentLoad,
    /// `false` for the wizard preview (fast), `true` when saving.
    pub with_workouts: bool,
    /// Seconds ridden in power zones Z3, Z4, Z5, Z6 over the 28 days before the week of
    /// the replan ([`recent_zones`]); `None` without data. It steers the second key of
    /// the weeks after the current one ([`steer_second_key`]).
    #[serde(default)]
    pub recent_zones: Option<[f64; 4]>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanDraft {
    pub name: String,
    pub weeks: Vec<PlanWeek>,
    /// Ids empty and `planId` `None`: src-tauri assigns them.
    pub sessions: Vec<PlannedSession>,
    pub warnings: Vec<String>,
}

/// Hard days of one week chosen by [`choose_key_days`] (weekdays, 0 = Monday).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct KeyDays {
    pub long: Option<u32>,
    /// Sorted.
    pub keys: Vec<u32>,
}

// ---------------------------------------------------------------------------
// Ramp test
// ---------------------------------------------------------------------------

/// Ramp FTP test: 10 min warm-up (50→60 %), 1-min steps from 50 % rising 6 % FTP per
/// minute up to 150 % (17 steps), 5 min cool-down at 40 %.
pub fn ramp_test() -> Workout {
    let mut blocks = vec![Block::ramp(RampRole::Warmup, 600, 0.50, 0.60)];
    let mut p = 0.50;
    while p <= 1.50 + 1e-9 {
        blocks.push(Block::steady(60, (p * 100.0f64).round() / 100.0));
        p += 0.06;
    }
    blocks.push(Block::ramp(RampRole::Cooldown, 300, 0.40, 0.40));
    Workout {
        name: "Ramp test".into(),
        author: "BikeTo".into(),
        description: "Ride each 1-minute step until you can't hold the target any more. \
                      Estimated FTP = 0.75 × your best 1-minute power."
            .into(),
        tags: vec!["ramp test".into(), "ftp test".into()],
        blocks,
        ..Default::default()
    }
}

/// FTP estimate from a ramp test: 0.75 × best 60 s power, rounded to the watt.
pub fn ramp_ftp(best_60s_w: f64) -> f64 {
    (0.75 * best_60s_w.max(0.0)).round()
}

// ---------------------------------------------------------------------------
// Goal focus (wizard cards)
// ---------------------------------------------------------------------------

/// Intensity focus of a goal (wizard goal cards; display only, the generator does not
/// read it): `hard` = how the hard riding splits over Z3..Z6 (sums to 1), `easy` = the
/// share of riding time in Z1–Z2. Our own numbers, chosen so the goals stand apart.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoalFocus {
    pub goal: Goal,
    pub easy: f64,
    /// Z3, Z4, Z5, Z6.
    pub hard: [f64; 4],
    /// Zone index (2..=5, 0 = Z1) with the largest hard share.
    pub dominant: u8,
}

/// See [`GoalFocus`]. Polarized: the hard shares below, about 75–86 % easy. Sweet spot
/// moves weight towards Z3/Z4 (+0.15 each, Z5 × 0.6, Z6 × 0.5, renormalised) with about
/// 20 points less easy riding.
pub fn goal_focus(goal: Goal, style: PlanStyle) -> GoalFocus {
    let (pol, easy): ([f64; 4], f64) = match goal {
        Goal::RaiseFtp => ([0.10, 0.45, 0.35, 0.10], 0.78),
        Goal::LongRides => ([0.50, 0.30, 0.15, 0.05], 0.86),
        Goal::Climbing => ([0.20, 0.50, 0.25, 0.05], 0.80),
        Goal::Crits => ([0.05, 0.20, 0.35, 0.40], 0.75),
        Goal::TimeTrial => ([0.25, 0.60, 0.12, 0.03], 0.78),
        Goal::GravelMtb => ([0.20, 0.25, 0.30, 0.25], 0.80),
        Goal::MaintainFitness => ([0.35, 0.35, 0.20, 0.10], 0.84),
        Goal::GeneralFitness => ([0.25, 0.30, 0.30, 0.15], 0.82),
    };
    let (hard, easy) = match style {
        PlanStyle::Polarized => (pol, easy),
        PlanStyle::SweetSpot => {
            let h = [pol[0] + 0.15, pol[1] + 0.15, pol[2] * 0.6, pol[3] * 0.5];
            let sum: f64 = h.iter().sum();
            (h.map(|v| v / sum), easy - 0.20)
        }
    };
    let dominant = (0..4)
        .max_by(|a, b| hard[*a].total_cmp(&hard[*b]).then(b.cmp(a)))
        .unwrap_or(0) as u8
        + 2;
    GoalFocus {
        goal,
        easy,
        hard,
        dominant,
    }
}

/// [`goal_focus`] of every goal, in [`Goal::ALL`] order (`plan_goal_focus`).
pub fn goal_focus_all(style: PlanStyle) -> Vec<GoalFocus> {
    Goal::ALL.iter().map(|g| goal_focus(*g, style)).collect()
}

// ---------------------------------------------------------------------------
// Key days
// ---------------------------------------------------------------------------

fn circ_adjacent(a: u32, b: u32) -> bool {
    (a + 1) % 7 == b || (b + 1) % 7 == a
}

/// Long day and key days of a week. `days`: the week's ride weekdays (0 = Monday);
/// `keys`: key sessions wanted; `fixed_hard`: weekdays already hard (test, event),
/// excluded from the choice but counted for spacing. The long day is the ride day
/// with the most minutes (ties: the latest). Every combination of the other days is
/// scored: −10 per adjacent pair of hard days (Sunday–Monday counts), −5 for a key the
/// day after the long day, +1 per hour of slot; the best wins, ties → earliest days.
pub fn choose_key_days(
    grid: &[DaySlot; 7],
    days: &[u32],
    keys: usize,
    fixed_hard: &[u32],
) -> KeyDays {
    choose_days(grid, days, keys, fixed_hard, true, &|_| true, &|_| 1, Tie::First)
}

/// Which of the equally good key days to take.
#[derive(Debug, Clone, Copy)]
enum Tie<'a> {
    /// The earliest of the very best.
    First,
    /// Another one each week: those within [`TIE_SCORE`] of the best, in turn.
    Turn(u32),
    /// Those nearest the days already planned (a week under way), then in turn.
    Near(&'a [u32], u32),
}

#[allow(clippy::too_many_arguments)]
/// [`choose_key_days`], with the long day optional (`want_long`) and the key days limited
/// to those `key_ok` accepts. `long_ok` ranks the days for the long ride, 0 = never.
fn choose_days(
    grid: &[DaySlot; 7],
    days: &[u32],
    keys: usize,
    fixed_hard: &[u32],
    want_long: bool,
    key_ok: &dyn Fn(u32) -> bool,
    long_ok: &dyn Fn(u32) -> u32,
    tie: Tie,
) -> KeyDays {
    let mut cands: Vec<u32> = days
        .iter()
        .copied()
        .filter(|d| *d < 7 && !fixed_hard.contains(d))
        .collect();
    cands.sort_unstable();
    cands.dedup();
    let long = cands
        .iter()
        .copied()
        .filter(|d| want_long && long_ok(*d) > 0)
        .max_by_key(|d| (long_ok(*d), grid[*d as usize].min(), *d));
    let pool: Vec<u32> = cands
        .iter()
        .copied()
        .filter(|d| Some(*d) != long && key_ok(*d))
        .collect();
    let k = keys.min(pool.len());
    if k == 0 {
        return KeyDays {
            long,
            keys: Vec::new(),
        };
    }
    let mut combos: Vec<(f64, Vec<u32>)> = Vec::new();
    for mask in 0u32..(1 << pool.len()) {
        if mask.count_ones() as usize != k {
            continue;
        }
        let combo: Vec<u32> = (0..pool.len())
            .filter(|i| mask & (1 << i) != 0)
            .map(|i| pool[i])
            .collect();
        let mut hard: Vec<u32> = combo
            .iter()
            .copied()
            .chain(long)
            .chain(fixed_hard.iter().copied())
            .collect();
        hard.sort_unstable();
        hard.dedup();
        let mut score = 0.0;
        for (i, a) in hard.iter().enumerate() {
            for b in &hard[i + 1..] {
                if circ_adjacent(*a, *b) {
                    score -= 10.0;
                }
            }
        }
        for d in &combo {
            let slot = grid[*d as usize];
            if long.is_some_and(|l| (l + 1) % 7 == *d) {
                score -= 5.0;
            }
            score += slot.min() as f64 / 60.0;
        }
        combos.push((score, combo));
    }
    let top = combos.iter().map(|c| c.0).fold(f64::MIN, f64::max);
    let slack = match tie {
        Tie::First => 1e-9,
        _ => TIE_SCORE,
    };
    let mut good: Vec<Vec<u32>> =
        combos.into_iter().filter(|c| c.0 >= top - slack).map(|c| c.1).collect();
    good.sort_unstable();
    if let Tie::Near(planned, _) = tie {
        let same = |c: &Vec<u32>| c.iter().filter(|d| planned.contains(d)).count();
        let most = good.iter().map(same).max().unwrap_or(0);
        good.retain(|c| same(c) == most);
    }
    let i = match tie {
        Tie::First => 0,
        Tie::Turn(t) | Tie::Near(_, t) => t as usize % good.len().max(1),
    };
    KeyDays {
        long,
        keys: good.into_iter().nth(i).unwrap_or_default(),
    }
}

// ---------------------------------------------------------------------------
// Generator
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
enum Special {
    Test,
    /// Index in [`PlanRequest::targets`].
    Event(usize),
    Openers,
}

/// One session being laid out.
#[derive(Debug, Clone)]
struct Draft {
    date: Day,
    role: Role,
    /// Intended workout kind.
    wk: K,
    special: Option<Special>,
    duration: u32,
    tss: f64,
    /// The race this key session trains for (index in [`PlanRequest::targets`]).
    target: Option<usize>,
}

impl Draft {
    fn fixed(&self) -> bool {
        self.special.is_some()
    }
    /// How hard the day is, for choosing the rest day after it (D-53).
    fn hardness(&self) -> u32 {
        hardness(self.role, self.wk)
    }
    fn weight(&self) -> f64 {
        let w = match self.role {
            Role::Key => 1.3,
            Role::Long => 1.1,
            Role::Recovery => 0.6,
            _ => 0.8,
        };
        self.duration as f64 * w
    }
}

/// How hard a day is (D-53): a test or race, then a key by its kind, then a long ride.
pub(super) fn hardness(role: Role, wk: K) -> u32 {
    match role {
        Role::Test | Role::Event => 200,
        Role::Key => 100 + kind_rank(wk) as u32,
        Role::Long => 50,
        _ => 0,
    }
}

/// A day of a running plan that is already settled ([`Live`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Held {
    pub date: Day,
    /// Ridden or to be ridden (`false`: skipped, the day stays free).
    pub rides: bool,
    pub role: Role,
    /// The key's workout kind, when it was a planned one.
    pub kind: Option<K>,
    /// See [`hardness`].
    pub hardness: u32,
    /// Ridden TSS, or planned TSS of a session the rider fixed.
    pub tss: f64,
}

impl Held {
    fn hard(&self) -> bool {
        self.rides && self.hardness > 0
    }
    /// Stands for a key session of its week.
    fn key(&self) -> bool {
        self.rides && self.role == Role::Key
    }
}

/// Replanning a running plan (D-34): sessions are laid out from `from` on only.
pub(super) struct Live<'a> {
    pub from: Day,
    /// Time available on a date (availability override, else the grid in force).
    pub slot: &'a dyn Fn(Day) -> DaySlot,
    /// Ridden days, and the days whose session the rider fixed; at most one per day.
    pub held: &'a [Held],
    /// Today, when the rider is too tired for a hard session.
    pub easy: Option<Day>,
    /// The session eased on `easy` was a key: it counts as one of its week.
    pub easy_key: bool,
    /// The plan's sessions that may be replaced: one that still fits is kept as it is.
    pub stored: &'a [PlannedSession],
    /// Ridden sessions and those the rider fixed: their workouts are not repeated next.
    pub settled: &'a [PlannedSession],
    /// Fitness at the end of `from − 1`, every activity counted as the Dashboard does.
    /// `None`: from [`CurrentLoad`] at the plan's start, with the held days' TSS.
    pub fitness: Option<Fitness>,
    /// The plan's stored weeks: what a past one asked, the phase a past one had.
    pub weeks: &'a [PlanWeek],
    /// The plan as it stood when the current week (`anchor.week_start`) began: its phases
    /// are where the recovery weeks may move from, by one week at most (D-35).
    pub anchor: Option<&'a PlanAnchor>,
    /// Real Form % well under the anchor's, or the RPE signal, on some day of this week so
    /// far: the next week may recover once the block has its minimum.
    pub tired: bool,
    /// Real Form % well over the anchor's on some day of this week so far (and never
    /// tired): a recovery week due next week waits one.
    pub fresh: bool,
}

/// IF used for a day's share of the weekly capacity.
fn cap_if(role: Role) -> f64 {
    match role {
        Role::Key | Role::Test => 0.83,
        Role::Long | Role::Event => 0.72,
        _ => 0.70,
    }
}

/// Most CTL may rise over a loading week (D-53).
fn ramp_cap(e: Experience) -> f64 {
    match e {
        Experience::None => 3.0,
        Experience::UnderOne => 4.0,
        Experience::OneToThree | Experience::ThreePlus => 5.0,
    }
}

/// Top IF of a long ride with late efforts.
const LONG_LATE_IF: f64 = 0.80;

/// Key IF added per absorbed block: past the hours cap, the load grows through intensity.
fn intensity_bonus(blocks: u32) -> f64 {
    (0.01 * f64::from(blocks)).min(0.03)
}

fn experience_ramp(e: Experience) -> f64 {
    match e {
        Experience::None => 0.03,
        Experience::UnderOne => 0.05,
        Experience::OneToThree => 0.06,
        Experience::ThreePlus => 0.07,
    }
}

/// Generator intensity 1–5 for a phase and experience.
pub(crate) fn phase_intensity(phase: Phase, e: Experience) -> u8 {
    let base: i32 = match phase {
        Phase::Base => 2,
        Phase::Build => 3,
        Phase::Peak => 4,
        Phase::Recovery | Phase::Taper => 2,
    };
    let adj = match e {
        Experience::None => -1,
        Experience::ThreePlus => 1,
        _ => 0,
    };
    (base + adj).clamp(1, 5) as u8
}

/// Seconds ridden in power zones Z3..Z6 over the 28 days before the Monday of the week
/// holding `today`, all cycling activities (indoor, outdoor, group rides). Rides without
/// power count their heart-rate zones 3–5 as Z3–Z5. `None` when nothing was ridden there.
///
/// The window ends before the *week*, not before `today`: it stays the same for the whole
/// week, so a replan the next day with no new ride sees the same zones and changes nothing
/// (D-34); the week under way is never steered by it anyway.
pub fn recent_zones(activities: &[Activity], tz_offset_min: i32, today: Day) -> Option<[f64; 4]> {
    let end = today.week_start();
    let start = end.shift(-28);
    let mut z = [0.0f64; 4];
    for a in activities.iter().filter(|a| !a.deleted && a.sport.is_cycling()) {
        let d = Day::of_ms(a.start_time, tz_offset_min);
        if d < start || d >= end {
            continue;
        }
        let Some(an) = a.analysis.as_ref() else { continue };
        if let Some(zs) = an.zone_s {
            for (k, v) in z.iter_mut().enumerate() {
                *v += f64::from(zs[2 + k]);
            }
        } else if let Some(hz) = an.hr_zone_s {
            for (k, v) in z.iter_mut().take(3).enumerate() {
                *v += f64::from(hz[2 + k]);
            }
        }
    }
    (z.iter().sum::<f64>() > 0.0).then_some(z)
}

/// Power zone (0 = Z3 … 3 = Z6) a hard kind trains.
fn kind_zone(k: K) -> Option<usize> {
    match k {
        K::Tempo | K::SweetSpot => Some(0),
        K::Threshold => Some(1),
        K::Vo2max | K::Mixed => Some(2),
        K::Anaerobic => Some(3),
        _ => None,
    }
}

/// The second key by the intensity ridden: `target` and `ridden` (Z3..Z6, any scale) are
/// compared as shares; the zone with the largest shortfall, at least 0.10, gives its kind
/// (Z3 sweet spot or tempo, Z4 threshold, Z5 VO2max, Z6 anaerobic), if `allowed` has it.
pub(crate) fn steer_second_key(target: [f64; 4], ridden: [f64; 4], allowed: &[K]) -> Option<K> {
    let share = |v: [f64; 4]| {
        let sum: f64 = v.iter().sum();
        (sum > 0.0).then(|| v.map(|x| x / sum))
    };
    let (t, r) = (share(target)?, share(ridden)?);
    let zone = (0..4).max_by(|a, b| (t[*a] - r[*a]).total_cmp(&(t[*b] - r[*b])).then(b.cmp(a)))?;
    if t[zone] - r[zone] < 0.10 - 1e-9 {
        return None;
    }
    let kinds: &[K] = match zone {
        0 => &[K::SweetSpot, K::Tempo],
        1 => &[K::Threshold],
        2 => &[K::Vo2max],
        _ => &[K::Anaerobic],
    };
    kinds.iter().copied().find(|k| allowed.contains(k))
}

/// Hard kinds a loading week may take for a second key when no race sets them.
fn steer_allowed(style: PlanStyle, phase: Phase) -> &'static [K] {
    match (style, phase) {
        (PlanStyle::Polarized, Phase::Peak) => &[K::Threshold, K::Vo2max, K::Anaerobic],
        (PlanStyle::Polarized, _) => &[K::Threshold, K::Vo2max],
        (PlanStyle::SweetSpot, Phase::Base) => &[K::SweetSpot, K::Threshold],
        (PlanStyle::SweetSpot, Phase::Build) => &[K::SweetSpot, K::Threshold, K::Vo2max],
        (PlanStyle::SweetSpot, _) => &[K::Threshold, K::Vo2max, K::Anaerobic],
    }
}

/// Key session kinds of a week, `n` long (before tests take their place).
fn key_kinds(
    style: PlanStyle,
    phase: Phase,
    goal: Goal,
    weak: &[WeakSpot],
    week_index: u32,
    n: usize,
) -> Vec<K> {
    use K::*;
    let base: &[K] = match (style, phase) {
        (PlanStyle::Polarized, Phase::Base) => &[Vo2max, Threshold],
        (PlanStyle::Polarized, Phase::Build) => &[Vo2max, Threshold],
        (PlanStyle::Polarized, Phase::Peak) => &[Vo2max, Anaerobic],
        (PlanStyle::Polarized, _) => &[Vo2max],
        (PlanStyle::SweetSpot, Phase::Base) => &[SweetSpot, SweetSpot],
        (PlanStyle::SweetSpot, Phase::Build) => &[SweetSpot, Threshold],
        (PlanStyle::SweetSpot, Phase::Peak) => &[Threshold, Vo2max],
        (PlanStyle::SweetSpot, _) => &[Threshold],
    };
    let mut v: Vec<K> = (0..n).map(|i| base[i % base.len()]).collect();
    let build_peak = matches!(phase, Phase::Build | Phase::Peak);
    match goal {
        Goal::Crits if phase == Phase::Peak && !v.contains(&Anaerobic) => {
            if let Some(last) = v.last_mut() {
                *last = Anaerobic;
            }
        }
        Goal::TimeTrial | Goal::Climbing if build_peak => {
            if let Some(k) = v.iter_mut().find(|k| **k == Vo2max) {
                *k = Threshold;
            }
        }
        _ => {}
    }
    let loading = matches!(phase, Phase::Base | Phase::Build | Phase::Peak);
    if loading && v.len() >= 2 && week_index.is_multiple_of(2) {
        // Each weak spot in turn.
        let swaps: Vec<K> = weak
            .iter()
            .filter_map(|w| match w {
                WeakSpot::Sprint => Some(Anaerobic),
                WeakSpot::Vo2max => Some(Vo2max),
                WeakSpot::SustainedPower => Some(Threshold),
                WeakSpot::Surges => Some(Mixed),
                _ => None,
            })
            .filter(|k| *k != v[0])
            .collect();
        let swap = (!swaps.is_empty()).then(|| swaps[(week_index as usize / 2) % swaps.len()]);
        if let Some(k) = swap {
            v[1] = k;
        }
    }
    v
}

/// Rest rules of a week in `phase` (D-53): `(minimum rest days, longest run of riding
/// days)`. Days the grid marks Rest count as rest. Auto minimum: 2 days a week, 1 for
/// riders with 3+ years; `request.rest_days` (1–3) overrides it; recovery weeks add one.
/// Runs of riding days are capped at 3 for new riders, 4 for everyone else, 6 with one rest day
/// asked for.
pub fn rest_policy(profile: &TrainingProfile, request: &PlanRequest, phase: Phase) -> (u32, u32) {
    let auto = if profile.experience == Experience::ThreePlus {
        1
    } else {
        2
    };
    let base = request
        .rest_days
        .map_or(auto, |r| u32::from(r).clamp(1, 3));
    let rest = base + u32::from(phase == Phase::Recovery);
    let streak = match (profile.experience, request.rest_days) {
        (Experience::None, _) => 3,
        // One rest day a week, asked for: six rides in a row.
        (_, Some(1)) if phase != Phase::Recovery => 6,
        _ => 4,
    };
    (rest, streak)
}

fn keys_wanted(
    style: PlanStyle,
    phase: Phase,
    e: Experience,
    goal: Goal,
    ride_days: usize,
    little: bool,
) -> usize {
    let trained = matches!(e, Experience::OneToThree | Experience::ThreePlus);
    let mut n: usize = match phase {
        Phase::Base => match style {
            PlanStyle::Polarized if !trained || ride_days < 5 => 1,
            _ => 2,
        },
        Phase::Build => 2,
        Phase::Peak => 2,
        Phase::Recovery => usize::from(trained && ride_days >= 4),
        Phase::Taper => 1,
    };
    if goal == Goal::MaintainFitness && matches!(phase, Phase::Build | Phase::Peak) {
        n = n.saturating_sub(1).max(1);
    }
    if little || (ride_days <= 3 && style == PlanStyle::Polarized) {
        n = n.min(1);
    }
    n.min(ride_days.saturating_sub(1))
}

struct Ctx<'a> {
    req: &'a PlanRequest,
    live: Option<&'a Live<'a>>,
    /// The races (empty in a plan without an event).
    targets: Vec<PlanEvent>,
    /// Race trained by each key slot of each week ([`key_targets`]).
    key_targets: Vec<[Option<(usize, K)>; 3]>,
    profile: &'a TrainingProfile,
    /// [`GenInput::recent_zones`].
    recent_zones: Option<[f64; 4]>,
    ramp_tss: f64,
    ramp_min: u32,
}

impl Ctx<'_> {
    fn slot(&self, d: Day) -> DaySlot {
        match self.live {
            Some(l) => (l.slot)(d),
            None => self.req.grid[d.weekday() as usize],
        }
    }

    /// Around a race: `(no hard ride, after the race, duration factor)` (D-61). Only with
    /// [`PlanRequest::events`]; the single event of an older plan keeps its taper week.
    fn fresh(&self, d: Day) -> (bool, bool, f64) {
        let mut out = (false, false, 1.0f64);
        for e in &self.req.events {
            let (taper, easy, recover) = e.priority.window();
            let before = e.date.since(d);
            if before >= 1 && before <= taper.0 {
                out.2 = out.2.min(taper.1);
            }
            if before >= 1 && before <= easy {
                out.0 = true;
            }
            if before < 0 && -before <= recover {
                out.0 = true;
                out.1 = true;
            }
        }
        out
    }

    /// The week's long ride carries tempo: the main race ahead is a long or steady effort.
    fn long_tempo(&self, ws: Day) -> bool {
        self.req
            .events
            .iter()
            .filter(|e| e.date >= ws)
            .min_by_key(|e| (e.priority, e.date))
            .is_some_and(|e| e.kind.steady())
    }

    /// Daily fitness through week `ws` from `start` (any day up to the week's last), with
    /// the held days' TSS and the drafts' planned TSS, and the state at the week's end.
    fn project_week(&self, start: Fitness, drafts: &[Draft], held_week: &[Held], ws: Day) -> (Vec<Fitness>, Fitness) {
        let loads: Vec<f64> = (start.date.0 + 1..=ws.shift(6).0)
            .map(|d| held_load(held_week, Day(d)) + drafts.iter().filter(|x| x.date == Day(d)).map(|x| x.tss).sum::<f64>())
            .collect();
        let days = projection::run(start, &loads);
        let end = days.last().copied().unwrap_or(start);
        (days, end)
    }

    /// Sessions of one week, roles and kinds decided, durations and fixed TSS set.
    #[allow(clippy::too_many_arguments)]
    fn layout(
        &self,
        phase: Phase,
        week_index: u32,
        ws: Day,
        days: &[Day],
        specials: &[(Day, Special)],
        prev: &BTreeMap<Day, u32>,
        ahead: &[Day],
        held: &[Held],
        little: bool,
    ) -> Vec<Draft> {
        let req = self.req;
        let (min_rest, max_streak) = rest_policy(self.profile, req, phase);
        // Riding days left once the settled ones are counted.
        let ridden = held.iter().filter(|h| h.rides).count();
        let left = 7usize.saturating_sub(min_rest as usize).saturating_sub(ridden);
        let rest_needed = days.len().saturating_sub(left);
        let easy_only = |d: Day| {
            self.fresh(d).0 || self.live.is_some_and(|l| l.easy == Some(d))
        };
        let want_long = !held.iter().any(|h| h.rides && h.role == Role::Long);
        let held_tests = held.iter().filter(|h| h.rides && h.role == Role::Test).count();
        // Never a key next to a settled hard day (last week's and next week's included).
        // Back from a break: an easy ride first.
        let back = |d: Day| {
            self.live.is_some_and(|l| {
                d == l.from
                    && l.from.since(req.start) >= BREAK_DAYS
                    && !l.held.iter().any(|h| {
                        h.rides && (1..=BREAK_DAYS).contains(&l.from.since(h.date))
                    })
            })
        };
        let key_ok = |d: Day| {
            !easy_only(d)
                && !back(d)
                // Nor on a day the rest rules will free.
                && !(1..=max_streak as i32).all(|k| prev.contains_key(&d.shift(-k)))
                && self.live.is_none_or(|l| {
                    !l.held.iter().any(|h| h.hard() && h.date.since(d).abs() == 1)
                })
        };
        // No long ride next to a settled one; better not the day after a hard day of last week.
        let long_ok = |w: u32| {
            let d = ws.shift(w as i32);
            let next_to_long = self.live.is_some_and(|l| {
                l.held.iter().any(|h| {
                    let long = h.role == Role::Long || (h.role == Role::Easy && h.date >= l.from && h.tss >= BIG_EASY_TSS);
                    h.rides && long && h.date.since(d).abs() == 1
                })
            });
            match prev.get(&d.shift(-1)) {
                _ if next_to_long => 0,
                Some(h) if *h > 0 => 1,
                _ => 2,
            }
        };
        let grid: [DaySlot; 7] = std::array::from_fn(|i| self.slot(ws.shift(i as i32)));
        let dur = |d: Day| -> u32 { round15(self.slot(d).min() as f64 * self.fresh(d).2).max(30) };
        let mut out: Vec<Draft> = Vec::new();
        for &(date, sp) in specials {
            let slot = self.slot(date);
            let (role, wk, duration, tss) = match sp {
                Special::Test => (Role::Test, K::Threshold, self.ramp_min, self.ramp_tss),
                Special::Event(_) => {
                    let m = if slot.min() > 0 { slot.min() } else { 120 };
                    (Role::Event, K::Threshold, m, tss_at(m, 0.85))
                }
                Special::Openers => {
                    let m = round15(slot.min() as f64 * 0.6).clamp(30, 45);
                    (Role::Easy, K::Openers, m, tss_at(m, 0.65))
                }
            };
            out.push(Draft {
                date,
                role,
                wk,
                special: Some(sp),
                duration,
                tss,
                target: match sp {
                    Special::Event(i) => Some(i),
                    _ => None,
                },
            });
        }
        let free: Vec<Day> = days
            .iter()
            .copied()
            .filter(|d| !specials.iter().any(|s| s.0 == *d))
            .collect();
        let tests = specials.iter().filter(|s| s.1 == Special::Test).count();
        let n = keys_wanted(
            req.style,
            phase,
            self.profile.experience,
            req.goal,
            days.len().saturating_sub(rest_needed) + ridden,
            little,
        );
        let kinds_full = key_kinds(
            req.style,
            phase,
            req.goal,
            &self.profile.weak_spots,
            week_index,
            n,
        );
        // A race's plan trains that race; tests and settled keys take a key's place.
        let aims = self.key_targets.get(week_index as usize - 1);
        let loading = matches!(phase, Phase::Base | Phase::Build | Phase::Peak);
        // Recovery and taper weeks keep to the next main race's kind of effort.
        let race_kind = (!loading)
            .then(|| req.events.iter().filter(|e| e.date >= ws).min_by_key(|e| (e.priority, e.date)))
            .flatten()
            .and_then(|e| e.kind.key_kinds(Phase::Build).first().copied());
        // The second key follows the zones ridden in the last 28 days (past days only: a
        // week under way keeps its keys).
        // New riders start under threshold.
        let remap = |k: K| match (self.profile.experience, phase, k) {
            (Experience::None, Phase::Base, K::Vo2max | K::Threshold | K::Anaerobic) => K::SweetSpot,
            (Experience::None, _, K::Vo2max | K::Anaerobic) => K::Threshold,
            _ => k,
        };
        // The first key as it will be ridden (race kind, remap applied).
        let first = kinds_full.first().map(|k| {
            remap(match aims.and_then(|a| a[0]).filter(|_| loading) {
                Some((_, kind)) => kind,
                None => race_kind.unwrap_or(*k),
            })
        });
        let steer = |i: usize, race: Option<usize>, kind: K| -> K {
            let ahead = self.live.is_none_or(|l| ws > l.from.week_start());
            let Some(ridden) = self.recent_zones.filter(|_| i == 1 && loading && ahead) else {
                return kind;
            };
            let (target, mut allowed): ([f64; 4], Vec<K>) = match race {
                Some(t) => {
                    let ks = self.targets[t].kind.key_kinds(phase);
                    let mut share = [0.0; 4];
                    for z in ks.iter().filter_map(|k| kind_zone(*k)) {
                        share[z] += 1.0;
                    }
                    (share, ks.to_vec())
                }
                None => (goal_focus(req.goal, req.style).hard, steer_allowed(req.style, phase).to_vec()),
            };
            // Not the first key's own kind twice in a week, and nothing the remap would turn
            // into something else (it could then equal the first key).
            allowed.retain(|k| Some(*k) != first && remap(*k) == *k);
            steer_second_key(target, ridden, &allowed).unwrap_or(kind)
        };
        let kinds_aims: Vec<(K, Option<usize>)> = kinds_full
            .into_iter()
            .enumerate()
            .map(|(i, k)| match aims.and_then(|a| a[i.min(2)]).filter(|_| loading) {
                Some((t, kind)) => (steer(i, Some(t), kind), Some(t)),
                None => (race_kind.unwrap_or_else(|| steer(i, None, k)), None),
            })
            .map(|(k, t)| (remap(k), t))
            .collect();
        // The days and the order change from week to week; those of a week under way stay.
        let planned: Vec<u32> = self
            .live
            .filter(|l| l.from.week_start() == ws)
            .map(|l| {
                let key = |s: &&PlannedSession| s.role == Role::Key && s.date.week_start() == ws;
                l.stored.iter().filter(key).map(|s| s.date.weekday()).collect()
            })
            .unwrap_or_default();
        // (One more every four weeks, or every recovery week would be alike.)
        let turn = week_index + week_index / 4;
        let tie = if planned.is_empty() {
            Tie::Turn(turn)
        } else {
            Tie::Near(&planned, turn)
        };
        let mut kinds_aims = kinds_aims;
        // (In long-ride plans the first one is the long ride itself.)
        if req.goal != Goal::LongRides && week_index.is_multiple_of(2) {
            kinds_aims.reverse();
        }
        // Settled keys take their own kind's place, the others the first.
        let mut taken: Vec<Option<K>> =
            held.iter().filter(|h| h.key()).map(|h| h.kind).collect();
        taken.extend(vec![None; tests + held_tests]);
        if let Some(l) = self.live
            && l.easy_key
            && l.easy.is_some_and(|d| d.week_start() == ws)
        {
            taken.push(None);
        }
        taken.sort_by_key(Option::is_none);
        for t in taken {
            let at = kinds_aims.iter().position(|k| Some(k.0) == t).unwrap_or(0);
            if at < kinds_aims.len() {
                kinds_aims.remove(at);
            }
        }
        let kinds: Vec<K> = kinds_aims.iter().map(|k| k.0).collect();
        let add = |out: &mut Vec<Draft>, date: Day, role: Role, wk: K| {
            out.push(Draft {
                date,
                role,
                wk,
                special: None,
                duration: dur(date),
                tss: 0.0,
                target: None,
            });
        };
        match phase {
            Phase::Taper => {
                let hard: Vec<Day> = specials
                    .iter()
                    .filter(|s| s.1 != Special::Openers)
                    .map(|s| s.0)
                    .chain(held.iter().filter(|h| h.hard()).map(|h| h.date))
                    .collect();
                let limit = specials
                    .iter()
                    .filter(|s| s.1 != Special::Test)
                    .map(|s| s.0)
                    .min()
                    .unwrap_or(Day(i32::MAX));
                let key = (!kinds.is_empty())
                    .then(|| {
                        free.iter()
                            .copied()
                            .find(|d| *d < limit && key_ok(*d) && hard.iter().all(|h| (d.since(*h)).abs() >= 2))
                    })
                    .flatten();
                for d in free {
                    if Some(d) == key {
                        add(&mut out, d, Role::Key, kinds[0]);
                    } else {
                        add(&mut out, d, Role::Easy, K::Endurance);
                    }
                }
            }
            Phase::Recovery => {
                let wd: Vec<u32> = free.iter().filter(|d| !easy_only(**d)).map(|d| d.weekday()).collect();
                let fixed: Vec<u32> = specials
                    .iter()
                    .filter(|s| s.1 != Special::Openers)
                    .map(|s| s.0.weekday())
                    .chain(held.iter().filter(|h| h.hard()).map(|h| h.date.weekday()))
                    .collect();
                let kd = choose_days(&grid, &wd, kinds.len(), &fixed, want_long, &|w| {
                    key_ok(ws.shift(w as i32))
                }, &long_ok, tie);
                for d in free {
                    if kd.keys.contains(&d.weekday()) {
                        add(&mut out, d, Role::Key, kinds[0]);
                    } else if Some(d.weekday()) == kd.long {
                        add(&mut out, d, Role::Long, K::Endurance);
                    } else if self.fresh(d).1 {
                        add(&mut out, d, Role::Recovery, K::Recovery);
                    } else {
                        // Z2, not a spin: the week keeps two thirds of its load.
                        add(&mut out, d, Role::Easy, K::Endurance);
                    }
                }
            }
            Phase::Base | Phase::Build | Phase::Peak => {
                let long_key = req.goal == Goal::LongRides
                    && matches!(phase, Phase::Build | Phase::Peak)
                    && !kinds.is_empty();
                let (long_kind, key_list): (K, &[K]) = if long_key {
                    (K::Mixed, &kinds[1..])
                } else if (phase == Phase::Peak && req.style == PlanStyle::SweetSpot)
                    || (phase != Phase::Base && self.long_tempo(ws))
                {
                    (K::Tempo, &kinds[..])
                } else {
                    (K::Endurance, &kinds[..])
                };
                let wd: Vec<u32> = free.iter().filter(|d| !easy_only(**d)).map(|d| d.weekday()).collect();
                let fixed: Vec<u32> = specials
                    .iter()
                    .filter(|s| s.1 != Special::Openers)
                    .map(|s| s.0.weekday())
                    .chain(held.iter().filter(|h| h.hard()).map(|h| h.date.weekday()))
                    .collect();
                let kd = choose_days(&grid, &wd, key_list.len(), &fixed, want_long, &|w| {
                    key_ok(ws.shift(w as i32))
                }, &long_ok, tie);
                let skipped = kinds.len() - key_list.len();
                // A week under way: a key made up late doesn't lean on the long ride.
                let under_way = self.live.is_some_and(|l| l.from > ws);
                let kd = KeyDays {
                    keys: kd
                        .keys
                        .iter()
                        .copied()
                        .filter(|k| !under_way || kd.long != Some(k + 1))
                        .collect(),
                    long: kd.long,
                };
                for d in free {
                    let w = d.weekday();
                    if Some(w) == kd.long {
                        add(&mut out, d, Role::Long, long_kind);
                    } else if let Some(i) = kd.keys.iter().position(|k| *k == w) {
                        add(&mut out, d, Role::Key, key_list[i]);
                        if let Some(x) = out.last_mut() {
                            x.target = kinds_aims[skipped + i].1;
                        }
                    } else if self.fresh(d).1 {
                        add(&mut out, d, Role::Recovery, K::Recovery);
                    } else {
                        add(&mut out, d, Role::Easy, K::Endurance);
                    }
                }
            }
        }
        self.apply_rest(&mut out, ws, rest_needed, max_streak, prev, ahead);
        out.sort_by_key(|d| d.date);
        out
    }

    /// D-53: drops the rides of the planned rest days. Rest days are chosen among the
    /// easy and recovery rides, one at a time until `rest_needed` are out and no run of
    /// riding days (`prev` = earlier weeks' ride days) exceeds `max_streak`. Order: the
    /// day that splits an over-long run best (fewest rest days still needed, then the
    /// shortest runs), then the day after the hardest session,
    /// then the shortest slot, then the earliest. A run of fixed or hard days only gives
    /// up a key or the long ride, as a last resort.
    fn apply_rest(
        &self,
        out: &mut Vec<Draft>,
        ws: Day,
        rest_needed: usize,
        max_streak: u32,
        prev: &BTreeMap<Day, u32>,
        ahead: &[Day],
    ) {
        let hardness = |out: &[Draft], d: Day| -> u32 {
            out.iter()
                .find(|x| x.date == d)
                .map_or_else(|| prev.get(&d).copied().unwrap_or(0), Draft::hardness)
        };
        let mut removed = 0;
        loop {
            let ridden = |out: &[Draft], d: Day| {
                prev.contains_key(&d) || ahead.contains(&d) || out.iter().any(|x| x.date == d)
            };
            // First run of riding days longer than the cap that has a day to give up
            // (days of this week only, next week's fixed sessions count; a run held by fixed days or by the previous
            // week is left to the weeks around it).
            let mut run: Vec<Day> = Vec::new();
            let mut over: Option<Vec<Day>> = None;
            for k in -(max_streak as i32 + 1)..=(7 + max_streak as i32) {
                let d = ws.shift(k);
                if k < 7 + max_streak as i32 && ridden(out, d) {
                    run.push(d);
                    continue;
                }
                if run.len() as u32 > max_streak {
                    let give: Vec<Day> = run
                        .iter()
                        .copied()
                        .filter(|d| out.iter().any(|x| x.date == *d && !x.fixed()))
                        .collect();
                    if !give.is_empty() {
                        over = Some(give);
                        break;
                    }
                }
                run.clear();
            }
            if over.is_none() && removed >= rest_needed {
                break;
            }
            let in_run = |d: Day| over.as_ref().is_none_or(|r| r.contains(&d));
            let pick = |easy_only: bool| {
                out.iter()
                    .filter(|x| {
                        !x.fixed()
                            && in_run(x.date)
                            && (!easy_only || matches!(x.role, Role::Easy | Role::Recovery))
                    })
                    .min_by_key(|x| {
                        // Rest days the runs left over still need, then the longest of them,
                        // after dropping this day.
                        let split = over.as_ref().map_or((0, 0), |_| {
                            let (mut l, mut r) = (0, 0);
                            while ridden(out, x.date.shift(-(l + 1))) {
                                l += 1;
                            }
                            while ridden(out, x.date.shift(r + 1)) {
                                r += 1;
                            }
                            let more = |n: i32| n / (max_streak as i32 + 1);
                            (more(l) + more(r), l.max(r))
                        });
                        (
                            !matches!(x.role, Role::Easy | Role::Recovery),
                            split,
                            std::cmp::Reverse(hardness(out, x.date.shift(-1))),
                            self.slot(x.date).min(),
                            x.date,
                        )
                    })
                    .map(|x| x.date)
            };
            let chosen = pick(true).or_else(|| over.as_ref().and_then(|_| pick(false)));
            let Some(d) = chosen else { break };
            out.retain(|x| x.date != d);
            removed += 1;
        }
    }
}

/// Σ over the week's sessions of `minutes/60 × IF_cap² × 100` (slot minutes; the event excluded).
fn capacity(ctx: &Ctx, drafts: &[Draft]) -> f64 {
    drafts
        .iter()
        .filter(|d| !matches!(d.special, Some(Special::Event(_))))
        .map(|d| match d.special {
            Some(_) => d.tss,
            None => tss_at(ctx.slot(d.date).min(), cap_if(d.role)),
        })
        .sum()
}

/// Longest an easy ride gets before the week runs short of load (min).
fn easy_cap(e: Experience) -> u32 {
    match e {
        Experience::None => 75,
        Experience::UnderOne => 90,
        Experience::OneToThree => 105,
        Experience::ThreePlus => 120,
    }
}

/// Sets the length of the week's rides (D-53): `total` TSS of flexible sessions at the
/// phase's TSS per hour is the riding time; the time available is only a ceiling. Easy and
/// recovery rides, keys and the long ride each have their own. A week short of time grows
/// its easy rides, then the long one; a week over it shortens easy rides, then the long
/// one, then keys, and gives up an easy ride when that is not enough, never going under
/// `keep` sessions (a taper's rides, D-61).
fn shape(drafts: &mut Vec<Draft>, total: f64, week_total: f64, most_min: f64, phase: Phase, e: Experience, keep: usize) {
    const STEP: u32 = 15;
    let light = matches!(phase, Phase::Recovery | Phase::Taper);
    let rate = match phase {
        Phase::Recovery => RECOVERY_TSS_PER_HOUR,
        _ => TSS_PER_HOUR,
    };
    let minutes = |tss: f64| tss.max(0.0) / rate * 60.0;
    let budget = minutes(total).min(most_min);
    let long_cap = (round15(0.35 * minutes(week_total)) / STEP * STEP).max(120);
    let slots: BTreeMap<Day, u32> = drafts.iter().map(|d| (d.date, d.duration)).collect();
    for d in drafts.iter_mut().filter(|d| !d.fixed()) {
        let cap = match d.role {
            Role::Recovery => 60,
            Role::Key if light => 60,
            Role::Key => 120,
            // A recovery week's long ride is a shorter one, not a week's long ride.
            Role::Long if phase == Phase::Recovery => long_cap.min(round15(0.75 * f64::from(d.duration))),
            Role::Long => long_cap,
            _ => easy_cap(e),
        };
        d.duration = d.duration.min(cap);
    }
    // A recovery week's long ride stays its longest.
    let long_len = drafts.iter().filter(|d| d.role == Role::Long).map(|d| d.duration).max();
    let easy_most = match (phase, long_len) {
        (Phase::Recovery, Some(l)) => l,
        _ => u32::MAX,
    };
    for d in drafts.iter_mut().filter(|d| !d.fixed() && d.role == Role::Easy) {
        d.duration = d.duration.min(easy_most);
    }
    let sum = |v: &[Draft]| v.iter().filter(|d| !d.fixed()).map(|d| f64::from(d.duration)).sum::<f64>();
    let flexible = |d: &Draft, role: Role| !d.fixed() && d.role == role;
    if phase != Phase::Taper {
        // Easy rides half an hour longer at most, the long one as its slot and cap allow.
        while sum(drafts) + f64::from(STEP) <= budget {
            let grow = drafts
                .iter_mut()
                .filter(|d| {
                    flexible(d, Role::Easy)
                        && d.duration + STEP <= slots[&d.date].min(easy_cap(e) + 30).min(easy_most)
                })
                .min_by_key(|d| (d.duration, d.date));
            match grow {
                Some(d) => d.duration += STEP,
                None => break,
            }
        }
    }
    let floors = [(Role::Easy, 45), (Role::Recovery, 45), (Role::Long, 90), (Role::Key, 60)];
    'over: while sum(drafts) > budget + f64::from(STEP) / 2.0 {
        for (role, floor) in floors {
            let cut = drafts
                .iter_mut()
                .filter(|d| flexible(d, role) && d.duration >= floor + STEP)
                .max_by_key(|d| (d.duration, d.date));
            if let Some(d) = cut {
                d.duration -= STEP;
                continue 'over;
            }
        }
        // Everything is at its shortest: a day off.
        let off = drafts
            .iter()
            .position(|d| flexible(d, Role::Recovery))
            .or_else(|| drafts.iter().position(|d| flexible(d, Role::Easy)));
        let rides = drafts.iter().filter(|d| !matches!(d.special, Some(Special::Event(_)))).count();
        match off {
            Some(i) if sum(drafts) > 1.15 * budget && rides > keep => drafts.remove(i),
            _ => break,
        };
    }
}

/// IF band of a session: its kind's, a key's topped by the phase plus `bonus`
/// ([`intensity_bonus`]), never above its kind's (the load a week is short of goes to the
/// easy and long rides, not to harder keys). Past 105 min a key gets no more TSS.
fn if_band(d: &Draft, phase: Phase, bonus: f64) -> (f64, f64) {
    let (lo, hi) = session_if_band(d.wk);
    if late_format(d, phase).is_some() {
        // The efforts of a long ride's last third (D-53).
        return (lo, hi.max(LONG_LATE_IF));
    }
    if d.role != Role::Key {
        return (lo, hi);
    }
    let top: f64 = match phase {
        Phase::Base => 0.82,
        Phase::Build => 0.84,
        // A taper keeps the peak's intensity (D-61).
        Phase::Peak | Phase::Taper => 0.86,
        Phase::Recovery => 0.80,
    } + bonus;
    let top = top * (105.0 / f64::from(d.duration.max(105))).sqrt();
    (lo, hi.min(top).max(lo))
}

/// Share `total` TSS over the flexible sessions ∝ minutes × role weight, each clamped
/// to its kind's session band (a session whose share is below the band's low end is
/// shortened first, to the nearest 15 min, ≥ 45 min); the leftover is redistributed once.
fn distribute(drafts: &mut [Draft], total: f64, phase: Phase, bonus: f64) {
    let idx: Vec<usize> = (0..drafts.len()).filter(|i| !drafts[*i].fixed()).collect();
    if idx.is_empty() {
        return;
    }
    let total = total.max(0.0);
    let wsum: f64 = idx.iter().map(|i| drafts[*i].weight()).sum();
    let mut free = vec![false; drafts.len()];
    for &i in &idx {
        let d = &mut drafts[i];
        let share = total * d.weight() / wsum;
        let (lo, hi) = if_band(d, phase, bonus);
        if share < tss_at(d.duration, lo) {
            let m = round15(share * 60.0 / (lo * lo * 100.0));
            let most = d.duration.max(30);
            d.duration = m.clamp(most.min(45), most);
        }
        let (a, b) = (tss_at(d.duration, lo), tss_at(d.duration, hi));
        d.tss = share.clamp(a, b);
        free[i] = share > a && share < b;
    }
    let left = total - idx.iter().map(|i| drafts[*i].tss).sum::<f64>();
    let fw: f64 = idx
        .iter()
        .filter(|i| free[**i])
        .map(|i| drafts[*i].weight())
        .sum();
    if left.abs() > 1e-6 && fw > 0.0 {
        for &i in idx.iter().filter(|i| free[**i]) {
            let d = &mut drafts[i];
            let (lo, hi) = if_band(d, phase, bonus);
            d.tss = (d.tss + left * d.weight() / fw)
                .clamp(tss_at(d.duration, lo), tss_at(d.duration, hi));
        }
    }
}

/// Generates one workout (seeded).
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_workout(
    kind: K,
    duration_min: u32,
    intensity: u8,
    target_tss: f64,
    rider: &RiderProfile,
    profile: &TrainingProfile,
    seed: u64,
    drill: Option<Drill>,
    recent: &[&str],
    format: Option<&str>,
) -> GenOption {
    let req = GenRequest {
        kind,
        duration_min,
        intensity,
        rider: rider.clone(),
        seed,
        target_tss: Some(target_tss),
        profile: Some(profile.clone()),
        drill,
    };
    format
        .and_then(|f| generator::generate_format(&req, f))
        .unwrap_or_else(|| generator::generate_avoiding(&req, recent))
}

/// The format of a long ride's late efforts (D-53): sweet spot in Build, threshold in Peak.
/// Recovery, Base and Taper long rides, and a tempo long ride (steady races), have none.
fn late_format(d: &Draft, phase: Phase) -> Option<&'static str> {
    if d.role != Role::Long || d.wk != K::Endurance {
        return None;
    }
    match phase {
        Phase::Build => Some("end-late-ss"),
        Phase::Peak => Some("end-late-thr"),
        _ => None,
    }
}

/// Seed of a session regenerated outside the generator (ease): from its
/// planned date, so the same session always gets the same workout.
pub(crate) fn session_seed(s: &PlannedSession) -> u64 {
    derive(s.planned_date.0 as u64, 0x5E55_1011)
}

/// TSS of the held rides of day `d`.
fn held_load(held: &[Held], d: Day) -> f64 {
    held.iter().filter(|h| h.rides && h.date == d).map(|h| h.tss).sum()
}

/// The state at the end of `day` (on or before `f`'s), going back through the held days.
fn back_to(mut f: Fitness, day: Day, held: &[Held]) -> Fitness {
    while f.date > day {
        f = projection::step_back(f, held_load(held, f.date));
    }
    f
}

/// Loading blocks (runs of loading weeks) that end before week `week`, counted as absorbed:
/// a past one ridden at [`ABSORBED`] of what it asked (`asked`, by week) or more, with no
/// session eased by the tired check in it; one not over yet is assumed absorbed (the next
/// replan corrects it).
fn absorbed_blocks(phases: &[Phase], week: u32, first_week: Day, asked: &[f64], live: Option<&Live>) -> u32 {
    let loading = |p: Phase| matches!(p, Phase::Base | Phase::Build | Phase::Peak);
    let ws = |w: usize| first_week.shift(7 * w as i32);
    let mut n = 0;
    let mut w = 0usize;
    while w < week as usize {
        if !loading(phases[w]) {
            w += 1;
            continue;
        }
        let first = w;
        while w < phases.len() && loading(phases[w]) {
            w += 1;
        }
        if w > week as usize {
            break;
        }
        let (from, to) = (ws(first), ws(w).shift(-1));
        let absorbed = match live {
            Some(l) if to < l.from => {
                let asked: f64 = asked[first..w].iter().sum();
                let ridden: f64 =
                    l.held.iter().filter(|h| h.rides && h.date >= from && h.date <= to).map(|h| h.tss).sum();
                let tired = l.settled.iter().any(|s| s.auto_note.is_some() && s.date >= from && s.date <= to);
                !tired && ridden >= ABSORBED * asked
            }
            _ => true,
        };
        n += u32::from(absorbed);
    }
    n
}

/// Whether a week's projection keeps the load rule: Form % at the end of each day from
/// `from` on (the form going into the next day) ≥ [`FORM_FLOOR_PCT`] + [`FLOOR_MARGIN`],
/// and CTL up by at most `ramp` over the week (`start`: the state the day before it).
fn load_holds(days: &[Fitness], start: Fitness, end: Fitness, from: Day, ramp: f64) -> bool {
    let pct: Vec<f64> = days.iter().filter(|f| f.date >= from).map(|f| form_pct(f.ctl - f.atl, f.ctl)).collect();
    let floor = pct.iter().all(|x| *x >= FORM_FLOOR_PCT + FLOOR_MARGIN);
    floor && end.ctl - start.ctl <= ramp + 1e-9
}

/// The largest target from `candidate` down, in steps of [`TARGET_STEP`], whose week
/// (`lay` gives its drafts) keeps [`load_holds`]; the smallest tried when none does.
#[allow(clippy::too_many_arguments)]
fn fit_target(
    ctx: &Ctx,
    candidate: f64,
    start: Fitness,
    held_week: &[Held],
    ws: Day,
    from: Day,
    ramp: f64,
    lay: impl Fn(f64) -> Vec<Draft>,
) -> (f64, Vec<Draft>) {
    let mut t = candidate;
    let mut k = 0;
    loop {
        let drafts = lay(t);
        let (days, end) = ctx.project_week(start, &drafts, held_week, ws);
        if k == TARGET_STEPS || load_holds(&days, start, end, from, ramp) {
            return (t, drafts);
        }
        t *= 1.0 - TARGET_STEP;
        k += 1;
    }
}

/// Fitness at the end of `from − 1`: the real one when known, else [`CurrentLoad`] the day
/// before the plan carried through the held rides. When the app had seen less than half of
/// what the plan starts from (rides outside it, nothing imported yet), the rider is taken
/// to be used to that load at the start: CTL and ATL at least `start_tss` / 7 then. Real
/// fitness, once known, is never floored.
pub(super) fn start_fitness(input: &GenInput, live: Option<&Live>, from: Day, start_tss: f64, data_tss: Option<f64>) -> Fitness {
    if let Some(f) = live.and_then(|l| l.fitness) {
        return f;
    }
    let seed = match data_tss {
        Some(d) if d >= 0.5 * start_tss => 0.0,
        _ => start_tss / 7.0,
    };
    let held: &[Held] = live.map_or(&[], |l| l.held);
    let start = input.request.start.shift(-1);
    let mut f = Fitness {
        date: start,
        ctl: input.current.ctl.max(seed),
        atl: input.current.atl.max(seed),
        ..Default::default()
    };
    while f.date < from.shift(-1) {
        f = projection::step(f, held_load(held, f.date.shift(1)));
    }
    f
}

/// Start of the generator's capacity warning.
const CAPACITY_WARNING: &str = "Your available time limits the load";

/// Generates a plan from the wizard's request (D-35, see the module docs and the contract).
pub fn generate(input: &GenInput) -> Result<PlanDraft, PlanError> {
    generate_from(input, None).map(|g| g.0)
}

/// [`generate`]; with `live`, the rest of a running plan: sessions are laid out only from
/// `live.from` on, around the settled days, and the load follows what was ridden. Also
/// returns the projected Form % going into each day laid out.
///
/// Two passes over the weeks ([`walk`]): the first decides which weeks recover
/// ([`plan_phases`]), the second lays the weeks out with those phases, the FTP tests placed.
///
/// - **Loading weeks** (D-53): from the level reached × (1 + the experience ramp), under
///   the ceiling (growing with the blocks absorbed) and at most [`STEP_MAX`] over the last
///   loading week; then lowered ([`fit_target`]) until the projected fitness keeps the form
///   floor and the ramp cap. The projection starts from the real fitness, so what was
///   ridden steers the weeks after it.
/// - **The current week** keeps its type, its key sessions and its target: what is left of
///   them is spread over the days left, between 60 % and 120 % of those days' normal share.
pub(super) fn generate_from(
    input: &GenInput,
    live: Option<&Live>,
) -> Result<(PlanDraft, BTreeMap<Day, f64>), PlanError> {
    let req = &input.request;
    let profile = &input.profile;
    if !req.grid.iter().any(DaySlot::is_ride) {
        return Err(PlanError::NoRideDays);
    }
    let first_week = req.start.week_start();
    let targets = req.targets();
    let n = match (targets.last(), &req.length) {
        (Some(e), _) => {
            if targets[0].date < req.start {
                return Err(PlanError::EventInPast);
            }
            let n = (e.date.week_start().since(first_week) / 7 + 1) as u32;
            if n < super::EVENT_WEEKS_RANGE.0 {
                return Err(PlanError::TooShort);
            }
            if n > super::EVENT_WEEKS_RANGE.1 {
                return Err(PlanError::TooLong);
            }
            n
        }
        (None, PlanLength::Weeks { weeks }) => {
            if *weeks < super::WEEKS_RANGE.0 {
                return Err(PlanError::TooShort);
            }
            if *weeks > super::WEEKS_RANGE.1 {
                return Err(PlanError::TooLong);
            }
            *weeks
        }
        // `targets` holds the event of an event plan.
        (None, PlanLength::Event { .. }) => return Err(PlanError::TooShort),
    };
    let week_of = |d: Day| (d.since(first_week) / 7) as u32;
    let skel = skeleton(n, &targets, first_week);
    let ramp = ramp_test();
    // Keys train for the races only in a plan with races (D-61).
    let race_targets: &[PlanEvent] = if req.events.is_empty() { &[] } else { &targets };
    let ctx_with = |phases: &[Phase]| Ctx {
        req,
        live,
        key_targets: key_targets(race_targets, phases, first_week),
        profile,
        recent_zones: input.recent_zones,
        ramp_tss: estimate_tss(&ramp),
        ramp_min: ramp.total_duration_s().div_ceil(60),
        targets: targets.clone(),
    };
    // The first pass knows only the weeks the races fix.
    let provisional: Vec<Phase> =
        (0..n as usize).map(|i| skel.fixed[i].unwrap_or_else(|| skel.provisional(i))).collect();
    let ctx1 = ctx_with(&provisional);

    let last_day = targets
        .last()
        .map_or(first_week.shift(7 * n as i32 - 1), |e| e.date);
    let from = live.map_or(req.start, |l| l.from.max(req.start));
    let held: &[Held] = live.map_or(&[], |l| l.held);
    let taken: BTreeSet<Day> = held.iter().map(|h| h.date).collect();
    // Days that can get a session.
    let ride_dates: Vec<Day> = (from.0..=last_day.0)
        .map(Day)
        .filter(|d| ctx1.slot(*d).is_ride() && !taken.contains(d))
        .collect();
    if ride_dates.is_empty() && live.is_none() {
        return Err(PlanError::NoRideDays);
    }

    // Fixed sessions: races, openers, tests.
    let mut specials: Vec<(Day, Special)> = Vec::new();
    for (i, e) in targets.iter().enumerate() {
        if e.date >= from && !taken.contains(&e.date) {
            specials.push((e.date, Special::Event(i)));
        }
    }
    // One race: up to six days before; several: the day or two before each.
    let reach = if req.events.is_empty() { 6 } else { 2 };
    for e in &targets {
        let busy = |d: &Day, sp: &[(Day, Special)]| sp.iter().any(|s| s.0 == *d);
        if let Some(o) = ride_dates
            .iter()
            .rev()
            .find(|d| **d < e.date && e.date.since(**d) <= reach && !busy(d, &specials))
        {
            specials.push((*o, Special::Openers));
        }
    }

    let hours_ref = profile.weekly_hours * 52.0;
    let data_tss = input
        .current
        .weekly_tss
        .filter(|t| t.is_finite() && *t > 0.0);
    // "How much you ride now" (wizard): at least that many hours' worth, even when the
    // app has seen fewer rides (rides outside the app, nothing imported yet).
    let stated = req
        .current_hours
        .filter(|h| h.is_finite() && *h > 0.0)
        .map(|h| h.min(MAX_CURRENT_HOURS) * TSS_PER_HOUR);
    let start_tss = match stated {
        Some(s) => data_tss.map_or(s, |d| d.max(s)),
        None => data_tss.unwrap_or(hours_ref),
    };
    let under = match stated {
        Some(_) => start_tss < 0.8 * hours_ref,
        None => input.current.weekly_tss.is_none_or(|t| t < 0.8 * hours_ref),
    };
    let best = input.current.best_weekly_tss.map_or(start_tss, |b| b.max(start_tss));
    // From before the plan, so riding it doesn't raise its own ceiling; it grows only with
    // the blocks the rider absorbs ([`absorbed_blocks`]).
    let start_ceiling = (LOAD_CEILING * best).max(best + LOAD_CEILING_STEP);
    let rule = LoadRule {
        start_tss,
        r: (experience_ramp(profile.experience) + if under { 0.02 } else { 0.0 }).min(0.10),
        start_ceiling,
        // Riding time: the starting ceiling's, past it the load grows through intensity.
        most_min: start_ceiling / CEILING_TSS_PER_HOUR * 60.0,
        ramp_max: ramp_cap(profile.experience),
        origin: start_fitness(input, live, from, start_tss, data_tss),
    };
    let tapers = skel.fixed.iter().map(|p| *p == Some(Phase::Taper)).collect();
    let mut race_weeks = vec![false; n as usize];
    for e in targets.iter().filter(|e| e.priority != super::Priority::C) {
        if let Some(r) = race_weeks.get_mut(week_of(e.date) as usize) {
            *r = true;
        }
    }
    let weeks_in = WeeksIn { first_week, n, from, last_day, ride_dates: &ride_dates, tapers, race_weeks };

    let phase_list = plan_phases(&ctx1, input, &rule, &weeks_in, &specials, &skel);

    if req.ftp_tests {
        let last = if targets.is_empty() { n - 1 } else { n - 2 };
        let first = match live {
            Some(_) => 0,
            None => ride_dates
                .iter()
                .find(|d| !specials.iter().any(|s| s.0 == **d))
                .map_or(0, |d| week_of(*d)),
        };
        // The closing test ends a recovery week of the second half (the middle week counts:
        // blocks of five leave a 12-week plan one recovery week, there), clear of the races.
        let closing = ((n - 1) / 2..=last).rev().find(|w| {
            let ws = first_week.shift(7 * *w as i32);
            phase_list[*w as usize] == Phase::Recovery
                && targets.iter().all(|e| {
                    let gap = e.date.since(ws.shift(6));
                    gap >= TEST_BEFORE_RACE || e.date.since(ws) < -7
                })
        });
        for w in [Some(first), closing.filter(|w| *w != first)].into_iter().flatten() {
            // A test already done, or moved by the rider, counts.
            let ws = first_week.shift(7 * w as i32);
            let tested = held
                .iter()
                .any(|h| h.rides && h.role == Role::Test && h.date.since(ws).abs() <= 10);
            if tested {
                continue;
            }
            let free = |d: &Day| {
                week_of(*d) == w && !ctx1.fresh(*d).0 && !specials.iter().any(|s| s.0 == *d)
            };
            // Week 1: at once. Later: after an easy start to the week.
            let day = ride_dates.iter().copied().find(|d| free(d) && (w == first || d.weekday() >= 3));
            if let Some(d) = day {
                specials.push((d, Special::Test));
            }
        }
    }

    let ctx = ctx_with(&phase_list);
    let walked = walk(&ctx, input, &rule, &weeks_in, &specials, &mut |i, _| phase_list[i]);
    let Walked { asked, drafts: drafts_all, capped_at, form_in, .. } = walked;

    // Formats of each kind's workouts, by date: the next one differs.
    let mut used: Vec<(Day, SessionKind, String)> = live
        .into_iter()
        .flat_map(|l| l.settled)
        .filter_map(|s| s.format_id.clone().map(|f| (s.date, s.kind.clone(), f)))
        .collect();
    let mut weeks = Vec::with_capacity(n as usize);
    let mut sessions: Vec<PlannedSession> = Vec::new();
    for (i, drafts) in drafts_all {
        let phase = phase_list[i as usize];
        let intensity = phase_intensity(phase, profile.experience);
        let mut tss_sum = 0.0;
        let mut min_sum = 0;
        for d in drafts {
            let target = d.target.map(|t| &ctx.targets[t]);
            let tss = (d.tss * 10.0).round() / 10.0;
            let mut s = PlannedSession {
                id: String::new(),
                updated_at: 0,
                deleted: false,
                plan_id: None,
                date: d.date,
                planned_date: d.date,
                role: d.role,
                kind: SessionKind::Workout { workout_kind: d.wk },
                title: d.wk.label().to_string(),
                duration_min: d.duration,
                target_tss: tss,
                intensity,
                workout: None,
                format_id: None,
                skipped: false,
                activity_id: None,
                eased_from: None,
                pinned: false,
                auto_note: None,
                for_event: target.map(PlanEvent::title),
                asked_tss: Some(tss),
                refused: Vec::new(),
                feedback: None,
            };
            match d.special {
                Some(Special::Test) => {
                    s.kind = SessionKind::FtpTest;
                    s.title = "Ramp test".into();
                    if input.with_workouts {
                        s.workout = Some(ramp.clone());
                    }
                }
                Some(Special::Event(t)) => {
                    s.kind = SessionKind::Event;
                    s.title = ctx.targets[t].title();
                    s.for_event = None;
                }
                _ => {
                    // A stored session that still fits stays as it is: the plan only
                    // changes when something changed.
                    used.sort_by_key(|u| u.0);
                    let same = || used.iter().filter(|u| u.1 == s.kind);
                    // The last two and, when the rider fixed it, the next one.
                    let mut recent: Vec<&str> =
                        same().rev().filter(|u| u.0 < s.date).map(|u| u.2.as_str()).take(2).collect();
                    let near = recent.first().copied();
                    if let Some(next) = same().find(|u| u.0 > s.date) {
                        recent.insert(recent.len().min(1), &next.2);
                    }
                    // A long ride's late efforts (D-53) reach the weeks still ahead: a stored
                    // long ride without them is laid out again, the current week's never.
                    let late = late_format(&d, phase);
                    let kept = live.and_then(|l| {
                        l.stored.iter().find(|o| {
                            still_fits(o, &s, l)
                                && late.is_none_or(|f| {
                                    o.format_id.as_deref() == Some(f) || d.date.week_start() <= l.from.week_start()
                                })
                        })
                    });
                    // One late format per phase: long rides share it, which is no repeat.
                    let repeats = late.is_none()
                        && kept.is_some_and(|o| o.format_id.is_some() && o.format_id.as_deref() == near);
                    let kept = kept.filter(|_| !repeats);
                    if let Some(o) = kept {
                        s = PlannedSession { id: String::new(), updated_at: 0, plan_id: None, ..o.clone() };
                    } else if input.with_workouts {
                        let goal = target.map_or(profile.goal, |t| t.kind.goal());
                        let g = build_workout(
                            d.wk,
                            d.duration,
                            intensity,
                            d.tss,
                            &input.rider,
                            &TrainingProfile { goal, ..profile.clone() },
                            derive(req.seed, d.date.0 as u64),
                            Some(Drill::of_day(d.date.0)),
                            &recent,
                            late_format(&d, phase),
                        );
                        s.target_tss = (g.tss * 10.0).round() / 10.0;
                        s.title = g.workout.name.clone();
                        s.format_id = Some(g.format_id);
                        s.workout = Some(g.workout);
                    }
                }
            }
            tss_sum += s.target_tss;
            min_sum += s.duration_min;
            if let Some(f) = &s.format_id {
                used.push((s.date, s.kind.clone(), f.clone()));
            }
            sessions.push(s);
        }
        weeks.push(PlanWeek {
            index: i + 1,
            start: first_week.shift(7 * i as i32),
            phase,
            target_tss: (tss_sum * 10.0f64).round() / 10.0,
            target_min: min_sum,
            asked_tss: Some((asked[i as usize] * 10.0).round() / 10.0),
        });
    }

    let mut warnings = Vec::new();
    if let Some(c) = capped_at {
        warnings.push(format!(
            "{CAPACITY_WARNING}: weekly TSS stops growing at about {}. Add time to the week grid to build further.",
            c.round()
        ));
    }
    if stated.is_none()
        && let Some(t) = data_tss
        && t < 0.5 * hours_ref
    {
        warnings.push(
            "Your recent training is well below your profile's hours: the plan starts from what you actually rode."
                .into(),
        );
    }
    let draft = PlanDraft {
        name: plan_name(req, n),
        weeks,
        sessions,
        warnings,
    };
    Ok((draft, form_in))
}

/// The load rule's settings for the whole plan.
struct LoadRule {
    start_tss: f64,
    /// Growth per loading week (experience ramp).
    r: f64,
    start_ceiling: f64,
    /// Most riding time a week (min), from the starting ceiling.
    most_min: f64,
    ramp_max: f64,
    /// Fitness at the end of `from − 1`.
    origin: Fitness,
}

/// The plan's weeks and the days that can get a session.
struct WeeksIn<'a> {
    first_week: Day,
    n: u32,
    from: Day,
    /// The plan's last day (its last race).
    last_day: Day,
    ride_dates: &'a [Day],
    /// The weeks the races make taper weeks ([`skeleton`]).
    tapers: Vec<bool>,
    /// The weeks holding a race that tapers (Main or Important).
    race_weeks: Vec<bool>,
}

/// One pass over the weeks ([`walk`]).
struct Walked {
    phases: Vec<Phase>,
    /// Each week's target as asked, before capacity.
    asked: Vec<f64>,
    drafts: Vec<(u32, Vec<Draft>)>,
    capped_at: Option<f64>,
    /// Projected Form % going into each day of the weeks laid out.
    form_in: BTreeMap<Day, f64>,
}

/// Pass 1 (D-35, D-53): which weeks load and which recover. Walks the weeks with the
/// projection ([`walk`], no FTP tests yet), deciding each week from the ones before it
/// ([`BlockRule`]); then names the loading weeks Base, Build, Peak ([`label`]). The weeks
/// up to the current one keep their stored phase.
fn plan_phases(
    ctx: &Ctx,
    input: &GenInput,
    rule: &LoadRule,
    w: &WeeksIn,
    specials: &[(Day, Special)],
    skel: &Skeleton,
) -> Vec<Phase> {
    let live = ctx.live;
    let current = live
        .and_then(|l| l.anchor)
        .map(|a| a.week_start.since(w.first_week))
        .filter(|d| *d >= 0)
        .map(|d| (d / 7) as usize);
    let stored: Vec<Option<Phase>> = (0..w.n as usize)
        .map(|i| {
            let l = live?;
            let ws = w.first_week.shift(7 * i as i32);
            let keeps = current.is_some_and(|c| i <= c) || ws.shift(6) < l.from;
            keeps.then(|| l.weeks.iter().find(|x| x.start == ws).map(|x| x.phase)).flatten()
        })
        .collect();
    let kept: Vec<bool> = stored.iter().map(Option::is_some).collect();
    // Loading weeks that keep their phase but ride 65 % of their asked load or less. Once
    // the current one counts, it holds for the week (the anchor keeps it).
    let sticky = live.and_then(|l| l.anchor).is_some_and(|a| a.light);
    let light: Vec<bool> = (0..w.n as usize)
        .map(|i| {
            let (Some(l), Some(p)) = (live, stored[i]) else {
                return false;
            };
            let ws = w.first_week.shift(7 * i as i32);
            loading(p) && (ridden_light(l, ws) || (sticky && current == Some(i)))
        })
        .collect();
    let mut blocks = BlockRule::new(
        skel,
        block_limits(input.profile.experience),
        stored,
        light,
        current,
        live.and_then(|l| l.anchor).map(|a| a.phases.as_slice()),
        (live.is_some_and(|l| l.tired), live.is_some_and(|l| l.fresh)),
    );
    let walked = walk(ctx, input, rule, w, specials, &mut |i, hist| blocks.decide(i, hist));
    label(&walked.phases, skel, &kept)
}

/// The week starting `ws` rides 65 % of its asked load or less: what was ridden and what
/// is left of it as laid out.
pub(super) fn ridden_light(l: &Live, ws: Day) -> bool {
    let in_week = |d: Day| d >= ws && d < ws.shift(7);
    let Some(asked) = l.weeks.iter().find(|x| x.start == ws).map(|x| x.asked_tss.unwrap_or(x.target_tss)) else {
        return false;
    };
    let held: f64 = l.held.iter().filter(|h| h.rides && in_week(h.date)).map(|h| h.tss).sum();
    let left: f64 =
        l.stored.iter().filter(|s| !s.skipped && s.date >= l.from && in_week(s.date)).map(|s| s.target_tss).sum();
    asked > 0.0 && held + left <= LIGHT_SHARE * asked
}

/// What [`walk`] carries from week to week.
#[derive(Clone)]
struct WalkState {
    /// The loading level reached (highest loading target).
    level: Option<f64>,
    /// TSS of the last loading week: planned, or asked when past.
    last_loading: Option<f64>,
    /// The target the next loading week steps from (at most `STEP_MAX` more).
    step_from: Option<f64>,
    /// Projected fitness at the end of the week before the one laid out.
    state: Option<Fitness>,
    phases: Vec<Phase>,
    hist: Vec<WeekLoad>,
    asked: Vec<f64>,
    capped_at: Option<f64>,
    drafts: Vec<(u32, Vec<Draft>)>,
    form_in: BTreeMap<Day, f64>,
    /// Ride days so far and how hard each was.
    prev_rides: BTreeMap<Day, u32>,
}

/// Lays the weeks out in order, each week's phase from `phase_of` (given the weeks before
/// it): the load rule for loading weeks, the share of the level for the light ones, and the
/// projection carried from week to week. A taper's loads are chosen when its first week
/// comes ([`taper_shares`]).
fn walk(
    ctx: &Ctx,
    input: &GenInput,
    rule: &LoadRule,
    w: &WeeksIn,
    specials: &[(Day, Special)],
    phase_of: &mut dyn FnMut(usize, &[WeekLoad]) -> Phase,
) -> Walked {
    let held: &[Held] = ctx.live.map_or(&[], |l| l.held);
    let mut st = WalkState {
        level: None,
        last_loading: None,
        step_from: None,
        state: None,
        phases: Vec::with_capacity(w.n as usize),
        hist: Vec::with_capacity(w.n as usize),
        asked: Vec::with_capacity(w.n as usize),
        capped_at: None,
        drafts: Vec::with_capacity(w.n as usize),
        form_in: BTreeMap::new(),
        prev_rides: held.iter().filter(|h| h.rides).map(|h| (h.date, h.hardness)).collect(),
    };
    let mut shares: BTreeMap<u32, f64> = BTreeMap::new();
    for i in 0..w.n {
        let phase = phase_of(i as usize, &st.hist);
        if phase == Phase::Taper && !shares.contains_key(&i) {
            shares.extend(taper_shares(ctx, input, rule, w, specials, &st, i));
        }
        lay_week(ctx, input, rule, w, specials, &mut st, i, phase, shares.get(&i).copied());
    }
    Walked {
        phases: st.phases,
        asked: st.asked,
        drafts: st.drafts,
        capped_at: st.capped_at,
        form_in: st.form_in,
    }
}

/// A taper week's load, as a share of the loading level: from this, the first one…
const TAPER_MOST: f64 = 0.70;
/// …down to this, the last one, by this much at a time.
const TAPER_LEAST: f64 = 0.40;
const TAPER_STEP: f64 = 0.05;
/// Projected Form % going into race day at least, and what a main race aims at.
const RACE_FORM: f64 = 10.0;
const MAIN_RACE_FORM: f64 = 15.0;

/// The race a taper week leads to: the highest-priority race in the last week of its run of
/// taper weeks ([`taper_run_end`]).
fn taper_race<'c>(ctx: &'c Ctx, w: &WeeksIn, i: u32) -> (u32, Option<&'c PlanEvent>) {
    let end = taper_run_end(&w.tapers, &w.race_weeks, i as usize) as u32;
    let race = ctx
        .targets
        .iter()
        .filter(|e| e.date.since(w.first_week).div_euclid(7) == end as i32)
        .min_by_key(|e| (e.priority, e.date));
    (end, race)
}

/// The taper's loads (share of the level per week, D-61), from week `i` to its race week:
/// non-increasing, from [`TAPER_MOST`] down to [`TAPER_LEAST`], the largest that brings
/// projected Form % going into race day to [`RACE_FORM`] (a main race [`MAIN_RACE_FORM`]).
/// Each candidate lays the weeks out from `st` and projects them. A week under way keeps
/// its load, and the ones after it stay at or under its share.
#[allow(clippy::too_many_arguments)]
fn taper_shares(
    ctx: &Ctx,
    input: &GenInput,
    rule: &LoadRule,
    w: &WeeksIn,
    specials: &[(Day, Special)],
    st: &WalkState,
    i: u32,
) -> Vec<(u32, f64)> {
    let (end, race) = taper_race(ctx, w, i);
    let weeks: Vec<u32> = (i..=end).collect();
    let level = st.level.unwrap_or(rule.start_tss).max(1.0);
    // The weeks that keep their load (past, or under way) and the share they carry.
    let kept: Vec<Option<f64>> = weeks.iter().map(|k| week_kept(ctx, w, *k).map(|a| a / level)).collect();
    let most = kept.iter().flatten().fold(TAPER_MOST, |m, f| m.min(*f)).max(TAPER_LEAST);
    let steps = ((most - TAPER_LEAST) / TAPER_STEP + 1e-9).floor() as usize;
    let values: Vec<f64> = (0..=steps).map(|s| most - s as f64 * TAPER_STEP).collect();
    let free = kept.iter().filter(|k| k.is_none()).count();
    // Non-increasing sequences over the free weeks, the largest load first.
    let mut seqs: Vec<Vec<usize>> = vec![Vec::new()];
    for _ in 0..free {
        seqs = seqs
            .into_iter()
            .flat_map(|s| {
                let from = s.last().copied().unwrap_or(0);
                (from..values.len()).map(move |v| {
                    let mut s = s.clone();
                    s.push(v);
                    s
                })
            })
            .collect();
    }
    seqs.sort_by_key(|s| (s.iter().sum::<usize>(), s.clone()));
    let as_shares = |s: &[usize]| -> Vec<(u32, f64)> {
        let mut free = s.iter();
        weeks
            .iter()
            .zip(&kept)
            .map(|(k, f)| (*k, f.unwrap_or_else(|| free.next().map_or(TAPER_LEAST, |v| values[*v]))))
            .collect()
    };
    let Some(race) = race else {
        return as_shares(seqs.first().map_or(&[], Vec::as_slice));
    };
    let aim = if race.priority == super::Priority::A { MAIN_RACE_FORM } else { RACE_FORM };
    let mut enough: Option<Vec<(u32, f64)>> = None;
    for s in &seqs {
        let shares = as_shares(s);
        let mut sim = st.clone();
        for (k, f) in &shares {
            lay_week(ctx, input, rule, w, specials, &mut sim, *k, Phase::Taper, Some(*f));
        }
        let Some(form) = sim.form_in.get(&race.date).copied() else {
            return shares;
        };
        if form >= aim {
            return shares;
        }
        if form >= RACE_FORM && enough.is_none() {
            enough = Some(shares);
        }
    }
    enough.unwrap_or_else(|| as_shares(seqs.last().map_or(&[], Vec::as_slice)))
}

/// The load a week keeps (askedTss): past, or under way (D-34).
fn week_kept(ctx: &Ctx, w: &WeeksIn, i: u32) -> Option<f64> {
    let l = ctx.live?;
    let ws = w.first_week.shift(7 * i as i32);
    let started = ws < w.from || l.held.iter().any(|h| h.date >= ws && h.date < ws.shift(7));
    started.then(|| l.weeks.iter().find(|x| x.start == ws)).flatten().map(|x| x.asked_tss.unwrap_or(x.target_tss))
}

/// Lays out week `i` in `phase` and carries `st` past it. `taper`: a taper week's share of
/// the level.
#[allow(clippy::too_many_arguments)]
fn lay_week(
    ctx: &Ctx,
    input: &GenInput,
    rule: &LoadRule,
    w: &WeeksIn,
    specials: &[(Day, Special)],
    st: &mut WalkState,
    i: u32,
    phase: Phase,
    taper: Option<f64>,
) {
    let live = ctx.live;
    let profile = &input.profile;
    let first_week = w.first_week;
    let from = w.from;
    let most_min = rule.most_min;
    let week_of = |d: Day| (d.since(first_week) / 7) as u32;
    let held: &[Held] = live.map_or(&[], |l| l.held);
    st.phases.push(phase);
    let ws = first_week.shift(7 * i as i32);
    let full_days: Vec<Day> = (0..7)
        .map(|d| ws.shift(d))
        .filter(|d| ctx.slot(*d).is_ride())
        .collect();
    let held_week: Vec<Held> = held.iter().filter(|h| week_of(h.date) == i && h.date >= ws).copied().collect();
    let held_tss: f64 = held_week.iter().filter(|h| h.rides).map(|h| h.tss).sum();
    let days: Vec<Day> = w
        .ride_dates
        .iter()
        .copied()
        .filter(|d| week_of(*d) == i)
        .collect();
    let sp: Vec<(Day, Special)> = specials
        .iter()
        .copied()
        .filter(|s| week_of(s.0) == i)
        .collect();
    let ahead: Vec<Day> = specials
        .iter()
        .filter(|s| week_of(s.0) == i + 1)
        .map(|s| s.0)
        .collect();
    let before: BTreeMap<Day, u32> =
        st.prev_rides.range(..ws).map(|(d, h)| (*d, *h)).collect();
    let little = st.level.unwrap_or(rule.start_tss) < ONE_KEY_TSS;
    let full = ctx.layout(phase, i + 1, ws, &full_days, &[], &before, &ahead, &[], little);
    let full_cap = capacity(ctx, &full);
    let loading = matches!(phase, Phase::Base | Phase::Build | Phase::Peak);
    // A taper keeps most of a loading week's rides (D-61), over the week's days other than
    // a race's (the race week of the plan's last race ends with it).
    let keep_rides = if phase == Phase::Taper {
        let usual = ctx.layout(Phase::Build, i + 1, ws, &full_days, &[], &before, &ahead, &[], little).len();
        let race = |d: Day| ctx.targets.iter().any(|e| e.date == d);
        let in_week = (0..7).map(|k| ws.shift(k)).filter(|d| *d <= w.last_day && !race(*d)).count();
        let rides_held = held_week.iter().filter(|h| h.rides).count();
        let keep = TAPER_RIDES * usual as f64 * in_week as f64 / 7.0;
        ((keep - 1e-9).ceil() as usize).saturating_sub(rides_held)
    } else {
        0
    };
    // Days before races carry less.
    let ease: f64 = if loading {
        (0..7).map(|d| ctx.fresh(ws.shift(d)).2).sum::<f64>() / 7.0
    } else {
        1.0
    };
    let blocks = if loading { absorbed_blocks(&st.phases, i, first_week, &st.asked, live) } else { 0 };
    let bonus = intensity_bonus(blocks);
    // Capacity-bound (days off): the week doesn't lower the ones after it.
    let mut short = false;
    let target = match phase {
        Phase::Base | Phase::Build | Phase::Peak => {
            let ceiling = (rule.start_ceiling * CEILING_GROWTH.powi(blocks as i32))
                .min(CEILING_GROWTH_MAX * rule.start_ceiling);
            let mut l = st.level.map_or(rule.start_tss, |l| l * (1.0 + rule.r)).min(ceiling);
            if l > full_cap {
                l = full_cap;
                short = true;
                if ease >= 1.0 {
                    st.capped_at.get_or_insert(full_cap);
                }
            }
            st.step_from.map_or(l, |s| l.min((1.0 + STEP_MAX) * s))
        }
        Phase::Recovery => {
            let share = RECOVERY_SHARE * st.level.unwrap_or(rule.start_tss);
            st.last_loading.map_or(share, |w| share.min(RECOVERY_MOST * w))
        }
        Phase::Taper => taper.unwrap_or(TAPER_LEAST) * st.level.unwrap_or(rule.start_tss),
    };
    // The loading level reached and the target the next loading week steps from, both
    // before the days around a race are eased.
    let reached = |st: &mut WalkState, t: f64| {
        st.level = Some(st.level.map_or(t, |l| l.max(t)));
        st.step_from = Some(if short { st.step_from.map_or(t, |s| s.max(t)) } else { t });
    };
    let week_load = |t: Option<f64>| WeekLoad { target: t.filter(|_| loading), short };
    let past = live.is_some() && ws.shift(6) < from;
    if past {
        // What the plan asked of it (real fitness carries what was ridden).
        let was = live
            .and_then(|l| l.weeks.iter().find(|w| w.start == ws))
            .map_or(target * ease, |w| w.asked_tss.unwrap_or(w.target_tss));
        if loading {
            reached(st, was / ease);
            st.last_loading = Some(was);
        }
        st.hist.push(week_load(Some(was / ease)));
        st.asked.push(was);
        st.drafts.push((i, Vec::new()));
        return;
    }
    let drafts =
        ctx.layout(phase, i + 1, ws, &days, &sp, &st.prev_rides, &ahead, &held_week, little);
    let running = live.is_some() && (ws < from || !held_week.is_empty());
    // Projected fitness the day before the week: the real one goes back through the
    // days of the week already ridden.
    let start = st.state.unwrap_or_else(|| back_to(rule.origin, ws.shift(-1), &held_week));
    let lay = |week_target: f64| {
        let mut drafts = drafts.clone();
        let mut full = full.clone();
        let cap = capacity(ctx, &drafts);
        let fixed: f64 = drafts
            .iter()
            .filter(|d| d.fixed() && !matches!(d.special, Some(Special::Event(_))))
            .map(|d| d.tss)
            .sum();
        let held_min = (held_tss / TSS_PER_HOUR * 60.0).min(most_min);
        let e = profile.experience;
        let target = if running {
            let weight = |v: &[Draft]| {
                v.iter().filter(|d| !d.fixed()).map(|d| d.weight()).sum::<f64>()
            };
            shape(&mut full, week_target, week_target, most_min, phase, e, 0);
            let mut left = drafts.clone();
            shape(&mut left, week_target, week_target, most_min, phase, e, keep_rides);
            let share = week_target * (weight(&left) / weight(&full).max(1.0)).min(1.0);
            (week_target - held_tss).clamp(0.6 * share, 1.2 * share).min(cap)
        } else {
            week_target.min(cap)
        };
        shape(&mut drafts, target - fixed, week_target, most_min - held_min, phase, e, keep_rides);
        distribute(&mut drafts, target - fixed, phase, bonus);
        drafts
    };
    // A week under way keeps the target it had when it began (a taper week too).
    let kept = live
        .filter(|_| running)
        .and_then(|l| l.weeks.iter().find(|w| w.start == ws))
        .and_then(|w| w.asked_tss.or(Some(w.target_tss)));
    let drafts = if let (true, Some(a)) = (loading || phase == Phase::Taper, kept) {
        if loading {
            reached(st, a / ease);
        }
        st.hist.push(week_load(Some(a / ease)));
        st.asked.push(a);
        lay(a)
    } else if loading {
        let (t, _) = fit_target(ctx, target, start, &held_week, ws, from, rule.ramp_max, |t| lay(t * ease));
        // Stored to 0.1 TSS: laid out from the stored value, as once the week is under way.
        let a = (t * ease * 10.0).round() / 10.0;
        reached(st, a / ease);
        st.hist.push(week_load(Some(a / ease)));
        st.asked.push(a);
        lay(a)
    } else {
        // A taper week asks no more than its sessions can carry (that is what it keeps once
        // under way). Stored to 0.1 TSS, as above.
        let most = match phase {
            Phase::Taper => capacity(ctx, &drafts) + if running { held_tss } else { 0.0 },
            _ => f64::INFINITY,
        };
        let a = (target.min(most) * 10.0).round() / 10.0;
        st.hist.push(week_load(None));
        st.asked.push(a);
        lay(a)
    };
    let (days, end) = ctx.project_week(start, &drafts, &held_week, ws);
    for f in std::iter::once(&start).chain(&days) {
        st.form_in.insert(f.date.shift(1), form_pct(f.ctl - f.atl, f.ctl));
    }
    st.state = Some(end);
    st.prev_rides.extend(drafts.iter().map(|d| (d.date, d.hardness())));
    if loading {
        let planned: f64 = drafts.iter().filter(|d| !matches!(d.special, Some(Special::Event(_)))).map(|d| d.tss).sum();
        st.last_loading = Some(held_tss + planned);
    }
    st.drafts.push((i, drafts));
}

/// The plan's name: its main race (and how many others), else the goal and length.
pub(super) fn plan_name(req: &PlanRequest, weeks: u32) -> String {
    let targets = req.targets();
    let main = targets.iter().min_by_key(|e| (e.priority, e.date));
    match main.and_then(|e| e.clean_name().map(|n| (n, targets.len() - 1))) {
        Some((name, 0)) => name.to_string(),
        Some((name, n)) => format!("{name} + {n} race{}", if n == 1 { "" } else { "s" }),
        None => format!("{} · {} weeks", req.goal.label(), weeks),
    }
}

/// Whether stored session `o` still does what the freshly laid out `s` asks for.
fn still_fits(o: &PlannedSession, s: &PlannedSession, live: &Live) -> bool {
    let slot = live.slot;
    // The current week's load moves a little with each ride.
    let near = if s.date.week_start() == live.from.week_start() { 0.12 } else { 0.06 };
    let (Some(a), Some(b)) = (o.asked_tss, s.asked_tss) else {
        return false;
    };
    o.date == s.date
        && o.workout.is_some()
        && o.eased_from.is_none()
        && o.role == s.role
        && o.kind == s.kind
        && o.intensity == s.intensity
        && o.for_event == s.for_event
        && o.duration_min.abs_diff(s.duration_min) <= 15
        && o.duration_min <= slot(o.date).min().max(30)
        && (a - b).abs() <= (near * b).max(5.0)
}

// ---------------------------------------------------------------------------
// Races (D-61)
// ---------------------------------------------------------------------------

/// The race each key session trains for and its kind, by week (two key slots; a third
/// repeats the first). Races still ahead share the keys by priority (4 : 2 : 1), twice as
/// much in a race's last three weeks, always the one most owed.
fn key_targets(
    events: &[PlanEvent],
    phases: &[Phase],
    first_week: Day,
) -> Vec<[Option<(usize, K)>; 3]> {
    let mut owed = vec![0.0f64; events.len()];
    let mut used = vec![0usize; events.len()];
    let mut out = Vec::with_capacity(phases.len());
    for (w, phase) in phases.iter().enumerate() {
        let ws = first_week.shift(7 * w as i32);
        let mut row: [Option<(usize, K)>; 3] = [None; 3];
        let weights: Vec<f64> = events
            .iter()
            .map(|e| {
                if e.date < ws {
                    return 0.0;
                }
                let near = if e.date.since(ws) <= 21 { 2.0 } else { 1.0 };
                e.priority.weight() * near
            })
            .collect();
        let sum: f64 = weights.iter().sum();
        if sum > 0.0 && matches!(phase, Phase::Base | Phase::Build | Phase::Peak) {
            for slot in 0..2 {
                for (o, w) in owed.iter_mut().zip(&weights) {
                    *o += w / sum;
                }
                let Some(t) = (0..events.len())
                    .filter(|i| weights[*i] > 0.0)
                    .max_by(|a, b| owed[*a].total_cmp(&owed[*b]).then(b.cmp(a)))
                else {
                    break;
                };
                owed[t] -= 1.0;
                let kinds = events[t].kind.key_kinds(*phase);
                let mut k = kinds[used[t] % kinds.len()];
                if slot == 1 && row[0].is_some_and(|r| r.1 == k) && kinds.len() > 1 {
                    k = kinds[(used[t] + 1) % kinds.len()];
                }
                used[t] += 1;
                row[slot] = Some((t, k));
            }
            row[2] = row[0];
        }
        out.push(row);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(i: i32, role: Role, wk: K, duration: u32) -> Draft {
        Draft { date: Day(20_000 + i), role, wk, special: None, duration, tss: 0.0, target: None }
    }

    /// A share just short of the slot at the band's low IF rounds to the nearest 15 min:
    /// a 1 h slot stays 1 h, not 45 min.
    #[test]
    fn short_share_rounds_to_nearest_quarter_hour() {
        let week = |today: u32| {
            vec![
                draft(0, Role::Easy, K::Endurance, today),
                draft(1, Role::Key, K::SweetSpot, 90),
                draft(2, Role::Easy, K::Endurance, 90),
                draft(3, Role::Key, K::Threshold, 90),
                draft(5, Role::Long, K::Endurance, 180),
                draft(6, Role::Easy, K::Endurance, 90),
            ]
        };
        let mut v = week(60);
        distribute(&mut v, 380.0, Phase::Base, 0.0);
        assert_eq!(v[0].duration, 60);
        let mut v = week(75);
        distribute(&mut v, 380.0, Phase::Base, 0.0);
        assert_eq!(v[0].duration, 75);
        // Well short still shortens: 300 TSS over the week leaves ~40 min at IF 0.55.
        let mut v = week(60);
        distribute(&mut v, 300.0, Phase::Base, 0.0);
        assert_eq!(v[0].duration, 45);
    }

    /// Each absorbed block raises a key's IF top by 0.01, 0.03 at most, never past its
    /// kind's band; easy rides keep theirs.
    #[test]
    fn intensity_bonus_raises_key_tops_within_their_band() {
        assert_eq!(intensity_bonus(0), 0.0);
        assert!((intensity_bonus(2) - 0.02).abs() < 1e-12);
        assert!((intensity_bonus(7) - 0.03).abs() < 1e-12);
        let key = draft(0, Role::Key, K::SweetSpot, 90);
        assert!((if_band(&key, Phase::Build, 0.02).1 - 0.86).abs() < 1e-9);
        assert_eq!(if_band(&key, Phase::Peak, 0.03).1, 0.88);
        let easy = draft(1, Role::Easy, K::Endurance, 90);
        assert_eq!(if_band(&easy, Phase::Build, 0.03), session_if_band(K::Endurance));
        // A taper's keys keep the peak's top (D-61), recovery weeks stay at 0.80.
        let short = draft(2, Role::Key, K::Vo2max, 60);
        assert_eq!(if_band(&short, Phase::Taper, 0.0).1, 0.86);
        assert_eq!(if_band(&short, Phase::Recovery, 0.0).1, 0.80);
    }
}
