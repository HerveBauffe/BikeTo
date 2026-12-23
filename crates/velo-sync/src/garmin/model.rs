//! Garmin answers → plain structs (pure, tested with the redacted fixtures in
//! `tests/fixtures/garmin/`).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use velo_core::activity::Sport;
use velo_core::analytics::Day;

/// One entry of Garmin's activity list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteActivity {
    pub id: i64,
    pub name: String,
    /// `activityType.typeKey` (`indoor_cycling`, `road_biking`, `running`…).
    pub type_key: String,
    /// Start (ms since the Unix epoch, UTC).
    pub start_ms: i64,
    pub duration_s: u32,
    pub distance_m: Option<f64>,
    /// Garmin's perceived effort as a BikeTo RPE (1–10).
    pub rpe: Option<u8>,
    /// Entered by hand in Garmin Connect (no file to download).
    pub manual: bool,
}

/// `"YYYY-MM-DD HH:MM:SS"` (UTC, optional fraction) → ms since the epoch.
pub fn parse_gmt(s: &str) -> Option<i64> {
    let s = s.trim();
    let day = Day::parse(s.get(..10)?)?;
    let rest = s.get(11..)?;
    let mut parts = rest.split(':');
    let h: i64 = parts.next()?.parse().ok()?;
    let m: i64 = parts.next()?.parse().ok()?;
    let sec: f64 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(0..24).contains(&h) || !(0..60).contains(&m) || !(0.0..61.0).contains(&sec) {
        return None;
    }
    Some(i64::from(day.0) * 86_400_000 + h * 3_600_000 + m * 60_000 + (sec * 1000.0).round() as i64)
}

/// The activity list (newest first). Items without an id or a start are skipped.
pub fn parse_activity_list(v: &Value) -> Vec<RemoteActivity> {
    let Some(items) = v.as_array() else { return vec![] };
    items
        .iter()
        .filter_map(|x| {
            let id = x["activityId"].as_i64()?;
            let start_ms = x["startTimeGMT"].as_str().and_then(parse_gmt).or_else(|| x["beginTimestamp"].as_i64())?;
            let duration = x["duration"].as_f64().or_else(|| x["elapsedDuration"].as_f64()).unwrap_or(0.0);
            Some(RemoteActivity {
                id,
                name: x["activityName"].as_str().unwrap_or_default().trim().to_string(),
                type_key: x["activityType"]["typeKey"].as_str().unwrap_or("other").to_string(),
                start_ms,
                duration_s: if duration.is_finite() { duration.round().clamp(0.0, u32::MAX as f64) as u32 } else { 0 },
                distance_m: x["distance"].as_f64().filter(|d| d.is_finite() && *d > 0.0),
                rpe: rpe_from_garmin(x["directWorkoutRpe"].as_f64()),
                manual: x["manualActivity"].as_bool().or_else(|| x["isManualActivity"].as_bool()).unwrap_or(false),
            })
        })
        .collect()
}

/// One of the rider's workouts in Garmin Connect (the workout list).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteWorkout {
    pub id: i64,
    pub name: String,
    /// Empty when Garmin sends none.
    pub description: String,
}

/// The workout list (`workoutId`, `workoutName`, `description`). Items without an id
/// are skipped; a missing name or description is empty.
pub fn parse_workout_list(v: &Value) -> Vec<RemoteWorkout> {
    let Some(items) = v.as_array() else { return vec![] };
    items
        .iter()
        .filter_map(|x| {
            Some(RemoteWorkout {
                id: x["workoutId"].as_i64()?,
                name: x["workoutName"].as_str().unwrap_or_default().to_string(),
                description: x["description"].as_str().unwrap_or_default().to_string(),
            })
        })
        .collect()
}

/// A bike in the rider's Garmin Connect gear.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteGear {
    pub uuid: String,
    pub name: String,
    pub retired: bool,
}

/// The bikes of the gear list; shoes and the rest, and items without an id, are left out.
pub fn parse_gear_list(v: &Value) -> super::Result<Vec<RemoteGear>> {
    let Some(items) = v.as_array() else { return Err(unexpected(v)) };
    let text = |x: &Value| x.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    Ok(items
        .iter()
        .filter(|x| x["gearTypeName"].as_str().is_some_and(|t| t.to_ascii_lowercase().contains("bike")))
        .filter_map(|x| {
            Some(RemoteGear {
                uuid: text(&x["uuid"])?,
                name: text(&x["displayName"]).or_else(|| text(&x["customMakeModel"])).unwrap_or_else(|| "Bike".into()),
                retired: x["gearStatusName"].as_str().is_some_and(|s| s.eq_ignore_ascii_case("retired")),
            })
        })
        .collect())
}

/// The ids of the activities done with a piece of gear.
pub fn parse_gear_activities(v: &Value) -> super::Result<Vec<i64>> {
    let items = v.as_array().ok_or_else(|| unexpected(v))?;
    let ids: Vec<i64> = items.iter().filter_map(|x| x["activityId"].as_i64()).collect();
    if ids.is_empty() && !items.is_empty() {
        return Err(unexpected(v));
    }
    Ok(ids)
}

/// An answer of another shape than ours: an error naming its keys (never its values),
/// rather than "nothing there".
fn unexpected(v: &Value) -> super::Error {
    super::Error::Net(format!("unexpected answer from Garmin ({})", super::source::shape(v)))
}

/// Garmin's perceived effort (10–100) → RPE 1–10; absent, zero or negative → `None`.
pub fn rpe_from_garmin(v: Option<f64>) -> Option<u8> {
    let v = v.filter(|v| v.is_finite() && *v > 0.0)?;
    Some((v / 10.0).round().clamp(1.0, 10.0) as u8)
}

/// The BikeTo sport of a Garmin type key, for the cycling types the contract maps;
/// `None` = left to the FIT importer.
pub fn sport_of(type_key: &str) -> Option<Sport> {
    Some(match type_key {
        "indoor_cycling" | "virtual_ride" => Sport::IndoorCycling,
        "road_biking" | "cycling" => Sport::Cycling,
        "gravel_cycling" | "cyclocross" => Sport::GravelCycling,
        "mountain_biking" => Sport::MountainBiking,
        _ => return None,
    })
}

/// Sport family of a Garmin type key, for matching local activities: every cycling
/// type is `Cycling`; the others by keyword (`Other` when unknown).
pub fn family_of(type_key: &str) -> Sport {
    if sport_of(type_key).is_some() || type_key.contains("cycl") || type_key.contains("bik") || type_key.contains("ride") {
        return Sport::Cycling;
    }
    if type_key.contains("run") {
        Sport::Running
    } else if type_key.contains("walk") || type_key.contains("hik") {
        Sport::Walking
    } else if type_key.contains("swim") {
        Sport::Swimming
    } else if type_key.contains("strength") {
        Sport::Strength
    } else {
        Sport::Other
    }
}

/// One weigh-in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WeighIn {
    /// `calendarDate`, `"YYYY-MM-DD"`.
    pub day: String,
    /// Garmin's `date` (ms).
    pub at_ms: i64,
    /// Rounded to 0.1 kg.
    pub kg: f64,
}

/// `dateWeightList` → weigh-ins (grams → kg, one decimal), oldest first. Entries
/// without a weight or a date are skipped.
pub fn parse_weights(v: &Value) -> Vec<WeighIn> {
    let Some(items) = v["dateWeightList"].as_array() else { return vec![] };
    let mut out: Vec<WeighIn> = items
        .iter()
        .filter_map(|x| {
            let g = x["weight"].as_f64().filter(|g| g.is_finite() && *g > 0.0)?;
            let at_ms = x["date"].as_i64().or_else(|| x["timestampGMT"].as_i64())?;
            let day = x["calendarDate"]
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| Day::of_ms(at_ms, 0).to_string());
            Some(WeighIn { day, at_ms, kg: (g / 100.0).round() / 10.0 })
        })
        .collect();
    out.sort_by_key(|w| w.at_ms);
    out
}

/// Garmin's training readiness of a day (read-only, D-34).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Readiness {
    pub day: String,
    pub score: u8,
    /// Garmin's level, as sent (`"LOW"`, `"MODERATE"`, `"HIGH"`, `"POOR"`…).
    pub level: String,
}

/// The day's readiness: the first (latest) entry for `day` with a score. Entries
/// without a `calendarDate` count as that day.
pub fn parse_readiness(v: &Value, day: &str) -> Option<Readiness> {
    let items: Vec<&Value> = match v {
        Value::Array(a) => a.iter().collect(),
        Value::Object(_) => vec![v],
        _ => return None,
    };
    items.into_iter().find_map(|x| {
        if x["calendarDate"].as_str().is_some_and(|d| d != day) {
            return None;
        }
        let score = x["score"].as_f64().filter(|s| s.is_finite())?;
        Some(Readiness {
            day: day.to_string(),
            score: score.round().clamp(0.0, 100.0) as u8,
            level: x["level"].as_str().unwrap_or_default().to_string(),
        })
    })
}

fn is_fit(b: &[u8]) -> bool {
    b.len() >= 12 && &b[8..12] == b".FIT"
}

/// The FIT file of Garmin's download: the first `.fit` entry of the zip, or the bytes
/// themselves when they already are a FIT file.
pub fn fit_from_zip(bytes: &[u8]) -> Result<Vec<u8>, String> {
    use std::io::Read;
    if is_fit(bytes) {
        return Ok(bytes.to_vec());
    }
    if !bytes.starts_with(b"PK") {
        return Err("Garmin sent neither a zip nor a FIT file".into());
    }
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| format!("unreadable zip from Garmin: {e}"))?;
    let index = (0..zip.len())
        .find(|&i| zip.name_for_index(i).is_some_and(|n| n.is_ok_and(|n| n.to_ascii_lowercase().ends_with(".fit"))))
        .ok_or("no FIT file in Garmin's zip")?;
    let mut f = zip.by_index(index).map_err(|e| format!("unreadable zip from Garmin: {e}"))?;
    let mut out = Vec::with_capacity(f.size() as usize);
    f.read_to_end(&mut out).map_err(|e| format!("unreadable zip from Garmin: {e}"))?;
    Ok(out)
}

/// The rider's thresholds in Garmin Connect (D-51). A missing, null or zero field is `None`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GarminThresholds {
    pub ftp_w: Option<f64>,
    /// The day Garmin dates the FTP with (`YYYY-MM-DD`), when it says.
    pub ftp_day: Option<String>,
    pub lthr_bpm: Option<u16>,
    pub max_hr: Option<u16>,
    /// Each raw answer, truncated, for the first-pull log (the endpoints are unverified).
    #[serde(default, skip)]
    pub raw: Vec<String>,
}

fn positive(v: &Value) -> Option<f64> {
    v.as_f64().filter(|x| x.is_finite() && *x > 0.0)
}

fn bpm(v: &Value) -> Option<u16> {
    positive(v).map(|x| x.round()).filter(|x| *x <= f64::from(u16::MAX)).map(|x| x as u16)
}

fn day_str(v: &Value) -> Option<String> {
    let s = v.as_str()?.get(..10)?;
    (s.as_bytes().get(4) == Some(&b'-') && s.as_bytes().get(7) == Some(&b'-')).then(|| s.to_string())
}

/// `latestFunctionalThresholdPower/CYCLING` → `(watts, day)`. Reads
/// `functionalThresholdPower` and `calendarDate` of an object, or of the newest item of a list.
pub fn parse_ftp(v: &Value) -> (Option<f64>, Option<String>) {
    let item = match v {
        Value::Array(a) => a.iter().filter(|x| positive(&x["functionalThresholdPower"]).is_some()).max_by_key(|x| day_str(&x["calendarDate"])),
        Value::Object(_) => Some(v),
        _ => None,
    };
    match item {
        Some(x) => (positive(&x["functionalThresholdPower"]), day_str(&x["calendarDate"])),
        None => (None, None),
    }
}

/// `user-settings` → `userData.lactateThresholdHeartRate`.
pub fn parse_lthr(v: &Value) -> Option<u16> {
    bpm(&v["userData"]["lactateThresholdHeartRate"])
}

/// `heartRateZones` → `maxHeartRateUsed` of the `CYCLING` entry, else `DEFAULT`. Only that
/// field is read; the zones are ignored.
pub fn parse_max_hr(v: &Value) -> Option<u16> {
    let items = v.as_array()?;
    let of = |sport: &str| items.iter().find(|x| x["sport"].as_str() == Some(sport)).and_then(|x| bpm(&x["maxHeartRateUsed"]));
    of("CYCLING").or_else(|| of("DEFAULT"))
}
