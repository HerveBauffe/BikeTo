//! Workout editor: live previews, the indoor form preview and the generator.
//!
//! The editor works on one `velo_core::workout::Workout`; saving goes through
//! `library::workout_save`. The pure helpers take the rider FTP / profile as arguments so
//! they can be tested without a database; the commands read them from the settings.

use crate::library::{self, Category};
use crate::ride::{chart_segments, ChartSegment};
use crate::storage;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use crate::plan::blocking;
use velo_core::generator::{self, GenOption, GenRequest, RiderProfile, WorkoutKind};
use velo_core::plan::SessionKind;
use velo_core::profile::TrainingProfile;
use velo_core::workout::{self, IndoorCtx, Workout};

type Result<T> = std::result::Result<T, String>;

/// FTP used when no rider settings are stored yet (same as `RideConfig::default`).
pub const DEFAULT_FTP_W: f64 = 200.0;
/// Durations the generator accepts from the editor (minutes).
pub const GEN_DURATION_MIN: (u32, u32) = (30, 180);

// ---------------------------------------------------------------------------
// Preview

/// The live numbers and profile shown under the editor (same values as `WorkoutSummary`).
#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub duration_s: u32,
    pub tss: f64,
    #[serde(rename = "if")]
    pub intensity: f64,
    /// Derived category (`library::categorize`).
    pub category: Category,
    pub zone_s: [f64; 6],
    pub free_s: f64,
    pub segments: Vec<ChartSegment>,
    /// One line for the main set ("2 × 10 min @ 71 %", `library::main_set`) and its target
    /// power as fractions of FTP (`[start, end]`, equal unless a ramp; `null` without one).
    pub main_set: String,
    pub main_set_power: Option<[f64; 2]>,
    /// Why `workout_save` would refuse the blocks (the name is not checked), if it would.
    pub problem: Option<String>,
}

pub fn preview(w: &Workout) -> Preview {
    let (zone_s, free_s) = library::chart_zone_seconds(w);
    let mut named = w.clone();
    if named.name.trim().is_empty() {
        named.name = "x".into();
    }
    let category = library::categorize(w);
    let main_set_power = workout::main_set(w).1.filter(|_| category != Category::FtpTest).map(|(a, b)| [a, b]);
    Preview {
        main_set: library::main_set(w, category),
        main_set_power,
        duration_s: w.total_duration_s(),
        tss: workout::estimate_tss(w),
        intensity: workout::estimate_if(w),
        category,
        zone_s,
        free_s,
        segments: chart_segments(&w.timeline()),
        problem: library::validate(&named).err(),
    }
}

// ---------------------------------------------------------------------------
// Indoor form (D-46)

/// `workout_indoor_preview`: a workout as ridden in BikeTo
/// (`velo_core::workout::indoor_form`), its preview, one line per step and the notes of
/// what changed.
#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndoorPreview {
    pub workout: Workout,
    pub preview: Preview,
    /// "Warm-up · 10 min from 45 % (113 W) to 65 % (163 W)", "3 × 8 min at 95 % (238 W) / …"
    pub steps: Vec<String>,
    /// What the indoor form changed ("Spin drills added: 4 × 1 min at 100–110 rpm", …);
    /// empty when the workout plays as stored.
    pub notes: Vec<String>,
}

/// "25 min", "1 h 05", "30 s", "1 min 30".
fn dur(s: u32) -> String {
    match (s / 3600, (s % 3600) / 60, s % 60) {
        (0, 0, sec) => format!("{sec} s"),
        (0, m, 0) => format!("{m} min"),
        (0, m, sec) => format!("{m} min {sec:02}"),
        (h, 0, _) => format!("{h} h"),
        (h, m, _) => format!("{h} h {m:02}"),
    }
}

/// "95 % (238 W)".
fn at(p: f64, ftp_w: f64) -> String {
    format!("{:.0} % ({:.0} W)", p * 100.0, p * ftp_w)
}

/// " at 65 rpm".
fn rpm(c: Option<u16>) -> String {
    c.map(|c| format!(" at {c} rpm")).unwrap_or_default()
}

/// One line per block, powers at `ftp_w`. Open free-ride steps first and last read as
/// the open warm-up and cool-down.
pub fn step_lines(w: &Workout, ftp_w: f64) -> Vec<String> {
    use workout::BlockKind as B;
    use workout::RampRole as R;
    let n = w.blocks.len();
    w.blocks
        .iter()
        .enumerate()
        .map(|(i, b)| match b.kind {
            B::FreeRide { duration_s, .. } if i == 0 && n > 1 => format!("Open warm-up · {}", dur(duration_s)),
            B::FreeRide { duration_s, .. } if i + 1 == n && n > 1 => format!("Open cool-down · {}", dur(duration_s)),
            B::FreeRide { duration_s, .. } => format!("Free ride · {}", dur(duration_s)),
            B::Steady { duration_s, power, cadence } => {
                format!("{} at {}{}", dur(duration_s), at(power, ftp_w), rpm(cadence))
            }
            B::Ramp { role, duration_s, power_start, power_end, .. } => {
                let head = match role {
                    R::Warmup => "Warm-up · ",
                    R::Cooldown => "Cool-down · ",
                    R::Ramp => "",
                };
                format!("{head}{} from {} to {}", dur(duration_s), at(power_start, ftp_w), at(power_end, ftp_w))
            }
            B::Intervals { repeat, on_duration_s, off_duration_s, on_power, off_power, on_cadence, off_cadence } => {
                format!(
                    "{repeat} × {} at {}{} / {} at {}{}",
                    dur(on_duration_s),
                    at(on_power, ftp_w),
                    rpm(on_cadence),
                    dur(off_duration_s),
                    at(off_power, ftp_w),
                    rpm(off_cadence)
                )
            }
            B::MaxEffort { duration_s, .. } => format!("{} all-out", dur(duration_s)),
        })
        .collect()
}

pub fn indoor_preview(w: &Workout, ctx: &IndoorCtx, ftp_w: f64) -> IndoorPreview {
    let (o, notes) = workout::indoor_form(w, ctx);
    IndoorPreview { preview: preview(&o), steps: step_lines(&o, ftp_w), workout: o, notes }
}

/// FNV-1a, a stable seed from an id.
fn seed_of(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

/// The indoor form's context for `w` (D-46): the training profile's cadence-drills switch;
/// the kind from the planned session (`session_id`: its workout kind, or its library
/// workout's category), else the library workout (`workout_id`), else the generated
/// workout's kind tag, else the workout's own category; the seed from the session id, else
/// the workout id, else the name.
pub fn indoor_ctx(conn: &Connection, w: &Workout, session_id: Option<&str>, workout_id: Option<&str>) -> IndoorCtx {
    let drills = crate::settings::training(conn).ok().flatten().is_some_and(|t| t.profile.cadence_drills);
    let lib_kind = |id: &str| library::get_live(conn, id).ok().and_then(|s| crate::plan::category_kind(s.category()));
    let session = session_id.and_then(|id| crate::plan::get_session(conn, id).ok());
    let kind = match session.as_ref().map(|s| &s.kind) {
        Some(SessionKind::Workout { workout_kind }) => Some(*workout_kind),
        Some(SessionKind::Library { workout_id }) => lib_kind(workout_id),
        Some(SessionKind::FtpTest | SessionKind::Event | SessionKind::GroupRide { .. } | SessionKind::Strength { .. }) => None,
        None => workout_id
            .and_then(lib_kind)
            .or_else(|| WorkoutKind::from_tags(&w.tags))
            .or_else(|| crate::plan::category_kind(library::categorize(w))),
    };
    IndoorCtx { drills, kind, seed: seed_of(session_id.or(workout_id).unwrap_or(&w.name)) }
}

// ---------------------------------------------------------------------------
// Generator

/// Training type picked in the UI: one of the generator kinds, or "auto" (pick for me).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum KindChoice {
    Kind(WorkoutKind),
    Auto(AutoKind),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoKind {
    Auto,
}

/// What the editor sends: the rider profile is added from the settings.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditorGenRequest {
    pub kind: KindChoice,
    pub duration_min: u32,
    pub intensity: u8,
    #[serde(default)]
    pub target_tss: Option<f64>,
    pub seed: u64,
}

/// One option card.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GenCard {
    pub format_id: String,
    pub workout: Workout,
    pub tss: f64,
    pub target_met: bool,
    /// Why this option suits the training profile (empty without one).
    #[serde(default)]
    pub why: String,
    /// Filled in results; ignored when sent back for a swap.
    #[serde(default, skip_deserializing)]
    pub preview: Option<Preview>,
}

impl From<GenOption> for GenCard {
    fn from(o: GenOption) -> Self {
        let p = preview(&o.workout);
        GenCard { format_id: o.format_id, workout: o.workout, tss: o.tss, target_met: o.target_met, why: o.why, preview: Some(p) }
    }
}

impl From<&GenCard> for GenOption {
    fn from(c: &GenCard) -> Self {
        GenOption {
            format_id: c.format_id.clone(),
            workout: c.workout.clone(),
            tss: c.tss,
            target_met: c.target_met,
            why: c.why.clone(),
        }
    }
}

/// `workout_generate` result. `kind` is the resolved kind (the pick for "auto"); send it
/// back in swap requests so the swapped card has the same kind.
#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GenResult {
    pub kind: WorkoutKind,
    pub options: Vec<GenCard>,
}

/// Rider profile for the generator: stored FTP and weight; weekly hours and years of
/// training from the training profile (D-32), else `RiderProfile::default` (6 h, 2 years).
pub fn rider_profile(ftp_w: Option<f64>, weight_kg: Option<f64>, training: Option<&TrainingProfile>) -> RiderProfile {
    let d = RiderProfile::default();
    let pos = |v: Option<f64>| v.filter(|x| x.is_finite() && *x > 0.0);
    let r = RiderProfile { ftp_w: pos(ftp_w).unwrap_or(d.ftp_w), weight_kg: pos(weight_kg).unwrap_or(d.weight_kg), ..d };
    match training {
        Some(t) => r.with_training(t),
        None => r,
    }
}

/// What the generator gets from the settings: rider profile and the training profile
/// (`None` until set: then "Pick for me" uses the default profile's weights and the
/// formats are not biased).
#[derive(Clone, PartialEq, Debug, Default)]
pub struct GenContext {
    pub rider: RiderProfile,
    pub training: Option<TrainingProfile>,
}

impl GenContext {
    pub fn new(ftp_w: Option<f64>, weight_kg: Option<f64>, training: Option<TrainingProfile>) -> Self {
        GenContext { rider: rider_profile(ftp_w, weight_kg, training.as_ref()), training }
    }
}

/// The generator request: kind resolved ("Pick for me" = `generator::pick_kind` with the
/// training profile), duration in 30–180 min (15-min steps), intensity 1–5, a non-positive
/// or non-finite TSS target dropped.
pub fn gen_request(r: &EditorGenRequest, ctx: &GenContext) -> GenRequest {
    let d = r.duration_min.clamp(GEN_DURATION_MIN.0, GEN_DURATION_MIN.1);
    let duration_min = ((d + 7) / 15 * 15).clamp(GEN_DURATION_MIN.0, GEN_DURATION_MIN.1);
    let kind = match r.kind {
        KindChoice::Kind(k) => k,
        KindChoice::Auto(_) => {
            generator::pick_kind(&ctx.training.clone().unwrap_or_default(), duration_min, r.seed)
        }
    };
    GenRequest {
        kind,
        duration_min,
        intensity: r.intensity.clamp(1, 5),
        rider: ctx.rider.clone(),
        seed: r.seed,
        target_tss: r.target_tss.filter(|t| t.is_finite() && *t > 0.0),
        profile: ctx.training.clone(),
        drill: None,
    }
}

pub fn generate(r: &EditorGenRequest, ctx: &GenContext) -> GenResult {
    let req = gen_request(r, ctx);
    GenResult { kind: req.kind, options: generator::generate_options(&req).into_iter().map(GenCard::from).collect() }
}

pub fn swap(r: &EditorGenRequest, ctx: &GenContext, options: &[GenCard], index: usize, n: u32) -> Result<GenCard> {
    if index >= options.len() {
        return Err("No such option".into());
    }
    let req = gen_request(r, ctx);
    let opts: Vec<GenOption> = options.iter().map(GenOption::from).collect();
    Ok(generator::swap(&req, &opts, index, n.max(1)).into())
}

// ---------------------------------------------------------------------------
// Commands

fn rider(conn: &Connection) -> (Option<f64>, Option<f64>) {
    match storage::rider_settings(conn) {
        Ok(Some(r)) => (Some(r.ftp_w), Some(r.weight_kg)),
        _ => (None, None),
    }
}

fn ftp(conn: &Connection) -> f64 {
    rider(conn).0.filter(|f| f.is_finite() && *f > 0.0).unwrap_or(DEFAULT_FTP_W)
}

#[tauri::command]
pub fn workout_preview(workout: Workout) -> Preview {
    preview(&workout)
}

/// A workout as ridden in BikeTo (D-46): the Workout screen's chart, steps and notes.
/// `session_id` / `workout_id`: the planned session or library workout it comes from
/// (they give the kind and the seed, see [`indoor_ctx`]).
#[tauri::command]
pub async fn workout_indoor_preview(app: tauri::AppHandle, workout: Workout, session_id: Option<String>, workout_id: Option<String>) -> Result<IndoorPreview> {
    blocking(app, move |db| {
        let conn = db.conn();
        let ctx = indoor_ctx(&conn, &workout, session_id.as_deref(), workout_id.as_deref());
        Ok(indoor_preview(&workout, &ctx, ftp(&conn)))
    })
    .await
}

fn gen_context(conn: &Connection) -> GenContext {
    let (f, w) = rider(conn);
    let training = match crate::settings::training(conn) {
        Ok(t) => t.map(|t| t.profile),
        Err(e) => {
            log::warn!("cannot read the training profile: {e}");
            None
        }
    };
    GenContext::new(f, w, training)
}

#[tauri::command]
pub async fn workout_generate(app: tauri::AppHandle, request: EditorGenRequest) -> Result<GenResult> {
    blocking(app, move |db| Ok(generate(&request, &gen_context(&db.conn())))).await
}

#[tauri::command]
pub async fn workout_generate_swap(app: tauri::AppHandle, request: EditorGenRequest, options: Vec<GenCard>, index: usize, n: u32) -> Result<GenCard> {
    blocking(app, move |db| swap(&request, &gen_context(&db.conn()), &options, index, n)).await
}

// ---------------------------------------------------------------------------
// Tests

#[cfg(test)]
mod tests {
    use super::*;
    use velo_core::workout::Block;

    fn req(kind: KindChoice, seed: u64) -> EditorGenRequest {
        EditorGenRequest { kind, duration_min: 60, intensity: 3, target_tss: None, seed }
    }

    #[test]
    fn preview_matches_library_summary_and_reports_problems() {
        let with = |blocks| Workout { name: String::new(), blocks, ..Workout::default() };
        let w = with(vec![Block::steady(600, 0.7)]);
        let p = preview(&w);
        assert_eq!(p.duration_s, 600);
        assert_eq!(p.tss, workout::estimate_tss(&w));
        assert_eq!(p.segments.len(), 1);
        assert_eq!(p.problem, None, "an empty name is not a block problem");
        assert!(preview(&with(vec![Block::steady(0, 0.7)])).problem.unwrap().starts_with("Block 1"));
        assert!(preview(&with(vec![])).problem.is_some());
    }

    #[test]
    fn kind_choice_deserializes() {
        let r: EditorGenRequest =
            serde_json::from_str(r#"{"kind":"sweet_spot","durationMin":60,"intensity":3,"seed":1}"#).unwrap();
        assert_eq!(r.kind, KindChoice::Kind(WorkoutKind::SweetSpot));
        let r: EditorGenRequest =
            serde_json::from_str(r#"{"kind":"auto","durationMin":60,"intensity":3,"targetTss":null,"seed":1}"#).unwrap();
        assert_eq!(r.kind, KindChoice::Auto(AutoKind::Auto));
    }

    #[test]
    fn request_is_clamped_and_auto_is_deterministic() {
        let mut r = req(KindChoice::Auto(AutoKind::Auto), 42);
        r.duration_min = 400;
        r.intensity = 9;
        r.target_tss = Some(-5.0);
        let g = gen_request(&r, &GenContext::default());
        assert_eq!(g.duration_min, 180);
        assert_eq!(g.intensity, 5);
        assert_eq!(g.target_tss, None);
        assert_eq!(g.kind, gen_request(&r, &GenContext::default()).kind);
        assert!([WorkoutKind::Endurance, WorkoutKind::Tempo, WorkoutKind::SweetSpot].contains(&g.kind));
        r.duration_min = 50;
        assert_eq!(gen_request(&r, &GenContext::default()).duration_min, 45);
        // Different seeds reach several kinds.
        let kinds: std::collections::HashSet<_> = (0..50).map(|s| generator::pick_kind(&TrainingProfile::default(), 60, s)).collect();
        assert!(kinds.len() > 3);
        assert!(!kinds.contains(&WorkoutKind::Recovery) && !kinds.contains(&WorkoutKind::Openers));
    }

    #[test]
    fn rider_profile_defaults() {
        let d = RiderProfile::default();
        let p = rider_profile(Some(280.0), None, None);
        assert_eq!(p.ftp_w, 280.0);
        assert_eq!(p.weight_kg, d.weight_kg);
        assert_eq!(p.weekly_hours, d.weekly_hours);
        assert_eq!(rider_profile(Some(f64::NAN), Some(-1.0), None), d);
        // The training profile provides hours and experience.
        let t = TrainingProfile {
            weekly_hours: 12.0,
            experience: velo_core::profile::Experience::ThreePlus,
            ..TrainingProfile::default()
        };
        let p = rider_profile(None, None, Some(&t));
        assert_eq!((p.weekly_hours, p.years_training), (12.0, 5.0));
        assert_eq!(rider_profile(None, None, Some(&TrainingProfile::default())), d, "the default profile changes nothing");
    }

    #[test]
    fn auto_follows_the_training_profile_and_cards_say_why() {
        use velo_core::profile::Goal;
        let crit = GenContext::new(None, None, Some(TrainingProfile { goal: Goal::Crits, ..TrainingProfile::default() }));
        let hard: usize = (0..200)
            .filter(|&s| {
                matches!(
                    gen_request(&req(KindChoice::Auto(AutoKind::Auto), s), &crit).kind,
                    WorkoutKind::Vo2max | WorkoutKind::Anaerobic | WorkoutKind::Mixed
                )
            })
            .count();
        assert!(hard > 120, "{hard}");
        let g = generate(&req(KindChoice::Kind(WorkoutKind::Endurance), 3), &crit);
        assert_eq!(g.kind, WorkoutKind::Endurance, "an explicit kind stays");
        assert!(g.options.iter().all(|o| !o.why.is_empty()));
        // Without a stored profile: no "why".
        let g = generate(&req(KindChoice::Kind(WorkoutKind::Endurance), 3), &GenContext::default());
        assert!(g.options.iter().all(|o| o.why.is_empty()));
    }

    #[test]
    fn generate_three_valid_options_and_swap() {
        let r = req(KindChoice::Kind(WorkoutKind::Threshold), 7);
        let g = generate(&r, &GenContext::default());
        assert_eq!(g.kind, WorkoutKind::Threshold);
        assert_eq!(g.options.len(), 3);
        for o in &g.options {
            let p = o.preview.as_ref().unwrap();
            assert_eq!(p.problem, None);
            assert!((p.duration_s as i64 - 3600).abs() <= 60, "{}", p.duration_s);
            library::validate(&o.workout).unwrap();
        }
        assert_eq!(g, generate(&r, &GenContext::default()), "same seed, same options");

        // Swap round-trips the cards through JSON as the UI does.
        let json = serde_json::to_string(&g.options).unwrap();
        let back: Vec<GenCard> = serde_json::from_str(&json).unwrap();
        let s = swap(&r, &GenContext::default(), &back, 1, 1).unwrap();
        assert!(g.options.iter().all(|o| o.workout != s.workout));
        assert_eq!(s, swap(&r, &GenContext::default(), &back, 1, 1).unwrap());
        assert!(swap(&r, &GenContext::default(), &back, 3, 1).is_err());
    }

    #[test]
    fn results_serialize_camel_case() {
        let g = generate(&req(KindChoice::Kind(WorkoutKind::Endurance), 3), &GenContext::default());
        let v = serde_json::to_value(&g).unwrap();
        assert_eq!(v["kind"], "endurance");
        let o = &v["options"][0];
        assert!(o["why"].is_string() && o["formatId"].is_string() && o["targetMet"].is_boolean() && o["preview"]["if"].is_number());
        assert!(o["preview"]["durationS"].is_number() && o["preview"]["zoneS"].is_array());
    }

    #[test]
    fn indoor_preview_lists_steps_and_notes() {
        let w = Workout {
            name: "SST".into(),
            blocks: vec![
                Block::free_ride(900),
                Block::intervals(3, 480, 0.95, 240, 0.55),
                Block::max_effort(30),
                Block::intervals(2, 300, 0.70, 180, 0.60).with_cadence(65),
                Block::free_ride(600),
            ],
            ..Default::default()
        };
        let o = indoor_preview(&w, &IndoorCtx::default(), 250.0);
        assert_eq!(
            o.steps,
            [
                "Warm-up · 15 min from 45 % (112 W) to 70 % (175 W)",
                "3 × 8 min at 95 % (238 W) / 4 min at 55 % (138 W)",
                "30 s all-out",
                "2 × 5 min at 70 % (175 W) at 65 rpm / 3 min at 60 % (150 W)",
                "Cool-down · 10 min from 60 % (150 W) to 45 % (112 W)",
            ]
        );
        assert_eq!(o.notes.len(), 2);
        assert_eq!(o.preview.duration_s, w.total_duration_s());
        assert_eq!(step_lines(&w, 250.0)[0], "Open warm-up · 15 min");
        assert_eq!(dur(3900), "1 h 05");
        assert_eq!(dur(90), "1 min 30");
        let v = serde_json::to_value(&o).unwrap();
        assert!(v["notes"].is_array() && v["steps"].is_array() && v["workout"]["blocks"].is_array());
        assert_eq!(seed_of("a"), seed_of("a"));
        assert_ne!(seed_of("a"), seed_of("b"));
    }
}
