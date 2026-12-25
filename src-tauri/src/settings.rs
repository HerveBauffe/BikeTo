//! Settings page: the stored settings records and their commands.
//!
//! Three records of kind `settings`, each with its own `updatedAt` so a future sync
//! (D-09) merges them independently:
//! - `settings/rider` ([`RiderSettings`], in `storage.rs`): FTP, weight, HR, birth year.
//! - `settings/preferences` ([`Preferences`]): ride behaviour and display units. The ride
//!   fields feed [`RideConfig`] (loaded at startup, applied from the next ride load).
//! - `settings/controls` ([`Controls`]): the Zwift Ride button remap, owned by the frontend
//!   (`src/lib/settings.ts`); Rust only stores it.
//! - `settings/training` ([`TrainingSettings`], D-32): the training profile (weekly hours,
//!   experience, goal, rider type, weak spots, cadence drills) used by the generator and,
//!   later, the plan wizard. Absent until the rider sets it.
//!
//! - `settings/goals` ([`Goals`], D-68): distance, time, climbing and TSS targets for 7 days, the month and the year
//!   (set by `goals_set` in `analytics.rs`). Absent until the rider sets them.
//!
//! The theme stays per device in localStorage, as do remembered BLE devices (addresses
//! are specific to this device's Bluetooth stack).

use crate::ride::{PhonePrefs, Rides};
use crate::storage::{self, Db, Record, RiderSettings};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use tauri::{Manager, State};
use crate::plan::blocking;
use velo_core::analytics::{Day, Goals, HrProfile};
use velo_core::profile::TrainingProfile;
use velo_core::threshold::Metric;
use velo_core::ride::RideConfig;
use velo_core::vshift::Difficulty;
use velo_core::zones::{self, ZONE_COUNT};

/// Distance and speed units for display.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Units {
    #[default]
    Km,
    Mi,
}

/// Ride preferences (`settings/preferences`). Missing fields read as defaults, which
/// match [`RideConfig::default`] exactly.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Preferences {
    pub updated_at: i64,
    /// ERG soft start (ramp in once the rider spins).
    pub soft_start: bool,
    /// rpm that counts as spinning for the soft start (D-21: 50).
    pub soft_start_rpm: f64,
    pub anti_stall: bool,
    pub auto_pause: bool,
    pub auto_start: bool,
    /// Intensity change per D-pad up/down press, in % (used by the frontend).
    pub intensity_step_pct: u8,
    pub shift_difficulty: Difficulty,
    pub units: Units,
    /// Beeps before each step on the phone, and an alert when the trainer drops.
    pub ride_sounds: bool,
    /// The phone's screen stays on during a ride.
    pub keep_screen_on: bool,
}

pub const SOFT_START_RPM_RANGE: (f64, f64) = (30.0, 90.0);
pub const INTENSITY_STEP_RANGE: (u8, u8) = (1, 10);

impl Default for Preferences {
    fn default() -> Self {
        let c = RideConfig::default();
        Self {
            updated_at: 0,
            soft_start: c.erg_guard.soft_start,
            soft_start_rpm: c.erg_guard.spin_cadence,
            anti_stall: c.erg_guard.anti_stall,
            auto_pause: c.auto_pause,
            auto_start: c.auto_start,
            intensity_step_pct: 5,
            shift_difficulty: c.shifting.difficulty,
            units: Units::Km,
            ride_sounds: true,
            keep_screen_on: true,
        }
    }
}

impl Preferences {
    /// Values brought into their ranges (a bad number falls back to the default).
    pub fn clamped(self) -> Self {
        let d = Self::default();
        let rpm = if self.soft_start_rpm.is_finite() { self.soft_start_rpm } else { d.soft_start_rpm };
        Self {
            soft_start_rpm: rpm.clamp(SOFT_START_RPM_RANGE.0, SOFT_START_RPM_RANGE.1).round(),
            intensity_step_pct: self.intensity_step_pct.clamp(INTENSITY_STEP_RANGE.0, INTENSITY_STEP_RANGE.1),
            ..self
        }
    }

    /// How the phone behaves during a ride.
    pub fn phone(&self) -> PhonePrefs {
        PhonePrefs { sounds: self.ride_sounds, keep_screen_on: self.keep_screen_on }
    }

    /// The ride engine settings with these preferences applied (rider fields untouched).
    pub fn apply(&self, mut cfg: RideConfig) -> RideConfig {
        cfg.erg_guard.soft_start = self.soft_start;
        cfg.erg_guard.spin_cadence = self.soft_start_rpm;
        cfg.erg_guard.anti_stall = self.anti_stall;
        cfg.auto_pause = self.auto_pause;
        cfg.auto_start = self.auto_start;
        cfg.shifting.difficulty = self.shift_difficulty;
        cfg
    }
}

impl Record for Preferences {
    const KIND: &'static str = "settings";
    fn id(&self) -> std::borrow::Cow<'_, str> {
        "preferences".into()
    }
    fn updated_at(&self) -> i64 {
        self.updated_at
    }
    fn deleted(&self) -> bool {
        false
    }
}

/// Button remap (`settings/controls`, D-27): only the `ride` table exists (button → action); a
/// missing table means the defaults. The controller works only during a ride (D-36), so a record
/// written by an older version may still carry a `nav` table: it is ignored and dropped on the
/// next write.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Controls {
    pub updated_at: i64,
    pub buttons: BTreeMap<String, BTreeMap<String, String>>,
}

impl Controls {
    /// Keep the `ride` table and the `app` one (the gateway, D-67); drops the retired `nav` one
    /// and anything unknown.
    fn normalized(mut self) -> Self {
        self.buttons.retain(|ctx, _| ctx == "ride" || ctx == "app");
        self
    }

    /// A ride remap must keep a button for the `menu` action, or the rider could not leave the ride.
    fn validate(&self) -> Result<(), String> {
        match self.buttons.get("ride") {
            Some(t) if !t.values().any(|a| a == "menu") => Err("The ride remap needs a button for the ride menu".into()),
            _ => Ok(()),
        }
    }
}

impl Record for Controls {
    const KIND: &'static str = "settings";
    fn id(&self) -> std::borrow::Cow<'_, str> {
        "controls".into()
    }
    fn updated_at(&self) -> i64 {
        self.updated_at
    }
    fn deleted(&self) -> bool {
        false
    }
}

/// The training profile record (`settings/training`): the profile plus its `updatedAt`.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TrainingSettings {
    pub updated_at: i64,
    #[serde(flatten)]
    pub profile: TrainingProfile,
}

impl Record for TrainingSettings {
    const KIND: &'static str = "settings";
    fn id(&self) -> std::borrow::Cow<'_, str> {
        "training".into()
    }
    fn updated_at(&self) -> i64 {
        self.updated_at
    }
    fn deleted(&self) -> bool {
        false
    }
}

impl Record for Goals {
    const KIND: &'static str = "settings";
    fn id(&self) -> std::borrow::Cow<'_, str> {
        "goals".into()
    }
    fn updated_at(&self) -> i64 {
        self.updated_at
    }
    fn deleted(&self) -> bool {
        false
    }
}

/// The stored goals, `None` until set (an unreadable record also gives `None`).
pub fn goals(conn: &Connection) -> storage::Result<Option<Goals>> {
    match storage::get::<Goals>(conn, "goals") {
        Ok(g) => Ok(g),
        Err(e) => {
            log::warn!("cannot read the goals: {e}");
            Ok(None)
        }
    }
}

/// Heart-rate anchors for hrTSS and HR zones (D-33) from the stored rider settings;
/// `None` without max HR and birth year.
pub fn hr_profile(conn: &Connection, now_ms: i64) -> Option<HrProfile> {
    let r = storage::rider_settings(conn).ok().flatten()?;
    HrProfile::resolve(r.max_hr, r.resting_hr, r.lthr_bpm, r.birth_year, Day::of_ms(now_ms, 0).year())
        .map(|p| HrProfile { zones: r.hr_zones.unwrap_or_default(), ..p })
}

/// The stored training profile (sanitized), or `None` if the rider never set it.
/// An unreadable record (e.g. a value from a newer version via sync) also gives `None`, so the
/// rest of the settings still load; the generator then asks for the profile again.
pub fn training(conn: &Connection) -> storage::Result<Option<TrainingSettings>> {
    match storage::get::<TrainingSettings>(conn, "training") {
        Ok(t) => Ok(t.map(|t| TrainingSettings { profile: t.profile.sanitized(), ..t })),
        Err(e) => {
            log::warn!("cannot read the training profile: {e}");
            Ok(None)
        }
    }
}

pub fn preferences(conn: &Connection) -> storage::Result<Preferences> {
    Ok(storage::get::<Preferences>(conn, "preferences")?.unwrap_or_default().clamped())
}

/// The power-zone table sent to the UI (D-29, `velo_core::zones`). Fractions of FTP,
/// upper bounds inclusive.
#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ZoneTable {
    /// Upper bounds of Z1–Z5; above the last is Z6.
    pub limits: [f64; ZONE_COUNT - 1],
    /// Names of Z1–Z6.
    pub names: [&'static str; ZONE_COUNT],
    /// Sweet-spot band `[lo, hi]`, `lo` exclusive and `hi` inclusive (88–94 % in whole percent).
    pub sweet_spot: [f64; 2],
}

impl ZoneTable {
    pub fn get() -> Self {
        ZoneTable {
            limits: zones::ZONE_LIMITS,
            names: zones::ZONE_NAMES,
            sweet_spot: [zones::SWEET_SPOT.0, zones::SWEET_SPOT.1],
        }
    }
}

/// Everything the Settings page needs in one call.
#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AllSettings {
    pub rider: Option<RiderSettings>,
    pub preferences: Preferences,
    pub controls: Option<Controls>,
    /// The power-zone table ([`ZoneTable`]).
    pub zones: ZoneTable,
    /// The training profile, `None` until set (the generator then shows its setup steps).
    pub training: Option<TrainingSettings>,
    /// Goals (`settings/goals`, D-68), `None` until set.
    pub goals: Option<Goals>,
    /// Accepted ranges of FTP, max HR and LTHR (`Metric::range`): the one table the
    /// Settings inputs and the history editor read.
    pub threshold_ranges: ThresholdRanges,
}

/// `[min, max]` per threshold metric.
#[derive(Clone, Copy, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThresholdRanges {
    pub ftp: [f64; 2],
    pub max_hr: [f64; 2],
    pub lthr: [f64; 2],
}

impl ThresholdRanges {
    pub fn get() -> Self {
        let r = |m: Metric| {
            let (lo, hi) = m.range();
            [lo, hi]
        };
        ThresholdRanges { ftp: r(Metric::Ftp), max_hr: r(Metric::MaxHr), lthr: r(Metric::Lthr) }
    }
}

pub fn all(conn: &Connection) -> storage::Result<AllSettings> {
    Ok(AllSettings {
        rider: storage::rider_settings(conn)?,
        preferences: preferences(conn)?,
        controls: storage::get::<Controls>(conn, "controls")?.map(Controls::normalized),
        zones: ZoneTable::get(),
        training: training(conn)?,
        goals: goals(conn)?,
        threshold_ranges: ThresholdRanges::get(),
    })
}

/// Rider fields sent by the Settings page.
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RiderInput {
    pub ftp_w: f64,
    pub weight_kg: f64,
    #[serde(default)]
    pub max_hr: Option<u16>,
    #[serde(default)]
    pub resting_hr: Option<u16>,
    #[serde(default)]
    pub birth_year: Option<u16>,
    #[serde(default)]
    pub lthr_bpm: Option<u16>,
}

impl RiderInput {
    /// The stored rider's fields (to change one of them).
    pub fn of(s: &RiderSettings) -> Self {
        RiderInput {
            ftp_w: s.ftp_w,
            weight_kg: s.weight_kg,
            max_hr: s.max_hr,
            resting_hr: s.resting_hr,
            birth_year: s.birth_year,
            lthr_bpm: s.lthr_bpm,
        }
    }

    pub(crate) fn validate(self, now_ms: i64) -> Result<RiderSettings, String> {
        if !(self.weight_kg.is_finite() && self.weight_kg > 0.0) {
            return Err("Weight must be positive".into());
        }
        // FTP, max HR and LTHR share the history's range table (`Metric::range`)
        Metric::Ftp.check(self.ftp_w)?;
        if let Some(h) = self.max_hr {
            Metric::MaxHr.check(f64::from(h))?;
        }
        if let Some(h) = self.lthr_bpm {
            Metric::Lthr.check(f64::from(h))?;
        }
        if self.resting_hr.is_some_and(|h| !(30..=250).contains(&h)) {
            return Err("Resting HR must be between 30 and 250 bpm".into());
        }
        if let (Some(max), Some(rest)) = (self.max_hr, self.resting_hr)
            && rest >= max
        {
            return Err("resting HR must be below max HR".into());
        }
        if let (Some(max), Some(lthr)) = (self.max_hr, self.lthr_bpm)
            && lthr >= max
        {
            return Err("LTHR must be below max HR".into());
        }
        if let (Some(rest), Some(lthr)) = (self.resting_hr, self.lthr_bpm)
            && lthr <= rest
        {
            return Err("LTHR must be above resting HR".into());
        }
        if self.birth_year.is_some_and(|y| !(1900..=2100).contains(&y)) {
            return Err("birth year out of range".into());
        }
        Ok(RiderSettings {
            updated_at: now_ms,
            ftp_w: self.ftp_w,
            weight_kg: self.weight_kg,
            max_hr: self.max_hr,
            resting_hr: self.resting_hr,
            birth_year: self.birth_year,
            lthr_bpm: self.lthr_bpm,
            hr_zones: None,
        })
    }
}

/// Apply the stored rider settings (put right by the threshold history, D-50) and
/// preferences to the ride engine config: at startup, and after records came in.
pub fn load_into(conn: &Connection, rides: &Rides) {
    match crate::thresholds::refresh_rider(conn, storage::now_ms(), crate::wear::tz(None)) {
        Ok(Some(s)) => rides.set_rider(s.ftp_w, s.weight_kg),
        Ok(None) => {}
        Err(e) => log::warn!("cannot read rider settings: {e}"),
    }
    match preferences(conn) {
        Ok(p) => {
            rides.update_config(|c| p.apply(c));
            rides.set_phone(p.phone());
        }
        Err(e) => log::warn!("cannot read preferences: {e}"),
    }
}

// ---------------------------------------------------------------------------
// Commands

#[tauri::command]
pub async fn settings_all(app: tauri::AppHandle) -> Result<AllSettings, String> {
    blocking(app, move |db| all(&db.conn())).await
}

/// Store the rider settings. FTP, max HR and LTHR become history entries dated `from`
/// (default today, `source` default manual, D-50); activities whose effective value
/// changes are re-analysed in the background.
#[tauri::command]
pub async fn rider_set(app: tauri::AppHandle, rider: RiderInput, from: Option<Day>, source: Option<velo_core::threshold::ThresholdSource>, tz_offset_min: Option<i32>) -> Result<RiderSettings, String> {
    let handle = app.clone();
    blocking(app, move |db| {
        let rides = handle.state::<Rides>();
        let now = storage::now_ms();
        let tz = crate::wear::tz(tz_offset_min);
        let from = from.unwrap_or_else(|| Day::of_ms(now, tz));
        let (s, ids) = crate::thresholds::apply_rider(&db.conn(), &rides, rider, from, source.unwrap_or(velo_core::threshold::ThresholdSource::Manual), now, tz)?;
        crate::analytics::reanalyze_in_background(&handle, ids);
        Ok(s)
    })
    .await
}

/// Validate and store the rider settings, and hand FTP and weight to the ride engine
/// (`rider_set`, and the Garmin weight, D-42).
pub fn set_rider(conn: &Connection, rides: &Rides, rider: RiderInput, now_ms: i64) -> Result<RiderSettings, String> {
    let mut s = rider.validate(storage::stamp(conn, "settings", "rider", now_ms))?;
    // the HR zone model is edited on its own (`hr_zones_set`)
    s.hr_zones = storage::rider_settings(conn)?.and_then(|r| r.hr_zones);
    storage::put(conn, &s)?;
    rides.set_rider(s.ftp_w, s.weight_kg);
    Ok(s)
}

/// Store the preferences (clamped); the ride fields apply from the next ride load.
#[tauri::command]
pub fn preferences_set(rides: State<'_, Rides>, db: State<'_, Db>, preferences: Preferences) -> Result<Preferences, String> {
    let conn = db.conn();
    let p = Preferences { updated_at: storage::stamp(&conn, "settings", "preferences", storage::now_ms()), ..preferences }.clamped();
    storage::put(&conn, &p)?;
    rides.update_config(|c| p.apply(c));
    rides.set_phone(p.phone());
    Ok(p)
}

/// Store the button tables, during a ride and for another app (a missing one = defaults).
#[tauri::command]
pub fn controls_set(db: State<'_, Db>, buttons: BTreeMap<String, BTreeMap<String, String>>) -> Result<Controls, String> {
    let conn = db.conn();
    let c = Controls { updated_at: storage::stamp(&conn, "settings", "controls", storage::now_ms()), buttons }.normalized();
    c.validate()?;
    storage::put(&conn, &c)?;
    Ok(c)
}

/// Store the training profile (hours clamped to 2–20 in 0.5 h, at most three weak spots).
#[tauri::command]
pub fn training_set(db: State<'_, Db>, profile: TrainingProfile) -> Result<TrainingSettings, String> {
    let conn = db.conn();
    let t = TrainingSettings { updated_at: storage::stamp(&conn, "settings", "training", storage::now_ms()), profile: profile.sanitized() };
    storage::put(&conn, &t)?;
    Ok(t)
}

#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageInfo {
    /// Live records per kind (`activity`, `settings`, ...).
    pub counts: BTreeMap<String, i64>,
    pub path: String,
}

#[tauri::command]
pub async fn storage_info(app: tauri::AppHandle) -> Result<StorageInfo, String> {
    blocking(app, move |db| {
        let counts = storage::record_counts(&db.conn())?.into_iter().collect();
        Ok(StorageInfo { counts, path: db.dir().join("biketo.db").display().to_string() })
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rider_input() -> RiderInput {
        RiderInput { ftp_w: 250.0, weight_kg: 70.0, max_hr: None, resting_hr: None, birth_year: None, lthr_bpm: None }
    }

    fn ride_buttons(button: &str, action: &str) -> BTreeMap<String, BTreeMap<String, String>> {
        BTreeMap::from([("ride".to_string(), BTreeMap::from([(button.to_string(), action.to_string())]))])
    }

    #[test]
    fn default_preferences_keep_the_ride_config() {
        let base = RideConfig { ftp_w: 260.0, weight_kg: 68.0, ..RideConfig::default() };
        assert_eq!(Preferences::default().apply(base), base);
        assert_eq!(Preferences::default().soft_start_rpm, 50.0, "D-21");
        assert_eq!(Preferences::default().intensity_step_pct, 5);
    }

    #[test]
    fn preferences_map_to_ride_config() {
        let p = Preferences {
            soft_start: false,
            soft_start_rpm: 65.0,
            anti_stall: false,
            auto_pause: false,
            auto_start: false,
            shift_difficulty: Difficulty::Hard,
            ..Preferences::default()
        };
        let base = RideConfig { ftp_w: 260.0, ..RideConfig::default() };
        let c = p.apply(base);
        assert!(!c.erg_guard.soft_start && !c.erg_guard.anti_stall && !c.auto_pause && !c.auto_start);
        assert_eq!(c.erg_guard.spin_cadence, 65.0);
        assert_eq!(c.shifting.difficulty, Difficulty::Hard);
        assert_eq!(c.ftp_w, 260.0, "rider fields untouched");
        assert_eq!(c.erg_guard.stall_cadence, base.erg_guard.stall_cadence);
    }

    #[test]
    fn preferences_clamp_and_partial_json() {
        let p = Preferences { soft_start_rpm: 200.0, intensity_step_pct: 0, ..Preferences::default() }.clamped();
        assert_eq!((p.soft_start_rpm, p.intensity_step_pct), (90.0, 1));
        let p = Preferences { soft_start_rpm: f64::NAN, ..Preferences::default() }.clamped();
        assert_eq!(p.soft_start_rpm, 50.0);
        let p: Preferences = serde_json::from_str(r#"{"updatedAt":3,"autoPause":false,"units":"mi"}"#).unwrap();
        assert_eq!(p, Preferences { updated_at: 3, auto_pause: false, units: Units::Mi, ..Preferences::default() });
        let json = serde_json::to_value(Preferences::default()).unwrap();
        assert_eq!(json["shiftDifficulty"], "medium");
        assert_eq!(json["softStartRpm"], 50.0);
    }

    #[test]
    fn old_controls_record_with_nav_loads_and_drops_it() {
        let c = storage::open_in_memory().unwrap();
        let mut buttons = ride_buttons("a", "menu");
        buttons.insert("nav".into(), BTreeMap::from([("a".to_string(), "select".to_string())]));
        let old = Controls { updated_at: 3, buttons };
        storage::put(&c, &old).unwrap();
        let loaded = all(&c).unwrap().controls.unwrap();
        assert_eq!(loaded.buttons.keys().collect::<Vec<_>>(), vec!["ride"]);
        assert_eq!(loaded.buttons["ride"]["a"], "menu");
        // the gateway's own table stays, and needs no menu
        let mut both = ride_buttons("a", "menu");
        both.insert("app".into(), BTreeMap::from([("a".to_string(), "select".to_string())]));
        let c2 = Controls { updated_at: 4, buttons: both }.normalized();
        assert_eq!(c2.buttons.len(), 2);
        assert!(c2.validate().is_ok());
        // the next write keeps only the ride table and refuses a ride table without `menu`
        assert!(old.clone().normalized().validate().is_ok());
        let bad = Controls { updated_at: 4, buttons: ride_buttons("a", "playPause") };
        assert!(bad.validate().is_err());
        assert!(Controls::default().validate().is_ok());
    }

    #[test]
    fn settings_round_trip() {
        let c = storage::open_in_memory().unwrap();
        let a = all(&c).unwrap();
        assert_eq!(a.rider, None);
        assert_eq!(a.preferences, Preferences::default());
        assert_eq!(a.controls, None);
        assert_eq!(a.zones.limits, zones::ZONE_LIMITS);
        let z = serde_json::to_value(&a.zones).unwrap();
        assert_eq!(z["limits"].as_array().unwrap().len(), 5);
        assert_eq!(z["names"][5], "Anaerobic");
        assert_eq!(z["sweetSpot"], serde_json::json!([0.87, 0.94]));

        let p = Preferences { updated_at: 5, auto_start: false, units: Units::Mi, ..Preferences::default() };
        storage::put(&c, &p).unwrap();
        let ctl = Controls { updated_at: 6, buttons: ride_buttons("a", "menu") };
        storage::put(&c, &ctl).unwrap();
        let r = RiderInput { max_hr: Some(186), resting_hr: Some(48), birth_year: Some(1985), lthr_bpm: Some(170), ..rider_input() }.validate(7).unwrap();
        storage::put(&c, &r).unwrap();

        let a = all(&c).unwrap();
        assert_eq!(a.preferences, p);
        assert_eq!(a.controls, Some(ctl));
        assert_eq!(a.rider, Some(r));
        // the three records are separate
        assert_eq!(storage::record_counts(&c).unwrap(), vec![("settings".to_string(), 3)]);
    }

    #[test]
    fn training_profile_record() {
        use velo_core::profile::{Goal, WeakSpot};
        let c = storage::open_in_memory().unwrap();
        assert_eq!(all(&c).unwrap().training, None, "never set");
        let t = TrainingSettings {
            updated_at: 9,
            profile: TrainingProfile {
                weekly_hours: 25.0,
                goal: Goal::Climbing,
                weak_spots: vec![WeakSpot::Sprint, WeakSpot::Sprint, WeakSpot::LowCadence],
                cadence_drills: true,
                ..TrainingProfile::default()
            },
        };
        storage::put(&c, &t).unwrap();
        let got = all(&c).unwrap().training.unwrap();
        assert_eq!(got.updated_at, 9);
        assert_eq!(got.profile, t.profile.clone().sanitized());
        assert_eq!(got.profile.weekly_hours, 20.0);
        assert_eq!(got.profile.weak_spots, vec![WeakSpot::Sprint, WeakSpot::LowCadence]);
        // Flat JSON, camelCase, missing fields read as defaults.
        let v = serde_json::to_value(&got).unwrap();
        assert_eq!(v["updatedAt"], 9);
        assert_eq!(v["goal"], "climbing");
        assert_eq!(v["cadenceDrills"], true);
        let partial: TrainingSettings = serde_json::from_str(r#"{"updatedAt":1,"weeklyHours":4}"#).unwrap();
        assert_eq!(partial.profile, TrainingProfile { weekly_hours: 4.0, ..TrainingProfile::default() });
    }

    #[test]
    fn rider_validation() {
        let ok = rider_input();
        for r in [
            ok,
            RiderInput { max_hr: Some(250), ..ok },
            RiderInput { lthr_bpm: Some(165), max_hr: Some(185), ..ok },
        ] {
            let saved = r.validate(1).unwrap();
            assert_eq!((saved.max_hr, saved.lthr_bpm), (r.max_hr, r.lthr_bpm));
        }
        for r in [
            RiderInput { ftp_w: 0.0, ..ok },
            RiderInput { max_hr: Some(300), ..ok },
            RiderInput { max_hr: Some(150), resting_hr: Some(160), ..ok },
            RiderInput { birth_year: Some(1800), ..ok },
            RiderInput { lthr_bpm: Some(20), ..ok },
            RiderInput { lthr_bpm: Some(50), resting_hr: Some(50), ..ok },
            RiderInput { lthr_bpm: Some(170), max_hr: Some(165), ..ok },
            // LTHR below max HR
            RiderInput { lthr_bpm: Some(180), max_hr: Some(180), ..ok },
            // the history's range table applies to the rider fields too (no half-failed saves)
            RiderInput { max_hr: Some(99), ..ok },
            RiderInput { ftp_w: 49.0, ..ok },
            RiderInput { ftp_w: 601.0, ..ok },
        ] {
            assert!(r.validate(1).is_err(), "{r:?}");
        }
        assert_eq!(serde_json::to_value(ThresholdRanges::get()).unwrap()["maxHr"], serde_json::json!([100.0, 250.0]));
        // older clients omit lthrBpm
        let r: RiderInput = serde_json::from_str(r#"{"ftpW":250,"weightKg":70}"#).unwrap();
        assert_eq!(r.lthr_bpm, None);
    }

    #[test]
    fn goals_record_and_hr_profile() {
        let c = storage::open_in_memory().unwrap();
        assert_eq!(all(&c).unwrap().goals, None);
        assert_eq!(hr_profile(&c, 0), None, "no rider settings");
        let g = Goals { updated_at: 4, weekly_distance_km: Some(150.0), weekly_tss: Some(400.0), ..Goals::default() };
        storage::put(&c, &g).unwrap();
        assert_eq!(all(&c).unwrap().goals, Some(g));
        let v = serde_json::to_value(all(&c).unwrap()).unwrap();
        assert_eq!(v["goals"]["weeklyDistanceKm"], 150.0);
        assert_eq!(v["goals"]["weeklyHours"], serde_json::Value::Null);

        let r = RiderInput { max_hr: Some(190), resting_hr: Some(50), lthr_bpm: Some(170), ..rider_input() }.validate(5).unwrap();
        storage::put(&c, &r).unwrap();
        let hr = hr_profile(&c, 1_795_284_330_000).unwrap();
        assert_eq!((hr.max_bpm, hr.resting_bpm, hr.lthr_bpm), (190.0, 50.0, 170.0));
        assert_eq!(serde_json::to_value(storage::rider_settings(&c).unwrap()).unwrap()["lthrBpm"], 170);
    }
}
