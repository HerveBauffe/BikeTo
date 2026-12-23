use super::*;
use crate::testutil::{self, TempDir};
use velo_core::activity::Source;
use velo_core::analytics::Day;
use velo_core::wear::{RideType, Status, Unit};

const H: i64 = 3_600_000;
const NOW: i64 = 1_800_000_000_000;

fn db() -> Connection {
    storage::open_in_memory().unwrap()
}

fn ms(s: &str) -> i64 {
    Day::parse(s).unwrap().start_ms(0)
}

fn ride(id: &str, day: &str, km: f64, sport: Sport, bike: Option<&str>) -> Activity {
    let mut a = testutil::activity(id, sport, Source::FitImport, ms(day) + 12 * H);
    a.name = crate::analytics::sport_label(sport).into();
    a.bike_id = bike.map(str::to_string);
    a.distance_m = Some(km * 1000.0);
    a.moving_s = 3600;
    a
}

fn bike_input(name: &str, defaults: &[(RideType, &str)]) -> BikeInput {
    BikeInput {
        id: None,
        name: name.into(),
        kind: BikeKind::Road,
        notes: Some("  ".into()),
        start_km: 0.0,
        start_hours: 0.0,
        defaults: defaults.iter().map(|(rt, d)| DefaultFrom { ride_type: *rt, from: Day::parse(d).unwrap() }).collect(),
        retired_at: None,
    }
}

fn comp_input(name: &str, parent: Option<Parent>, at: Option<i64>) -> ComponentInput {
    ComponentInput {
        id: None,
        name: name.into(),
        kind: ComponentKind::Chain,
        notes: None,
        start_km: 0.0,
        start_hours: 0.0,
        parent,
        at,
    }
}

fn task_input(target: Parent, name: &str, unit: Unit, value: f64, since: Option<i64>) -> TaskInput {
    TaskInput { id: None, target, name: name.into(), interval: Interval { unit, value }, since }
}

fn act(c: &Connection, id: &str) -> Activity {
    storage::get::<Activity>(c, id).unwrap().unwrap()
}

#[test]
fn bike_save_update_and_validation() {
    let c = db();
    let b = save_bike(&c, bike_input(" Road bike ", &[(RideType::Road, "2026-01-01")]), NOW).unwrap();
    assert_eq!((b.name.as_str(), b.notes.clone(), b.created_at), ("Road bike", None, NOW));
    let renamed = BikeInput { id: Some(b.id.clone()), ..bike_input("Renamed", &[]) };
    let b2 = save_bike(&c, renamed, NOW).unwrap();
    storage::put(&c, &Bike { garmin_gear: vec!["u".into()], ..b2.clone() }).unwrap();
    let again = BikeInput { id: Some(b2.id.clone()), ..bike_input("Road", &[]) };
    assert_eq!(save_bike(&c, again, NOW).unwrap().garmin_gear, ["u"], "editing a bike keeps its Garmin gear");
    assert_eq!((b2.id.as_str(), b2.created_at, b2.updated_at), (b.id.as_str(), NOW, NOW + 1));
    assert!(save_bike(&c, bike_input("", &[]), NOW).is_err());
    assert!(save_bike(&c, bike_input("x", &[(RideType::Road, "2026-01-01"), (RideType::Road, "2026-02-01")]), NOW).is_err());
    let missing = BikeInput { id: Some("nope".into()), ..bike_input("x", &[]) };
    assert_eq!(save_bike(&c, missing, NOW).unwrap_err(), "Bike not found");
    let json = serde_json::to_value(storage::get::<Bike>(&c, &b.id).unwrap().unwrap()).unwrap();
    assert_eq!(json["kind"], "road");
    assert_eq!(storage::record_counts(&c).unwrap(), vec![("bike".to_string(), 1)]);
}

#[test]
fn backfill_preview_and_apply() {
    let mut c = db();
    let old = save_bike(&c, bike_input("Old", &[(RideType::Road, "2025-01-01")]), NOW).unwrap();
    for a in [
        ride("r1", "2026-03-02", 10.0, Sport::Cycling, None),
        ride("r2", "2026-03-03", 10.0, Sport::Cycling, Some(&old.id)),
        ride("r3", "2026-02-01", 10.0, Sport::Cycling, None),
        ride("run", "2026-03-04", 10.0, Sport::Running, None),
    ] {
        storage::put(&c, &a).unwrap();
    }
    let new = save_bike(&c, bike_input("New", &[(RideType::Road, "2026-03-01")]), NOW + 10).unwrap();
    let p = backfill_preview(&c, &new.id, 0).unwrap();
    assert_eq!(p, BackfillPreview { unassigned: 1, other_bike: 1 });
    assert_eq!(serde_json::to_value(p).unwrap()["otherBike"], 1);
    assert_eq!(backfill(&mut c, &new.id, false, NOW + 20, 0).unwrap(), 1);
    assert_eq!(act(&c, "r1").bike_id.as_deref(), Some(new.id.as_str()));
    assert_eq!(act(&c, "r2").bike_id.as_deref(), Some(old.id.as_str()));
    assert_eq!(backfill(&mut c, &new.id, true, NOW + 30, 0).unwrap(), 1);
    assert_eq!(act(&c, "r2").bike_id.as_deref(), Some(new.id.as_str()));
    assert_eq!(act(&c, "r2").updated_at, NOW + 30);
    assert_eq!(act(&c, "r3").bike_id, None, "before the from date");
    assert_eq!(backfill_preview(&c, &new.id, 0).unwrap(), BackfillPreview::default());
    // old bike: r3 is its own, unassigned
    assert_eq!(backfill_preview(&c, &old.id, 0).unwrap().unassigned, 1);
}

#[test]
fn components_install_replace_delete() {
    let mut c = db();
    let b = save_bike(&c, bike_input("Bike", &[]), NOW).unwrap();
    let on_bike = Some(Parent::Bike(b.id.clone()));
    let wheel = save_component(&c, comp_input("Wheel", on_bike.clone(), Some(NOW - 100 * H)), NOW).unwrap();
    assert_eq!(wheel.installs.len(), 1);
    let tyre = save_component(&c, comp_input("Tyre", Some(Parent::Component(wheel.id.clone())), Some(NOW - 50 * H)), NOW).unwrap();
    let tube = save_component(&c, comp_input("Tube", Some(Parent::Component(tyre.id.clone())), None), NOW).unwrap();
    assert_eq!(tube.installs[0].from, NOW);
    // a 4th level is refused
    let err = save_component(&c, comp_input("Valve", Some(Parent::Component(tube.id.clone())), None), NOW).unwrap_err();
    assert!(err.contains("3 levels"), "{err}");
    // the wheel can't go inside its own tyre
    let err = install_component(&c, &wheel.id, Some(Parent::Component(tyre.id.clone())), NOW + H, NOW).unwrap_err();
    assert!(err.contains("itself"), "{err}");
    // an existing component keeps its installs when edited (parent/at ignored)
    let edit = ComponentInput { id: Some(wheel.id.clone()), kind: ComponentKind::Wheel, ..comp_input("Front wheel", None, None) };
    let w2 = save_component(&c, edit, NOW + 1).unwrap();
    assert_eq!((w2.name.as_str(), w2.installs.len(), w2.created_at), ("Front wheel", 1, NOW));
    // overlapping history is refused
    let bad = vec![
        Install { parent: Parent::Bike(b.id.clone()), from: 0, to: Some(100) },
        Install { parent: Parent::Bike(b.id.clone()), from: 50, to: None },
    ];
    assert!(set_installs(&c, &wheel.id, bad, NOW).unwrap_err().contains("overlap"));
    // a task on the tyre, then replace the tyre: tube moves, task copied
    let t = save_task(&c, task_input(Parent::Component(tyre.id.clone()), "Check", Unit::Km, 500.0, None), NOW).unwrap();
    assert_eq!(t.since, NOW);
    let new = replace_component(&mut c, &tyre.id, "New tyre", NOW + 2 * H, true, NOW + 2 * H).unwrap();
    assert_eq!(new.installs[0].parent, Parent::Component(wheel.id.clone()));
    let old = get_component(&c, &tyre.id).unwrap();
    assert_eq!(old.retired_at, Some(NOW + 2 * H));
    let tube = get_component(&c, &tube.id).unwrap();
    assert_eq!(tube.current().unwrap().parent, Parent::Component(new.id.clone()));
    let tasks = storage::list::<Task>(&c).unwrap();
    assert_eq!(tasks.len(), 2);
    assert!(tasks.iter().any(|t| t.target == Parent::Component(new.id.clone()) && t.since == NOW + 2 * H));

    let o = overview(&c, NOW + 3 * H, 0).unwrap();
    let path = |id: &str| o.components.iter().find(|x| x.component.id == id).unwrap().path.clone();
    assert_eq!(path(&tube.id), "Bike › Front wheel › New tyre");
    let old_task = o.tasks.iter().find(|x| x.task.id == t.id).unwrap();
    assert_eq!(old_task.status, Status::Inactive);

    // deleting the wheel: its tyre goes spare, the wheel's tasks go
    delete_component(&mut c, &wheel.id, NOW + 4 * H).unwrap();
    assert!(get_component(&c, &wheel.id).is_err());
    let n = get_component(&c, &new.id).unwrap();
    assert!(n.current().is_none());
    assert_eq!(n.installs.last().unwrap().to, Some(NOW + 4 * H));

    // retire
    let chain = save_component(&c, comp_input("Chain", on_bike, Some(NOW)), NOW).unwrap();
    let r = retire_component(&c, &chain.id, NOW + H, NOW + H).unwrap();
    assert_eq!((r.retired_at, r.current()), (Some(NOW + H), None));
    assert!(install_component(&c, &chain.id, Some(Parent::Bike(b.id.clone())), NOW + 2 * H, NOW).is_err());
}

#[test]
fn bike_delete_cascades() {
    let mut c = db();
    let b = save_bike(&c, bike_input("Bike", &[(RideType::Road, "2026-01-01")]), NOW).unwrap();
    let wheel = save_component(&c, comp_input("Wheel", Some(Parent::Bike(b.id.clone())), Some(NOW - H)), NOW).unwrap();
    let tyre = save_component(&c, comp_input("Tyre", Some(Parent::Component(wheel.id.clone())), Some(NOW - H)), NOW).unwrap();
    let input = |target| task_input(target, "Wash", Unit::Days, 30.0, Some(NOW));
    save_task(&c, input(Parent::Bike(b.id.clone())), NOW).unwrap();
    let wt = save_task(&c, input(Parent::Component(wheel.id.clone())), NOW).unwrap();
    storage::put(&c, &ride("r", "2026-03-02", 10.0, Sport::Cycling, Some(&b.id))).unwrap();
    delete_bike(&mut c, &b.id, NOW + H).unwrap();
    assert_eq!(act(&c, "r").bike_id, None);
    assert!(get_component(&c, &wheel.id).unwrap().current().is_none());
    assert!(get_component(&c, &tyre.id).unwrap().current().is_some(), "nested stays in the wheel");
    let tasks = storage::list::<Task>(&c).unwrap();
    assert_eq!(tasks.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), [wt.id.as_str()]);
    assert!(save_task(&c, input(Parent::Bike(b.id.clone())), NOW).is_err(), "deleted target");
}

#[test]
fn tasks_done_and_log() {
    let c = db();
    let b = save_bike(&c, bike_input("Bike", &[]), NOW).unwrap();
    let mut input = task_input(Parent::Bike(b.id.clone()), "Lube", Unit::Km, 0.0, Some(5));
    assert!(save_task(&c, input.clone(), NOW).is_err(), "value > 0");
    input.interval.value = 200.0;
    let t = save_task(&c, input.clone(), NOW).unwrap();
    let t = task_done(&c, &t.id, 300, Some("  ".into()), NOW).unwrap();
    let t = task_done(&c, &t.id, 200, Some("waxed".into()), NOW).unwrap();
    assert_eq!(t.log.iter().map(|l| l.at).collect::<Vec<_>>(), [200, 300]);
    assert_eq!((t.log[0].note.as_deref(), t.log[1].note.as_deref()), (Some("waxed"), None));
    assert_eq!(t.last_done(), 300);
    // edit keeps the log and `since` when not given
    input.id = Some(t.id.clone());
    input.since = None;
    input.name = "Lube chain".into();
    let t2 = save_task(&c, input, NOW).unwrap();
    assert_eq!((t2.log.len(), t2.since, t2.created_at), (2, 5, NOW));
    let t3 = task_log_delete(&c, &t.id, &t.log[1].id, NOW).unwrap();
    assert_eq!(t3.log.len(), 1);
    assert!(task_log_delete(&c, &t.id, "nope", NOW).is_err());
    delete_task(&c, &t.id, NOW).unwrap();
    assert!(storage::list::<Task>(&c).unwrap().is_empty());
}

#[test]
fn bulk_set_bike_and_sport() {
    let mut c = db();
    let b = save_bike(&c, bike_input("Bike", &[]), NOW).unwrap();
    for a in [
        ride("r1", "2026-03-02", 10.0, Sport::Cycling, None),
        ride("r2", "2026-03-03", 10.0, Sport::IndoorCycling, None),
        ride("run", "2026-03-04", 10.0, Sport::Running, None),
    ] {
        storage::put(&c, &a).unwrap();
    }
    let ids: Vec<String> = ["r1", "r2", "run", "missing"].map(String::from).to_vec();
    assert_eq!(set_bike(&mut c, &ids, Some(b.id.clone()), NOW).unwrap(), 2);
    assert_eq!(act(&c, "run").bike_id, None);
    assert_eq!(set_bike(&mut c, &ids, Some(b.id.clone()), NOW).unwrap(), 0, "unchanged");
    assert!(set_bike(&mut c, &ids, Some("nope".into()), NOW).is_err());
    assert_eq!(set_sport(&mut c, &ids, Sport::GravelCycling, NOW).unwrap(), 2);
    assert_eq!((act(&c, "r1").sport, act(&c, "r1").name.as_str()), (Sport::GravelCycling, "Gravel ride"));
    assert_eq!(act(&c, "run").sport, Sport::Running);
    assert!(set_sport(&mut c, &ids, Sport::Running, NOW).is_err());
    assert_eq!(set_bike(&mut c, &ids, None, NOW).unwrap(), 2);
}

#[test]
fn ride_alerts_and_auto_assign() {
    let c = db();
    let b = save_bike(&c, bike_input("Bike", &[(RideType::Indoor, "2026-01-01")]), NOW).unwrap();
    save_task(&c, task_input(Parent::Bike(b.id.clone()), "Lube", Unit::Km, 30.0, Some(ms("2026-01-01"))), NOW).unwrap();
    let mut a1 = ride("a1", "2026-03-02", 20.0, Sport::IndoorCycling, None);
    auto_assign(&c, &mut a1, 0).unwrap();
    assert_eq!(a1.bike_id.as_deref(), Some(b.id.as_str()));
    storage::put(&c, &a1).unwrap();
    assert!(ride_alerts(&c, &a1, NOW, 0).unwrap().is_empty());
    let mut a2 = ride("a2", "2026-03-03", 15.0, Sport::IndoorCycling, None);
    auto_assign(&c, &mut a2, 0).unwrap();
    storage::put(&c, &a2).unwrap();
    let alerts = ride_alerts(&c, &a2, NOW, 0).unwrap();
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0].status, Status::Overdue);
    let mut run = ride("run", "2026-03-03", 15.0, Sport::Running, None);
    auto_assign(&c, &mut run, 0).unwrap();
    assert_eq!(run.bike_id, None);
    let mut road = ride("road", "2026-03-03", 15.0, Sport::Cycling, None);
    auto_assign(&c, &mut road, 0).unwrap();
    assert_eq!(road.bike_id, None, "no road default");
}

#[test]
fn recorder_assigns_the_default_bike() {
    let dir = TempDir::new();
    let mut c = db();
    let b = save_bike(&c, bike_input("Trainer bike", &[(RideType::Indoor, "2020-01-01")]), 1).unwrap();
    let a = crate::recorder::finalize(&mut c, &dir, &testutil::meta("r"), &testutil::samples(120), 9).unwrap().unwrap();
    assert_eq!(a.bike_id.as_deref(), Some(b.id.as_str()));
    assert_eq!(act(&c, &a.id).bike_id.as_deref(), Some(b.id.as_str()));
    let r = crate::recorder::Recorded::saved(&c, a, 9);
    assert!(r.alerts.is_empty());
    assert_eq!(serde_json::to_value(&r).unwrap()["alerts"], serde_json::json!([]));
}

#[test]
fn utc_offset_file_is_read_back_and_sanity_checked() {
    let dir = TempDir::new();
    let f = dir.join("tz_offset");
    assert_eq!(read_tz(&f), None, "no file yet");
    for (content, tz) in [("120\n", Some(120)), ("-300", Some(-300)), ("99999", None), ("abc", None)] {
        std::fs::write(&f, content).unwrap();
        assert_eq!(read_tz(&f), tz, "{content:?}");
    }
}
