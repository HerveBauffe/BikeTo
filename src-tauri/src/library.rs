//! The workout library: stored workouts (`workout` records, D-09/D-25), built-in samples
//! seeded once, ZWO import/export, and the summaries the Home page lists.
//!
//! The pure functions take a `&Connection` so they can be tested on an in-memory
//! database; the `#[tauri::command]`s at the bottom are thin wrappers.

use crate::ride::{chart_segments, ChartSegment};
use crate::storage::{self, Db, Record, RideSource};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};
use crate::plan::blocking;
use velo_core::ride::Cue;
use velo_core::workout::{self, BlockKind, SegmentKind, Workout};
use velo_core::generator::WorkoutKind;
use velo_core::zones::{self, ZONE_COUNT};
use velo_core::zwo;

type Result<T> = std::result::Result<T, String>;

// ---------------------------------------------------------------------------
// Record

/// Training category shown on cards and used by the Home filters. The first seven are
/// power bands; `Mixed` and `FtpTest` are derived from the whole workout ([`categorize`]).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Category {
    Recovery,
    Endurance,
    Tempo,
    SweetSpot,
    Threshold,
    Vo2max,
    Anaerobic,
    /// Substantial work in two or more distinct hard bands (see [`categorize`]).
    Mixed,
    /// An FTP or ramp test (by name or tag).
    FtpTest,
}

/// The category of each band of [`CATEGORY_LIMITS`] (index = band).
const BAND_CATEGORIES: [Category; 7] = [
    Category::Recovery,
    Category::Endurance,
    Category::Tempo,
    Category::SweetSpot,
    Category::Threshold,
    Category::Vo2max,
    Category::Anaerobic,
];

/// Upper limits (fraction of FTP, inclusive) of the category bands; above the last is
/// anaerobic. The six zones with the sweet-spot band cut out of Z3/Z4 (D-29).
pub use velo_core::zones::CATEGORY_LIMITS;

/// Where a stored workout came from.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WorkoutSource {
    BuiltIn,
    Imported,
    Created,
    Generated,
}

/// A workout in the library (record kind `workout`).
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredWorkout {
    /// ULID (built-ins have fixed ids, see [`BUILTINS`]).
    pub id: String,
    pub updated_at: i64,
    #[serde(default)]
    pub deleted: bool,
    pub created_at: i64,
    pub source: WorkoutSource,
    #[serde(default)]
    pub favorite: bool,
    /// Set by the user; `None` = derived from the workout ([`categorize`]).
    #[serde(default)]
    pub category_override: Option<Category>,
    /// Start time (ms) of the latest saved ride of this workout.
    #[serde(default)]
    pub last_ridden_at: Option<i64>,
    pub workout: Workout,
}

impl Record for StoredWorkout {
    const KIND: &'static str = "workout";
    fn id(&self) -> std::borrow::Cow<'_, str> {
        self.id.as_str().into()
    }
    fn updated_at(&self) -> i64 {
        self.updated_at
    }
    fn deleted(&self) -> bool {
        self.deleted
    }
}

impl StoredWorkout {
    pub fn category(&self) -> Category {
        self.category_override.unwrap_or_else(|| categorize(&self.workout))
    }
}

/// A newer `updated_at` than the stored one, so the write always wins (D-09).
fn stamp(now_ms: i64, prev: i64) -> i64 {
    now_ms.max(prev + 1)
}

// ---------------------------------------------------------------------------
// Derived values

/// Phrases (case-insensitive) in a name or tag that make a workout an FTP test.
const FTP_TEST_PHRASES: [&str; 9] = [
    "ftp test",
    "ftp-test",
    "test ftp",
    "ramp test",
    "20 min test",
    "20-min test",
    "20 minute test",
    "20-minute test",
    "8 min test",
];

/// Minimum share of the core time (warm-up/cool-down excluded) and minimum seconds a hard
/// group must hold to count towards [`Category::Mixed`].
const MIXED_MIN_SHARE: f64 = 0.10;
const MIXED_MIN_S: f64 = 180.0;

fn is_ftp_test(w: &Workout) -> bool {
    let norm = |s: &str| s.to_lowercase().replace(['_', '–', '—'], " ");
    std::iter::once(&w.name)
        .chain(w.tags.iter())
        .map(|s| norm(s))
        .any(|s| FTP_TEST_PHRASES.iter().any(|p| s.contains(p)))
}

/// The training category of a workout, checked in this order:
/// 1. **FTP test** when the name or a tag contains one of [`FTP_TEST_PHRASES`]; then a
///    generated workout (`["generated", "<kind>"]` tags) is its kind's category, so a
///    recovery ride at 50–57 % FTP (D-49) stays a recovery ride (openers are categorized
///    by their blocks).
/// 2. **Mixed** when at least two of the hard groups {tempo + sweet spot, threshold,
///    VO2max, anaerobic} each hold ≥ 10 % of the core time and ≥ 3 min.
/// 3. Otherwise the hardest band ([`CATEGORY_LIMITS`]) holding at least 60 s and 8 % of
///    the time, like `workout::main_zone` but with sweet spot and anaerobic split out.
///
/// The core time ignores warm-ups and cool-downs, and the open free-ride steps before
/// and after everything else (the neutral warm-up/cool-down, D-46), when there is
/// anything else; other free ride counts as endurance and max efforts as anaerobic. When no band qualifies, the band
/// with the most time wins (an empty workout is endurance).
pub fn categorize(w: &Workout) -> Category {
    if is_ftp_test(w) {
        return Category::FtpTest;
    }
    if let Some(c) = WorkoutKind::from_tags(&w.tags).and_then(kind_category) {
        return c;
    }
    let tl = w.timeline();
    let segs = tl.segments();
    let open = |k: SegmentKind| matches!(k, SegmentKind::FreeRide);
    let lead = segs.iter().take_while(|s| open(s.kind) && s.cadence.is_none()).count();
    let tail = segs[lead..].iter().rev().take_while(|s| open(s.kind) && s.cadence.is_none()).count();
    let is_edge = |i: usize, k: SegmentKind| {
        matches!(k, SegmentKind::Warmup | SegmentKind::Cooldown) || i < lead || i >= segs.len() - tail
    };
    let core = segs.iter().enumerate().any(|(i, s)| !is_edge(i, s.kind) && s.duration_s > 0);
    let mut t = [0.0; 7];
    for (_, s) in segs.iter().enumerate().filter(|(i, s)| !core || !is_edge(*i, s.kind)) {
        let d = s.duration_s as f64;
        match (s.kind, s.power_start) {
            (SegmentKind::MaxEffort, _) => t[6] += d,
            (_, None) => t[1] += d,
            (_, Some(a)) => zones::add_to_bands(&mut t, &CATEGORY_LIMITS, a, s.power_end.unwrap_or(a), d),
        }
    }
    let total: f64 = t.iter().sum();
    if total <= 0.0 {
        return Category::Endurance;
    }
    let groups = [t[2] + t[3], t[4], t[5], t[6]];
    let counted = groups
        .iter()
        .filter(|&&g| g >= MIXED_MIN_S && g >= total * MIXED_MIN_SHARE - 1e-9)
        .count();
    if counted >= 2 {
        return Category::Mixed;
    }
    let need = (total * 0.08).max(60.0);
    let i = (1..7).rev().find(|&i| t[i] >= need).unwrap_or_else(|| {
        (0..7).fold(0, |best, i| if t[i] > t[best] { i } else { best })
    });
    BAND_CATEGORIES[i]
}

/// The library category of a generator kind (`None` for openers).
pub fn kind_category(k: WorkoutKind) -> Option<Category> {
    Some(match k {
        WorkoutKind::Recovery => Category::Recovery,
        WorkoutKind::Endurance => Category::Endurance,
        WorkoutKind::Tempo => Category::Tempo,
        WorkoutKind::SweetSpot => Category::SweetSpot,
        WorkoutKind::Threshold => Category::Threshold,
        WorkoutKind::Vo2max => Category::Vo2max,
        WorkoutKind::Anaerobic => Category::Anaerobic,
        WorkoutKind::Mixed => Category::Mixed,
        WorkoutKind::Openers => return None,
    })
}

/// One line for the main set (library glance, D-49): "Ramp test" / "FTP test" for an
/// FTP test, else `workout::main_set_summary` ("4 × 8 min @ 105 %", "60 min @ 65 %").
pub fn main_set(w: &Workout, category: Category) -> String {
    if category == Category::FtpTest {
        let ramp = std::iter::once(&w.name).chain(w.tags.iter()).any(|s| s.to_lowercase().contains("ramp"));
        return if ramp { "Ramp test" } else { "FTP test" }.into();
    }
    workout::main_set_summary(w)
}

/// Seconds in each of the six power zones (`workout::zone_seconds`, D-29) with max efforts
/// counted as Z6; free-ride time is returned apart.
pub fn chart_zone_seconds(w: &Workout) -> ([f64; ZONE_COUNT], f64) {
    let mut z = workout::zone_seconds(w);
    let mut free = 0.0;
    for s in w.timeline().segments() {
        match (s.kind, s.power_start) {
            (SegmentKind::MaxEffort, _) => z[ZONE_COUNT - 1] += s.duration_s as f64,
            (_, None) => free += s.duration_s as f64,
            _ => {}
        }
    }
    (z, free)
}

/// What the library lists for one workout (no blocks; the chart segments for the profile).
#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkoutSummary {
    pub id: String,
    pub name: String,
    pub description: String,
    pub author: String,
    pub tags: Vec<String>,
    /// Effective category (the override, else derived).
    pub category: Category,
    /// `true` when `category` is derived (no override).
    pub category_auto: bool,
    pub favorite: bool,
    pub source: WorkoutSource,
    pub created_at: i64,
    pub updated_at: i64,
    pub last_ridden_at: Option<i64>,
    pub duration_s: u32,
    /// Estimated TSS (`workout::estimate_tss`).
    pub tss: f64,
    /// Estimated intensity factor (`workout::estimate_if`).
    #[serde(rename = "if")]
    pub intensity: f64,
    /// Seconds per power zone Z1..Z6 (`velo_core::zones`, same as the ride chart).
    pub zone_s: [f64; ZONE_COUNT],
    /// Seconds without a target (free ride).
    pub free_s: f64,
    /// The flattened timeline, for the mini profile.
    pub segments: Vec<ChartSegment>,
    /// One line for the main set ([`main_set`]): "4 × 8 min @ 105 %", "Ramp test".
    pub main_set: String,
    /// The main set's target power (fractions of FTP, `[start, end]`; `null` without one).
    pub main_set_power: Option<[f64; 2]>,
}

pub fn summarize(r: &StoredWorkout) -> WorkoutSummary {
    let w = &r.workout;
    let tl = w.timeline();
    let (zone_s, free_s) = chart_zone_seconds(w);
    let category = r.category();
    WorkoutSummary {
        id: r.id.clone(),
        name: w.name.clone(),
        description: w.description.clone(),
        author: w.author.clone(),
        tags: w.tags.clone(),
        category,
        category_auto: r.category_override.is_none(),
        favorite: r.favorite,
        source: r.source,
        created_at: r.created_at,
        updated_at: r.updated_at,
        last_ridden_at: r.last_ridden_at,
        duration_s: w.total_duration_s(),
        tss: workout::estimate_tss(w),
        intensity: workout::estimate_if(w),
        zone_s,
        free_s,
        segments: chart_segments(&tl),
        main_set: main_set(w, category),
        main_set_power: workout::main_set(w).1.filter(|_| category != Category::FtpTest).map(|(a, b)| [a, b]),
    }
}

/// `workout_get` result: the full record (for the editor), its summary and the cues.
#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkoutDetail {
    pub record: StoredWorkout,
    pub summary: WorkoutSummary,
    /// Text cues at absolute workout times.
    pub cues: Vec<Cue>,
}

fn detail_of(record: StoredWorkout) -> WorkoutDetail {
    let summary = summarize(&record);
    let cues = record
        .workout
        .timeline()
        .cues()
        .iter()
        .map(|(time_s, message)| Cue { time_s: *time_s, message: message.clone() })
        .collect();
    WorkoutDetail { record, summary, cues }
}

// ---------------------------------------------------------------------------
// Validation

/// Reject what the ride engine or a ZWO file cannot represent.
pub fn validate(w: &Workout) -> Result<()> {
    if w.name.trim().is_empty() {
        return Err("The workout needs a name".into());
    }
    if w.blocks.is_empty() {
        return Err("The workout has no blocks".into());
    }
    let power = |p: f64| p.is_finite() && (0.0..=5.0).contains(&p);
    let len = |d: u32| d > 0 && d <= zwo::MAX_ELEMENT_SECS;
    for (i, b) in w.blocks.iter().enumerate() {
        let n = i + 1;
        let ok = match &b.kind {
            BlockKind::Steady { duration_s, power: p, .. } => len(*duration_s) && power(*p),
            BlockKind::Ramp { duration_s, power_start, power_end, .. } => {
                len(*duration_s) && power(*power_start) && power(*power_end)
            }
            BlockKind::Intervals { repeat, on_duration_s, off_duration_s, on_power, off_power, .. } => {
                (1..=zwo::MAX_REPS).contains(repeat)
                    && len(*on_duration_s)
                    && *off_duration_s <= zwo::MAX_ELEMENT_SECS
                    && power(*on_power)
                    && power(*off_power)
            }
            BlockKind::FreeRide { duration_s, .. } | BlockKind::MaxEffort { duration_s, .. } => len(*duration_s),
        };
        if !ok {
            return Err(format!("Block {n}: durations must be 1 s to 24 h, powers 0–500 % FTP, 1–{} repeats", zwo::MAX_REPS));
        }
        if b.cues.iter().any(|c| !c.offset_s.is_finite() || c.offset_s < 0.0) {
            return Err(format!("Block {n}: cue offsets must be positive"));
        }
    }
    if w.total_duration_s() > zwo::MAX_WORKOUT_SECS {
        return Err("The workout is longer than 48 hours".into());
    }
    Ok(())
}

fn tidy(mut w: Workout) -> Workout {
    w.name = w.name.trim().to_string();
    w.description = w.description.trim().to_string();
    w
}

// ---------------------------------------------------------------------------
// Built-in samples (original content, GPL-3.0 like the app)

/// Built-in workouts with fixed ids (valid ULIDs), seeded once each: a deleted one leaves
/// a tombstone and is not seeded again. New entries are seeded on the next start.
pub const BUILTINS: &[(&str, &str)] = &[
    ("000000000000000000000BT001", include_str!("../workouts/sweet-spot-3x8.zwo")),
    ("000000000000000000000BT002", include_str!("../workouts/thirty-thirty.zwo")),
    ("000000000000000000000BT003", include_str!("../workouts/endurance-1h.zwo")),
    ("000000000000000000000BT004", include_str!("../workouts/ramp-spin-ups.zwo")),
    ("000000000000000000000BT005", include_str!("../workouts/recovery-spin.zwo")),
    ("000000000000000000000BT006", include_str!("../workouts/endurance-90min.zwo")),
    ("000000000000000000000BT007", include_str!("../workouts/endurance-2h.zwo")),
    ("000000000000000000000BT008", include_str!("../workouts/tempo-2x20.zwo")),
    ("000000000000000000000BT009", include_str!("../workouts/low-cadence-5x5.zwo")),
    ("000000000000000000000BT010", include_str!("../workouts/sweet-spot-2x20.zwo")),
    ("000000000000000000000BT011", include_str!("../workouts/threshold-4x8.zwo")),
    ("000000000000000000000BT012", include_str!("../workouts/over-unders-3x9.zwo")),
    ("000000000000000000000BT013", include_str!("../workouts/vo2-5x3.zwo")),
    ("000000000000000000000BT014", include_str!("../workouts/forty-twenty.zwo")),
    ("000000000000000000000BT015", include_str!("../workouts/anaerobic-8x30.zwo")),
    ("000000000000000000000BT016", include_str!("../workouts/race-mix.zwo")),
    ("000000000000000000000BT017", include_str!("../workouts/ftp-test-20min.zwo")),
    ("000000000000000000000BT018", include_str!("../workouts/ramp-test.zwo")),
];

/// The `updatedAt` of a freshly seeded built-in.
pub const SEED_UPDATED_AT: i64 = 1;

/// Insert the built-ins that were never stored (tombstones count as stored). Returns how
/// many were added.
pub fn seed(conn: &Connection, now_ms: i64) -> Result<usize> {
    let mut n = 0;
    for (id, xml) in BUILTINS {
        if storage::get::<StoredWorkout>(conn, id)?.is_some() {
            continue;
        }
        let w = zwo::parse(xml).map_err(|e| format!("built-in {id}: {e}"))?;
        // `updatedAt = 1` (D-45): any edit or tombstone synced from another device wins
        // over this fresh copy; `createdAt` stays now.
        let r = StoredWorkout {
            id: (*id).into(),
            updated_at: SEED_UPDATED_AT,
            deleted: false,
            created_at: now_ms,
            source: WorkoutSource::BuiltIn,
            favorite: false,
            category_override: None,
            last_ridden_at: None,
            workout: w,
        };
        storage::put(conn, &r)?;
        n += 1;
    }
    Ok(n)
}

// ---------------------------------------------------------------------------
// Operations

/// Case-insensitive name order, then id (stable).
pub fn list_summaries(conn: &Connection) -> Result<Vec<WorkoutSummary>> {
    let mut v: Vec<_> = storage::list::<StoredWorkout>(conn)?.iter().map(summarize).collect();
    v.sort_by_cached_key(|s| (s.name.to_lowercase(), s.id.clone()));
    Ok(v)
}

/// A live (not deleted) record.
pub fn get_live(conn: &Connection, id: &str) -> Result<StoredWorkout> {
    storage::get::<StoredWorkout>(conn, id)?
        .filter(|r| !r.deleted)
        .ok_or_else(|| "Workout not found".into())
}

pub fn detail(conn: &Connection, id: &str) -> Result<WorkoutDetail> {
    get_live(conn, id).map(detail_of)
}

/// `workout_save` input. Without `id` a new record is created; with one, that record is
/// updated (it must exist and not be deleted).
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkoutDraft {
    #[serde(default)]
    pub id: Option<String>,
    pub workout: Workout,
    /// Replaces the stored override (`null` = derive it); send the current value to keep it.
    #[serde(default)]
    pub category_override: Option<Category>,
    /// Kept as stored when absent.
    #[serde(default)]
    pub favorite: Option<bool>,
    /// Only for new records: `created` (default) or `generated`.
    #[serde(default)]
    pub source: Option<WorkoutSource>,
}

pub fn save(conn: &Connection, d: WorkoutDraft, now_ms: i64) -> Result<WorkoutDetail> {
    let w = tidy(d.workout);
    validate(&w)?;
    let r = match d.id {
        Some(id) => {
            let old = get_live(conn, &id)?;
            StoredWorkout {
                updated_at: stamp(now_ms, old.updated_at),
                favorite: d.favorite.unwrap_or(old.favorite),
                category_override: d.category_override,
                workout: w,
                ..old
            }
        }
        None => StoredWorkout {
            id: ulid::Ulid::generate().to_string(),
            updated_at: now_ms,
            deleted: false,
            created_at: now_ms,
            source: match d.source {
                Some(WorkoutSource::Generated) => WorkoutSource::Generated,
                _ => WorkoutSource::Created,
            },
            favorite: d.favorite.unwrap_or(false),
            category_override: d.category_override,
            last_ridden_at: None,
            workout: w,
        },
    };
    storage::put(conn, &r)?;
    Ok(detail_of(r))
}

/// Tombstone (D-09).
pub fn delete(conn: &Connection, id: &str, now_ms: i64) -> Result<()> {
    let mut r = get_live(conn, id)?;
    r.deleted = true;
    r.updated_at = stamp(now_ms, r.updated_at);
    storage::put(conn, &r).map(|_| ())
}

/// Tombstone several workouts in one transaction (all or nothing). Unknown, already deleted
/// and repeated ids are skipped; returns how many were deleted.
pub fn delete_many(conn: &mut Connection, ids: &[String], now_ms: i64) -> Result<usize> {
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let mut n = 0;
    for id in ids {
        if let Some(mut r) = storage::get::<StoredWorkout>(&tx, id)?.filter(|r| !r.deleted) {
            r.deleted = true;
            r.updated_at = stamp(now_ms, r.updated_at);
            storage::put(&tx, &r)?;
            n += 1;
        }
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(n)
}

/// A copy named "… (copy)": a new `created` record, not a favorite, never ridden.
pub fn duplicate(conn: &Connection, id: &str, now_ms: i64) -> Result<WorkoutDetail> {
    let src = get_live(conn, id)?;
    let mut w = src.workout;
    w.name = format!("{} (copy)", w.name);
    let r = StoredWorkout {
        id: ulid::Ulid::generate().to_string(),
        updated_at: now_ms,
        deleted: false,
        created_at: now_ms,
        source: WorkoutSource::Created,
        favorite: false,
        category_override: src.category_override,
        last_ridden_at: None,
        workout: w,
    };
    storage::put(conn, &r)?;
    Ok(detail_of(r))
}

pub fn set_favorite(conn: &Connection, id: &str, favorite: bool, now_ms: i64) -> Result<WorkoutSummary> {
    let mut r = get_live(conn, id)?;
    if r.favorite != favorite {
        r.favorite = favorite;
        r.updated_at = stamp(now_ms, r.updated_at);
        storage::put(conn, &r)?;
    }
    Ok(summarize(&r))
}

/// Record a saved ride of the workout (`at` = the activity's start time). Deleted or
/// unknown workouts are ignored; an older ride does not move the date back.
pub fn mark_ridden(conn: &Connection, id: &str, at: i64, now_ms: i64) -> Result<()> {
    let Some(mut r) = storage::get::<StoredWorkout>(conn, id)?.filter(|r| !r.deleted) else { return Ok(()) };
    if r.last_ridden_at.is_some_and(|t| t >= at) {
        return Ok(());
    }
    r.last_ridden_at = Some(at);
    r.updated_at = stamp(now_ms, r.updated_at);
    storage::put(conn, &r).map(|_| ())
}

/// One file for `workout_import_zwo`.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportFile {
    pub file_name: String,
    pub xml: String,
}

#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportSkip {
    pub file_name: String,
    pub reason: String,
}

#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportResult {
    pub imported: Vec<WorkoutSummary>,
    pub skipped: Vec<ImportSkip>,
}

/// File name without its extension, as a fallback workout name.
fn stem(file_name: &str) -> String {
    let base = file_name.rsplit(['/', '\\']).next().unwrap_or(file_name);
    let s = base.rsplit_once('.').map_or(base, |(s, _)| s).trim();
    if s.is_empty() { "Imported workout".into() } else { s.into() }
}

/// Import ZWO files. Each file is parsed on its own: bad files are skipped with a reason,
/// as are workouts already in the library (same name and blocks). Empty blocks are dropped.
pub fn import_zwo(conn: &Connection, files: Vec<ImportFile>, now_ms: i64) -> Result<ImportResult> {
    let mut existing: Vec<Workout> = storage::list::<StoredWorkout>(conn)?.into_iter().map(|r| r.workout).collect();
    let mut out = ImportResult { imported: Vec::new(), skipped: Vec::new() };
    for f in files {
        let skip = |reason: String| ImportSkip { file_name: f.file_name.clone(), reason };
        let mut w = match zwo::parse(&f.xml) {
            Ok(w) => tidy(w),
            Err(e) => {
                out.skipped.push(skip(e.to_string()));
                continue;
            }
        };
        if w.name.is_empty() {
            w.name = stem(&f.file_name);
        }
        w.blocks.retain(|b| b.duration_s() > 0);
        if let Err(e) = validate(&w) {
            out.skipped.push(skip(e));
            continue;
        }
        if existing.iter().any(|x| x.name == w.name && x.blocks == w.blocks) {
            out.skipped.push(skip("Already in the library".into()));
            continue;
        }
        let r = StoredWorkout {
            id: ulid::Ulid::generate().to_string(),
            updated_at: now_ms,
            deleted: false,
            created_at: now_ms,
            source: WorkoutSource::Imported,
            favorite: false,
            category_override: None,
            last_ridden_at: None,
            workout: w.clone(),
        };
        storage::put(conn, &r)?;
        existing.push(w);
        out.imported.push(summarize(&r));
    }
    Ok(out)
}

/// What the ride engine plays for a stored workout: its ZWO form, parsed back, so a ride
/// continued from the journal (`RideSource::Zwo`) is the very same program.
pub fn ride_program(w: &Workout) -> Result<(Workout, RideSource)> {
    if w.total_duration_s() == 0 {
        return Err("The workout is empty".into());
    }
    let xml = zwo::write(w);
    let parsed = zwo::parse(&xml).map_err(|e| e.to_string())?;
    Ok((parsed, RideSource::Zwo { xml }))
}

/// Suggested export name: `Sweet_Spot_3_8.zwo`.
pub fn export_file_name(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_alphanumeric() || c == '-' { c } else { '_' }).collect();
    let s = s.split('_').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("_");
    let s: String = s.chars().take(60).collect();
    format!("{}.zwo", if s.is_empty() { "workout" } else { &s })
}

// ---------------------------------------------------------------------------
// Commands

/// Seed the built-ins at startup (best effort).
pub fn init(db: &Db) {
    match seed(&db.conn(), storage::now_ms()) {
        Ok(0) => {}
        Ok(n) => log::info!("seeded {n} built-in workouts"),
        Err(e) => log::warn!("cannot seed built-in workouts: {e}"),
    }
}

#[tauri::command]
pub async fn workout_list(app: AppHandle) -> Result<Vec<WorkoutSummary>> {
    blocking(app, move |db| list_summaries(&db.conn())).await
}

#[tauri::command]
pub async fn workout_get(app: AppHandle, id: String) -> Result<WorkoutDetail> {
    blocking(app, move |db| detail(&db.conn(), &id)).await
}

#[tauri::command]
pub async fn workout_save(app: AppHandle, draft: WorkoutDraft) -> Result<WorkoutDetail> {
    blocking(app, move |db| save(&db.conn(), draft, storage::now_ms())).await
}

#[tauri::command]
pub async fn workout_delete(app: AppHandle, id: String) -> Result<()> {
    blocking(app, move |db| delete(&db.conn(), &id, storage::now_ms())).await
}

#[tauri::command]
pub async fn workout_delete_many(app: AppHandle, ids: Vec<String>) -> Result<usize> {
    blocking(app, move |db| delete_many(&mut db.conn(), &ids, storage::now_ms())).await
}

#[tauri::command]
pub async fn workout_duplicate(app: AppHandle, id: String) -> Result<WorkoutDetail> {
    blocking(app, move |db| duplicate(&db.conn(), &id, storage::now_ms())).await
}

#[tauri::command]
pub async fn workout_set_favorite(app: AppHandle, id: String, favorite: bool) -> Result<WorkoutSummary> {
    blocking(app, move |db| set_favorite(&db.conn(), &id, favorite, storage::now_ms())).await
}

#[tauri::command]
pub async fn workout_import_zwo(app: AppHandle, files: Vec<ImportFile>) -> Result<ImportResult> {
    blocking(app, move |db| import_zwo(&db.conn(), files, storage::now_ms())).await
}

/// Save dialog (desktop) or the system "create document" picker (Android, SAF), then
/// write the workout as ZWO. Returns the chosen location, or `null` when cancelled.
#[tauri::command]
pub async fn workout_export_zwo(app: AppHandle, id: String) -> Result<Option<String>> {
    use std::io::Write;
    use tauri_plugin_dialog::DialogExt;
    use tauri_plugin_fs::{FsExt, OpenOptions};

    let (xml, file_name) = {
        let db = app.state::<Db>();
        let r = get_live(&db.conn(), &id)?;
        (zwo::write(&r.workout), export_file_name(&r.workout.name))
    };
    let (tx, rx) = tokio::sync::oneshot::channel();
    let dialog = app.dialog().file().set_file_name(&file_name);
    // Android maps filters to MIME types; ".zwo" has none, so ask for a generic binary
    // (as for FIT files) to keep the extension.
    #[cfg(target_os = "android")]
    let dialog = dialog.add_filter("ZWO", &["application/octet-stream"]);
    #[cfg(not(target_os = "android"))]
    let dialog = dialog.add_filter("Zwift workout", &["zwo"]);
    dialog.save_file(move |p| {
        let _ = tx.send(p);
    });
    let Some(path) = rx.await.map_err(|e| e.to_string())? else { return Ok(None) };
    let shown = path.to_string();
    let mut opts = OpenOptions::new();
    opts.read(false).write(true).create(true).truncate(true);
    let mut f = app.fs().open(path, opts).map_err(|e| format!("cannot open {shown}: {e}"))?;
    f.write_all(xml.as_bytes()).map_err(|e| e.to_string())?;
    f.sync_all().ok();
    Ok(Some(shown))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{meta, samples, TempDir};
    use velo_core::workout::{Block, RampRole};

    fn wk(name: &str, blocks: Vec<Block>) -> Workout {
        Workout { name: name.into(), blocks, ..Default::default() }
    }

    fn draft(w: Workout) -> WorkoutDraft {
        WorkoutDraft { id: None, workout: w, category_override: None, favorite: None, source: None }
    }

    fn db() -> Connection {
        storage::open_in_memory().unwrap()
    }

    #[test]
    fn builtins_are_valid_and_ride_as_stored() {
        let c = db();
        seed(&c, 1).unwrap();
        for (id, xml) in BUILTINS {
            assert!(ulid::Ulid::from_string(id).is_ok(), "{id} is a ULID");
            let direct = zwo::parse(xml).unwrap();
            validate(&direct).unwrap();
            let (w, source) = ride_program(&get_live(&c, id).unwrap().workout).unwrap();
            assert_eq!(w.timeline().segments(), direct.timeline().segments(), "{}", w.name);
            assert_eq!(w.timeline().cues(), direct.timeline().cues());
            assert_eq!(workout::estimate_tss(&w), workout::estimate_tss(&direct));
            // the journal can rebuild it
            let RideSource::Zwo { xml } = source else { panic!() };
            assert_eq!(zwo::parse(&xml).unwrap().timeline().segments(), direct.timeline().segments());
        }
        let names: Vec<_> = BUILTINS.iter().map(|(_, x)| zwo::parse(x).unwrap().name).collect();
        assert!(names.contains(&"Ramp & spin-ups".to_string()));
        assert!(ride_program(&wk("e", vec![])).is_err());
    }

    #[test]
    fn record_round_trips_as_camel_case_json() {
        let c = db();
        let d = save(&c, WorkoutDraft { favorite: Some(true), category_override: Some(Category::Mixed), ..draft(wk("A", vec![Block::steady(600, 0.8)])) }, 10).unwrap();
        let j = serde_json::to_value(&d.record).unwrap();
        for k in ["id", "updatedAt", "deleted", "createdAt", "source", "favorite", "categoryOverride", "lastRiddenAt", "workout"] {
            assert!(j.get(k).is_some(), "{k}");
        }
        assert_eq!(j["source"], "created");
        assert_eq!(j["categoryOverride"], "mixed");
        let back: StoredWorkout = serde_json::from_value(j).unwrap();
        assert_eq!(back, d.record);
        assert_eq!(storage::get::<StoredWorkout>(&c, &d.record.id).unwrap().unwrap(), d.record);
        let s = serde_json::to_value(&d.summary).unwrap();
        assert_eq!(s["if"], d.summary.intensity);
        assert_eq!(s["zoneS"].as_array().unwrap().len(), 6);
        assert_eq!((&s["category"], &s["categoryAuto"]), (&"mixed".into(), &false.into()));
        assert_eq!(s["segments"][0]["kind"], "steady");
        for (cat, name) in [(Category::SweetSpot, "sweetSpot"), (Category::Vo2max, "vo2max"), (Category::Mixed, "mixed"), (Category::FtpTest, "ftpTest")] {
            assert_eq!(serde_json::to_value(cat).unwrap(), name);
        }
        assert_eq!(serde_json::to_value(WorkoutSource::BuiltIn).unwrap(), "builtIn");
    }

    #[test]
    fn seeds_once_and_not_after_delete() {
        let c = db();
        assert_eq!(seed(&c, 1).unwrap(), BUILTINS.len());
        assert_eq!(seed(&c, 2).unwrap(), 0);
        let l = list_summaries(&c).unwrap();
        assert_eq!(l.len(), BUILTINS.len());
        assert!(l.iter().all(|s| s.source == WorkoutSource::BuiltIn));
        delete(&c, BUILTINS[0].0, 3).unwrap();
        assert_eq!(seed(&c, 4).unwrap(), 0, "a deleted built-in is not seeded again");
        assert_eq!(list_summaries(&c).unwrap().len(), BUILTINS.len() - 1);
        assert!(get_live(&c, BUILTINS[0].0).is_err());
        assert!(delete(&c, BUILTINS[0].0, 5).is_err());
    }

    #[test]
    fn builtin_categories() {
        let cats = BUILTINS.iter().map(|(_, xml)| categorize(&zwo::parse(xml).unwrap())).collect::<Vec<_>>();
        use Category::*;
        assert_eq!(
            cats,
            [
                SweetSpot, Vo2max, Endurance, Threshold, Recovery, Endurance, Endurance, Tempo, Tempo, SweetSpot,
                Threshold, Threshold, Vo2max, Vo2max, Anaerobic, Mixed, FtpTest, FtpTest,
            ]
        );
    }

    #[test]
    fn categories_by_band() {
        let warm = Block::ramp(RampRole::Warmup, 900, 0.4, 0.9);
        let cool = Block::ramp(RampRole::Cooldown, 600, 0.7, 0.4);
        for (main, cat) in [
            (Block::steady(2400, 0.5), Category::Recovery), // warm-up ignored
            (Block::steady(2400, 0.65), Category::Endurance),
            (Block::steady(2400, 0.82), Category::Tempo),
            (Block::intervals(2, 1200, 0.92, 300, 0.5), Category::SweetSpot),
            (Block::intervals(2, 1200, 1.0, 300, 0.5), Category::Threshold),
            (Block::intervals(5, 180, 1.15, 180, 0.5), Category::Vo2max),
            (Block::intervals(8, 30, 1.5, 270, 0.5), Category::Anaerobic),
            (Block::intervals(6, 20, 0.5, 280, 0.5), Category::Recovery),
        ] {
            assert_eq!(categorize(&wk("x", vec![warm.clone(), main.clone(), cool.clone()])), cat, "{main:?}");
        }
        for (blocks, cat) in [
            (vec![], Category::Endurance),
            (vec![Block::free_ride(3600)], Category::Endurance),
            (vec![Block::steady(3000, 0.6), Block::max_effort(300)], Category::Anaerobic),
            // only a warm-up: it counts
            (vec![Block::ramp(RampRole::Warmup, 600, 0.3, 0.5)], Category::Recovery),
            // short spin-ups in a long ride (< 8 %) stay endurance
            (vec![Block::steady(3600, 0.68), Block::intervals(4, 60, 1.1, 60, 0.6)], Category::Endurance),
        ] {
            assert_eq!(categorize(&wk("x", blocks.clone())), cat, "{blocks:?}");
        }
    }

    #[test]
    fn ftp_tests_by_name_or_tag_first() {
        let hard = vec![Block::steady(1200, 1.05)];
        for (name, cat) in [
            ("20 min Test", Category::FtpTest),
            ("My FTP_test", Category::FtpTest),
            ("Test FTP August", Category::FtpTest),
            // "ramp" or "test" alone is not enough
            ("Ramp & spin-ups", Category::Threshold),
            ("Test of patience", Category::Threshold),
        ] {
            assert_eq!(categorize(&wk(name, hard.clone())), cat, "{name}");
        }
        assert_eq!(categorize(&wk("Ramp test", vec![Block::ramp(RampRole::Ramp, 1200, 0.5, 1.4)])), Category::FtpTest);
        let tagged = Workout { tags: vec!["FTP test".into()], ..wk("Benchmark", hard) };
        assert_eq!(categorize(&tagged), Category::FtpTest);
    }

    #[test]
    fn mixed_needs_two_hard_groups_of_10_percent_and_3_min() {
        let warm = Block::ramp(RampRole::Warmup, 600, 0.4, 0.75);
        let cool = Block::ramp(RampRole::Cooldown, 600, 0.6, 0.4);
        let with = |bs: Vec<Block>| {
            let mut v = vec![warm.clone()];
            v.extend(bs);
            v.push(cool.clone());
            wk("x", v)
        };
        // sweet spot then 30/15s (anaerobic): 20 min SS + 6 min at 130 %
        let ss_anaerobic = with(vec![Block::steady(1200, 0.9), Block::steady(300, 0.5), Block::intervals(12, 30, 1.3, 15, 0.5)]);
        assert_eq!(categorize(&ss_anaerobic), Category::Mixed);
        // pyramid: tempo, threshold and VO2max steps
        let pyramid = with(vec![Block::steady(360, 0.85), Block::steady(120, 0.5), Block::steady(360, 1.0), Block::steady(120, 0.5), Block::steady(240, 1.15), Block::steady(120, 0.5), Block::steady(360, 1.0)]);
        assert_eq!(categorize(&pyramid), Category::Mixed);
        // tempo and sweet spot are one group
        assert_eq!(categorize(&with(vec![Block::steady(1200, 0.8), Block::steady(1200, 0.92)])), Category::SweetSpot);
        // a second group under 3 min does not count
        assert_eq!(categorize(&with(vec![Block::intervals(3, 600, 1.0, 300, 0.5), Block::intervals(5, 30, 1.25, 60, 0.5)])), Category::Threshold);
        // a second group under 10 % of the core time does not count
        let long = with(vec![Block::steady(5400, 0.65), Block::steady(400, 0.85), Block::intervals(5, 180, 1.15, 180, 0.5)]);
        assert_eq!(categorize(&long), Category::Vo2max);
        // warm-up/cool-down time is not core time
        assert_eq!(categorize(&with(vec![Block::intervals(5, 180, 1.15, 180, 0.5)])), Category::Vo2max);
    }

    #[test]
    fn chart_zones_use_the_shared_table() {
        let w = wk("z", vec![Block::steady(100, 0.55), Block::steady(50, 0.5), Block::ramp(RampRole::Ramp, 100, 0.9, 1.1), Block::free_ride(30), Block::max_effort(10)]);
        let (z, free) = chart_zone_seconds(&w);
        assert_eq!(z[0], 150.0, "0.55 is Z1 (inclusive upper bounds, D-29)");
        assert!((z[3] - 75.0).abs() < 1e-9 && (z[4] - 25.0).abs() < 1e-9);
        assert_eq!(z[5], 10.0);
        assert_eq!(free, 30.0);
    }

    #[test]
    fn list_is_sorted_by_name_with_summaries() {
        let c = db();
        for n in ["beta", "Alpha", "gamma"] {
            save(&c, draft(wk(n, vec![Block::steady(1800, 0.7)])), 1).unwrap();
        }
        let l = list_summaries(&c).unwrap();
        assert_eq!(l.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Alpha", "beta", "gamma"]);
        let s = &l[0];
        assert_eq!(s.duration_s, 1800);
        assert!((s.intensity - 0.7).abs() < 1e-9);
        assert!((s.tss - 0.49 * 0.5 * 100.0).abs() < 1e-6);
        assert_eq!(s.zone_s[1], 1800.0);
        assert_eq!(s.category, Category::Endurance);
        assert!(s.category_auto);
        assert_eq!(s.segments.len(), 1);
    }

    #[test]
    fn save_validates_creates_and_updates() {
        let c = db();
        for (name, blocks, problem) in [
            ("  ", vec![Block::steady(60, 0.5)], "name"),
            ("x", vec![], "no blocks"),
            ("x", vec![Block::steady(0, 0.5)], "Block 1"),
            ("x", vec![Block::steady(60, f64::NAN)], ""),
            ("x", vec![Block::intervals(0, 60, 1.0, 60, 0.5)], ""),
            ("x", vec![Block::steady(60, 0.5).with_cue(-1.0, "no")], ""),
        ] {
            let e = save(&c, draft(wk(name, blocks.clone())), 1).unwrap_err();
            assert!(e.contains(problem), "{blocks:?}: {e}");
        }

        let d = save(&c, WorkoutDraft { source: Some(WorkoutSource::Generated), ..draft(wk(" New ", vec![Block::steady(60, 0.5)])) }, 100).unwrap();
        assert_eq!(d.record.workout.name, "New", "trimmed");
        assert_eq!(d.record.source, WorkoutSource::Generated);
        assert_eq!((d.record.created_at, d.record.updated_at), (100, 100));
        let id = d.record.id.clone();
        mark_ridden(&c, &id, 50, 101).unwrap();
        set_favorite(&c, &id, true, 102).unwrap();

        // update: same id, keeps created/source/favorite/lastRidden; newer updatedAt even with an old clock
        let u = save(&c, WorkoutDraft { id: Some(id.clone()), ..draft(wk("Renamed", vec![Block::steady(120, 0.6)])) }, 5).unwrap();
        assert_eq!(u.record.id, id);
        assert_eq!(u.record.created_at, 100);
        assert_eq!(u.record.source, WorkoutSource::Generated);
        assert!(u.record.favorite);
        assert_eq!(u.record.last_ridden_at, Some(50));
        assert_eq!(u.record.updated_at, 103);
        assert_eq!(detail(&c, &id).unwrap().record.workout.name, "Renamed");
        assert_eq!(list_summaries(&c).unwrap().len(), 1);
        assert!(save(&c, WorkoutDraft { id: Some("nope".into()), ..draft(wk("x", vec![Block::steady(60, 0.5)])) }, 5).is_err());
    }

    #[test]
    fn duplicate_favorite_delete_mark_ridden() {
        let c = db();
        seed(&c, 1).unwrap();
        let id = BUILTINS[0].0;
        let dup = duplicate(&c, id, 2).unwrap();
        assert_ne!(dup.record.id, id);
        assert_eq!(dup.record.workout.name, "Sweet Spot 3×8 (copy)");
        assert_eq!(dup.record.source, WorkoutSource::Created);
        assert_eq!(dup.record.workout.blocks, get_live(&c, id).unwrap().workout.blocks);
        assert!(set_favorite(&c, id, true, 3).unwrap().favorite);
        assert!(get_live(&c, id).unwrap().favorite);

        mark_ridden(&c, id, 1_000, 4).unwrap();
        mark_ridden(&c, id, 500, 5).unwrap();
        assert_eq!(get_live(&c, id).unwrap().last_ridden_at, Some(1_000), "an older ride does not move it back");
        mark_ridden(&c, "unknown", 1, 6).unwrap();

        delete(&c, &dup.record.id, 7).unwrap();
        assert!(detail(&c, &dup.record.id).is_err());
        assert!(storage::get::<StoredWorkout>(&c, &dup.record.id).unwrap().unwrap().deleted, "tombstone");
    }

    #[test]
    fn delete_many_tombstones_in_one_go() {
        let mut c = db();
        seed(&c, 1).unwrap();
        let a = save(&c, draft(wk("A", vec![Block::steady(600, 0.8)])), 2).unwrap().record.id;
        let b = save(&c, draft(wk("B", vec![Block::steady(600, 0.9)])), 2).unwrap().record.id;
        delete(&c, &b, 3).unwrap();
        let before = list_summaries(&c).unwrap().len();
        let ids = vec![a.clone(), b.clone(), a.clone(), BUILTINS[0].0.to_string(), "unknown".into()];
        assert_eq!(delete_many(&mut c, &ids, 4).unwrap(), 2, "a and the built-in; b already deleted, repeats and unknown skipped");
        assert_eq!(list_summaries(&c).unwrap().len(), before - 2);
        for id in [&a, BUILTINS[0].0] {
            let r = storage::get::<StoredWorkout>(&c, id).unwrap().unwrap();
            assert!(r.deleted, "tombstone for {id}");
            assert!(r.updated_at >= 4);
        }
        seed(&c, 5).unwrap();
        assert!(detail(&c, BUILTINS[0].0).is_err(), "a deleted built-in is not seeded again");
        assert_eq!(delete_many(&mut c, &[], 6).unwrap(), 0);
    }

    #[test]
    fn import_several_files() {
        let c = db();
        seed(&c, 1).unwrap();
        let ok = r#"<workout_file><workout><SteadyState Duration="600" Power="0.75"/><SteadyState Duration="0" Power="1"/></workout></workout_file>"#;
        let named = ok.replace("<workout>", "<name>My Tempo</name><workout>");
        let files = vec![
            ImportFile { file_name: "/tmp/My Tempo.zwo".into(), xml: ok.into() },
            ImportFile { file_name: "bad.zwo".into(), xml: "<nope".into() },
            ImportFile { file_name: "empty.zwo".into(), xml: "<workout_file><workout/></workout_file>".into() },
            ImportFile { file_name: "copy.zwo".into(), xml: BUILTINS[1].1.into() },
            ImportFile { file_name: "again.zwo".into(), xml: named },
        ];
        let r = import_zwo(&c, files, 2).unwrap();
        assert_eq!(r.imported.len(), 1);
        assert_eq!(r.imported[0].name, "My Tempo", "name from the file name");
        assert_eq!(r.imported[0].source, WorkoutSource::Imported);
        assert_eq!(r.imported[0].duration_s, 600, "empty blocks dropped");
        let skipped: Vec<_> = r.skipped.iter().map(|s| s.file_name.as_str()).collect();
        assert_eq!(skipped, ["bad.zwo", "empty.zwo", "copy.zwo", "again.zwo"]);
        assert_eq!(r.skipped[2].reason, "Already in the library");
        assert_eq!(list_summaries(&c).unwrap().len(), BUILTINS.len() + 1);
        assert_eq!(stem("a.b.zwo"), "a.b");
        assert_eq!(stem(".zwo"), "Imported workout");
    }

    #[test]
    fn finished_ride_sets_last_ridden_at() {
        let dir = TempDir::new();
        let mut c = db();
        seed(&c, 1).unwrap();
        let id = BUILTINS[2].0;
        let meta = storage::JournalMeta { workout_id: Some(id.into()), ..meta("r") };
        let a = crate::recorder::finalize(&mut c, &dir, &meta, &samples(120), 9).unwrap().unwrap();
        assert_eq!(get_live(&c, id).unwrap().last_ridden_at, Some(a.start_time));
    }

    #[test]
    fn export_names() {
        assert_eq!(export_file_name("Sweet Spot 3×8"), "Sweet_Spot_3_8.zwo");
        assert_eq!(export_file_name("  "), "workout.zwo");
    }

    #[test]
    fn generated_rides_keep_their_kind_and_open_steps_are_edges() {
        use velo_core::generator::{generate, GenRequest, RiderProfile};
        for k in WorkoutKind::ALL {
            let g = generate(&GenRequest {
                kind: k,
                duration_min: 60,
                intensity: 3,
                rider: RiderProfile::default(),
                seed: 3,
                target_tss: None,
                profile: None,
                drill: None,
            });
            if let Some(c) = kind_category(k) {
                assert_eq!(categorize(&g.workout), c, "{k:?}");
            }
            assert!(!main_set(&g.workout, categorize(&g.workout)).is_empty());
        }
        // An untagged recovery ride with open warm-up/cool-down (counted at 60 % otherwise).
        let w = wk("r", vec![Block::free_ride(900), Block::steady(2400, 0.53), Block::free_ride(600)]);
        assert_eq!(categorize(&w), Category::Recovery);
        assert_eq!(categorize(&wk("f", vec![Block::free_ride(3600)])), Category::Endurance);
        // Summaries carry the main set.
        let r = StoredWorkout {
            id: "x".into(),
            updated_at: 1,
            deleted: false,
            created_at: 1,
            source: WorkoutSource::Created,
            favorite: false,
            category_override: None,
            last_ridden_at: None,
            workout: wk("Ramp test", vec![Block::steady(60, 0.5), Block::steady(60, 0.56)]),
        };
        let s = summarize(&r);
        assert_eq!((s.category, s.main_set.as_str()), (Category::FtpTest, "Ramp test"));
        assert_eq!(serde_json::to_value(&s).unwrap()["mainSet"], "Ramp test");
        assert_eq!(main_set(&w, Category::Recovery), "40 min @ 53 %");
    }
}
