//! Workout auto-generator.
//!
//! Our own design, inspired only by the ideas of
//! zwo-workout-builder (rider level, seeded PRNG, warm-up → openers → interval
//! format closest to a work dose → filler → cool-down). No code or data from
//! that project is used (D-05): the format library and the work-dose table
//! below are ours.
//!
//! Entry points:
//! - [`generate`]: the best single workout for a request.
//! - [`generate_options`]: three options with different interval formats.
//! - [`swap`]: a replacement for one option card, avoiding the formats shown.
//!
//! Every function is deterministic: the same request (seed included) always
//! gives the same result. Power values are fractions of FTP.
//!
//! With a [`TrainingProfile`] (D-32) in the request: [`pick_kind`] weighs the kinds by
//! goal, weak spots, rider type, hours and experience; formats that train the goal's
//! abilities or the weak spots rank higher; low-cadence formats need a climbing/gravel
//! goal or the weak spot; with the profile's cadence drills on, some easy rides get
//! spin drills, some force drills and the rest none (see [`Drill`]; D-46,
//! [`crate::workout::indoor_form`]); "maintain fitness" lowers the work dose; each option
//! says why it was chosen ([`GenOption::why`]).
//!
//! The workout is the neutral, outdoor-ready form (D-46): open warm-up and cool-down
//! (free-ride steps), no ramps, intervals as intervals.

use serde::{Deserialize, Serialize};

use crate::profile::{Experience, Goal, TrainingProfile, WeakSpot};
use crate::workout::{Block, BlockKind, Workout, estimate_tss};

// ---------------------------------------------------------------------------
// Public types
// ---------------------------------------------------------------------------

/// What the generated workout trains.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkoutKind {
    Recovery,
    Endurance,
    Tempo,
    SweetSpot,
    Threshold,
    Vo2max,
    /// Anaerobic capacity and sprints.
    Anaerobic,
    /// A main set combining two intensities.
    Mixed,
    /// Short pre-race / pre-test session: easy riding with a few sharp efforts.
    Openers,
}

impl WorkoutKind {
    pub const ALL: [WorkoutKind; 9] = [
        WorkoutKind::Recovery,
        WorkoutKind::Endurance,
        WorkoutKind::Tempo,
        WorkoutKind::SweetSpot,
        WorkoutKind::Threshold,
        WorkoutKind::Vo2max,
        WorkoutKind::Anaerobic,
        WorkoutKind::Mixed,
        WorkoutKind::Openers,
    ];

    /// Display label.
    pub fn label(self) -> &'static str {
        match self {
            WorkoutKind::Recovery => "Recovery",
            WorkoutKind::Endurance => "Endurance",
            WorkoutKind::Tempo => "Tempo",
            WorkoutKind::SweetSpot => "Sweet spot",
            WorkoutKind::Threshold => "Threshold",
            WorkoutKind::Vo2max => "VO2max",
            WorkoutKind::Anaerobic => "Anaerobic",
            WorkoutKind::Mixed => "Mixed",
            WorkoutKind::Openers => "Openers",
        }
    }

    /// Tag written on generated workouts.
    pub fn slug(self) -> &'static str {
        match self {
            WorkoutKind::Recovery => "recovery",
            WorkoutKind::Endurance => "endurance",
            WorkoutKind::Tempo => "tempo",
            WorkoutKind::SweetSpot => "sweet_spot",
            WorkoutKind::Threshold => "threshold",
            WorkoutKind::Vo2max => "vo2max",
            WorkoutKind::Anaerobic => "anaerobic",
            WorkoutKind::Mixed => "mixed",
            WorkoutKind::Openers => "openers",
        }
    }

    /// The kind of a [`WorkoutKind::slug`].
    pub fn from_slug(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.slug() == s)
    }

    /// The kind tag of a generated workout (`["generated", "<slug>"]`), if any.
    pub fn from_tags(tags: &[String]) -> Option<Self> {
        if !tags.iter().any(|t| t == "generated") {
            return None;
        }
        tags.iter().find_map(|t| Self::from_slug(t))
    }

    /// Power band (fraction of FTP, inclusive) of the main-set efforts.
    /// Built on `zones::ZONE_LIMITS` (Z1 ≤ 0.55, Z2 ≤ 0.75, Z3 ≤ 0.90,
    /// Z4 ≤ 1.05, Z5 ≤ 1.20, Z6 above); sweet spot straddles Z3/Z4, threshold allows
    /// 5 % overs for over-unders, mixed and openers span several zones.
    pub fn band(self) -> (f64, f64) {
        match self {
            WorkoutKind::Recovery => (0.50, 0.57),
            WorkoutKind::Endurance => (0.56, 0.75),
            WorkoutKind::Tempo => (0.76, 0.90),
            WorkoutKind::SweetSpot => (0.84, 0.97),
            WorkoutKind::Threshold => (0.90, 1.10),
            WorkoutKind::Vo2max => (1.06, 1.30),
            WorkoutKind::Anaerobic => (1.25, 1.80),
            WorkoutKind::Mixed => (0.76, 1.30),
            WorkoutKind::Openers => (0.95, 1.50),
        }
    }

    fn hard(self) -> bool {
        matches!(
            self,
            WorkoutKind::Threshold | WorkoutKind::Vo2max | WorkoutKind::Mixed
        )
    }
}

/// The rider the workout is generated for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RiderProfile {
    pub ftp_w: f64,
    pub weight_kg: f64,
    /// Typical riding hours per week.
    #[serde(default)]
    pub weekly_hours: f64,
    /// Years of structured training.
    #[serde(default)]
    pub years_training: f64,
    /// Explicit level 1–5; derived from the other fields when `None`.
    #[serde(default)]
    pub level: Option<u8>,
}

impl Default for RiderProfile {
    fn default() -> Self {
        RiderProfile {
            ftp_w: 200.0,
            weight_kg: 70.0,
            weekly_hours: 6.0,
            years_training: 2.0,
            level: None,
        }
    }
}

fn unit(v: f64, lo: f64, hi: f64) -> f64 {
    ((v - lo) / (hi - lo)).clamp(0.0, 1.0)
}

impl RiderProfile {
    /// Training "hardness" in 0..=1: 50 % W/kg (1.5 → 4.5), 30 % weekly hours
    /// (2 → 14 h), 20 % experience (0 → 8 years).
    pub fn hardness(&self) -> f64 {
        let wkg = if self.ftp_w > 0.0 && self.weight_kg > 0.0 {
            unit(self.ftp_w / self.weight_kg, 1.5, 4.5)
        } else {
            0.4
        };
        0.5 * wkg
            + 0.3 * unit(self.weekly_hours, 2.0, 14.0)
            + 0.2 * unit(self.years_training, 0.0, 8.0)
    }

    /// Level 1–5 (explicit, or `1 + round(4 × hardness)`).
    pub fn level(&self) -> u8 {
        match self.level {
            Some(l) => l.clamp(1, 5),
            None => 1 + (self.hardness() * 4.0).round() as u8,
        }
    }

    /// Weekly hours and years of training taken from the training profile.
    pub fn with_training(mut self, p: &TrainingProfile) -> Self {
        self.weekly_hours = p.weekly_hours;
        self.years_training = p.experience.years();
        self
    }
}

/// A generation request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GenRequest {
    pub kind: WorkoutKind,
    /// Total duration in minutes (clamped to 15–360).
    pub duration_min: u32,
    /// 1 (easy) … 5 (hard); moves targets within the kind's band and the work dose.
    pub intensity: u8,
    pub rider: RiderProfile,
    pub seed: u64,
    /// When set, intensity and work dose are adjusted to land within ±10 %.
    #[serde(default)]
    pub target_tss: Option<f64>,
    /// The rider's training profile (D-32). When set, it also provides the rider's
    /// weekly hours and experience (overriding `rider`), biases the formats, adds
    /// cadence drills on request and fills [`GenOption::why`]. `None`: the plain generator.
    #[serde(default)]
    pub profile: Option<TrainingProfile>,
    /// Drill of an easy ride, when the profile wants drills. `None`: drawn from the seed
    /// (a plan passes [`Drill::of_day`] instead, so neighbouring rides differ).
    #[serde(default)]
    pub drill: Option<Drill>,
}

/// What an easy ride (recovery, endurance) adds when the profile's drills are on.
/// Most rides get nothing: the drills are there for variety.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Drill {
    None,
    /// Low cadence, seated (60–70 rpm).
    Force,
    /// 1-min spin-ups at 100–110 rpm.
    Spin,
}

impl Drill {
    /// The drill of a plan's easy ride on a local day (days since 1970): two days in five
    /// have one, never two days running; the five-day cycle drifts across the week.
    pub fn of_day(day: i32) -> Drill {
        match day.rem_euclid(5) {
            0 => Drill::Spin,
            2 => Drill::Force,
            _ => Drill::None,
        }
    }
}

/// One generated option (one card in the UI).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GenOption {
    /// Interval format used for the main set (stable id).
    pub format_id: String,
    pub workout: Workout,
    /// Estimated TSS of `workout`.
    pub tss: f64,
    /// False when `target_tss` was given but could not be reached within ±10 %.
    pub target_met: bool,
    /// Why this option suits the profile ("For your goal: Raise FTP · works your weak
    /// spot: Sustained power"); empty without a profile.
    #[serde(default)]
    pub why: String,
}

// ---------------------------------------------------------------------------
// PRNG (SplitMix64)
// ---------------------------------------------------------------------------

/// Small seeded PRNG (SplitMix64) so results are reproducible without a dependency.
#[derive(Debug, Clone)]
pub struct SplitMix64(u64);

impl SplitMix64 {
    pub fn new(seed: u64) -> Self {
        SplitMix64(seed)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in [0, 1).
    pub fn next_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Derives an independent seed from a seed and a salt.
pub(crate) fn derive(seed: u64, salt: u64) -> u64 {
    SplitMix64::new(seed ^ salt.wrapping_mul(0xD1B5_4A32_D192_ED03)).next_u64()
}

// ---------------------------------------------------------------------------
// Format library (ours)
// ---------------------------------------------------------------------------

/// What happens between the "on" efforts of a piece.
#[derive(Debug, Clone, Copy)]
enum Off {
    /// Easy recovery (Z1).
    Easy,
    /// Still work, at this power range (over-unders, floats, drills).
    Work(f64, f64),
}

/// A repeated unit of a main set: `sets` × (`reps` × (on, off)), with
/// `set_rest_s` easy riding between sets.
#[derive(Debug, Clone, Copy)]
struct Piece {
    on_s: u32,
    /// Power range of the effort: `x = 0` → `.0`, `x = 1` → `.1`.
    on: (f64, f64),
    off_s: u32,
    off: Off,
    reps: (u32, u32),
    sets: (u32, u32),
    set_rest_s: u32,
    cadence: Option<u16>,
}

const fn p(on_s: u32, lo: f64, hi: f64, off_s: u32, reps_min: u32, reps_max: u32) -> Piece {
    Piece {
        on_s,
        on: (lo, hi),
        off_s,
        off: Off::Easy,
        reps: (reps_min, reps_max),
        sets: (1, 1),
        set_rest_s: 0,
        cadence: None,
    }
}

impl Piece {
    const fn sets(mut self, min: u32, max: u32, rest_s: u32) -> Self {
        self.sets = (min, max);
        self.set_rest_s = rest_s;
        self
    }
    const fn work_off(mut self, lo: f64, hi: f64) -> Self {
        self.off = Off::Work(lo, hi);
        self
    }
    const fn cad(mut self, rpm: u16) -> Self {
        self.cadence = Some(rpm);
        self
    }
    fn work_per_rep(&self) -> u32 {
        match self.off {
            Off::Easy => self.on_s,
            Off::Work(..) => self.on_s + self.off_s,
        }
    }
}

/// An interval format. `label` placeholders: `{r}` reps of piece 1, `{s}` its
/// sets, `{n}` its total reps, `{sm}` minutes per set, `{r2}` reps of piece 2,
/// `{d}` total ride minutes.
#[derive(Debug)]
struct Format {
    id: &'static str,
    kind: WorkoutKind,
    label: &'static str,
    pieces: &'static [Piece],
    /// Easy riding between pieces.
    gap_s: u32,
    /// Efforts in the last third of the ride, easy before them (a plan's long ride, D-53):
    /// never offered by the pickers.
    late: bool,
}

impl Format {
    const fn late(mut self) -> Self {
        self.late = true;
        self
    }
}

const fn f(
    id: &'static str,
    kind: WorkoutKind,
    label: &'static str,
    pieces: &'static [Piece],
) -> Format {
    Format {
        id,
        kind,
        label,
        pieces,
        gap_s: 240,
        late: false,
    }
}

use WorkoutKind as K;

static FORMATS: &[Format] = &[
    // Recovery: 50–57 % (D-49).
    f("rec-steady", K::Recovery, "{d} min easy spin", &[]),
    f(
        "rec-firm",
        K::Recovery,
        "easy, {r}×3 min a touch firmer",
        &[p(180, 0.55, 0.57, 420, 1, 6).work_off(0.50, 0.52)],
    ),
    f(
        "rec-steps",
        K::Recovery,
        "easy steps",
        &[p(300, 0.55, 0.57, 300, 1, 5).work_off(0.50, 0.52)],
    ),
    // Endurance: Z2.
    f("end-steady", K::Endurance, "{d} min steady", &[]),
    f(
        "end-upper",
        K::Endurance,
        "{r}×10 min upper Z2",
        &[p(600, 0.70, 0.75, 300, 1, 6).work_off(0.60, 0.66)],
    ),
    f(
        "end-lowcad",
        K::Endurance,
        "{r}×3 min low cadence",
        &[p(180, 0.66, 0.74, 180, 2, 10).work_off(0.58, 0.64).cad(70)],
    ),
    // The long ride's late efforts (Build, Peak): the last third, after two hours of Z2.
    f(
        "end-late-ss",
        K::Endurance,
        "{r}×10 min late sweet spot",
        &[p(600, 0.88, 0.94, 300, 2, 3)],
    )
    .late(),
    f(
        "end-late-thr",
        K::Endurance,
        "{r}×9 min late threshold",
        &[p(540, 0.95, 1.02, 300, 2, 2)],
    )
    .late(),
    // Tempo: Z3.
    f(
        "tempo-20",
        K::Tempo,
        "{r}×20 min",
        &[p(1200, 0.76, 0.90, 300, 1, 4)],
    ),
    f(
        "tempo-10",
        K::Tempo,
        "{r}×10 min",
        &[p(600, 0.78, 0.90, 180, 1, 7)],
    ),
    f(
        "tempo-30",
        K::Tempo,
        "{r}×30 min",
        &[p(1800, 0.76, 0.88, 300, 1, 3)],
    ),
    f(
        "tempo-5",
        K::Tempo,
        "{r}×5 min",
        &[p(300, 0.80, 0.90, 60, 2, 10)],
    ),
    f(
        "tempo-lowcad",
        K::Tempo,
        "{r}×6 min low-cadence tempo",
        &[p(360, 0.78, 0.90, 120, 2, 9).cad(65)],
    ),
    // Sweet spot.
    f(
        "ss-15",
        K::SweetSpot,
        "{r}×15 min",
        &[p(900, 0.86, 0.94, 300, 1, 4)],
    ),
    f(
        "ss-20",
        K::SweetSpot,
        "{r}×20 min",
        &[p(1200, 0.85, 0.92, 300, 1, 3)],
    ),
    f(
        "ss-10",
        K::SweetSpot,
        "{r}×10 min",
        &[p(600, 0.88, 0.96, 180, 1, 6)],
    ),
    f(
        "ss-6",
        K::SweetSpot,
        "{r}×6 min",
        &[p(360, 0.88, 0.97, 120, 2, 8)],
    ),
    f(
        "ss-floats",
        K::SweetSpot,
        "{s}×{sm} min floats",
        &[p(240, 0.84, 0.88, 120, 2, 3)
            .work_off(0.92, 0.97)
            .sets(1, 4, 240)],
    ),
    // Threshold.
    f(
        "thr-20",
        K::Threshold,
        "{r}×20 min",
        &[p(1200, 0.92, 0.99, 300, 1, 3)],
    ),
    f(
        "thr-12",
        K::Threshold,
        "{r}×12 min",
        &[p(720, 0.94, 1.02, 240, 1, 4)],
    ),
    f(
        "thr-8",
        K::Threshold,
        "{r}×8 min",
        &[p(480, 0.96, 1.03, 180, 2, 6)],
    ),
    f(
        "thr-5",
        K::Threshold,
        "{r}×5 min",
        &[p(300, 0.98, 1.05, 180, 2, 8)],
    ),
    f(
        "thr-ou",
        K::Threshold,
        "{s}×{sm} min over-unders",
        &[p(60, 1.03, 1.10, 120, 3, 3)
            .work_off(0.90, 0.95)
            .sets(1, 5, 240)],
    ),
    // VO2max.
    f(
        "vo2-3",
        K::Vo2max,
        "{r}×3 min",
        &[p(180, 1.08, 1.18, 180, 3, 8)],
    ),
    f(
        "vo2-4",
        K::Vo2max,
        "{r}×4 min",
        &[p(240, 1.06, 1.15, 240, 3, 6)],
    ),
    f(
        "vo2-5",
        K::Vo2max,
        "{r}×5 min",
        &[p(300, 1.06, 1.12, 300, 2, 5)],
    ),
    f(
        "vo2-2",
        K::Vo2max,
        "{r}×2 min",
        &[p(120, 1.10, 1.20, 120, 4, 10)],
    ),
    f(
        "vo2-3030",
        K::Vo2max,
        "{s}×{r}×30/30 s",
        &[p(30, 1.15, 1.30, 30, 6, 12).sets(1, 4, 300)],
    ),
    f(
        "vo2-4020",
        K::Vo2max,
        "{s}×{r}×40/20 s",
        &[p(40, 1.12, 1.25, 20, 6, 10).sets(1, 4, 300)],
    ),
    // Anaerobic / sprints.
    f(
        "ana-1",
        K::Anaerobic,
        "{r}×1 min",
        &[p(60, 1.25, 1.40, 180, 3, 10)],
    ),
    f(
        "ana-30",
        K::Anaerobic,
        "{r}×30 s",
        &[p(30, 1.40, 1.60, 270, 4, 12)],
    ),
    f(
        "ana-sprint",
        K::Anaerobic,
        "{r}×15 s sprints",
        &[p(15, 1.60, 1.80, 285, 3, 10).cad(105)],
    ),
    f(
        "ana-2040",
        K::Anaerobic,
        "{s}×{r}×20/40 s",
        &[p(20, 1.30, 1.50, 40, 5, 10).sets(1, 3, 300)],
    ),
    // Mixed.
    f(
        "mix-ss-vo2",
        K::Mixed,
        "{r}×10 min SS + {r2}×2 min VO2",
        &[p(600, 0.86, 0.94, 180, 1, 3), p(120, 1.10, 1.20, 120, 2, 6)],
    ),
    f(
        "mix-thr-3030",
        K::Mixed,
        "{r}×8 min + {r2}×30/30 s",
        &[p(480, 0.90, 1.00, 180, 1, 3), p(30, 1.15, 1.30, 30, 3, 10)],
    ),
    f(
        "mix-tempo-3030",
        K::Mixed,
        "{r}×6 min tempo + {r2}×30/30 s",
        &[p(360, 0.80, 0.88, 120, 1, 3), p(30, 1.15, 1.30, 30, 4, 10)],
    ),
    f(
        "mix-surges",
        K::Mixed,
        "tempo with {n} surges",
        &[p(30, 1.15, 1.25, 270, 3, 12)
            .work_off(0.80, 0.87)
            .sets(1, 3, 180)],
    ),
    Format {
        id: "mix-pyramid",
        kind: K::Mixed,
        label: "1-2-3-2-1 min pyramid",
        pieces: &[
            p(60, 1.15, 1.25, 60, 1, 1),
            p(120, 1.10, 1.20, 120, 1, 1),
            p(180, 1.05, 1.12, 180, 1, 1),
            p(120, 1.10, 1.20, 120, 1, 1),
            p(60, 1.15, 1.25, 60, 1, 1),
        ],
        gap_s: 0,
        late: false,
    },
    // Openers.
    f(
        "open-classic",
        K::Openers,
        "{r}×1 min + {r2}×15 s",
        &[p(60, 1.00, 1.05, 120, 2, 3), p(15, 1.30, 1.50, 165, 2, 4)],
    ),
    f(
        "open-ramp",
        K::Openers,
        "{r}×2 min + {r2}×30 s",
        &[p(120, 0.95, 1.00, 120, 1, 2), p(30, 1.15, 1.30, 150, 2, 4)],
    ),
    f(
        "open-spin",
        K::Openers,
        "{r}×30 s high-cadence efforts",
        &[p(30, 1.10, 1.25, 150, 3, 6).cad(110)],
    ),
];

/// Format ids available for a kind, in library order.
#[cfg(test)]
fn formats_for(kind: WorkoutKind) -> Vec<&'static str> {
    FORMATS
        .iter()
        .filter(|f| f.kind == kind && !f.late)
        .map(|f| f.id)
        .collect()
}

fn format_by_id(id: &str) -> Option<&'static Format> {
    FORMATS.iter().find(|f| f.id == id)
}

// ---------------------------------------------------------------------------
// Training profile (ours, D-32)
// ---------------------------------------------------------------------------

use WeakSpot as W;

/// What a format trains, beyond its kind (used for the profile bias and the "why").
fn format_trains(id: &str) -> &'static [WeakSpot] {
    match id {
        "open-spin" => &[W::HighCadence],
        "end-lowcad" => &[W::LowCadence, W::Endurance],
        "tempo-lowcad" => &[W::LowCadence],
        "end-steady" | "end-upper" | "tempo-20" | "tempo-30" => &[W::Endurance],
        "end-late-ss" | "end-late-thr" => &[W::Endurance, W::SustainedPower],
        "tempo-10" | "ss-15" | "ss-20" | "ss-10" | "ss-6" | "thr-20" | "thr-12" | "thr-8" | "thr-5" => {
            &[W::SustainedPower]
        }
        "ss-floats" | "thr-ou" | "mix-thr-3030" => &[W::SustainedPower, W::Surges],
        "vo2-3" | "vo2-4" | "vo2-5" | "vo2-2" | "mix-pyramid" => &[W::Vo2max],
        "vo2-3030" | "vo2-4020" => &[W::Vo2max, W::Surges],
        "ana-1" | "mix-surges" | "mix-tempo-3030" => &[W::Surges],
        "ana-30" | "ana-sprint" => &[W::Sprint],
        "ana-2040" => &[W::Sprint, W::Surges],
        "mix-ss-vo2" => &[W::SustainedPower, W::Vo2max],
        _ => &[],
    }
}

/// What a kind trains as a whole.
fn kind_trains(kind: WorkoutKind) -> &'static [WeakSpot] {
    match kind {
        K::Endurance | K::Tempo => &[W::Endurance],
        K::SweetSpot | K::Threshold => &[W::SustainedPower],
        K::Vo2max => &[W::Vo2max],
        K::Anaerobic => &[W::Sprint],
        K::Mixed => &[W::Surges],
        K::Recovery | K::Openers => &[],
    }
}

/// Kinds "Pick for me" chooses from (recovery and openers are deliberate choices, D-30).
pub const PICK_POOL: [WorkoutKind; 7] =
    [K::Endurance, K::Tempo, K::SweetSpot, K::Threshold, K::Vo2max, K::Anaerobic, K::Mixed];
/// From this ride length on, "Pick for me" only offers aerobic kinds.
pub const LONG_RIDE_MIN: u32 = 120;

/// How much a goal wants each kind of [`PICK_POOL`] (relative weights).
fn goal_weights(goal: Goal) -> [f64; 7] {
    //               End  Tempo  SS   Thr  VO2  Ana  Mixed
    match goal {
        Goal::RaiseFtp => [1.0, 1.0, 4.0, 4.0, 3.0, 0.5, 1.5],
        Goal::LongRides => [5.0, 3.0, 2.0, 1.0, 0.5, 0.25, 1.0],
        Goal::Climbing => [1.5, 2.0, 3.0, 4.0, 2.5, 0.5, 1.5],
        Goal::Crits => [1.0, 0.5, 1.0, 1.5, 4.0, 4.0, 3.0],
        Goal::TimeTrial => [1.5, 3.0, 4.0, 4.0, 1.5, 0.25, 1.0],
        Goal::GravelMtb => [3.0, 1.5, 2.0, 2.0, 2.0, 1.5, 3.0],
        Goal::MaintainFitness => [2.0, 2.0, 2.0, 1.5, 1.5, 1.0, 2.0],
        Goal::GeneralFitness => [2.0, 2.0, 2.0, 2.0, 2.0, 1.0, 2.0],
    }
}

fn pool_index(kind: WorkoutKind) -> Option<usize> {
    PICK_POOL.iter().position(|&k| k == kind)
}

/// Whether the kind is one of the goal's main kinds (≥ 60 % of its top weight).
fn goal_suits(goal: Goal, kind: WorkoutKind) -> bool {
    let w = goal_weights(goal);
    let max = w.iter().copied().fold(0.0, f64::max);
    pool_index(kind).is_some_and(|i| w[i] >= 0.6 * max)
}

/// Extra weight a weak spot adds to the kinds that train it.
fn weak_spot_boost(w: WeakSpot) -> &'static [(WorkoutKind, f64)] {
    match w {
        W::Sprint => &[(K::Anaerobic, 3.0)],
        W::Vo2max => &[(K::Vo2max, 3.0), (K::Mixed, 1.0)],
        W::SustainedPower => &[(K::Threshold, 2.5), (K::SweetSpot, 2.0)],
        W::Endurance => &[(K::Endurance, 2.5), (K::Tempo, 1.5)],
        W::Surges => &[(K::Mixed, 2.5), (K::Vo2max, 1.0), (K::Anaerobic, 1.0)],
        W::HighCadence => &[(K::Endurance, 1.0)],
        W::LowCadence => &[(K::Tempo, 1.5), (K::Endurance, 0.5)],
    }
}

/// "Pick for me" weights over [`PICK_POOL`] for a profile and ride length:
/// goal weights, plus weak-spot boosts, × 0.8 for kinds training the rider type's
/// strengths, fewer endurance rides under 4 h/week (more from 10 h), less anaerobic
/// and VO2 work for riders new to structured training. Rides of
/// [`LONG_RIDE_MIN`] or more keep endurance, tempo and sweet spot only.
pub fn kind_weights(p: &TrainingProfile, duration_min: u32) -> Vec<(WorkoutKind, f64)> {
    let mut w = goal_weights(p.goal);
    for spot in &p.weak_spots {
        for &(k, b) in weak_spot_boost(*spot) {
            if let Some(i) = pool_index(k) {
                w[i] += b;
            }
        }
    }
    let scale = |w: &mut [f64; 7], k: WorkoutKind, f: f64| {
        if let Some(i) = pool_index(k) {
            w[i] *= f;
        }
    };
    for (i, k) in PICK_POOL.iter().enumerate() {
        if kind_trains(*k).iter().any(|a| p.rider_type.strengths().contains(a)) {
            w[i] *= 0.8;
        }
    }
    if p.weekly_hours < 4.0 {
        scale(&mut w, K::Endurance, 0.5);
        scale(&mut w, K::Tempo, 0.8);
    } else if p.weekly_hours >= 10.0 {
        scale(&mut w, K::Endurance, 1.3);
    }
    match p.experience {
        Experience::None => {
            scale(&mut w, K::Anaerobic, 0.5);
            scale(&mut w, K::Vo2max, 0.8);
            scale(&mut w, K::Mixed, 0.7);
        }
        Experience::UnderOne => scale(&mut w, K::Anaerobic, 0.75),
        _ => {}
    }
    PICK_POOL
        .iter()
        .zip(w)
        .filter(|(k, _)| duration_min < LONG_RIDE_MIN || matches!(k, K::Endurance | K::Tempo | K::SweetSpot))
        .map(|(&k, w)| (k, w))
        .collect()
}

/// "Pick for me": a kind drawn from [`kind_weights`] with the seed (deterministic).
pub fn pick_kind(p: &TrainingProfile, duration_min: u32, seed: u64) -> WorkoutKind {
    let weights = kind_weights(p, duration_min);
    let total: f64 = weights.iter().map(|w| w.1).sum();
    let mut r = SplitMix64::new(derive(seed, 0x00C0_FFEE)).next_f64() * total;
    for &(k, w) in &weights {
        if r < w {
            return k;
        }
        r -= w;
    }
    weights.last().map_or(K::Endurance, |w| w.0)
}

/// Whether a format may be used for the profile: low-cadence work only when the goal or
/// a weak spot calls for it.
fn allowed(profile: Option<&TrainingProfile>, f: &Format) -> bool {
    let Some(p) = profile else { return true };
    !(format_trains(f.id).contains(&W::LowCadence) && !p.wants_low_cadence())
}

/// Ranking bonus (subtracted from the score) for formats that train the goal's
/// abilities (0.2 each) or the weak spots (0.25 each), minus 0.1 per strength.
fn profile_bias(profile: Option<&TrainingProfile>, f: &Format) -> f64 {
    let Some(p) = profile else { return 0.0 };
    let t = format_trains(f.id);
    let mut b: f64 = 0.0;
    for a in t {
        if p.goal.abilities().contains(a) {
            b += 0.2;
        }
        if p.weak_spots.contains(a) {
            b += 0.25;
        }
        if p.rider_type.strengths().contains(a) {
            b -= 0.1;
        }
    }
    b.clamp(-0.1, 0.45)
}

/// Upper-case first letter.
fn capitalized(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

/// The "why" line of an option (empty without a profile).
fn why(
    profile: Option<&TrainingProfile>,
    kind: WorkoutKind,
    fmt: &Format,
    drill: Drill,
) -> String {
    let Some(p) = profile else { return String::new() };
    let ft = format_trains(fmt.id);
    let kt = kind_trains(kind);
    let mut out = Vec::new();
    if goal_suits(p.goal, kind) || ft.iter().any(|a| p.goal.abilities().contains(a)) {
        out.push(format!("for your goal: {}", p.goal.label()));
    }
    let weak: Vec<&str> =
        p.weak_spots.iter().filter(|w| ft.contains(w) || kt.contains(w)).map(|w| w.label()).collect();
    if !weak.is_empty() {
        let s = if weak.len() > 1 { "s" } else { "" };
        out.push(format!("works your weak spot{s}: {}", weak.join(", ")));
    }
    if drill == Drill::Force {
        out.push("with force drills".into());
    } else if drill == Drill::Spin {
        out.push("with cadence drills".into());
    } else if ft.contains(&W::HighCadence) && p.cadence_drills {
        out.push("cadence drills".into());
    }
    if ft.contains(&W::LowCadence) && !weak.contains(&W::LowCadence.label()) {
        out.push("low-cadence strength".into());
    }
    if out.is_empty() {
        out.push(
            match kind {
                K::Recovery => "an easy day between harder sessions",
                K::Openers => "sharpens your legs before an event or test",
                _ => "adds variety to your week",
            }
            .into(),
        );
    }
    capitalized(&out.join(" · "))
}

// ---------------------------------------------------------------------------
// Work dose (ours)
// ---------------------------------------------------------------------------

/// Ride durations (min) of the work-dose table columns.
const DOSE_COLS: [f64; 5] = [30.0, 45.0, 60.0, 90.0, 120.0];

/// Minutes of main-set work for a level-3 rider at intensity 3. For kinds
/// whose recoveries are still work (floats, drills), the whole piece counts.
fn dose_row(kind: WorkoutKind) -> [f64; 5] {
    match kind {
        K::Recovery => [10.0, 15.0, 20.0, 30.0, 40.0],
        K::Endurance => [12.0, 20.0, 30.0, 45.0, 60.0],
        K::Tempo => [12.0, 20.0, 30.0, 45.0, 60.0],
        K::SweetSpot => [10.0, 18.0, 30.0, 40.0, 50.0],
        K::Threshold => [8.0, 14.0, 20.0, 30.0, 40.0],
        K::Vo2max => [6.0, 10.0, 14.0, 18.0, 24.0],
        K::Anaerobic => [3.0, 4.0, 5.0, 7.0, 9.0],
        K::Mixed => [9.0, 14.0, 20.0, 28.0, 36.0],
        K::Openers => [3.0, 4.0, 5.0, 6.0, 6.0],
    }
}

const LEVEL_FACTOR: [f64; 5] = [0.65, 0.8, 1.0, 1.15, 1.3];
const INTENSITY_FACTOR: [f64; 5] = [0.8, 0.9, 1.0, 1.1, 1.2];

/// Target work time in minutes for (kind, ride duration, level, intensity).
pub fn work_dose_min(kind: WorkoutKind, duration_min: u32, level: u8, intensity: u8) -> f64 {
    let row = dose_row(kind);
    let d = duration_min as f64;
    let base = if d <= DOSE_COLS[0] {
        row[0] * d / DOSE_COLS[0]
    } else if d >= DOSE_COLS[4] {
        row[4] * d / DOSE_COLS[4]
    } else {
        let i = DOSE_COLS.iter().rposition(|&c| c <= d).unwrap_or(0);
        let t = (d - DOSE_COLS[i]) / (DOSE_COLS[i + 1] - DOSE_COLS[i]);
        row[i] + t * (row[i + 1] - row[i])
    };
    base * LEVEL_FACTOR[(level.clamp(1, 5) - 1) as usize]
        * INTENSITY_FACTOR[(intensity.clamp(1, 5) - 1) as usize]
}

// ---------------------------------------------------------------------------
// Composition
// ---------------------------------------------------------------------------

/// Easy recovery power range between efforts (Z1).
const EASY: (f64, f64) = (0.45, 0.55);
/// Between the steps of a recovery ride (D-49: the recovery band is 50–57 %).
const EASY_RECOVERY_KIND: f64 = 0.50;

/// Role of a part, used for naming, cues and the bound tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Warmup,
    Opener,
    /// Force drills in an easy ride (profile option, D-46).
    Force,
    /// Spin drills in an easy ride (profile option, D-46).
    Spin,
    Main,
    Rest,
    Filler,
    Cooldown,
}

#[derive(Debug, Clone)]
struct Part {
    role: Role,
    /// For main interval blocks: whether the "off" is work (in band) or easy.
    off_is_work: bool,
    block: Block,
}

/// Normalized request.
#[derive(Debug, Clone)]
struct Req {
    kind: WorkoutKind,
    duration_s: u32,
    duration_min: u32,
    intensity: u8,
    level: u8,
    ftp_w: f64,
    target_tss: Option<f64>,
    /// No format fits with its normal counts (very short rides): allow a
    /// single set and a single rep.
    relaxed: bool,
    profile: Option<TrainingProfile>,
    drill: Option<Drill>,
    /// Work-dose multiplier from the profile (0.85 to maintain fitness).
    dose_factor: f64,
}

impl Req {
    fn from(r: &GenRequest) -> Self {
        let duration_min = r.duration_min.clamp(15, 360);
        let profile = r.profile.clone().map(TrainingProfile::sanitized);
        let rider = match &profile {
            Some(p) => r.rider.clone().with_training(p),
            None => r.rider.clone(),
        };
        let dose_factor = match profile.as_ref().map(|p| p.goal) {
            Some(Goal::MaintainFitness) => 0.85,
            _ => 1.0,
        };
        Req {
            kind: r.kind,
            duration_s: duration_min * 60,
            duration_min,
            intensity: r.intensity.clamp(1, 5),
            level: rider.level(),
            ftp_w: rider.ftp_w,
            target_tss: r.target_tss.filter(|t| t.is_finite() && *t > 0.0),
            relaxed: false,
            profile,
            drill: r.drill,
            dose_factor,
        }
    }

    fn dose_min(&self) -> f64 {
        work_dose_min(self.kind, self.duration_min, self.level, self.intensity) * self.dose_factor
    }

    /// Whether the profile asks for drills and the kind is easy (D-32).
    fn drills_on(&self) -> bool {
        self.profile.as_ref().is_some_and(|p| p.cadence_drills)
            && matches!(self.kind, K::Recovery | K::Endurance)
    }

}

/// A spin drill (easy rides with the profile's drills on, D-46): 1 min spun up at [`DRILL_RPM`], then
/// 2 min at normal cadence, at the same power.
pub(crate) const DRILL_ON_S: u32 = 60;
pub(crate) const DRILL_OFF_S: u32 = 120;
pub(crate) const DRILL_RPM: u16 = 105;

/// Number of 1-min spin drills for a ride of `duration_min`.
pub(crate) fn spin_drill_reps(duration_min: u32) -> u32 {
    match duration_min {
        0..=44 => 2,
        45..=74 => 3,
        75..=104 => 4,
        _ => 5,
    }
}

/// `reps` spin drills at `power` (equal on and off power), one cue per drill.
pub(crate) fn spin_drills(reps: u32, power: f64) -> Block {
    let mut b = Block::intervals(reps, DRILL_ON_S, power, DRILL_OFF_S, power).with_cadence(DRILL_RPM);
    for r in 0..reps {
        let tip = if r % 2 == 0 {
            "same power, hips steady, relaxed upper body"
        } else {
            "think of a round stroke: pull through the bottom"
        };
        b = b.with_cue(
            (r * (DRILL_ON_S + DRILL_OFF_S)) as f64,
            format!("Cadence drill {}/{reps} — 1 min at 100–110 rpm, {tip}", r + 1),
        );
    }
    b
}

/// Force drills (easy rides with the profile's drills on, D-46): `reps` × (`on_s` seated at `rpm`–`rpm + 5`
/// in upper Z2, then [`FORCE_OFF_S`] at the ride's endurance power).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Force {
    reps: u32,
    on_s: u32,
    rpm: u16,
}

const FORCE_OFF_S: u32 = 180;
/// Fewest force efforts worth doing; fewer fit → none.
const FORCE_MIN_REPS: u32 = 2;

/// Power of a force effort: upper Z2 for endurance, the top of the recovery band for a
/// recovery ride (each kind's band is kept).
fn force_power(kind: WorkoutKind, x: f64) -> f64 {
    if kind == K::Recovery {
        lerp((0.55, 0.57), x)
    } else {
        lerp((0.68, 0.75), x)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Opener {
    None,
    /// 3 × 30 s at 110 % (hard kinds).
    Efforts,
}

/// The random choices of one option, drawn once so TSS fitting can rebuild it.
#[derive(Debug, Clone)]
struct Plan {
    warm_s: u32,
    opener: Opener,
    cool_s: u32,
    /// Share of the filler ridden before the main set.
    pre_share: f64,
    /// Default position in the power bands (0..=1).
    x0: f64,
    /// Force drills (some easy rides with drills on).
    force: Option<Force>,
    /// Spin drills (some easy rides with drills on).
    spin: bool,
}

const OPENER_S: u32 = 180;

fn round_min(s: f64) -> u32 {
    ((s / 60.0).round().max(0.0) as u32) * 60
}

fn r2(p: f64) -> f64 {
    (p * 100.0).round() / 100.0
}

fn lerp((lo, hi): (f64, f64), x: f64) -> f64 {
    r2(lo + (hi - lo) * x)
}

fn make_plan(req: &Req, seed: u64) -> Plan {
    let mut rng = SplitMix64::new(seed);
    let d = req.duration_min as f64;
    let mut warm = (d * 0.15).clamp(5.0, 15.0);
    if warm >= 8.0 {
        warm += (rng.next_f64() * 3.0).floor() - 1.0;
    }
    let cool = (d * 0.08).clamp(5.0, 10.0);
    let opener = if req.duration_min >= 45 && rng.next_f64() < 0.75 && req.kind.hard() {
        Opener::Efforts
    } else {
        Opener::None
    };
    let pre_share = [0.0, 0.33, 0.5][(rng.next_f64() * 3.0) as usize % 3];
    let x0 = 0.1
        + 0.2 * (req.intensity as f64 - 1.0)
        + 0.05 * (req.level as f64 - 3.0)
        + (rng.next_f64() - 0.5) * 0.1;
    // Own PRNG stream: the force drills don't move the other draws.
    let mut f = SplitMix64::new(derive(seed, 0xF0_4CE));
    let draw = f.next_f64();
    let drill = match req.drill {
        _ if !req.drills_on() => Drill::None,
        Some(d) => d,
        None if draw < 0.25 => Drill::Force,
        None if draw < 0.55 => Drill::Spin,
        None => Drill::None,
    };
    let force = (drill == Drill::Force).then(|| Force {
            reps: 2 + (f.next_f64() * 3.0) as u32,
            on_s: if f.next_f64() < 0.5 { 240 } else { 300 },
            rpm: if f.next_f64() < 0.5 { 60 } else { 65 },
    });
    Plan {
        warm_s: round_min(warm * 60.0),
        opener,
        cool_s: round_min(cool * 60.0),
        pre_share,
        x0: x0.clamp(0.0, 1.0),
        force,
        spin: drill == Drill::Spin,
    }
}

/// (sets, reps) chosen for each piece.
type Counts = Vec<(u32, u32)>;

fn piece_time(pc: &Piece, sets: u32, reps: u32) -> u32 {
    sets * reps * (pc.on_s + pc.off_s) + sets.saturating_sub(1) * pc.set_rest_s
}

fn main_time(fmt: &Format, counts: &Counts) -> u32 {
    let t: u32 = fmt
        .pieces
        .iter()
        .zip(counts)
        .map(|(pc, &(s, r))| piece_time(pc, s, r))
        .sum();
    t + fmt.gap_s * (fmt.pieces.len().saturating_sub(1) as u32)
}

fn main_work(fmt: &Format, counts: &Counts) -> u32 {
    fmt.pieces
        .iter()
        .zip(counts)
        .map(|(pc, &(s, r))| s * r * pc.work_per_rep())
        .sum()
}

/// The counts whose work is closest to `dose_s` (then shortest) that fit in `window_s`.
fn choose_counts(fmt: &Format, dose_s: f64, window_s: u32, relaxed: bool) -> Option<Counts> {
    let options: Vec<Vec<(u32, u32)>> = fmt
        .pieces
        .iter()
        .map(|pc| {
            let (s0, r0) = if relaxed {
                (1, 1)
            } else {
                (pc.sets.0, pc.reps.0)
            };
            (s0..=pc.sets.1)
                .flat_map(move |s| (r0..=pc.reps.1).map(move |r| (s, r)))
                .collect()
        })
        .collect();
    let mut best: Option<(f64, u32, Counts)> = None;
    let mut idx = vec![0usize; options.len()];
    loop {
        let counts: Counts = idx.iter().zip(&options).map(|(&i, o)| o[i]).collect();
        let t = main_time(fmt, &counts);
        if t <= window_s {
            let err = (main_work(fmt, &counts) as f64 - dose_s).abs();
            if best
                .as_ref()
                .is_none_or(|(e, bt, _)| err < *e - 1e-9 || ((err - *e).abs() < 1e-9 && t < *bt))
            {
                best = Some((err, t, counts));
            }
        }
        // Next combination (odometer).
        let mut k = 0;
        loop {
            if k == idx.len() {
                return best.map(|b| b.2);
            }
            idx[k] += 1;
            if idx[k] < options[k].len() {
                break;
            }
            idx[k] = 0;
            k += 1;
        }
    }
}

pub(crate) fn pct(p: f64) -> u32 {
    (p * 100.0).round() as u32
}

pub(crate) fn dur_label(s: u32) -> String {
    if s.is_multiple_of(60) {
        format!("{} min", s / 60)
    } else if s < 60 {
        format!("{s} s")
    } else {
        format!("{}:{:02} min", s / 60, s % 60)
    }
}

/// Builds the parts of a workout for one format at band position `x` and
/// work-dose multiplier `m`. `None` when the format does not fit.
fn build(req: &Req, plan: &Plan, fmt: &Format, x: f64, m: f64) -> Option<(Vec<Part>, Counts)> {
    build_with(req, plan, fmt, x, m, None)
}

/// [`build`] with the counts decided (`pinned`) instead of drawn from the work dose.
fn build_with(
    req: &Req,
    plan: &Plan,
    fmt: &Format,
    x: f64,
    m: f64,
    pinned: Option<Counts>,
) -> Option<(Vec<Part>, Counts)> {
    let kind = req.kind;
    let total = req.duration_s;
    let opener_s = if plan.opener == Opener::None {
        0
    } else {
        OPENER_S
    };
    let mut warm_s = plan.warm_s;
    let mut cool_s = plan.cool_s;
    // Short rides: shrink warm-up/cool-down to leave at least half for the rest.
    while warm_s + cool_s + opener_s > total / 2 && warm_s > 180 {
        warm_s -= 60;
        cool_s = cool_s.saturating_sub(60).max(180);
    }
    // Force drills (profile option) come out of the main window; fewer on short rides;
    // none in a format that already is low-cadence work.
    let force = plan
        .force
        .filter(|_| !format_trains(fmt.id).contains(&W::LowCadence));
    let force_rep_s = force.map_or(0, |f| f.on_s + FORCE_OFF_S);
    let mut force_reps = force.map_or(0, |f| f.reps);
    while force_reps > 0 && warm_s + opener_s + cool_s + force_reps * force_rep_s + 300 > total {
        force_reps -= 1;
    }
    if force_reps < FORCE_MIN_REPS {
        force_reps = 0;
    }
    let force_s = force_reps * force_rep_s;
    // Spin drills, the same way.
    let spin_rep_s = DRILL_ON_S + DRILL_OFF_S;
    let mut spin_reps = if plan.spin { spin_drill_reps(req.duration_min) } else { 0 };
    while spin_reps > 0 && warm_s + opener_s + cool_s + spin_reps * spin_rep_s + 300 > total {
        spin_reps -= 1;
    }
    let fixed = warm_s + opener_s + cool_s + force_s + spin_reps * spin_rep_s;
    let window = total.checked_sub(fixed)?;
    let dose_s = (req.dose_min() * 60.0 * m).min(window as f64 * 0.85);
    // Late efforts: the main set and the cool-down fit in the last third.
    let window = if fmt.late { window.min((total / 3).checked_sub(cool_s)?) } else { window };
    let counts = match pinned {
        Some(c) if main_time(fmt, &c) <= window => c,
        Some(_) => return None,
        None => choose_counts(fmt, dose_s, window, req.relaxed)?,
    };
    let main_s = main_time(fmt, &counts);
    let mut filler = window - main_s;
    if fmt.late {
        // All the easy riding comes first.
        filler = total - fixed - main_s;
    } else if filler < 60 {
        cool_s += filler;
        filler = 0;
    }
    let (pre, post) = if fmt.late {
        (filler, 0)
    } else if !fmt.pieces.is_empty() && filler >= 1200 {
        let pre = round_min(filler as f64 * plan.pre_share);
        let pre = if pre < 300 { 0 } else { pre };
        (pre, filler - pre)
    } else {
        (0, filler)
    };

    let recovery_kind = kind == K::Recovery;
    // Everything except the efforts' own band moves a little with `x` too, so
    // TSS can be fitted on short rides where warm-up and cool-down weigh a lot.
    let easy = if recovery_kind {
        EASY_RECOVERY_KIND
    } else {
        lerp(EASY, x)
    };
    let filler_p = if recovery_kind {
        lerp(K::Recovery.band(), x)
    } else {
        lerp((0.56, 0.75), x)
    };

    let mut parts = Vec::new();
    let push = |parts: &mut Vec<Part>, role, block: Block| {
        if block.duration_s() > 0 {
            parts.push(Part {
                role,
                off_is_work: false,
                block,
            });
        }
    };
    push(
        &mut parts,
        Role::Warmup,
        Block::free_ride(warm_s).with_cue(0.0, "Warm-up — ride easy"),
    );
    match plan.opener {
        Opener::None => {}
        Opener::Efforts => push(
            &mut parts,
            Role::Opener,
            Block::intervals(3, 30, 1.10, 30, easy).with_cue(0.0, "Openers — 3×30 s at 110 %"),
        ),
    }
    if let Some(f) = force.filter(|_| force_reps > 0) {
        let fp = force_power(kind, x).max(filler_p);
        let mut b = Block::intervals(force_reps, f.on_s, fp, FORCE_OFF_S, filler_p).with_cadence(f.rpm);
        for r in 0..force_reps {
            b = b.with_cue(
                (r * force_rep_s) as f64,
                format!(
                    "Force {}/{force_reps}: {} at {}–{} rpm, seated, on a climb if you can",
                    r + 1,
                    dur_label(f.on_s),
                    f.rpm,
                    f.rpm + 5
                ),
            );
        }
        push(&mut parts, Role::Force, b);
    }
    if spin_reps > 0 {
        push(&mut parts, Role::Spin, spin_drills(spin_reps, filler_p));
    }
    push(&mut parts, Role::Filler, Block::steady(pre, filler_p));

    for (pi, (pc, &(sets, reps))) in fmt.pieces.iter().zip(&counts).enumerate() {
        if pi > 0 {
            push(&mut parts, Role::Rest, Block::steady(fmt.gap_s, easy));
        }
        let on_p = lerp(pc.on, x);
        let (off_p, off_is_work) = match pc.off {
            Off::Easy => (easy, false),
            Off::Work(lo, hi) => (lerp((lo, hi), x), true),
        };
        let total_reps = sets * reps;
        for s in 0..sets {
            let mut b = Block::intervals(reps, pc.on_s, on_p, pc.off_s, off_p);
            if let Some(c) = pc.cadence {
                b = b.with_cadence(c);
            }
            let cad = pc
                .cadence
                .map(|c| format!(" at {c} rpm"))
                .unwrap_or_default();
            if off_is_work && pc.on_s < 120 && pc.off_s >= 120 && reps > 1 && sets == 1 {
                // Drills/surges inside a steady effort: one cue per effort.
                for r in 0..reps {
                    b = b.with_cue(
                        (r * (pc.on_s + pc.off_s)) as f64,
                        format!("Effort {}/{} — {} %{cad}", r + 1, reps, pct(on_p)),
                    );
                }
            } else if off_is_work {
                b = b.with_cue(
                    0.0,
                    format!(
                        "Set {}/{} — {} % / {} %{cad}",
                        s + 1,
                        sets,
                        pct(on_p),
                        pct(off_p)
                    ),
                );
            } else if pc.on_s >= 60 {
                for r in 0..reps {
                    b = b.with_cue(
                        (r * (pc.on_s + pc.off_s)) as f64,
                        format!(
                            "Interval {}/{} — hold {} %{cad}",
                            s * reps + r + 1,
                            total_reps,
                            pct(on_p)
                        ),
                    );
                }
            } else {
                b = b.with_cue(
                    0.0,
                    format!(
                        "Set {}/{} — {}×{} at {} %{cad}",
                        s + 1,
                        sets,
                        reps,
                        dur_label(pc.on_s),
                        pct(on_p)
                    ),
                );
            }
            if b.duration_s() > 0 {
                parts.push(Part {
                    role: Role::Main,
                    off_is_work,
                    block: b,
                });
            }
            if s + 1 < sets {
                push(&mut parts, Role::Rest, Block::steady(pc.set_rest_s, easy));
            }
        }
    }

    push(&mut parts, Role::Filler, Block::steady(post, filler_p));
    push(
        &mut parts,
        Role::Cooldown,
        Block::free_ride(cool_s).with_cue(0.0, "Cool-down — ride easy"),
    );
    Some((parts, counts))
}

fn workout_of(parts: &[Part]) -> Workout {
    Workout {
        blocks: parts.iter().map(|p| p.block.clone()).collect(),
        ..Default::default()
    }
}

fn tss_of(parts: &[Part]) -> f64 {
    estimate_tss(&workout_of(parts))
}

const DOSE_MULTS: [f64; 11] = [1.0, 0.85, 1.15, 0.7, 1.3, 0.55, 1.5, 0.4, 1.75, 0.25, 2.0];

/// Work-dose bias of option variants (used when a kind has too few formats
/// for three distinct options: same format, other rep counts).
const VARIANT_DOSE: [f64; 3] = [1.0, 0.65, 1.5];

/// Builds the option at its default intensity, or fitted to the target TSS by
/// moving the band position `x` (bisection) for a series of work-dose
/// multipliers. Returns (parts, counts, target met).
fn fit(req: &Req, plan: &Plan, fmt: &Format, variant: usize) -> Option<(Vec<Part>, Counts, bool)> {
    let bias = VARIANT_DOSE[variant % VARIANT_DOSE.len()];
    if fmt.late
        && let Some(target) = req.target_tss
    {
        return fit_late(req, plan, fmt, target);
    }
    let Some(target) = req.target_tss else {
        let (parts, counts) = build(req, plan, fmt, plan.x0, bias)?;
        return Some((parts, counts, true));
    };
    let within = |t: f64| (t - target).abs() <= target * 0.10;
    let mut best: Option<(f64, Vec<Part>, Counts)> = None;
    let mut consider = |parts: Vec<Part>, counts: Counts| -> bool {
        let t = tss_of(&parts);
        let err = (t - target).abs() / target;
        if best.as_ref().is_none_or(|b| err < b.0) {
            best = Some((err, parts, counts));
        }
        within(t)
    };
    for m in DOSE_MULTS.map(|m| m * bias) {
        let (Some(lo), Some(hi)) = (build(req, plan, fmt, 0.0, m), build(req, plan, fmt, 1.0, m))
        else {
            continue;
        };
        let (t_lo, t_hi) = (tss_of(&lo.0), tss_of(&hi.0));
        if target <= t_lo {
            if consider(lo.0, lo.1) {
                break;
            }
            continue;
        }
        if target >= t_hi {
            if consider(hi.0, hi.1) {
                break;
            }
            continue;
        }
        // Bisection on the band position.
        let (mut a, mut b) = (0.0, 1.0);
        for _ in 0..30 {
            let mid = (a + b) / 2.0;
            let (parts, _) = build(req, plan, fmt, mid, m)?;
            if tss_of(&parts) < target {
                a = mid;
            } else {
                b = mid;
            }
        }
        let (parts, counts) = build(req, plan, fmt, (a + b) / 2.0, m)?;
        if consider(parts, counts) {
            break;
        }
    }
    let (err, parts, counts) = best?;
    Some((parts, counts, err <= 0.10))
}

/// A late-efforts format fitted to `target` TSS: the fewest repetitions whose ride, with its
/// efforts mid-band, carries the target (the most when none does), then the band position
/// that lands on it (D-53: the load a long ride carries past the plain one goes to its
/// efforts, deterministically).
fn fit_late(req: &Req, plan: &Plan, fmt: &Format, target: f64) -> Option<(Vec<Part>, Counts, bool)> {
    let piece = fmt.pieces.first()?;
    let at = |reps: u32, x: f64| build_with(req, plan, fmt, x, 1.0, Some(vec![(1, reps)]));
    let mut reps = None;
    for r in piece.reps.0..=piece.reps.1 {
        let Some(mid) = at(r, 0.5) else { continue };
        reps = Some(r);
        if tss_of(&mid.0) >= target {
            break;
        }
    }
    let reps = reps?;
    let (lo, hi) = (at(reps, 0.0)?, at(reps, 1.0)?);
    let best = if target <= tss_of(&lo.0) {
        lo
    } else if target >= tss_of(&hi.0) {
        hi
    } else {
        let (mut a, mut b) = (0.0, 1.0);
        for _ in 0..30 {
            let mid = (a + b) / 2.0;
            if tss_of(&at(reps, mid)?.0) < target {
                a = mid;
            } else {
                b = mid;
            }
        }
        at(reps, (a + b) / 2.0)?
    };
    let met = (tss_of(&best.0) - target).abs() <= target * 0.10;
    Some((best.0, best.1, met))
}

fn label_of(fmt: &Format, counts: &Counts, duration_min: u32) -> String {
    let (s, r) = counts.first().copied().unwrap_or((0, 0));
    let r2 = counts.get(1).map_or(0, |c| c.1);
    let sm = fmt
        .pieces
        .first()
        .map_or(0, |pc| r * (pc.on_s + pc.off_s) / 60);
    fmt.label
        .replace("{r2}", &r2.to_string())
        .replace("{r}", &r.to_string())
        .replace("{s}", &s.to_string())
        .replace("{n}", &(s * r).to_string())
        .replace("{sm}", &sm.to_string())
        .replace("{d}", &duration_min.to_string())
        .split(' ')
        // "1×9×40/20 s" → "9×40/20 s", "1×20 min" → "20 min".
        .map(|w| w.trim_start_matches("1×"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn describe(req: &Req, fmt: &Format, parts: &[Part], tss: f64) -> String {
    let watts = |p: f64| {
        if req.ftp_w > 0.0 {
            format!(" ({} W)", (p * req.ftp_w).round() as u32)
        } else {
            String::new()
        }
    };
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    let mut work_s = 0u32;
    for p in parts.iter().filter(|p| p.role == Role::Main) {
        if let BlockKind::Intervals {
            repeat,
            on_duration_s,
            off_duration_s,
            on_power,
            off_power,
            ..
        } = p.block.kind
        {
            lo = lo.min(on_power);
            hi = hi.max(on_power);
            work_s += repeat * on_duration_s;
            if p.off_is_work {
                lo = lo.min(off_power);
                hi = hi.max(off_power);
                work_s += repeat * off_duration_s;
            }
        }
    }
    let head = if fmt.pieces.is_empty() {
        let p = parts
            .iter()
            .find(|p| p.role == Role::Filler)
            .and_then(|p| match p.block.kind {
                BlockKind::Steady { power, .. } => Some(power),
                _ => None,
            })
            .unwrap_or(0.6);
        format!("Steady riding at {} % FTP{}", pct(p), watts(p))
    } else if (hi - lo).abs() < 1e-9 {
        format!(
            "{} of work at {} % FTP{}",
            dur_label(round_min(work_s as f64).max(60)),
            pct(lo),
            watts(lo)
        )
    } else {
        format!(
            "{} of work at {}–{} % FTP",
            dur_label(round_min(work_s as f64).max(60)),
            pct(lo),
            pct(hi)
        )
    };
    let force = parts
        .iter()
        .find(|p| matches!(p.role, Role::Force | Role::Spin))
        .and_then(|p| match p.block.kind {
            BlockKind::Intervals { repeat, on_duration_s, .. } => {
                let what = if p.role == Role::Force { "force" } else { "cadence" };
                Some(format!("; {repeat}×{} {what} drills", dur_label(on_duration_s)))
            }
            _ => None,
        })
        .unwrap_or_default();
    format!(
        "{head}{force}; {} min, ~{} TSS.",
        req.duration_min,
        tss.round() as u32
    )
}

fn assemble(
    req: &Req,
    seed: u64,
    fmt: &'static Format,
    variant: usize,
) -> Option<(GenOption, Vec<Part>)> {
    let plan = make_plan(req, seed);
    let (parts, counts, met) = fit(req, &plan, fmt, variant)?;
    let tss = tss_of(&parts);
    let mut workout = workout_of(&parts);
    workout.name = format!(
        "{} · {}",
        req.kind.label(),
        label_of(fmt, &counts, req.duration_min)
    );
    workout.author = "BikeTo generator".into();
    workout.description = describe(req, fmt, &parts, tss);
    workout.tags = vec!["generated".into(), req.kind.slug().into()];
    let has = |r: Role| parts.iter().any(|p| p.role == r);
    let drill = if has(Role::Force) {
        Drill::Force
    } else if has(Role::Spin) {
        Drill::Spin
    } else {
        Drill::None
    };
    Some((
        GenOption {
            format_id: fmt.id.to_string(),
            workout,
            tss,
            target_met: met,
            why: why(req.profile.as_ref(), req.kind, fmt, drill),
        },
        parts,
    ))
}

/// Feasible formats for the request, best first: closeness of the work to the
/// dose plus a seeded jitter (so different seeds give different picks).
fn ranked(req: &Req, seed: u64) -> Vec<&'static Format> {
    let mut rng = SplitMix64::new(derive(seed, 0x5EED));
    let plan = make_plan(req, derive(seed, 0));
    let dose = req.dose_min() * 60.0;
    let mut scored: Vec<(f64, &'static Format)> = FORMATS
        .iter()
        .filter(|f| f.kind == req.kind && !f.late)
        .filter_map(|f| {
            if !allowed(req.profile.as_ref(), f) {
                // Draw the jitter anyway so the other formats' jitter stays the same.
                rng.next_f64();
                return None;
            }
            let jitter = rng.next_f64() * 0.35;
            let (_, counts) = build(req, &plan, f, plan.x0, 1.0)?;
            let err = if f.pieces.is_empty() {
                0.3
            } else {
                (main_work(f, &counts) as f64 - dose).abs() / dose.max(60.0)
            };
            Some((err.min(2.0) + jitter - profile_bias(req.profile.as_ref(), f), f))
        })
        .collect();
    scored.sort_by(|a, b| a.0.total_cmp(&b.0));
    scored.into_iter().map(|s| s.1).collect()
}

/// Normalized request and its ranking (relaxed when nothing fits normally).
fn prepare(req: &GenRequest, rank_seed: u64) -> (Req, Vec<&'static Format>) {
    let mut r = Req::from(req);
    let mut list = ranked(&r, rank_seed);
    if list.is_empty() {
        r.relaxed = true;
        list = ranked(&r, rank_seed);
    }
    (r, list)
}

#[cfg(test)]
fn generate_parts(req: &GenRequest, slot: u64) -> Option<(GenOption, Vec<Part>)> {
    let (r, list) = prepare(req, req.seed);
    let fmt = *list.first()?;
    assemble(&r, derive(req.seed, slot), fmt, 0)
}

/// The best single workout for the request.
/// Same as the first card of [`generate_options`].
pub fn generate(req: &GenRequest) -> GenOption {
    pick(req, req.seed, &[1], &[], &[]).remove(0)
}

/// [`generate`] without the formats just used (`recent`, latest first).
///
/// The best format that isn't one of them and meets the TSS target; when every format was
/// just used, the latest is the one left out. Falls back on [`generate`], which may repeat.
pub(crate) fn generate_avoiding(req: &GenRequest, recent: &[&str]) -> GenOption {
    let (r, ranking) = prepare(req, req.seed);
    (1..=recent.len())
        .rev()
        .find_map(|n| {
            ranking
                .iter()
                .filter(|f| !recent[..n].contains(&f.id))
                .find_map(|f| assemble(&r, derive(req.seed, 1), f, 0).filter(|g| g.0.target_met))
        })
        .map_or_else(|| generate(req), |g| g.0)
}

/// The workout of one named format (a plan's long ride with late efforts), when it fits
/// the ride: no drills, which belong to easy rides. `None` for an unknown or unfitting one.
pub(crate) fn generate_format(req: &GenRequest, id: &str) -> Option<GenOption> {
    let fmt = format_by_id(id)?;
    let r = Req::from(&GenRequest { drill: Some(Drill::None), ..req.clone() });
    assemble(&r, derive(req.seed, 1), fmt, 0).map(|g| g.0)
}

/// A plain steady ride, used only if no format fits even relaxed (a safety
/// net; the built-in library always has one).
fn fallback(req: &GenRequest) -> GenOption {
    let r = Req::from(req);
    let fmt = format_by_id(if r.kind == K::Recovery {
        "rec-steady"
    } else {
        "end-steady"
    })
    .expect("steady formats exist");
    assemble(&r, req.seed, fmt, 0)
        .map(|g| g.0)
        .expect("steady format always fits")
}

/// Picks options for `slots`, avoiding `exclude` formats when possible and
/// making sure no two returned workouts are identical.
fn pick(
    req: &GenRequest,
    rank_seed: u64,
    slot_salts: &[u64],
    exclude: &[&str],
    avoid_blocks: &[&Workout],
) -> Vec<GenOption> {
    let (r, ranking) = prepare(req, rank_seed);
    if ranking.is_empty() {
        return slot_salts.iter().map(|_| fallback(req)).collect();
    }
    let mut out: Vec<GenOption> = Vec::new();
    for &salt in slot_salts {
        let taken: Vec<&str> = exclude
            .iter()
            .copied()
            .chain(out.iter().map(|o| o.format_id.as_str()))
            .collect();
        let mut chosen = None;
        // First pass: only options that meet the TSS target; second: any.
        for strict in [true, false] {
            let ok = |o: &GenOption| {
                (!strict || o.target_met)
                    && out
                        .iter()
                        .map(|p| &p.workout)
                        .chain(avoid_blocks.iter().copied())
                        .all(|w| w.blocks != o.workout.blocks)
            };
            chosen = ranking
                .iter()
                .filter(|f| !taken.contains(&f.id))
                .find_map(|f| assemble(&r, derive(req.seed, salt), f, 0).filter(|g| ok(&g.0)));
            // Not enough formats: reuse one with other rep counts (variant)
            // and another seed until it differs.
            let mut attempt = 0u64;
            while chosen.is_none() && attempt < 2 * ranking.len() as u64 {
                let fmt = ranking[attempt as usize / 2];
                let variant = 1 + attempt as usize % 2;
                attempt += 1;
                chosen = assemble(&r, derive(req.seed, salt ^ (attempt << 32)), fmt, variant)
                    .filter(|g| ok(&g.0));
            }
            if chosen.is_some() {
                break;
            }
        }
        out.push(chosen.map_or_else(|| fallback(req), |g| g.0));
    }
    out
}

/// Three options with different interval formats (when the kind has three
/// formats that fit the duration). Deterministic for a given request.
pub fn generate_options(req: &GenRequest) -> [GenOption; 3] {
    let v = pick(req, req.seed, &[1, 2, 3], &[], &[]);
    let mut it = v.into_iter();
    [
        it.next().expect("3 options"),
        it.next().expect("3 options"),
        it.next().expect("3 options"),
    ]
}

/// A replacement for `options[index]` (the "swap" button): a format not shown
/// in any current card when possible. `n` counts swaps of that card (1, 2, …),
/// so repeated swaps give different results; the same inputs give the same
/// output.
pub fn swap(req: &GenRequest, options: &[GenOption], index: usize, n: u32) -> GenOption {
    let exclude: Vec<&str> = options.iter().map(|o| o.format_id.as_str()).collect();
    let others: Vec<&Workout> = options.iter().map(|o| &o.workout).collect();
    let rank_seed = derive(req.seed, 0x5A_0000 + ((index as u64) << 16) + n as u64);
    let salt = 1000 + ((index as u64) << 20) + n as u64;
    // Formats already shown are skipped; when none is left, `pick` reuses a
    // format with another seed, still different from every card.
    pick(req, rank_seed, &[salt], &exclude, &others).remove(0)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zwo;

    const DURS: [u32; 6] = [30, 45, 60, 75, 90, 120];

    fn req(kind: WorkoutKind, d: u32, level: u8, seed: u64) -> GenRequest {
        GenRequest {
            kind,
            duration_min: d,
            intensity: 3,
            rider: RiderProfile {
                level: Some(level),
                ..Default::default()
            },
            seed,
            target_tss: None,
            profile: None,
            drill: None,
        }
    }

    fn profile(goal: Goal) -> TrainingProfile {
        TrainingProfile { goal, ..Default::default() }
    }

    fn with_profile(kind: WorkoutKind, d: u32, seed: u64, p: TrainingProfile) -> GenRequest {
        GenRequest { profile: Some(p), rider: RiderProfile::default(), ..req(kind, d, 3, seed) }
    }

    /// Share of each kind over many seeds.
    fn shares(p: &TrainingProfile, d: u32) -> std::collections::HashMap<WorkoutKind, f64> {
        let n = 2000;
        let mut m = std::collections::HashMap::new();
        for seed in 0..n {
            *m.entry(pick_kind(p, d, seed)).or_insert(0.0) += 1.0 / n as f64;
        }
        m
    }

    fn share(m: &std::collections::HashMap<WorkoutKind, f64>, ks: &[WorkoutKind]) -> f64 {
        ks.iter().map(|k| m.get(k).copied().unwrap_or(0.0)).sum()
    }

    fn cues(w: &Workout) -> Vec<String> {
        w.blocks.iter().flat_map(|b| b.cues.iter().map(|c| c.message.clone())).collect()
    }

    /// A training profile with force and spin drills on.
    fn drills_on() -> TrainingProfile {
        TrainingProfile { cadence_drills: true, ..Default::default() }
    }

    /// Checks any generated workout must pass.
    #[track_caller]
    fn assert_sound(w: &Workout, duration_min: u32) {
        assert_eq!(w.total_duration_s(), duration_min * 60, "{}", w.name);
        for b in &w.blocks {
            assert!(b.duration_s() > 0, "{}", w.name);
            for c in &b.cues {
                assert!(c.offset_s < b.duration_s() as f64, "{}", w.name);
            }
        }
    }

    #[track_caller]
    fn assert_distinct(o: &[GenOption], context: &str) {
        for (i, j) in [(0, 1), (0, 2), (1, 2)] {
            assert_ne!(o[i].workout.blocks, o[j].workout.blocks, "{context}");
        }
    }

    #[test]
    fn avoiding_recent_formats() {
        let mut r = req(K::Vo2max, 75, 3, 9);
        r.target_tss = Some(generate(&r).tss);
        assert_eq!(generate_avoiding(&r, &[]), generate(&r));
        let a = generate(&r).format_id;
        let b = generate_avoiding(&r, &[&a]);
        assert_ne!(b.format_id, a);
        assert!(b.target_met);
        let c = generate_avoiding(&r, &[&b.format_id, &a]);
        assert!(c.format_id != a && c.format_id != b.format_id && c.target_met);
        // Nothing else fits: the latest is the one not to repeat.
        let all = formats_for(K::Vo2max);
        let o = generate_avoiding(&r, &all);
        assert_ne!(o.format_id, all[0]);
        assert!(o.target_met);
    }

    #[test]
    fn pick_for_me_follows_the_goal() {
        use K::*;
        for g in Goal::ALL {
            let p = profile(g);
            for seed in 0..20 {
                let k = pick_kind(&p, 60, seed);
                assert_eq!(k, pick_kind(&p, 60, seed), "deterministic");
                assert!(PICK_POOL.contains(&k));
                assert!([Endurance, Tempo, SweetSpot].contains(&pick_kind(&p, 150, seed)), "long rides stay aerobic");
            }
        }
        for (goal, kinds, min_share) in [
            (Goal::RaiseFtp, &[SweetSpot, Threshold, Vo2max][..], 0.6),
            (Goal::LongRides, &[Endurance, Tempo], 0.55),
            (Goal::Crits, &[Vo2max, Anaerobic, Mixed], 0.6),
            (Goal::TimeTrial, &[Tempo, SweetSpot, Threshold], 0.6),
            (Goal::Climbing, &[SweetSpot, Threshold], 0.4),
            (Goal::GravelMtb, &[Endurance, Mixed], 0.35),
        ] {
            let s = shares(&profile(goal), 60);
            assert!(share(&s, kinds) > min_share, "{goal:?} {s:?}");
        }
        // General fitness: every pool kind shows up.
        let s = shares(&profile(Goal::GeneralFitness), 60);
        assert!(PICK_POOL.iter().all(|k| s.get(k).copied().unwrap_or(0.0) > 0.05), "{s:?}");
    }

    #[test]
    fn weak_spots_and_rider_type_bias_the_pick() {
        let base = profile(Goal::GeneralFitness);
        let ana = |p: &TrainingProfile| share(&shares(p, 60), &[K::Anaerobic]);
        let sprint = TrainingProfile { weak_spots: vec![W::Sprint], ..base.clone() };
        assert!(ana(&sprint) > ana(&base) * 2.0);
        let sprinter = TrainingProfile { rider_type: crate::profile::RiderType::Sprinter, ..base.clone() };
        assert!(ana(&sprinter) < ana(&base));
        let thr = |p: &TrainingProfile| share(&shares(p, 60), &[K::Threshold, K::SweetSpot]);
        let sustained = TrainingProfile { weak_spots: vec![W::SustainedPower], ..base.clone() };
        assert!(thr(&sustained) > thr(&base) + 0.1);
        // Few hours: fewer endurance picks; beginners: fewer anaerobic picks.
        let end = |p: &TrainingProfile| share(&shares(p, 60), &[K::Endurance]);
        assert!(end(&TrainingProfile { weekly_hours: 3.0, ..base.clone() }) < end(&base));
        assert!(ana(&TrainingProfile { experience: Experience::None, ..base.clone() }) < ana(&base));
    }

    #[test]
    fn formats_follow_goal_and_weak_spots() {
        // Low-cadence formats only when the goal or a weak spot asks for them.
        let lowcad = |p: TrainingProfile| {
            (0..30).any(|seed| {
                generate_options(&with_profile(K::Tempo, 60, seed, p.clone()))
                    .iter()
                    .any(|o| o.format_id == "tempo-lowcad")
            })
        };
        assert!(!lowcad(profile(Goal::RaiseFtp)));
        assert!(lowcad(profile(Goal::Climbing)));
        assert!(lowcad(TrainingProfile { weak_spots: vec![W::LowCadence], ..profile(Goal::Crits) }));
        // Surges for crits: the surge format is the first card more often than without.
        let first_surges = |p: Option<TrainingProfile>| {
            (0..60)
                .filter(|&seed| {
                    let mut r = req(K::Mixed, 60, 3, seed);
                    r.profile = p.clone();
                    format_trains(&generate(&r).format_id).contains(&W::Surges)
                })
                .count()
        };
        assert!(first_surges(Some(profile(Goal::Crits))) > first_surges(None));
    }

    #[test]
    fn drills_only_when_asked() {
        for kind in [K::Recovery, K::Endurance] {
            for d in [30, 60, 90, 120, 180] {
                for seed in 0..4 {
                    for o in generate_options(&with_profile(kind, d, seed, drills_on())) {
                        let c = max_cadence(&o.workout);
                        assert!(c == 0 || c == DRILL_RPM || (60..=65).contains(&c), "{kind:?} {d} {}", o.workout.name);
                        assert_eq!(o.workout.total_duration_s(), d * 60);
                    }
                    let off = TrainingProfile::default();
                    for o in generate_options(&with_profile(kind, d, seed, off)) {
                        assert_eq!(max_cadence(&o.workout), 0, "{kind:?} {d} {}", o.workout.name);
                        assert_eq!(o.workout.total_duration_s(), d * 60);
                    }
                }
            }
        }
        // Hard kinds never get drills.
        for o in generate_options(&with_profile(K::Threshold, 60, 1, drills_on())) {
            assert!(!cues(&o.workout).iter().any(|c| c.starts_with("Force") || c.starts_with("Cadence drill")));
        }
    }

    /// Highest cadence target of a workout (0 without one).
    fn max_cadence(w: &Workout) -> u16 {
        w.blocks
            .iter()
            .filter_map(|b| match b.kind {
                BlockKind::Steady { cadence, .. }
                | BlockKind::Ramp { cadence, .. }
                | BlockKind::FreeRide { cadence, .. }
                | BlockKind::MaxEffort { cadence, .. } => cadence,
                BlockKind::Intervals { on_cadence, off_cadence, .. } => on_cadence.max(off_cadence),
            })
            .max()
            .unwrap_or(0)
    }

    #[test]
    fn plan_drills_vary_by_day() {
        let w: Vec<Drill> = (0..35).map(Drill::of_day).collect();
        assert!(w.windows(2).all(|p| p[0] == Drill::None || p[1] == Drill::None));
        for d in [Drill::Spin, Drill::Force] {
            // Every weekday gets each drill once in five weeks.
            for wd in 0..7 {
                assert_eq!((0..5).filter(|k| w[k * 7 + wd] == d).count(), 1);
            }
        }
        let on = drills_on();
        for seed in 0..20 {
            let r = GenRequest { drill: Some(Drill::Spin), ..with_profile(K::Endurance, 90, seed, on.clone()) };
            assert!(generate_parts(&r, 1).unwrap().1.iter().any(|p| p.role == Role::Spin));
            let r = GenRequest { drill: Some(Drill::None), ..r };
            assert_eq!(max_cadence(&generate_parts(&r, 1).unwrap().0.workout), 0);
        }
    }

    #[test]
    fn easy_rides_get_force_spin_or_no_drills() {
        let on = drills_on();
        for k in [K::Endurance, K::Recovery] {
            let n = 200;
            let (mut with_force, mut with_spin) = (0, 0);
            for seed in 0..n {
                let r = with_profile(k, 90, seed, on.clone());
                let (o, parts) = generate_parts(&r, 1).unwrap();
                if let Some(s) = parts.iter().find(|p| p.role == Role::Spin) {
                    with_spin += 1;
                    assert!(parts.iter().all(|p| p.role != Role::Force), "one drill per ride");
                    assert!(s.block.cues[0].message.starts_with("Cadence drill 1/"));
                    assert!(o.workout.description.contains("cadence drills"));
                    // The watch gets the drills too.
                    assert_eq!(max_cadence(&crate::workout::garmin_form(&o.workout)), DRILL_RPM);
                    continue;
                }
                assert!(max_cadence(&o.workout) < 90, "{k:?} {seed}: {}", o.workout.name);
                let Some(f) = parts.iter().find(|p| p.role == Role::Force) else {
                    assert!(!o.workout.description.contains("drills"), "{}", o.workout.description);
                    continue;
                };
                with_force += 1;
                match f.block.kind {
                    BlockKind::Intervals { repeat, on_duration_s, on_cadence, off_cadence, .. } => {
                        assert!((2..=4).contains(&repeat), "{repeat}");
                        assert!([240, 300].contains(&on_duration_s));
                        assert!(matches!(on_cadence, Some(60 | 65)) && off_cadence.is_none());
                    }
                    _ => panic!("force drills are intervals"),
                }
                assert!(f.block.cues[0].message.starts_with("Force 1/"), "{:?}", f.block.cues);
                assert!(f.block.cues[0].message.contains("on a climb if you can"));
                assert!(o.workout.description.contains("force drills"), "{}", o.workout.description);
                assert!(o.why.contains("force drills"), "{}", o.why);
                // The Garmin form keeps the force cadence.
                assert!((60..=65).contains(&max_cadence(&crate::workout::garmin_form(&o.workout))));
            }
            let share = |x: i32| x as f64 / n as f64;
            assert!((0.15..=0.35).contains(&share(with_force)), "{k:?} force {with_force}");
            assert!((0.2..=0.4).contains(&share(with_spin)), "{k:?} spin {with_spin}");
        }
    }

    #[test]
    fn force_drills_respect_bands_and_tss_targets() {
        let on = drills_on();
        for (k, tss) in [(K::Endurance, 65.0), (K::Recovery, 45.0)] {
            let (lo, hi) = k.band();
            let (o, parts) = (0..40)
                .find_map(|seed| {
                    let mut r = with_profile(k, 90, seed, on.clone());
                    r.target_tss = Some(tss);
                    generate_parts(&r, 1).filter(|(_, p)| p.iter().any(|p| p.role == Role::Force))
                })
                .expect("force drills");
            assert!(o.target_met, "{k:?} {}", o.tss);
            let f = parts.iter().find(|p| p.role == Role::Force).unwrap();
            let filler = parts.iter().find_map(|p| match p.block.kind {
                BlockKind::Steady { power, .. } if p.role == Role::Filler => Some(power),
                _ => None,
            });
            match f.block.kind {
                BlockKind::Intervals { on_power, off_power, off_duration_s, .. } => {
                    assert!(on_power >= lo - 1e-9 && on_power <= hi + 1e-9, "{k:?} {on_power}");
                    if k == K::Endurance {
                        assert!(on_power >= 0.68 - 1e-9, "upper Z2: {on_power}");
                    }
                    assert!(off_power <= on_power + 1e-9);
                    assert_eq!(off_duration_s, FORCE_OFF_S);
                    if let Some(fp) = filler {
                        assert!((off_power - fp).abs() < 1e-9);
                    }
                }
                _ => panic!("force drills are intervals"),
            }
            assert_eq!(o.workout.total_duration_s(), 90 * 60);
        }
    }

    /// D-46: open warm-up and cool-down, no ramps, no spin cadence (but the openers'
    /// high-cadence efforts).
    #[test]
    fn generated_workouts_are_neutral() {
        let on = drills_on();
        for k in WorkoutKind::ALL {
            for d in [30, 60, 120] {
                for seed in 0..3 {
                    for o in generate_options(&with_profile(k, d, seed, on.clone())) {
                        let b = &o.workout.blocks;
                        assert!(matches!(b[0].kind, BlockKind::FreeRide { cadence: None, .. }), "{k:?} {}", o.workout.name);
                        assert!(matches!(b[b.len() - 1].kind, BlockKind::FreeRide { cadence: None, .. }));
                        assert!(!b.iter().any(|b| matches!(b.kind, BlockKind::Ramp { .. })));
                        // Spin drills are the one fast cadence that is kept (D-46).
                        if o.format_id != "open-spin" && !cues(&o.workout).iter().any(|c| c.starts_with("Cadence drill")) {
                            assert!(max_cadence(&o.workout) <= crate::workout::GARMIN_CADENCE_MAX, "{}", o.workout.name);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn explicit_kind_ignores_the_goal_and_why_explains() {
        for g in Goal::ALL {
            let r = with_profile(K::Vo2max, 60, 4, profile(g));
            for c in generate_options(&r) {
                assert!(formats_for(K::Vo2max).contains(&c.format_id.as_str()));
                assert!(c.workout.name.starts_with("VO2max"));
                assert!(!c.why.is_empty());
            }
        }
        let p = TrainingProfile { weak_spots: vec![W::SustainedPower], ..profile(Goal::RaiseFtp) };
        let o = generate(&with_profile(K::Threshold, 60, 1, p));
        assert!(o.why.starts_with("For your goal: Raise FTP"), "{}", o.why);
        assert!(o.why.contains("works your weak spot: Sustained power"), "{}", o.why);
        // Without a profile: no "why", same result as before.
        let plain = generate(&req(K::Threshold, 60, 3, 1));
        assert!(plain.why.is_empty());
    }

    #[test]
    fn profile_sets_hours_experience_and_maintain_dose() {
        let low = TrainingProfile { weekly_hours: 2.0, experience: Experience::None, ..Default::default() };
        let high = TrainingProfile { weekly_hours: 20.0, experience: Experience::ThreePlus, ..Default::default() };
        let rider = RiderProfile { ftp_w: 250.0, weight_kg: 70.0, ..Default::default() };
        assert!(Req::from(&GenRequest { rider: rider.clone(), ..with_profile(K::Threshold, 60, 1, low) }).level
            < Req::from(&GenRequest { rider, ..with_profile(K::Threshold, 60, 1, high) }).level);
        let gen_ = Req::from(&with_profile(K::Threshold, 60, 1, profile(Goal::GeneralFitness)));
        let maint = Req::from(&with_profile(K::Threshold, 60, 1, profile(Goal::MaintainFitness)));
        assert!(maint.dose_min() < gen_.dose_min());
        assert!(generate(&with_profile(K::Threshold, 60, 1, profile(Goal::MaintainFitness))).tss
            <= generate(&with_profile(K::Threshold, 60, 1, profile(Goal::GeneralFitness))).tss + 1.0);
    }

    #[test]
    fn profile_requests_stay_valid() {
        let p = TrainingProfile {
            cadence_drills: true,
            weak_spots: vec![W::LowCadence, W::Surges, W::Sprint],
            goal: Goal::GravelMtb,
            ..Default::default()
        };
        for k in WorkoutKind::ALL {
            for d in [15, 30, 45, 60, 90, 120, 180] {
                let r = with_profile(k, d, 2, p.clone());
                let o = generate_options(&r);
                if d >= 30 {
                    assert_distinct(&o, &format!("{k:?} {d}"));
                }
                for c in &o {
                    assert_sound(&c.workout, d);
                    assert!(!c.why.is_empty());
                    let back = zwo::parse(&zwo::write(&c.workout)).unwrap();
                    assert_eq!(back, c.workout);
                }
                if d >= 30 {
                    let s = swap(&r, &o, 2, 1);
                    assert!(o.iter().all(|c| c.workout.blocks != s.workout.blocks), "{k:?} {d}");
                }
            }
        }
    }

    #[test]
    fn prng_is_deterministic_and_spread() {
        let mut a = SplitMix64::new(42);
        let mut b = SplitMix64::new(42);
        for _ in 0..100 {
            let x = a.next_f64();
            assert_eq!(x, b.next_f64());
            assert!((0.0..1.0).contains(&x));
        }
        assert_ne!(SplitMix64::new(1).next_u64(), SplitMix64::new(2).next_u64());
    }

    #[test]
    fn rider_level_is_derived() {
        let novice = RiderProfile {
            ftp_w: 150.0,
            weight_kg: 85.0,
            weekly_hours: 2.0,
            years_training: 0.0,
            level: None,
        };
        let pro = RiderProfile {
            ftp_w: 330.0,
            weight_kg: 68.0,
            weekly_hours: 15.0,
            years_training: 10.0,
            level: None,
        };
        assert_eq!(novice.level(), 1);
        assert_eq!(pro.level(), 5);
        assert_eq!(RiderProfile::default().level(), 3);
        let explicit = RiderProfile {
            level: Some(9),
            ..Default::default()
        };
        assert_eq!(explicit.level(), 5);
    }

    #[test]
    fn work_dose_table_scales() {
        let d = |k, m, l, i| work_dose_min(k, m, l, i);
        assert_eq!(d(K::Vo2max, 60, 3, 3), 14.0);
        assert!(d(K::Vo2max, 75, 3, 3) > 14.0 && d(K::Vo2max, 75, 3, 3) < 18.0);
        assert!(d(K::Threshold, 60, 1, 3) < d(K::Threshold, 60, 5, 3));
        assert!(d(K::Threshold, 60, 3, 1) < d(K::Threshold, 60, 3, 5));
        assert_eq!(d(K::Tempo, 240, 3, 3), 120.0);
    }

    #[test]
    fn every_kind_has_three_formats_and_unique_ids() {
        for k in WorkoutKind::ALL {
            assert!(formats_for(k).len() >= 3, "{k:?}");
        }
        let mut ids: Vec<_> = FORMATS.iter().map(|f| f.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), FORMATS.len());
    }

    #[test]
    fn formats_stay_in_their_band() {
        // The late formats' efforts are sweet spot and threshold inside an endurance ride.
        for fmt in FORMATS.iter().filter(|f| !f.late) {
            let (lo, hi) = fmt.kind.band();
            for pc in fmt.pieces {
                assert!(pc.on.0 >= lo - 1e-9 && pc.on.1 <= hi + 1e-9, "{}", fmt.id);
                if let Off::Work(a, b) = pc.off {
                    assert!(a >= lo - 1e-9 && b <= hi + 1e-9, "{}", fmt.id);
                }
                // Whole minutes per rep, so filler and totals stay in whole minutes.
                assert!(
                    (pc.on_s + pc.off_s) % 60 == 0 && pc.set_rest_s % 60 == 0,
                    "{}",
                    fmt.id
                );
            }
        }
    }

    #[test]
    fn same_seed_same_result_and_other_seeds_differ() {
        for k in WorkoutKind::ALL {
            let r = req(k, 60, 3, 7);
            let options = generate_options(&r);
            assert_eq!(options, generate_options(&r));
            assert_eq!(generate(&r), generate(&r));
            assert_eq!(swap(&r, &options, 1, 1), swap(&r, &options, 1, 1));
        }
        let a = generate_options(&req(K::Vo2max, 60, 3, 1));
        assert!((2..20).any(|s| generate_options(&req(K::Vo2max, 60, 3, s)) != a));
    }

    #[test]
    fn three_distinct_options() {
        for k in WorkoutKind::ALL {
            for d in DURS {
                for level in 1..=5 {
                    let o = generate_options(&req(k, d, level, 11));
                    assert_distinct(&o, &format!("{k:?} {d} L{level}"));
                    if d >= 45 {
                        assert_ne!(o[0].format_id, o[1].format_id, "{k:?} {d}");
                        assert_ne!(o[0].format_id, o[2].format_id, "{k:?} {d}");
                        assert_ne!(o[1].format_id, o[2].format_id, "{k:?} {d}");
                    }
                }
            }
        }
    }

    #[test]
    fn swap_avoids_shown_formats() {
        for k in WorkoutKind::ALL {
            let r = req(k, 90, 3, 5);
            let opts = generate_options(&r);
            let n_formats = formats_for(k).len();
            for n in 1..4 {
                let s = swap(&r, &opts, 0, n);
                assert!(opts.iter().all(|o| o.workout.blocks != s.workout.blocks));
                if n_formats > 3 {
                    assert!(opts.iter().all(|o| o.format_id != s.format_id), "{k:?}");
                }
            }
        }
    }

    #[test]
    fn durations_and_blocks_are_sane() {
        for k in WorkoutKind::ALL {
            for d in [15, 20, 30, 45, 60, 75, 90, 120, 180] {
                for level in [1, 3, 5] {
                    for seed in 0..3 {
                        let r = req(k, d, level, seed);
                        for o in generate_options(&r) {
                            let w = &o.workout;
                            assert_sound(w, d);
                            for b in &w.blocks {
                                match b.kind {
                                    BlockKind::Intervals {
                                        repeat,
                                        on_duration_s,
                                        off_duration_s,
                                        ..
                                    } => {
                                        assert!(repeat >= 1 && on_duration_s > 0);
                                        assert!(off_duration_s > 0);
                                    }
                                    BlockKind::Steady { duration_s, .. } => {
                                        assert!(duration_s % 15 == 0, "{}", w.name)
                                    }
                                    _ => {}
                                }
                            }
                            assert!(!w.name.contains('{'), "{}", w.name);
                            assert!(!w.name.contains(" 1×"), "{}", w.name);
                            assert!(w.name.starts_with(k.label()));
                            assert!(!w.description.is_empty());
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn powers_respect_kind_bands() {
        for k in WorkoutKind::ALL {
            let (lo, hi) = k.band();
            for d in DURS {
                for level in 1..=5 {
                    for target in [None, Some(0.5), Some(2.0)] {
                        let mut r = req(k, d, level, 3);
                        r.target_tss = target.map(|f| f * d as f64);
                        let (_, parts) = generate_parts(&r, 1).unwrap();
                        for p in &parts {
                            let powers: Vec<(f64, bool)> = match p.block.kind {
                                BlockKind::Steady { power, .. } => vec![(power, false)],
                                BlockKind::Ramp {
                                    power_start,
                                    power_end,
                                    ..
                                } => vec![(power_start, false), (power_end, false)],
                                BlockKind::Intervals {
                                    on_power,
                                    off_power,
                                    ..
                                } => vec![(on_power, true), (off_power, p.off_is_work)],
                                _ => vec![],
                            };
                            for (pw, work) in powers {
                                assert!(pw <= hi.max(1.10) + 1e-9, "{k:?} {pw}");
                                assert!(pw >= 0.40 - 1e-9, "{k:?} {pw}");
                                match p.role {
                                    Role::Main if work => assert!(
                                        pw >= lo - 1e-9 && pw <= hi + 1e-9,
                                        "{k:?} main {pw}"
                                    ),
                                    Role::Main | Role::Rest => assert!(pw <= 0.55),
                                    Role::Filler if k == K::Recovery => assert!((0.50..=0.57).contains(&pw)),
                                    Role::Filler => assert!((0.56..=0.75).contains(&pw)),
                                    Role::Warmup | Role::Cooldown => assert!(pw <= 0.75),
                                    Role::Opener => assert!(pw <= hi.max(0.75) + 1e-9),
                                    Role::Force | Role::Spin => assert!(pw >= lo - 1e-9 && pw <= hi + 1e-9),
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn tss_target_is_met() {
        let mut checked = 0;
        let mut fails = Vec::new();
        for k in WorkoutKind::ALL {
            for d in DURS {
                for level in 1..=5 {
                    let base = generate(&req(k, d, level, 9)).tss;
                    // ±10 % from the default everywhere (−5 % on 30-min rides, whose
                    // open warm-up and cool-down weigh a third); ±20 % on rides of an
                    // hour or more for mid levels. Outside that, the kind's bands and
                    // the open warm-up/cool-down (counted at 60 %) may make it
                    // impossible (then `target_met` is false, tested below).
                    let wide = d >= 60 && (2..=4).contains(&level) && k != K::Recovery;
                    let factors: &[f64] = if wide {
                        &[0.8, 0.9, 1.1, 1.2]
                    } else if d < 45 {
                        &[0.95, 1.1]
                    } else {
                        &[0.9, 1.1]
                    };
                    for &f in factors {
                        let mut r = req(k, d, level, 9);
                        let target = base * f;
                        r.target_tss = Some(target);
                        for o in generate_options(&r) {
                            let tss = estimate_tss(&o.workout);
                            assert!((tss - o.tss).abs() < 1e-9);
                            if (tss - target).abs() > target * 0.10 + 1e-9 {
                                fails.push(format!(
                                    "{k:?} {d} L{level} ×{f}: {tss:.1} vs {target:.1} ({})",
                                    o.workout.name
                                ));
                            }
                            assert_eq!(o.target_met, (tss - target).abs() <= target * 0.10 + 1e-9);
                            assert_eq!(o.workout.total_duration_s(), d * 60);
                            checked += 1;
                        }
                    }
                }
            }
        }
        assert!(
            fails.is_empty(),
            "{} misses:\n{}",
            fails.len(),
            fails.join("\n")
        );
        assert!(checked > 1000);
    }

    #[test]
    fn typical_absolute_targets_are_met() {
        // (kind, minutes, TSS) a coach might ask for.
        let cases = [
            (K::Recovery, 45, 23.0),
            (K::Endurance, 90, 65.0),
            (K::Endurance, 120, 90.0),
            (K::Tempo, 60, 60.0),
            (K::SweetSpot, 75, 80.0),
            (K::Threshold, 60, 70.0),
            (K::Vo2max, 60, 65.0),
            (K::Anaerobic, 60, 55.0),
            (K::Mixed, 90, 95.0),
            (K::Openers, 45, 35.0),
        ];
        for (k, d, t) in cases {
            for level in 1..=5 {
                let mut r = req(k, d, level, 4);
                r.target_tss = Some(t);
                let o = generate(&r);
                assert!(o.target_met, "{k:?} {d} L{level}: {:.1} vs {t}", o.tss);
            }
        }
    }

    #[test]
    fn unreachable_target_is_flagged() {
        let mut r = req(K::Recovery, 60, 3, 1);
        r.target_tss = Some(150.0);
        let o = generate(&r);
        assert!(!o.target_met);
        assert_eq!(o.workout.total_duration_s(), 3600);
    }

    #[test]
    fn names_and_cues_read_well() {
        let r = req(K::Vo2max, 60, 3, 2);
        let o = assemble(&Req::from(&r), derive(2, 1), format_by_id("vo2-3").unwrap(), 0).unwrap().0;
        assert!(
            o.workout.name.starts_with("VO2max · "),
            "{}",
            o.workout.name
        );
        assert!(o.workout.name.ends_with("×3 min"), "{}", o.workout.name);
        let cues = cues(&o.workout);
        assert!(cues.iter().any(|c| c.starts_with("Interval 1/")), "{cues:?}");
        assert!(o.workout.description.contains("TSS"));
        assert!(o.workout.description.contains("min of work"));
    }
    /// Efforts above Z2 of a workout: (start s, length s, power).
    fn efforts(w: &Workout) -> Vec<(u32, u32, f64)> {
        w.timeline()
            .segments()
            .iter()
            .filter_map(|s| s.power_start.filter(|p| *p > 0.76).map(|p| (s.start_s, s.duration_s, p)))
            .collect()
    }

    #[test]
    fn late_sweet_spot_efforts_come_after_two_thirds() {
        for seed in 0..20 {
            let g = generate_format(&req(K::Endurance, 180, 3, seed), "end-late-ss").unwrap();
            assert_eq!(g.format_id, "end-late-ss");
            assert_sound(&g.workout, 180);
            let e = efforts(&g.workout);
            assert!(e.iter().all(|x| x.0 >= 120 * 60), "seed {seed}: {e:?}");
            let work: u32 = e.iter().map(|x| x.1).sum();
            assert!((20 * 60..=30 * 60).contains(&work), "seed {seed}: {work} s");
            assert!(e.iter().all(|x| (0.84..=0.97).contains(&x.2)), "{e:?}");
        }
    }

    #[test]
    fn late_threshold_efforts_come_after_two_thirds() {
        for seed in 0..20 {
            let g = generate_format(&req(K::Endurance, 180, 3, seed), "end-late-thr").unwrap();
            assert_sound(&g.workout, 180);
            let e = efforts(&g.workout);
            assert!(e.iter().all(|x| x.0 >= 120 * 60), "seed {seed}: {e:?}");
            let work: u32 = e.iter().map(|x| x.1).sum();
            assert!((16 * 60..=20 * 60).contains(&work), "seed {seed}: {work} s");
            assert!(e.iter().all(|x| (0.94..=1.05).contains(&x.2)), "{e:?}");
        }
    }

    /// More TSS asked of the same ride: more repetitions, never fewer.
    #[test]
    fn late_efforts_take_more_reps_for_more_tss() {
        let reps = |tss: f64| {
            let r = GenRequest { target_tss: Some(tss), ..req(K::Endurance, 180, 3, 5) };
            let g = generate_format(&r, "end-late-ss").unwrap();
            efforts(&g.workout).len().min(99) as u32
        };
        let plain = generate_format(&req(K::Endurance, 180, 3, 5), "end-late-ss").unwrap().tss;
        let (low, high) = (reps(plain * 0.85), reps(plain * 1.1));
        assert!(low < high, "{low} vs {high}");
        assert!(low >= 2 && high <= 3);
    }

    /// The late formats belong to the plan's long rides only: the pickers never offer them.
    #[test]
    fn late_formats_stay_out_of_the_pickers() {
        for seed in 0..30 {
            for d in [60, 90, 150, 180] {
                let o = generate_options(&req(K::Endurance, d, 3, seed));
                assert!(o.iter().all(|g| !g.format_id.starts_with("end-late")), "{d} {seed}");
            }
        }
    }
}
