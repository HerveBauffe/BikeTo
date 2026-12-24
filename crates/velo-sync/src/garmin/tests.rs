//! Tests of the Garmin sync's pure parts, with the redacted fixtures of
//! `tests/fixtures/garmin/` (real answer shapes, fake data) and a fake source.

use super::*;
use super::source::fit_download;
use serde_json::{json, Value};
use velo_core::activity::{Activity, NewActivity, Source, Sport};
use velo_core::ride::Sample;
use velo_core::workout::{Block, RampRole, Workout};

fn fixture(name: &str) -> Value {
    let text = match name {
        "activities" => include_str!("../../tests/fixtures/garmin/activities.json"),
        "weight" => include_str!("../../tests/fixtures/garmin/weight.json"),
        "readiness" => include_str!("../../tests/fixtures/garmin/readiness.json"),
        _ => unreachable!(),
    };
    serde_json::from_str(text).unwrap()
}

fn gmt(s: &str) -> i64 {
    parse_gmt(s).unwrap()
}

// ---------------------------------------------------------------------------
// Parsing

#[test]
fn first_pull_log_carries_key_names_never_values() {
    let v = json!({ "userData": { "birthDate": "1980-01-02", "weight": 70000 }, "emailAddress": "me@example.org" });
    let s = source::shape(&v);
    assert_eq!(s, "object with keys [emailAddress, userData]");
    assert!(!s.contains("1980") && !s.contains("example"));
    assert_eq!(source::shape(&json!([{ "a": 1 }, {}])), "array of 2, first is object with keys [a]");
    assert_eq!(source::shape(&json!(42)), "a plain value");
}

#[test]
fn gmt_times() {
    assert_eq!(parse_gmt("1970-01-01 00:00:00"), Some(0));
    assert_eq!(parse_gmt("2026-10-22 09:27:59"), Some(1_792_661_279_000));
    assert_eq!(parse_gmt("2026-10-22 09:27:59.5"), Some(1_792_661_279_500));
    for bad in ["", "2026-10-22", "2026-10-22T09:27", "2026-10-22 25:00:00", "2026-13-01 00:00:00", "x"] {
        assert_eq!(parse_gmt(bad), None, "{bad}");
    }
}

#[test]
fn activity_list_from_fixture() {
    let list = parse_activity_list(&fixture("activities"));
    assert_eq!(list.len(), 4);
    assert_eq!(
        list[0],
        RemoteActivity {
            id: 9_100_000_001,
            name: "Morning Ride".into(),
            type_key: "road_biking".into(),
            start_ms: gmt("2026-10-22 09:27:59"),
            duration_s: 13_745,
            distance_m: Some(109_707.343_75),
            rpe: None,
            manual: false,
        }
    );
    assert_eq!((list[1].type_key.as_str(), list[1].rpe, list[1].duration_s), ("indoor_cycling", Some(7), 5550));
    assert_eq!(list[2].type_key, "gravel_cycling");
    assert_eq!((list[3].manual, list[3].rpe, list[3].type_key.as_str()), (true, Some(4), "treadmill_running"));
}

#[test]
fn activity_list_skips_incomplete_items() {
    let v = json!([
        { "activityName": "no id", "startTimeGMT": "2026-10-22 09:27:59" },
        { "activityId": 1, "activityName": "no start" },
        { "activityId": 2, "beginTimestamp": 1_000_000, "duration": null, "distance": 0.0, "isManualActivity": true },
        { "activityId": 3, "startTimeGMT": "garbage" },
    ]);
    let list = parse_activity_list(&v);
    assert_eq!(list.len(), 1);
    let a = &list[0];
    assert_eq!((a.id, a.start_ms, a.duration_s, a.distance_m, a.manual), (2, 1_000_000, 0, None, true));
    assert_eq!((a.name.as_str(), a.type_key.as_str()), ("", "other"));
    assert!(parse_activity_list(&json!({ "error": "x" })).is_empty());
}

#[test]
fn workout_list() {
    let v = json!([
        { "workoutId": 11, "workoutName": "Endurance", "description": "BikeTo · Key · 80 TSS. Managed by BikeTo: changes made in Garmin Connect are overwritten.", "sportType": { "sportTypeKey": "cycling" } },
        { "workoutId": 12, "workoutName": "Run", "description": null },
        { "workoutId": 13 },
        { "workoutName": "no id" }
    ]);
    let list = parse_workout_list(&v);
    assert_eq!(list.len(), 3);
    assert_eq!((list[0].id, list[0].name.as_str()), (11, "Endurance"));
    assert!(list[0].description.contains(BIKETO_MARK));
    assert_eq!((list[1].id, list[1].description.as_str()), (12, ""));
    assert_eq!((list[2].id, list[2].name.as_str(), list[2].description.as_str()), (13, "", ""));
    assert!(parse_workout_list(&json!({ "error": "x" })).is_empty());
}

#[test]
fn rpe_scale() {
    assert_eq!(rpe_from_garmin(None), None);
    assert_eq!(rpe_from_garmin(Some(0.0)), None);
    assert_eq!(rpe_from_garmin(Some(-10.0)), None);
    assert_eq!(rpe_from_garmin(Some(f64::NAN)), None);
    assert_eq!(rpe_from_garmin(Some(10.0)), Some(1));
    assert_eq!(rpe_from_garmin(Some(70.0)), Some(7));
    assert_eq!(rpe_from_garmin(Some(65.0)), Some(7), "rounds half up");
    assert_eq!(rpe_from_garmin(Some(100.0)), Some(10));
    assert_eq!(rpe_from_garmin(Some(3.0)), Some(1), "clamped to 1");
    assert_eq!(rpe_from_garmin(Some(150.0)), Some(10), "clamped to 10");
}

#[test]
fn sports_and_families() {
    assert_eq!(sport_of("indoor_cycling"), Some(Sport::IndoorCycling));
    assert_eq!(sport_of("virtual_ride"), Some(Sport::IndoorCycling));
    assert_eq!(sport_of("road_biking"), Some(Sport::Cycling));
    assert_eq!(sport_of("cycling"), Some(Sport::Cycling));
    assert_eq!(sport_of("gravel_cycling"), Some(Sport::GravelCycling));
    assert_eq!(sport_of("cyclocross"), Some(Sport::GravelCycling));
    assert_eq!(sport_of("mountain_biking"), Some(Sport::MountainBiking));
    assert_eq!(sport_of("running"), None);
    assert_eq!(family_of("e_bike_fitness"), Sport::Cycling);
    assert_eq!(family_of("treadmill_running"), Sport::Running);
    assert_eq!(family_of("hiking"), Sport::Walking);
    assert_eq!(family_of("lap_swimming"), Sport::Swimming);
    assert_eq!(family_of("strength_training"), Sport::Strength);
    assert_eq!(family_of("yoga"), Sport::Other);
}

#[test]
fn weights_from_fixture() {
    let w = parse_weights(&fixture("weight"));
    let got: Vec<(&str, f64)> = w.iter().map(|w| (w.day.as_str(), w.kg)).collect();
    assert_eq!(got, [("2026-10-21", 70.5), ("2026-10-22", 70.3), ("2026-10-23", 70.0)], "oldest first, 0.1 kg");
    assert_eq!(w[2].at_ms, 1_792_747_385_000);
    let v = json!({ "dateWeightList": [
        { "weight": null, "date": 5 },
        { "weight": 66_049.0, "timestampGMT": 86_400_000 },
        { "weight": 60_000.0 }
    ]});
    assert_eq!(parse_weights(&v), [WeighIn { day: "1970-01-02".into(), at_ms: 86_400_000, kg: 66.0 }]);
    assert!(parse_weights(&json!({})).is_empty());
}

#[test]
fn readiness_from_fixture() {
    let v = fixture("readiness");
    assert_eq!(
        parse_readiness(&v, "2026-10-23"),
        Some(Readiness { day: "2026-10-23".into(), score: 25, level: "LOW".into() }),
        "the first (latest) entry of the day"
    );
    assert_eq!(parse_readiness(&v, "2026-10-24"), None);
    assert_eq!(parse_readiness(&json!([]), "2026-10-23"), None);
    assert_eq!(parse_readiness(&Value::Null, "2026-10-23"), None);
    assert_eq!(
        parse_readiness(&json!({ "score": 61.4, "level": "MODERATE" }), "2026-10-23").map(|r| (r.score, r.level)),
        Some((61, "MODERATE".to_string()))
    );
    assert_eq!(parse_readiness(&json!([{ "calendarDate": "2026-10-23", "level": "LOW" }]), "2026-10-23"), None, "no score");
    let r = serde_json::to_value(parse_readiness(&v, "2026-10-23").unwrap()).unwrap();
    assert_eq!(r, json!({ "day": "2026-10-23", "score": 25, "level": "LOW" }));
}

// ---------------------------------------------------------------------------
// FIT download

fn sample(t: u32) -> Sample {
    Sample { t_s: t, power_w: Some(200.0), cadence_rpm: Some(90.0), hr_bpm: Some(140), speed_kmh: Some(32.0), target_w: None, segment: None }
}

fn act(id: &str, sport: Sport, start: i64, secs: u32) -> Activity {
    let samples: Vec<Sample> = (0..secs.min(120)).map(sample).collect();
    let mut a = Activity::from_samples(
        NewActivity {
            id: id.into(),
            now_ms: 1,
            start_time_ms: start,
            name: id.into(),
            source: Source::App,
            sport,
            workout_name: None,
            duration_s: secs,
            ftp_w: Some(250.0),
            planned_tss: None,
            rpe: None,
            notes: None,
            bike_id: None,
            hr: None,
            workout_id: None,
            session_id: None,
        },
        &samples,
    )
    .unwrap();
    a.duration_s = secs;
    a
}

fn fit_bytes() -> Vec<u8> {
    let a = act("x", Sport::IndoorCycling, 1_792_661_279_000, 120);
    let samples: Vec<Sample> = (0..120).map(sample).collect();
    velo_core::fit::encode_activity(&a, &samples, a.start_time)
}

fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
    use std::io::Write;
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, bytes) in entries {
        z.start_file(*name, opts).unwrap();
        z.write_all(bytes).unwrap();
    }
    z.finish().unwrap().into_inner()
}

#[test]
fn fit_out_of_garmins_zip() {
    let fit = fit_bytes();
    let zipped = zip_of(&[("readme.txt", b"hello"), ("9100000001_ACTIVITY.FIT", &fit), ("other.fit", b"no")]);
    assert_eq!(fit_from_zip(&zipped).unwrap(), fit, "first .fit entry, any case, deflated");
    let decoded = velo_core::analytics::fit_import::decode(&fit_from_zip(&zipped).unwrap()).unwrap();
    assert_eq!(decoded.start_time_ms, 1_792_661_279_000);
    assert_eq!(fit_from_zip(&fit).unwrap(), fit, "a bare FIT passes through");
    assert!(fit_from_zip(&zip_of(&[("readme.txt", b"hello")])).unwrap_err().contains("no FIT"));
    assert!(fit_from_zip(b"<html>error</html>").is_err());
    assert!(fit_from_zip(b"PK\x03\x04broken").is_err());
    // an old upload's original is a TCX or GPX: that file is the problem, not the network
    let tcx = zip_of(&[("123.tcx", b"<TrainingCenterDatabase/>")]);
    assert!(matches!(fit_download(&tcx), Err(Error::NoFit(m)) if m.contains("no FIT")));
    assert_eq!(fit_download(&fit).unwrap(), fit);
}

#[test]
fn gear_list_keeps_the_bikes() {
    let v = json!([
        { "uuid": "a", "gearTypeName": "Bike", "displayName": " Roadster ", "customMakeModel": "X", "gearStatusName": "active" },
        { "uuid": "b", "gearTypeName": "Bike", "displayName": null, "customMakeModel": "Old one", "gearStatusName": "retired" },
        { "uuid": "c", "gearTypeName": "Shoes", "displayName": "Shoes" },
        { "gearTypeName": "Bike", "displayName": "no id" },
        { "uuid": "d", "gearTypeName": "Bike" },
    ]);
    let g = |u: &str, n: &str, retired| RemoteGear { uuid: u.into(), name: n.into(), retired };
    assert_eq!(parse_gear_list(&v).unwrap(), [g("a", "Roadster", false), g("b", "Old one", true), g("d", "Bike", false)]);
    assert_eq!(parse_gear_list(&json!([])).unwrap(), []);
    assert_eq!(parse_gear_activities(&json!([{ "activityId": 5 }, { "x": 1 }, { "activityId": 6 }])).unwrap(), [5, 6]);
    assert_eq!(parse_gear_activities(&json!([])).unwrap(), Vec::<i64>::new());
    // not what we expect: said, instead of "no rides"; never with the account's data
    for bad in [json!({ "secret": 1 }), json!(null), json!([{ "id": 1 }])] {
        let e = parse_gear_activities(&bad).unwrap_err().to_string();
        assert!(e.contains("unexpected answer"), "{e}");
    }
    assert!(parse_gear_list(&json!({ "gear": [] })).is_err());
}

// ---------------------------------------------------------------------------
// Pull planning

fn remote(id: i64, key: &str, start: i64, secs: u32) -> RemoteActivity {
    RemoteActivity { id, name: format!("G{id}"), type_key: key.into(), start_ms: start, duration_s: secs, distance_m: None, rpe: None, manual: false }
}

const T0: i64 = 1_792_661_279_000;
const MIN: i64 = 60_000;
const DAY: i64 = 86_400_000;

/// A local ride that already has a Garmin id.
fn linked(id: &str, sport: Sport, start: i64, garmin_id: i64) -> Activity {
    Activity { garmin_id: Some(garmin_id), ..act(id, sport, start, 3600) }
}

fn deleted(a: Activity) -> Activity {
    Activity { deleted: true, ..a }
}

fn rated(r: RemoteActivity, rpe: u8) -> RemoteActivity {
    RemoteActivity { rpe: Some(rpe), ..r }
}

#[test]
fn pull_imports_unknown_and_skips_manual() {
    let list = parse_activity_list(&fixture("activities"));
    let actions = plan_pull(&[], &list);
    let ids: Vec<i64> = actions
        .iter()
        .map(|a| match a {
            PullAction::Import(r) => r.id,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(ids, [9_100_000_001, 9_100_000_002, 9_100_000_003], "the manual run has no file");
}

#[test]
fn pull_known_garmin_ids_only_fill_rpe() {
    let locals = [
        linked("a", Sport::IndoorCycling, T0, 1),
        Activity { rpe: Some(5), ..linked("b", Sport::IndoorCycling, T0 + DAY, 2) },
        deleted(linked("gone", Sport::Cycling, T0 + 2 * DAY, 3)),
        linked("d", Sport::IndoorCycling, T0 + 5 * DAY, 4),
    ];
    let remotes = [
        rated(remote(1, "indoor_cycling", T0, 3600), 8),
        rated(remote(2, "indoor_cycling", T0 + DAY, 3600), 8),
        rated(remote(3, "road_biking", T0 + 2 * DAY, 3600), 8),
        remote(4, "indoor_cycling", T0 + 5 * DAY, 3600), // known without RPE on either side
    ];
    assert_eq!(
        plan_pull(&locals, &remotes),
        [PullAction::SetRpe { activity_id: "a".into(), rpe: 8 }],
        "local RPE wins; a deleted activity stays deleted (no re-import)"
    );
}

#[test]
fn pull_links_same_family_by_start_or_overlap() {
    let locals = [
        act("near", Sport::IndoorCycling, T0, 3600),                          // starts 90 s apart
        act("overlap", Sport::Cycling, T0 + DAY, 7200),                // 10 min apart, overlaps fully
        act("short", Sport::GravelCycling, T0 + 2 * DAY, 1200),        // 15 min apart, 50 % of the shorter
        act("run", Sport::Running, T0 + 3 * DAY, 1800),                // other family
        act("far", Sport::IndoorCycling, T0 + 4 * DAY, 1800),          // 20 min apart, no overlap
    ];
    let remotes = [
        rated(remote(10, "virtual_ride", T0 + 90_000, 3600), 6),
        remote(11, "road_biking", T0 + DAY + 10 * MIN, 3000),
        remote(12, "mountain_biking", T0 + 2 * DAY - 15 * MIN, 1800),
        remote(13, "indoor_cycling", T0 + 3 * DAY, 1800),
        remote(14, "indoor_cycling", T0 + 4 * DAY + 20 * MIN, 1800),
    ];
    assert_eq!(
        plan_pull(&locals, &remotes),
        [
            PullAction::Link { activity_id: "near".into(), garmin_id: 10 },
            PullAction::SetRpe { activity_id: "near".into(), rpe: 6 },
            PullAction::Link { activity_id: "overlap".into(), garmin_id: 11 },
            PullAction::Link { activity_id: "short".into(), garmin_id: 12 },
            PullAction::Import(remotes[3].clone()),
            PullAction::Import(remotes[4].clone()),
        ]
    );
}

#[test]
fn pull_links_one_local_to_the_closest_remote() {
    let locals = [
        act("a", Sport::IndoorCycling, T0, 3600),
        linked("linked", Sport::IndoorCycling, T0 + DAY, 99),
        deleted(act("tomb", Sport::IndoorCycling, T0 + 2 * DAY, 3600)),
    ];
    let remotes = [
        remote(1, "indoor_cycling", T0 + 100_000, 3600),
        remote(2, "indoor_cycling", T0 + 30_000, 3600), // closer: wins the link
        remote(3, "indoor_cycling", T0 + DAY, 3600), // the local one has another garminId
        remote(4, "indoor_cycling", T0 + 2 * DAY, 3600), // tombstones without garminId don't link
    ];
    assert_eq!(
        plan_pull(&locals, &remotes),
        [
            PullAction::Import(remotes[0].clone()),
            PullAction::Link { activity_id: "a".into(), garmin_id: 2 },
            PullAction::Import(remotes[2].clone()),
            PullAction::Import(remotes[3].clone()),
        ]
    );
}

// ---------------------------------------------------------------------------
// Workout bodies

fn steps(v: &Value) -> &Vec<Value> {
    v["workoutSegments"][0]["workoutSteps"].as_array().unwrap()
}

/// `targetValueOne`/`Two` of a step (or `secondaryTargetValue…`).
fn range(step: &Value, key: &str) -> [i64; 2] {
    ["One", "Two"].map(|n| step[format!("{key}{n}")].as_i64().unwrap())
}

fn workout(blocks: Vec<Block>) -> Workout {
    Workout { blocks, ..Default::default() }
}

#[test]
fn workout_body_shapes() {
    let w = Workout {
        name: "SST".into(),
        blocks: vec![
            Block::ramp(RampRole::Warmup, 600, 0.75, 0.45),
            Block::steady(300, 0.9),
            Block::steady(120, 0.5),
            Block::intervals(3, 480, 0.9, 120, 0.5),
            Block::intervals(1, 60, 1.2, 60, 0.4),
            Block::ramp(RampRole::Ramp, 60, 0.6, 0.8),
            Block::free_ride(300),
            Block::max_effort(15),
            Block::steady(0, 1.0), // empty: dropped
            Block::ramp(RampRole::Cooldown, 300, 0.6, 0.4),
        ],
        ..Default::default()
    };
    let v = workout_to_garmin(&w, 250.0, "Sweet spot", "BikeTo · Key · 80 TSS.", 0.025);
    assert_eq!(v["workoutName"], "Sweet spot");
    assert_eq!(v["description"], "BikeTo · Key · 80 TSS.");
    assert_eq!(v["sportType"], json!({ "sportTypeId": 2, "sportTypeKey": "cycling" }));
    assert_eq!(v["workoutSegments"][0]["segmentOrder"], 1);
    assert_eq!(v["estimatedDurationInSecs"], w.total_duration_s());
    let s = steps(&v);
    let summary: Vec<(i64, &str, Value, Value)> = s
        .iter()
        .map(|x| (x["stepOrder"].as_i64().unwrap(), x["stepType"]["stepTypeKey"].as_str().unwrap(), x["targetValueOne"].clone(), x["targetValueTwo"].clone()))
        .collect();
    assert_eq!(
        summary,
        [
            (1, "warmup", json!(113), json!(188)),
            (2, "interval", json!(219), json!(231)),
            (3, "recovery", json!(119), json!(131)),
            (4, "repeat", Value::Null, Value::Null),
            (7, "interval", json!(294), json!(306)), // repeat 1: plain steps
            (8, "recovery", json!(94), json!(106)),
            (9, "interval", json!(150), json!(200)),
            (10, "interval", Value::Null, Value::Null),
            (11, "interval", Value::Null, Value::Null),
            (12, "cooldown", json!(100), json!(150)),
        ]
    );
    assert_eq!(s[0]["endCondition"], json!({ "conditionTypeId": 2, "conditionTypeKey": "time" }));
    assert_eq!(s[0]["endConditionValue"], 600);
    assert_eq!(s[0]["targetType"], json!({ "workoutTargetTypeId": 2, "workoutTargetTypeKey": "power.zone" }));
    assert_eq!(s[0]["stepType"]["stepTypeId"], 1);
    assert_eq!(s[2]["stepType"]["stepTypeId"], 4);
    assert_eq!(s[9]["stepType"]["stepTypeId"], 2);
    // the repeat group
    let g = &s[3];
    assert_eq!(g["type"], "RepeatGroupDTO");
    assert_eq!(g["stepType"], json!({ "stepTypeId": 6, "stepTypeKey": "repeat" }));
    assert_eq!((g["numberOfIterations"].clone(), g["smartRepeat"].clone()), (json!(3), json!(false)));
    assert_eq!(g["endCondition"], json!({ "conditionTypeId": 7, "conditionTypeKey": "iterations" }));
    let kids = g["workoutSteps"].as_array().unwrap();
    assert_eq!(kids.iter().map(|k| k["stepOrder"].as_i64().unwrap()).collect::<Vec<_>>(), [5, 6]);
    assert_eq!((kids[0]["stepType"]["stepTypeKey"].as_str(), kids[1]["stepType"]["stepTypeKey"].as_str()), (Some("interval"), Some("recovery")));
    assert_eq!((kids[0]["endConditionValue"].clone(), kids[1]["targetValueOne"].clone()), (json!(480), json!(119)));
    assert_eq!(kids[0]["childStepId"], g["childStepId"]);
    // free ride and max effort: no target
    assert_eq!(s[7]["targetType"], json!({ "workoutTargetTypeId": 1, "workoutTargetTypeKey": "no.target" }));
    assert!(s[7].get("description").is_none());
    assert_eq!(s[8]["description"], "Max effort");
    assert_eq!(s[8]["endConditionValue"], 15);
}

#[test]
fn cadence_is_a_secondary_target_or_the_target_without_power() {
    use velo_core::workout::BlockKind;
    let b = |kind| Block { kind, cues: vec![] };
    let w = workout(vec![
        b(BlockKind::Steady { duration_s: 60, power: 0.7, cadence: Some(110) }),
        b(BlockKind::Intervals {
            repeat: 3, on_duration_s: 60, off_duration_s: 60, on_power: 0.9, off_power: 0.5,
            on_cadence: Some(60), off_cadence: None,
        }),
        b(BlockKind::FreeRide { duration_s: 120, cadence: Some(95) }),
        Block::steady(60, 0.6),
    ]);
    let v = workout_to_garmin(&w, 200.0, "Drills", "", 0.025);
    let s = steps(&v);
    let cad = json!({ "workoutTargetTypeId": 3, "workoutTargetTypeKey": "cadence" });
    assert_eq!(s[0]["targetType"]["workoutTargetTypeKey"], "power.zone");
    assert_eq!(s[0]["secondaryTargetType"], cad);
    assert_eq!(range(&s[0], "secondaryTargetValue"), [105, 115]);
    let kids = s[1]["workoutSteps"].as_array().unwrap();
    assert_eq!(range(&kids[0], "secondaryTargetValue"), [55, 65]);
    assert!(kids[1].get("secondaryTargetType").is_none());
    assert_eq!(s[2]["targetType"], cad);
    assert_eq!(range(&s[2], "targetValue"), [90, 100]);
    assert!(s[3].get("secondaryTargetType").is_none());
}

#[test]
fn ranges_follow_the_half_range() {
    let w = workout(vec![Block::steady(600, 0.9), Block::intervals(3, 60, 1.2, 60, 0.5)]);
    let indoor = workout_to_garmin(&w, 250.0, "x", "", 0.025);
    let outdoor = workout_to_garmin(&w, 250.0, "x", "", HALF_RANGE);
    assert_eq!(range(&steps(&indoor)[0], "targetValue"), [219, 231], "±2.5 % FTP");
    assert_eq!(range(&steps(&outdoor)[0], "targetValue"), [213, 238], "±5 % FTP");
    assert_eq!(range(&steps(&outdoor)[1]["workoutSteps"][0], "targetValue"), [288, 313], "in a repeat too");
    assert_ne!(content_hash(&indoor), content_hash(&outdoor), "the range is part of the body");
}

#[test]
fn watts_never_go_negative() {
    let v = workout_to_garmin(&workout(vec![Block::steady(60, 0.0)]), 200.0, "x", "", 0.025);
    assert_eq!(range(&steps(&v)[0], "targetValue"), [0, 5]);
}

#[test]
fn too_many_steps_or_none_become_one_open_step() {
    let garmin = |blocks| workout_to_garmin(&workout(blocks), 250.0, "Long", "d", 0.025);
    let many = (0..101).map(|i| Block::steady(30, 0.5 + f64::from(i % 3) / 10.0)).collect();
    assert_eq!(garmin(many), open_workout(3030, "Long", "d"));
    assert_eq!(steps(&garmin(vec![Block::steady(30, 0.6); 100])).len(), 100, "100 is fine");
    // 34 repeat groups of 2 = 102 steps counted
    assert_eq!(steps(&garmin(vec![Block::intervals(2, 30, 1.0, 30, 0.5); 34])).len(), 1);
    assert_eq!(garmin(vec![]), open_workout(0, "Long", "d"));
}

#[test]
fn open_workout_shape() {
    let v = open_workout(5400, "Outdoor endurance", "BikeTo · Long · 90 TSS.");
    let s = steps(&v);
    assert_eq!(s.len(), 1);
    assert_eq!(s[0]["stepOrder"], 1);
    assert_eq!(s[0]["endConditionValue"], 5400);
    assert_eq!(s[0]["targetType"]["workoutTargetTypeKey"], "no.target");
    let lap = open_workout(0, "x", "");
    assert_eq!(steps(&lap)[0]["endCondition"]["conditionTypeKey"], "lap.button");
    assert!(steps(&lap)[0].get("endConditionValue").is_none());
}

#[test]
fn content_hash_is_stable() {
    let hash = |text: &str| content_hash(&serde_json::from_str(text).unwrap());
    let a = hash(r#"{ "b": 1, "a": [1, { "y": "z", "x": 2.5 }] }"#);
    assert_eq!(a, hash(r#"{ "a": [1, { "x": 2.5, "y": "z" }], "b": 1 }"#), "key order doesn't matter");
    assert_ne!(a, hash(r#"{ "b": 2, "a": [1, { "y": "z", "x": 2.5 }] }"#));
    assert_eq!(hash("{}"), "bf21a9e8fbc5a3846fb05b4fa0859e0917b2202f", "SHA-1 of {{}}");
    let w = workout(vec![Block::steady(600, 0.9)]);
    let at_ftp = |ftp| content_hash(&workout_to_garmin(&w, ftp, "x", "", 0.025));
    assert_ne!(at_ftp(250.0), at_ftp(260.0), "an FTP change changes the body");
}

// ---------------------------------------------------------------------------
// Calendar

fn desired(id: &str, date: &str, hash: &str) -> Desired {
    Desired { session_id: id.into(), date: date.into(), body: json!({ "workoutName": id }), hash: hash.into() }
}

fn link(id: &str, date: &str, hash: &str) -> Link {
    Link { session_id: id.into(), workout_id: 7, schedule_id: Some(8), date: date.into(), hash: hash.into() }
}

#[test]
fn reconcile_cases_and_order() {
    let today = "2026-11-23";
    let d = [
        desired("new", "2026-11-25", "h"),
        desired("same", "2026-11-24", "h"),
        desired("changed", "2026-11-24", "h2"),
        desired("moved", "2026-11-26", "h"),
        desired("past-again", "2026-11-27", "h"),
        desired("unscheduled", "2026-11-24", "h"),
    ];
    let unscheduled = Link { schedule_id: None, ..link("unscheduled", "2026-11-24", "h") };
    let l = [
        link("same", "2026-11-24", "h"),
        link("changed", "2026-11-23", "h"),
        link("moved", "2026-11-24", "h"),
        link("past-again", "2026-11-20", "h"),
        link("past", "2026-11-22", "h"),
        link("dropped-today", "2026-11-23", "h"),
        link("dropped-later", "2026-12-01", "h"),
        unscheduled.clone(),
    ];
    let ops = reconcile(&d, &l, today);
    assert_eq!(
        ops,
        [
            CalendarOp::Remove { link: l[5].clone() },
            CalendarOp::Remove { link: l[6].clone() },
            CalendarOp::Update { link: l[1].clone(), desired: d[2].clone() },
            CalendarOp::Reschedule { link: l[2].clone(), date: "2026-11-26".into() },
            CalendarOp::Reschedule { link: l[3].clone(), date: "2026-11-27".into() },
            CalendarOp::Reschedule { link: unscheduled, date: "2026-11-24".into() },
            CalendarOp::Create { desired: d[0].clone() },
        ]
    );
    assert!(reconcile(&[], &[], today).is_empty());
    let v = serde_json::to_value(&l[0]).unwrap();
    assert_eq!(v, json!({ "sessionId": "same", "workoutId": 7, "scheduleId": 8, "date": "2026-11-24", "hash": "h" }));
}

// ---------------------------------------------------------------------------
// Source

#[test]
fn removals_already_gone_are_done() {
    let http = |status| Err(Error::Http { status, message: String::new() });
    assert_eq!(gone_is_ok(http(404)), Ok(()));
    assert!(gone_is_ok(http(500)).is_err());
    assert!(gone_is_ok(Err(Error::Net("x".into()))).is_err());
}

// ---------------------------------------------------------------------------
// Thresholds (D-51). The endpoint shapes are community knowledge, not yet verified on a
// real account: these are assumed shapes, parsed defensively.

#[test]
fn ftp_answers() {
    assert_eq!(parse_ftp(&json!({"sport": "CYCLING", "functionalThresholdPower": 290, "calendarDate": "2026-11-02T00:00:00.0"})), (Some(290.0), Some("2026-11-02".into())));
    assert_eq!(parse_ftp(&json!({"functionalThresholdPower": 250})), (Some(250.0), None));
    let list = json!([
        {"functionalThresholdPower": 250, "calendarDate": "2026-01-05"},
        {"functionalThresholdPower": 290, "calendarDate": "2026-10-05"},
        {"functionalThresholdPower": null, "calendarDate": "2026-11-05"}
    ]);
    assert_eq!(parse_ftp(&list), (Some(290.0), Some("2026-10-05".into())), "newest with a value");
    for none in [json!(null), json!({}), json!({"functionalThresholdPower": null}), json!({"functionalThresholdPower": 0}), json!([]), json!("x")] {
        assert_eq!(parse_ftp(&none), (None, None), "{none}");
    }
}

#[test]
fn lthr_answers() {
    assert_eq!(parse_lthr(&json!({"userData": {"lactateThresholdHeartRate": 171, "other": 1}})), Some(171));
    assert_eq!(parse_lthr(&json!({"userData": {"lactateThresholdHeartRate": 171.4}})), Some(171));
    for none in [json!(null), json!({}), json!({"userData": {}}), json!({"userData": {"lactateThresholdHeartRate": null}}), json!({"userData": {"lactateThresholdHeartRate": 0}})] {
        assert_eq!(parse_lthr(&none), None, "{none}");
    }
}

#[test]
fn max_hr_answers() {
    let both = json!([
        {"sport": "DEFAULT", "maxHeartRateUsed": 200, "zone1Floor": 100},
        {"sport": "CYCLING", "maxHeartRateUsed": 193}
    ]);
    assert_eq!(parse_max_hr(&both), Some(193), "the cycling entry wins");
    assert_eq!(parse_max_hr(&json!([{"sport": "DEFAULT", "maxHeartRateUsed": 200}])), Some(200));
    assert_eq!(parse_max_hr(&json!([{"sport": "CYCLING", "maxHeartRateUsed": 0}, {"sport": "DEFAULT", "maxHeartRateUsed": 200}])), Some(200), "zero = no value");
    for none in [json!(null), json!({}), json!([]), json!([{"sport": "RUNNING", "maxHeartRateUsed": 190}]), json!([{"sport": "CYCLING", "maxHeartRateUsed": null}])] {
        assert_eq!(parse_max_hr(&none), None, "{none}");
    }
}

// ---- strength workouts ----

#[test]
fn a_weight_goes_along_and_into_the_note() {
    use velo_core::strength::Work;
    let e = velo_core::strength::PlannedExercise { load_g: Some(12_500), ..exercise("SQUAT/GOBLET_SQUAT", 3, Work::Reps(8), false, 90) };
    let v = strength_to_garmin(&[e], 600, "Legs", "");
    let step = &v["workoutSegments"][0]["workoutSteps"][0]["workoutSteps"][0];
    assert_eq!(step["weightValue"], 12.5);
    assert_eq!(step["weightUnit"]["unitKey"], "kilogram");
    assert_eq!(step["description"], "12.5 kg. Slowly.");
}

fn exercise(name: &str, sets: u8, work: velo_core::strength::Work, per_side: bool, rest_s: u16) -> velo_core::strength::PlannedExercise {
    velo_core::strength::PlannedExercise { exercise: name.into(), label: "x".into(), cue: "Slowly.".into(), sets, work, per_side, rest_s, load_g: None }
}

/// Every step in order, repeat groups and their children.
fn flat(v: &[Value]) -> Vec<Value> {
    v.iter()
        .flat_map(|s| {
            let kids = s["workoutSteps"].as_array().map(|k| flat(k)).unwrap_or_default();
            std::iter::once(s.clone()).chain(kids)
        })
        .collect()
}

#[test]
fn strength_reps_become_a_repeat_group() {
    use velo_core::strength::Work;
    let v = strength_to_garmin(&[exercise("SQUAT/AIR_SQUAT", 3, Work::Reps(10), false, 75)], 600, "Legs", "d");
    let s = steps(&v);
    assert_eq!(s.len(), 1);
    assert_eq!((s[0]["type"].as_str(), s[0]["numberOfIterations"].as_i64()), (Some("RepeatGroupDTO"), Some(3)));
    let kids = s[0]["workoutSteps"].as_array().unwrap();
    assert_eq!(kids.len(), 2);
    assert_eq!((kids[0]["category"].as_str(), kids[0]["exerciseName"].as_str()), (Some("SQUAT"), Some("AIR_SQUAT")));
    assert_eq!(kids[0]["endCondition"], json!({ "conditionTypeId": 10, "conditionTypeKey": "reps" }));
    assert_eq!((kids[0]["endConditionValue"].as_i64(), kids[0]["description"].as_str()), (Some(10), Some("Slowly.")));
    assert_eq!(kids[1]["stepType"], json!({ "stepTypeId": 5, "stepTypeKey": "rest" }));
    assert_eq!(kids[1]["endCondition"], json!({ "conditionTypeId": 2, "conditionTypeKey": "time" }));
    assert_eq!(kids[1]["endConditionValue"], 75);
    assert_eq!(kids[0]["childStepId"], s[0]["childStepId"]);
}

#[test]
fn strength_per_side_doubles_reps_and_splits_holds() {
    use velo_core::strength::Work;
    let v = strength_to_garmin(
        &[exercise("LUNGE/LUNGE", 1, Work::Reps(8), true, 75), exercise("PLANK/SIDE_PLANK", 1, Work::Seconds(20), true, 45)],
        600,
        "x",
        "",
    );
    let s = steps(&v);
    assert_eq!(s.len(), 5, "one set: plain steps");
    assert_eq!((s[0]["endConditionValue"].as_i64(), s[0]["description"].as_str()), (Some(16), Some("8 per side. Slowly.")));
    let holds: Vec<_> = s[2..4].iter().map(|k| (k["endConditionValue"].as_i64().unwrap(), k["description"].as_str().unwrap())).collect();
    assert_eq!(holds, [(20, "Left side. Slowly."), (20, "Right side. Slowly.")]);
    assert_eq!(s[4]["stepType"]["stepTypeKey"], "rest");
}

#[test]
fn strength_body_sport_and_step_order() {
    use velo_core::strength::{StrengthSession, build};
    let v = strength_to_garmin(&build(StrengthSession::CoreB, 0, 3, &Default::default(), &|_| 0), 1500, "Core B", "d");
    let sport = json!({ "sportTypeId": 5, "sportTypeKey": "strength_training" });
    assert_eq!((&v["sportType"], &v["workoutSegments"][0]["sportType"]), (&sport, &sport));
    assert_eq!((v["workoutName"].as_str(), v["estimatedDurationInSecs"].as_i64()), (Some("Core B"), Some(1500)));
    let order: Vec<i64> = flat(steps(&v)).iter().map(|s| s["stepOrder"].as_i64().unwrap()).collect();
    assert_eq!(order, (1..=order.len() as i64).collect::<Vec<_>>());
}

#[test]
fn every_session_fits_garmins_step_limit() {
    use velo_core::strength::{StrengthSession::*, build};
    for kind in [Legs, ShortLegs, CoreA, CoreB] {
        for level in [0, u16::MAX] {
            let v = strength_to_garmin(&build(kind, 0, 3, &Default::default(), &|_| level), 0, "x", "");
            assert!(flat(steps(&v)).len() <= MAX_STEPS);
        }
    }
}
