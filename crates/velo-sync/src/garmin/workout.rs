//! BikeTo workouts → Garmin Connect workout bodies (pure).

use serde_json::{json, Value};
use velo_core::workout::{BlockKind, RampRole, Workout};

/// Garmin's limit on the steps of a workout (repeat groups and their children included).
pub const MAX_STEPS: usize = 100;
/// Half-width of a steady step's power range (fraction of FTP, D-42, D-46): the road
/// isn't an ERG trainer.
pub const HALF_RANGE: f64 = 0.05;
/// Steady steps at or under this share of FTP are recovery steps.
const RECOVERY_MAX: f64 = 0.55;
/// Half-width of a cadence range (rpm) around the block's cadence (drills, low-cadence work).
const CADENCE_HALF_RANGE: i64 = 5;

#[derive(Clone, Copy)]
enum Kind {
    Warmup = 1,
    Cooldown = 2,
    Interval = 3,
    Recovery = 4,
}

impl Kind {
    fn json(self) -> Value {
        let key = match self {
            Kind::Warmup => "warmup",
            Kind::Cooldown => "cooldown",
            Kind::Interval => "interval",
            Kind::Recovery => "recovery",
        };
        json!({ "stepTypeId": self as u8, "stepTypeKey": key })
    }
}

/// A step before numbering.
enum Draft {
    Step { kind: Kind, secs: u32, range: Option<(i64, i64)>, cadence: Option<u16>, description: Option<&'static str> },
    Repeat { times: u32, children: Vec<Draft> },
}

impl Draft {
    fn count(&self) -> usize {
        match self {
            Draft::Step { .. } => 1,
            Draft::Repeat { children, .. } => 1 + children.iter().map(Draft::count).sum::<usize>(),
        }
    }
}

fn cycling() -> Value {
    json!({ "sportTypeId": 2, "sportTypeKey": "cycling" })
}

fn watts(ftp_w: f64, p: f64) -> i64 {
    (ftp_w * p).round().max(0.0) as i64
}

fn steady_range(ftp_w: f64, p: f64, half: f64) -> (i64, i64) {
    (watts(ftp_w, p - half), watts(ftp_w, p + half))
}

fn steady(secs: u32, p: f64, cadence: Option<u16>, ftp_w: f64, half: f64) -> Draft {
    let kind = if p <= RECOVERY_MAX { Kind::Recovery } else { Kind::Interval };
    Draft::Step { kind, secs, range: Some(steady_range(ftp_w, p, half)), cadence, description: None }
}

fn drafts(w: &Workout, ftp_w: f64, half: f64) -> Vec<Draft> {
    let mut out = vec![];
    for b in &w.blocks {
        match &b.kind {
            BlockKind::Steady { duration_s, power, cadence } if *duration_s > 0 => out.push(steady(*duration_s, *power, *cadence, ftp_w, half)),
            BlockKind::Ramp { role, duration_s, power_start, power_end, cadence } if *duration_s > 0 => {
                let kind = match role {
                    RampRole::Warmup => Kind::Warmup,
                    RampRole::Cooldown => Kind::Cooldown,
                    RampRole::Ramp => Kind::Interval,
                };
                let range = (watts(ftp_w, power_start.min(*power_end)), watts(ftp_w, power_start.max(*power_end)));
                out.push(Draft::Step { kind, secs: *duration_s, range: Some(range), cadence: *cadence, description: None });
            }
            BlockKind::Intervals { repeat, on_duration_s, off_duration_s, on_power, off_power, on_cadence, off_cadence } if *repeat > 0 => {
                let mut pair = vec![];
                if *on_duration_s > 0 {
                    let range = Some(steady_range(ftp_w, *on_power, half));
                    pair.push(Draft::Step { kind: Kind::Interval, secs: *on_duration_s, range, cadence: *on_cadence, description: None });
                }
                if *off_duration_s > 0 {
                    let range = Some(steady_range(ftp_w, *off_power, half));
                    pair.push(Draft::Step { kind: Kind::Recovery, secs: *off_duration_s, range, cadence: *off_cadence, description: None });
                }
                if *repeat == 1 || pair.is_empty() {
                    out.extend(pair);
                } else {
                    out.push(Draft::Repeat { times: *repeat, children: pair });
                }
            }
            BlockKind::FreeRide { duration_s, cadence } if *duration_s > 0 => {
                out.push(Draft::Step { kind: Kind::Interval, secs: *duration_s, range: None, cadence: *cadence, description: None })
            }
            BlockKind::MaxEffort { duration_s, cadence } if *duration_s > 0 => {
                out.push(Draft::Step { kind: Kind::Interval, secs: *duration_s, range: None, cadence: *cadence, description: Some("Max effort") })
            }
            _ => {}
        }
    }
    out
}

fn cadence_range(rpm: u16) -> (i64, i64) {
    let c = i64::from(rpm);
    ((c - CADENCE_HALF_RANGE).max(0), c + CADENCE_HALF_RANGE)
}

/// Power range as the target and the cadence range as the secondary target; a step with
/// no power target but a cadence gets the cadence as its (only) target.
fn target(range: Option<(i64, i64)>, cadence: Option<u16>) -> Value {
    let cad = cadence.filter(|c| *c > 0).map(cadence_range);
    match (range, cad) {
        (Some((lo, hi)), cad) => {
            let mut v = json!({
                "targetType": { "workoutTargetTypeId": 2, "workoutTargetTypeKey": "power.zone" },
                "targetValueOne": lo,
                "targetValueTwo": hi,
            });
            if let Some((clo, chi)) = cad {
                let o = v.as_object_mut().expect("object");
                o.insert("secondaryTargetType".into(), json!({ "workoutTargetTypeId": 3, "workoutTargetTypeKey": "cadence" }));
                o.insert("secondaryTargetValueOne".into(), clo.into());
                o.insert("secondaryTargetValueTwo".into(), chi.into());
            }
            v
        }
        (None, Some((clo, chi))) => json!({
            "targetType": { "workoutTargetTypeId": 3, "workoutTargetTypeKey": "cadence" },
            "targetValueOne": clo,
            "targetValueTwo": chi,
        }),
        (None, None) => json!({ "targetType": { "workoutTargetTypeId": 1, "workoutTargetTypeKey": "no.target" } }),
    }
}

#[allow(clippy::too_many_arguments)]
fn step_json(
    kind: Kind,
    order: usize,
    secs: u32,
    range: Option<(i64, i64)>,
    cadence: Option<u16>,
    description: Option<&str>,
    child: Option<usize>,
) -> Value {
    let mut v = json!({
        "type": "ExecutableStepDTO",
        "stepOrder": order,
        "stepType": kind.json(),
        "endCondition": { "conditionTypeId": 2, "conditionTypeKey": "time" },
        "endConditionValue": secs,
    });
    let o = v.as_object_mut().expect("object");
    if let Value::Object(t) = target(range, cadence) {
        o.extend(t);
    }
    if let Some(d) = description {
        o.insert("description".into(), d.into());
    }
    if let Some(c) = child {
        o.insert("childStepId".into(), c.into());
    }
    v
}

/// Number the drafts: `stepOrder` runs over every step in order, a repeat group's
/// children included; each repeat group gets its own `childStepId`.
fn number(drafts: &[Draft], order: &mut usize, group: &mut usize, child: Option<usize>) -> Vec<Value> {
    let mut out = vec![];
    for d in drafts {
        *order += 1;
        match d {
            Draft::Step { kind, secs, range, cadence, description } => {
                out.push(step_json(*kind, *order, *secs, *range, *cadence, *description, child))
            }
            Draft::Repeat { times, children } => {
                *group += 1;
                let me = *order;
                let id = *group;
                let steps = number(children, order, group, Some(id));
                out.push(json!({
                    "type": "RepeatGroupDTO",
                    "stepOrder": me,
                    "stepType": { "stepTypeId": 6, "stepTypeKey": "repeat" },
                    "childStepId": id,
                    "numberOfIterations": times,
                    "smartRepeat": false,
                    "endCondition": { "conditionTypeId": 7, "conditionTypeKey": "iterations" },
                    "endConditionValue": times,
                    "workoutSteps": steps,
                }));
            }
        }
    }
    out
}

fn body(name: &str, description: &str, duration_s: u32, steps: Vec<Value>) -> Value {
    json!({
        "workoutName": name,
        "description": description,
        "sportType": cycling(),
        "estimatedDurationInSecs": duration_s,
        "workoutSegments": [{ "segmentOrder": 1, "sportType": cycling(), "workoutSteps": steps }],
    })
}

/// A Garmin cycling workout with power ranges in watts at `ftp_w`: steady targets ±
/// `half_range` of FTP (BikeTo sends [`HALF_RANGE`]), ramps from
/// their start to their end power. Over [`MAX_STEPS`] steps it becomes
/// [`open_workout`] of the same duration.
pub fn workout_to_garmin(w: &Workout, ftp_w: f64, name: &str, description: &str, half_range: f64) -> Value {
    let d = drafts(w, ftp_w, half_range.max(0.0));
    let total = w.total_duration_s();
    if d.iter().map(Draft::count).sum::<usize>() > MAX_STEPS || d.is_empty() {
        return open_workout(total, name, description);
    }
    body(name, description, total, number(&d, &mut 0, &mut 0, None))
}

/// One open step (no target) of `duration_s`, or ended with the lap button when 0:
/// events (no workout) and workouts that can't be described.
pub fn open_workout(duration_s: u32, name: &str, description: &str) -> Value {
    let mut step = step_json(Kind::Interval, 1, duration_s, None, None, None, None);
    if duration_s == 0 {
        step["endCondition"] = json!({ "conditionTypeId": 1, "conditionTypeKey": "lap.button" });
        step.as_object_mut().expect("object").remove("endConditionValue");
    }
    body(name, description, duration_s, vec![step])
}

/// Write `v` with object keys sorted, whatever map type serde_json was built with.
fn canonical(v: &Value, out: &mut String) {
    match v {
        Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            out.push('{');
            for (i, k) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String(k.clone()).to_string());
                out.push(':');
                canonical(&m[k], out);
            }
            out.push('}');
        }
        Value::Array(a) => {
            out.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canonical(x, out);
            }
            out.push(']');
        }
        other => out.push_str(&other.to_string()),
    }
}

/// Stable hash of a workout body (SHA-1 hex of its canonical JSON): a changed hash
/// means the Garmin workout must be updated.
pub fn content_hash(v: &Value) -> String {
    use sha1::{Digest, Sha1};
    let mut s = String::new();
    canonical(v, &mut s);
    Sha1::digest(s.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}
