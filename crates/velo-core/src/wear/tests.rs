use super::*;
use crate::analytics::testutil::{act, d};

const H: i64 = 3_600_000;
const DAY: i64 = 24 * H;

fn ms(s: &str) -> i64 {
    d(s).start_ms(0)
}

fn bike(id: &str, created: i64, defaults: &[(RideType, &str)]) -> Bike {
    Bike {
        id: id.into(),
        updated_at: created,
        deleted: false,
        created_at: created,
        name: format!("Bike {id}"),
        kind: BikeKind::Road,
        notes: None,
        start_km: 0.0,
        start_hours: 0.0,
        defaults: defaults.iter().map(|(rt, f)| DefaultFrom { ride_type: *rt, from: d(f) }).collect(),
        retired_at: None,
        garmin_gear: vec![],
    }
}

fn comp(id: &str, installs: Vec<Install>) -> Component {
    Component {
        id: id.into(),
        updated_at: 1,
        deleted: false,
        created_at: 1,
        name: id.into(),
        kind: ComponentKind::Other,
        notes: None,
        start_km: 0.0,
        start_hours: 0.0,
        installs,
        retired_at: None,
    }
}

fn on_bike(b: &str, from: i64, to: Option<i64>) -> Install {
    Install { parent: Parent::Bike(b.into()), from, to }
}

fn in_comp(c: &str, from: i64, to: Option<i64>) -> Install {
    Install { parent: Parent::Component(c.into()), from, to }
}

/// A ride on `day` (noon UTC), `km` long, 1 h, on `bike`.
fn ride(id: &str, day: &str, km: f64, bike: Option<&str>, sport: Sport) -> Activity {
    let mut a = act(id, d(day), None, 3600);
    a.distance_m = Some(km * 1000.0);
    a.bike_id = bike.map(str::to_string);
    a.sport = sport;
    a
}

fn task(id: &str, target: Parent, unit: Unit, value: f64, since: i64) -> Task {
    Task {
        id: id.into(),
        updated_at: 1,
        deleted: false,
        created_at: 1,
        target,
        name: id.into(),
        interval: Interval { unit, value },
        since,
        log: Vec::new(),
    }
}

fn ov(bikes: &[Bike], comps: &[Component], tasks: &[Task], acts: &[Activity], now: i64) -> GearOverview {
    overview(&GearInput { bikes, components: comps, tasks, activities: acts, now_ms: now, tz_offset_min: 0 })
}

#[test]
fn sport_ride_types_and_serde() {
    for rt in RideType::ALL {
        assert_eq!(RideType::of(rt.sport()), Some(rt));
    }
    assert_eq!(RideType::of(Sport::Running), None);
    assert!(Sport::GravelCycling.is_cycling() && Sport::MountainBiking.is_outdoor_cycling());
    assert!(!Sport::IndoorCycling.is_outdoor_cycling() && !Sport::Walking.is_cycling());
    assert_eq!(serde_json::to_string(&Sport::GravelCycling).unwrap(), "\"gravelCycling\"");
    assert_eq!(serde_json::to_string(&Sport::MountainBiking).unwrap(), "\"mountainBiking\"");
    assert_eq!(serde_json::to_string(&RideType::Mtb).unwrap(), "\"mtb\"");
    assert_eq!(serde_json::to_string(&Unit::DaysUsed).unwrap(), "\"daysUsed\"");
    assert_eq!(serde_json::to_string(&ComponentKind::BrakePads).unwrap(), "\"brakePads\"");
    let p: Parent = serde_json::from_str(r#"{"component":"c1"}"#).unwrap();
    assert_eq!(p, Parent::Component("c1".into()));
    assert_eq!(serde_json::to_string(&Parent::Bike("b".into())).unwrap(), r#"{"bike":"b"}"#);
    let b = bike("b", 1, &[(RideType::Road, "2026-03-01")]);
    let json = serde_json::to_value(&b).unwrap();
    assert_eq!(json["defaults"][0]["rideType"], "road");
    assert_eq!(json["defaults"][0]["from"], "2026-03-01");
    assert_eq!(serde_json::from_value::<Bike>(json).unwrap(), b);
}

#[test]
fn names_and_bike_validation() {
    assert_eq!(clean_name("  Chain ").unwrap(), "Chain");
    assert!(clean_name("   ").is_err());
    assert!(clean_name(&"x".repeat(61)).is_err());
    assert!(clean_name(&"é".repeat(60)).is_ok());
    assert_eq!(clean_notes(Some("  ")), None);
    let mut b = bike("b", 1, &[(RideType::Road, "2026-01-01"), (RideType::Road, "2026-02-01")]);
    assert!(validate_bike(&b).is_err());
    b.defaults.pop();
    assert!(validate_bike(&b).is_ok());
    b.start_km = -1.0;
    assert!(validate_bike(&b).is_err());
}

#[test]
fn installs_validation() {
    let ok = [on_bike("b", 0, Some(10)), in_comp("w", 10, Some(20)), on_bike("b", 30, None)];
    assert!(validate_installs(&ok).is_ok());
    assert!(validate_installs(&[on_bike("b", 0, Some(10)), on_bike("b", 5, Some(20))]).is_err(), "overlap");
    assert!(validate_installs(&[on_bike("b", 0, None), on_bike("b", 5, Some(20))]).is_err(), "open not last");
    assert!(validate_installs(&[on_bike("b", 10, Some(10))]).is_err(), "empty");
    assert!(validate_installs(&[on_bike("b", 20, Some(30)), on_bike("b", 0, Some(10))]).is_err(), "order");
    assert!(validate_installs(&[on_bike("b", 0, Some(10)), on_bike("b", 10, None)]).is_ok(), "touching");
    let mut c = comp("c", vec![on_bike("b", 0, None)]);
    c.retired_at = Some(5);
    assert!(validate_component(&c).is_err(), "retired but installed");
    let c = comp("c", vec![in_comp("c", 0, None)]);
    assert!(validate_component(&c).is_err(), "self parent");
}

#[test]
fn gear_rejects_cycles_depth_and_missing_parents() {
    let bikes = [bike("b", 1, &[])];
    let a = comp("a", vec![in_comp("b2", 0, None)]);
    let b2 = comp("b2", vec![in_comp("a", 0, None)]);
    assert!(validate_gear(&bikes, &[a, b2]).unwrap_err().contains("itself"));
    // wheel > tyre > tube is fine; a 4th level is not
    let wheel = comp("wheel", vec![on_bike("b", 0, None)]);
    let tyre = comp("tyre", vec![in_comp("wheel", 0, None)]);
    let tube = comp("tube", vec![in_comp("tyre", 0, None)]);
    let valve = comp("valve", vec![in_comp("tube", 0, None)]);
    let mut gear = vec![wheel, tyre, tube];
    assert!(validate_gear(&bikes, &gear).is_ok());
    gear.push(valve);
    assert!(validate_gear(&bikes, &gear).unwrap_err().contains("3 levels"));
    // a spare chain of 4 isn't on a bike: allowed
    gear[0].installs.clear();
    assert!(validate_gear(&bikes, &gear).is_ok());
    // open install in a missing parent
    let lost = comp("lost", vec![on_bike("nope", 0, None)]);
    assert!(validate_gear(&bikes, &[lost]).is_err());
    // a closed install in a deleted parent is history: fine
    let old = comp("old", vec![on_bike("gone", 0, Some(10))]);
    assert!(validate_gear(&bikes, &[old]).is_ok());
}

#[test]
fn default_bike_takeover_by_date_and_retirement() {
    let old = bike("old", 1, &[(RideType::Road, "2025-01-01"), (RideType::Indoor, "2025-01-01")]);
    let new = bike("new", 2, &[(RideType::Road, "2026-12-01")]);
    let bikes = vec![old.clone(), new.clone()];
    let id = |rt, day: &str| default_bike(&bikes, rt, d(day), 0).map(|b| b.id.clone());
    assert_eq!(id(RideType::Road, "2024-12-31"), None);
    assert_eq!(id(RideType::Road, "2026-11-30").as_deref(), Some("old"));
    assert_eq!(id(RideType::Road, "2026-12-01").as_deref(), Some("new"));
    assert_eq!(id(RideType::Indoor, "2027-01-01").as_deref(), Some("old"));
    assert_eq!(id(RideType::Gravel, "2027-01-01"), None);
    // same `from`: the latest created wins
    let tie = vec![bike("a", 1, &[(RideType::Road, "2026-01-01")]), bike("b", 2, &[(RideType::Road, "2026-01-01")])];
    assert_eq!(default_bike(&tie, RideType::Road, d("2026-02-01"), 0).unwrap().id, "b");
    // retiring the new bike hands back to the old one from that day
    let mut retired = new;
    retired.retired_at = Some(ms("2027-02-01") + 10 * H);
    let bikes = vec![old, retired];
    assert_eq!(default_bike(&bikes, RideType::Road, d("2027-01-31"), 0).unwrap().id, "new");
    assert_eq!(default_bike(&bikes, RideType::Road, d("2027-02-01"), 0).unwrap().id, "old");
    // auto-assign
    assert_eq!(auto_bike(&bikes, Sport::Cycling, ms("2025-06-01") + H, 0).as_deref(), Some("old"));
    assert_eq!(auto_bike(&bikes, Sport::Running, ms("2025-06-01"), 0), None);
    // the UTC offset decides the day: 23:30 UTC on 30 Nov is 1 Dec at UTC+1
    let bikes = vec![bike("old", 1, &[(RideType::Road, "2025-01-01")]), bike("new", 2, &[(RideType::Road, "2026-12-01")])];
    let t = ms("2026-12-01") - 30 * 60_000;
    assert_eq!(auto_bike(&bikes, Sport::Cycling, t, 0).as_deref(), Some("old"));
    assert_eq!(auto_bike(&bikes, Sport::Cycling, t, 60).as_deref(), Some("new"));
}

#[test]
fn backfill_matching() {
    let old = bike("old", 1, &[(RideType::Road, "2025-01-01")]);
    let new = bike("new", 2, &[(RideType::Road, "2026-03-01"), (RideType::Gravel, "2026-01-01")]);
    let bikes = vec![old, new];
    let acts = vec![
        ride("r0", "2026-02-01", 10.0, None, Sport::Cycling),         // before from: old's
        ride("r1", "2026-03-02", 10.0, None, Sport::Cycling),         // unassigned
        ride("r2", "2026-03-03", 10.0, Some("old"), Sport::Cycling),  // other bike
        ride("r3", "2026-03-04", 10.0, Some("new"), Sport::Cycling),  // already
        ride("r4", "2026-03-05", 10.0, None, Sport::IndoorCycling),   // not a default type
        ride("r5", "2026-01-05", 10.0, None, Sport::GravelCycling),   // gravel from Jan
        ride("r6", "2026-03-06", 10.0, None, Sport::Running),
    ];
    let (un, other) = backfill_matches("new", &bikes, &acts, 0);
    assert_eq!(un, vec![1, 5]);
    assert_eq!(other, vec![2]);
    let (un, other) = backfill_matches("old", &bikes, &acts, 0);
    assert_eq!((un, other), (vec![0], vec![]));
}

#[test]
fn nested_timelines_intersect_parents() {
    // wheel on bike A [0,100), then on bike B [150, ∞); tyre on the wheel [50, 200)
    let wheel = comp("wheel", vec![on_bike("A", 0, Some(100)), on_bike("B", 150, None)]);
    let tyre = comp("tyre", vec![in_comp("wheel", 50, Some(200))]);
    let tube = comp("tube", vec![in_comp("tyre", 60, None)]);
    let list = [&wheel, &tyre, &tube];
    let m = index(&list);
    let t = timeline("tyre", &m, &mut Vec::new()).unwrap();
    assert_eq!(
        t,
        vec![
            Seg { bike_id: "A".into(), from: 50, to: Some(100), depth: 2 },
            Seg { bike_id: "B".into(), from: 150, to: Some(200), depth: 2 },
        ]
    );
    let t = timeline("tube", &m, &mut Vec::new()).unwrap();
    assert_eq!(t.len(), 2);
    assert_eq!((t[0].from, t[0].to, t[0].depth), (60, Some(100), 3));
    assert_eq!((t[1].from, t[1].to), (150, Some(200)));
}

#[test]
fn bike_and_component_usage() {
    let mut b = bike("b", 1, &[(RideType::Road, "2026-01-01")]);
    b.start_km = 1000.0;
    b.start_hours = 10.0;
    let t_install = ms("2026-02-01");
    let mut chain = comp("chain", vec![on_bike("b", ms("2026-01-01"), Some(t_install)), on_bike("b", t_install + DAY * 10, None)]);
    chain.start_km = 50.0;
    let acts = vec![
        ride("a1", "2026-01-10", 40.0, Some("b"), Sport::Cycling),
        ride("a2", "2026-01-10", 20.0, Some("b"), Sport::Cycling), // same day
        ride("a3", "2026-02-05", 30.0, Some("b"), Sport::Cycling), // chain off the bike
        ride("a4", "2026-02-20", 25.0, Some("b"), Sport::GravelCycling),
        ride("a5", "2026-02-21", 99.0, Some("other"), Sport::Cycling),
        ride("a6", "2026-02-22", 99.0, Some("b"), Sport::Running), // not cycling
        {
            let mut a = ride("a7", "2026-02-23", 99.0, Some("b"), Sport::Cycling);
            a.deleted = true;
            a
        },
    ];
    let o = ov(&[b], &[chain], &[], &acts, ms("2026-03-01"));
    let u = &o.bikes[0].usage;
    assert!((u.km - 1115.0).abs() < 1e-9);
    assert!((u.hours - 14.0).abs() < 1e-9);
    assert_eq!((u.rides, u.days_used), (4, 3));
    assert_eq!(u.last_ride, Some(ms("2026-02-20") + 12 * H));
    let c = &o.components[0];
    assert!((c.usage.km - 135.0).abs() < 1e-9, "{}", c.usage.km);
    assert_eq!(c.usage.rides, 3);
    let si = c.since_install.unwrap();
    assert!((si.km - 25.0).abs() < 1e-9 && (si.hours - 1.0).abs() < 1e-9);
    assert_eq!(c.bike_id.as_deref(), Some("b"));
    assert_eq!(c.path, "Bike b");
    assert_eq!(o.bikes[0].component_ids, vec!["chain".to_string()]);
    assert_eq!(o.bikes[0].default_now, vec![RideType::Road]);
}

#[test]
fn nested_component_views() {
    let b = bike("b", 1, &[]);
    let wheel = comp("Rear wheel", vec![on_bike("b", 0, None)]);
    let tyre = comp("Tyre", vec![in_comp("Rear wheel", 0, None)]);
    let spare = comp("Spare", vec![on_bike("b", 0, Some(10))]);
    let acts = vec![ride("a", "2026-01-10", 40.0, Some("b"), Sport::Cycling)];
    let o = ov(&[b], &[tyre, spare, wheel], &[], &acts, ms("2026-03-01"));
    let names: Vec<&str> = o.components.iter().map(|c| c.component.name.as_str()).collect();
    assert_eq!(names, ["Spare", "Rear wheel", "Tyre"], "by path then name");
    let tyre = &o.components[2];
    assert_eq!(tyre.path, "Bike b › Rear wheel");
    assert_eq!(tyre.bike_id.as_deref(), Some("b"));
    assert_eq!(tyre.parent, Some(Parent::Component("Rear wheel".into())));
    assert!((tyre.usage.km - 40.0).abs() < 1e-9);
    assert_eq!(o.components[1].child_ids, vec!["Tyre".to_string()]);
    let spare = &o.components[0];
    assert_eq!((spare.path.as_str(), spare.bike_id.as_deref(), spare.since_install), ("", None, None));
    assert_eq!(spare.usage.rides, 0);
    assert_eq!(o.bikes[0].component_ids, vec!["Rear wheel".to_string()]);
}

#[test]
fn status_thresholds() {
    assert_eq!(Status::of(0.0), Status::Ok);
    assert_eq!(Status::of(0.79), Status::Ok);
    assert_eq!(Status::of(0.8), Status::Soon);
    assert_eq!(Status::of(0.979), Status::Soon);
    assert_eq!(Status::of(0.98), Status::Due);
    assert_eq!(Status::of(1.0), Status::Due);
    assert_eq!(Status::of(1.0001), Status::Overdue);
}

#[test]
fn task_usage_status_and_alerts() {
    let mut b = bike("b", 1, &[]);
    b.start_km = 5000.0; // never counted in tasks
    let chain = comp("chain", vec![on_bike("b", ms("2026-01-01"), None)]);
    let mut lube = task("lube", Parent::Component("chain".into()), Unit::Km, 100.0, ms("2026-01-01"));
    lube.log.push(LogEntry { id: "l1".into(), at: ms("2026-01-10") + 13 * H, note: None });
    let wash = task("wash", Parent::Bike("b".into()), Unit::Days, 30.0, ms("2026-01-01") + 20 * H);
    let used = task("used", Parent::Bike("b".into()), Unit::DaysUsed, 2.0, ms("2026-01-01"));
    let hours = task("hours", Parent::Bike("b".into()), Unit::Hours, 10.0, ms("2026-01-01"));
    let orphan = task("orphan", Parent::Component("gone".into()), Unit::Km, 10.0, 0);
    let acts = vec![
        ride("a1", "2026-01-10", 500.0, Some("b"), Sport::Cycling), // before the log entry (noon < 13h)
        ride("a2", "2026-01-11", 60.0, Some("b"), Sport::Cycling),
        ride("a3", "2026-01-12", 40.0, Some("b"), Sport::Cycling),
    ];
    let tasks = [lube, wash, used, hours, orphan];
    let o = ov(std::slice::from_ref(&b), std::slice::from_ref(&chain), &tasks, &acts, ms("2026-01-31") + 8 * H);
    let get = |o: &GearOverview, id: &str| o.tasks.iter().find(|t| t.task.id == id).cloned().unwrap();
    assert!(o.tasks.iter().all(|t| t.task.id != "orphan"), "deleted target dropped");
    let lube = get(&o, "lube");
    assert!((lube.used - 100.0).abs() < 1e-9);
    assert_eq!((lube.status, lube.target_name.as_str(), lube.bike_id.as_deref()), (Status::Due, "chain", Some("b")));
    assert_eq!(lube.last_done, ms("2026-01-10") + 13 * H);
    let wash = get(&o, "wash");
    assert_eq!(wash.used, 30.0, "calendar days since 1 Jan");
    assert_eq!(wash.status, Status::Due);
    assert_eq!(wash.remaining, 0.0);
    let used = get(&o, "used");
    assert_eq!((used.used, used.status), (3.0, Status::Overdue));
    let hours = get(&o, "hours");
    assert!((hours.progress - 0.3).abs() < 1e-9);
    assert_eq!(hours.status, Status::Ok);
    // sorted by progress; alerts overdue first
    assert_eq!(o.tasks[0].task.id, "used");
    let alerts: Vec<&str> = o.alerts.iter().map(|t| t.task.id.as_str()).collect();
    assert_eq!(alerts[0], "used");
    assert_eq!(alerts.len(), 3);
    assert_eq!((o.bikes[0].due_count, o.bikes[0].overdue_count), (2, 1));

    // the 3rd ride made lube due and used overdue (they weren't before)
    let before = ov(std::slice::from_ref(&b), std::slice::from_ref(&chain), &tasks, &acts[..2], ms("2026-01-31") + 8 * H);
    let fresh: Vec<String> = new_alerts(&before, &o, "b").into_iter().map(|t| t.task.id).collect();
    assert!(fresh.contains(&"lube".to_string()) && fresh.contains(&"used".to_string()));
    assert!(!fresh.contains(&"wash".to_string()), "wash was already due");
    assert!(new_alerts(&before, &o, "other").is_empty());

    // a retired target: inactive, not an alert
    let mut c2 = chain;
    retire(&mut c2, ms("2026-01-20")).unwrap();
    let o = ov(&[b], &[c2], &tasks, &acts, ms("2026-01-31"));
    assert_eq!(get(&o, "lube").status, Status::Inactive);
    assert!(o.alerts.iter().all(|t| t.task.id != "lube"));
    assert_eq!(o.tasks.last().unwrap().task.id, "lube", "inactive last");
}

#[test]
fn retired_bike_tasks_inactive() {
    let mut b = bike("b", 1, &[(RideType::Road, "2026-01-01")]);
    b.retired_at = Some(ms("2026-02-01"));
    let chain = comp("chain", vec![on_bike("b", 0, None)]);
    let tasks = [
        task("t1", Parent::Bike("b".into()), Unit::Days, 1.0, 0),
        task("t2", Parent::Component("chain".into()), Unit::Days, 1.0, 0),
    ];
    let o = ov(&[b], &[chain], &tasks, &[], ms("2026-03-01"));
    assert!(o.tasks.iter().all(|t| t.status == Status::Inactive));
    assert!(o.alerts.is_empty());
    assert!(o.bikes[0].default_now.is_empty());
}

#[test]
fn install_retire_and_replace() {
    let mut c = comp("c", vec![]);
    install(&mut c, Some(Parent::Bike("b".into())), 100).unwrap();
    assert!(install(&mut c, Some(Parent::Bike("b2".into())), 50).is_err(), "before the open install");
    install(&mut c, Some(Parent::Bike("b2".into())), 200).unwrap();
    assert_eq!(c.installs, vec![on_bike("b", 100, Some(200)), on_bike("b2", 200, None)]);
    install(&mut c, None, 300).unwrap();
    assert!(c.current().is_none());
    assert!(install(&mut c, Some(Parent::Bike("b".into())), 250).is_err(), "before the removal");
    // same instant as the open install: replaced, no empty install
    install(&mut c, Some(Parent::Bike("b".into())), 400).unwrap();
    install(&mut c, Some(Parent::Bike("b3".into())), 400).unwrap();
    assert_eq!(c.installs.last().unwrap(), &on_bike("b3", 400, None));
    assert!(validate_installs(&c.installs).is_ok());
    retire(&mut c, 500).unwrap();
    assert_eq!((c.retired_at, c.installs.last().unwrap().to), (Some(500), Some(500)));
    assert!(install(&mut c, Some(Parent::Bike("b".into())), 600).is_err());

    // replace a wheel holding a tyre
    let wheel = comp("wheel", vec![on_bike("b", 0, None)]);
    let tyre = comp("tyre", vec![in_comp("wheel", 10, None)]);
    let mut done = task("true", Parent::Component("wheel".into()), Unit::Km, 3000.0, 0);
    done.log.push(LogEntry { id: "x".into(), at: 50, note: None });
    let other = task("other", Parent::Component("tyre".into()), Unit::Km, 10.0, 0);
    let comps = vec![wheel.clone(), tyre];
    let mut n = 0;
    let r = replace(&wheel, &comps, &[done, other], "wheel2".into(), " New wheel ", 1000, true, 7, || {
        n += 1;
        format!("t{n}")
    })
    .unwrap();
    assert_eq!(r.old.retired_at, Some(1000));
    assert_eq!(r.old.installs, vec![on_bike("b", 0, Some(1000))]);
    assert_eq!((r.new.name.as_str(), r.new.kind), ("New wheel", ComponentKind::Other));
    assert_eq!(r.new.installs, vec![on_bike("b", 1000, None)]);
    assert_eq!(r.children.len(), 1);
    assert_eq!(r.children[0].installs, vec![in_comp("wheel", 10, Some(1000)), in_comp("wheel2", 1000, None)]);
    assert_eq!(r.tasks.len(), 1);
    assert_eq!((r.tasks[0].id.as_str(), r.tasks[0].since, r.tasks[0].log.len()), ("t1", 1000, 0));
    assert_eq!(r.tasks[0].target, Parent::Component("wheel2".into()));
    let mut all = vec![r.old.clone(), r.new.clone()];
    all.extend(r.children.clone());
    assert!(validate_gear(&[bike("b", 1, &[])], &all).is_ok());
    // a spare one is replaced by a spare one, without tasks
    let spare = comp("s", vec![]);
    let r = replace(&spare, &[], &[], "s2".into(), "S2", 5, false, 7, String::new).unwrap();
    assert!(r.new.installs.is_empty() && r.tasks.is_empty());
    assert!(replace(&r.old, &[], &[], "s3".into(), "S3", 6, false, 7, String::new).is_err(), "already retired");
}
