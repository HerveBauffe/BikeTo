//! Strength sessions → Garmin Connect strength workouts (pure).

use serde_json::{Value, json};
use velo_core::strength::{PlannedExercise, Work};

fn sport() -> Value {
    json!({ "sportTypeId": 5, "sportTypeKey": "strength_training" })
}

fn step(order: usize, kind: (u8, &str), end: (u8, &str), value: u16, child: Option<usize>) -> Value {
    let mut v = json!({
        "type": "ExecutableStepDTO",
        "stepOrder": order,
        "stepType": { "stepTypeId": kind.0, "stepTypeKey": kind.1 },
        "endCondition": { "conditionTypeId": end.0, "conditionTypeKey": end.1 },
        "endConditionValue": value,
        "targetType": { "workoutTargetTypeId": 1, "workoutTargetTypeKey": "no.target" },
    });
    if let Some(c) = child {
        v["childStepId"] = c.into();
    }
    v
}

/// One set: the work (a one-sided hold is a step per side) and its rest.
fn set(e: &PlannedExercise, first: usize, child: Option<usize>) -> Vec<Value> {
    let (category, name) = e.exercise.split_once('/').unwrap_or((&e.exercise, ""));
    let mut out: Vec<Value> = Vec::new();
    let mut work = |end, value, text: String| {
        let mut v = step(first + out.len(), (3, "interval"), end, value, child);
        v["category"] = category.into();
        if !name.is_empty() {
            v["exerciseName"] = name.into();
        }
        v["description"] = text.into();
        if let Some(g) = e.load_g {
            v["weightValue"] = json!(f64::from(g) / 1000.0);
            v["weightUnit"] = json!({ "unitId": 8, "unitKey": "kilogram", "factor": 1000.0 });
        }
        out.push(v);
    };
    let (reps, time) = ((10, "reps"), (2, "time"));
    // In the note too: not every watch shows the weight before the set.
    let cue = match e.load_g {
        Some(g) => format!("{} kg. {}", f64::from(g) / 1000.0, e.cue),
        None => e.cue.clone(),
    };
    match (e.work, e.per_side) {
        // The watch counts both sides together.
        (Work::Reps(n), true) => work(reps, n * 2, format!("{n} per side. {cue}")),
        (Work::Reps(n), false) => work(reps, n, cue),
        (Work::Seconds(s), true) => {
            work(time, s, format!("Left side. {cue}"));
            work(time, s, format!("Right side. {cue}"));
        }
        (Work::Seconds(s), false) => work(time, s, cue),
    }
    if e.rest_s > 0 {
        out.push(step(first + out.len(), (5, "rest"), time, e.rest_s, child));
    }
    out
}

/// A Garmin strength workout: a repeat group per exercise (its sets, each followed by the
/// rest), plain steps for a single set.
pub fn strength_to_garmin(ex: &[PlannedExercise], duration_s: u32, name: &str, description: &str) -> Value {
    let (mut order, mut group) = (1, 0);
    let mut steps = Vec::new();
    for e in ex {
        if e.sets <= 1 {
            let s = set(e, order, None);
            order += s.len();
            steps.extend(s);
            continue;
        }
        group += 1;
        let s = set(e, order + 1, Some(group));
        let count = s.len();
        steps.push(json!({
            "type": "RepeatGroupDTO",
            "stepOrder": order,
            "stepType": { "stepTypeId": 6, "stepTypeKey": "repeat" },
            "childStepId": group,
            "numberOfIterations": e.sets,
            "smartRepeat": false,
            "endCondition": { "conditionTypeId": 7, "conditionTypeKey": "iterations" },
            "endConditionValue": e.sets,
            "workoutSteps": s,
        }));
        order += 1 + count;
    }
    json!({
        "workoutName": name,
        "description": description,
        "sportType": sport(),
        "estimatedDurationInSecs": duration_s,
        "workoutSegments": [{ "segmentOrder": 1, "sportType": sport(), "workoutSteps": steps }],
    })
}
