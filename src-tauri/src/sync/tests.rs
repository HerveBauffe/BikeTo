//! Two devices (in-memory databases) syncing through one `FakeStore`, and backups.

use super::*;
use crate::backup;
use crate::testutil::{block_on, ftp_entry, plan_request, store_with_fit, stored, test_db, TestDb, HOUR, NOW, TZ};
use velo_core::activity::{Source, Sport};
use velo_core::analytics::Day;
use velo_core::threshold::Threshold;
use velo_core::plan::SessionKind;
use velo_sync::webdav::fake::FakeStore;

/// One device: a database, its ride engine config and its sync index.
struct Dev {
    db: TestDb,
    rides: Rides,
    idx: SyncIndex,
}

impl Dev {
    fn new() -> Dev {
        Dev { db: test_db(), rides: Rides::default(), idx: SyncIndex::new("fake://root/") }
    }

    fn sync(&mut self, s: &FakeStore, now: i64) -> SyncReport {
        let r = block_on(run(s, &self.db, &self.rides, &mut self.idx, now, true, &|_, _| {}, &AtomicBool::new(false)));
        analytics::analyse_pulled(&self.db, now, r.rides.clone(), &|| true);
        r
    }

    fn push_pass(&mut self, s: &FakeStore, now: i64) -> SyncReport {
        block_on(run(s, &self.db, &self.rides, &mut self.idx, now, false, &|_, _| {}, &AtomicBool::new(false)))
    }

    fn act(&self, id: &str) -> Activity {
        stored(&self.db, id)
    }

    fn live(&self) -> Vec<String> {
        storage::list::<Activity>(&self.db.conn()).unwrap().into_iter().map(|a| a.id).collect()
    }

    fn has_fit(&self, id: &str) -> bool {
        storage::fit_path(self.db.dir(), id).exists()
    }
}

fn act(id: &str, start: i64, updated_at: i64) -> Activity {
    Activity { updated_at, ..crate::testutil::activity(id, Sport::IndoorCycling, Source::App, start) }
}

fn store(d: &Dev, a: &Activity) {
    store_with_fit(&d.db, a);
}

/// Two devices that both have ride 01A, and the store they synced through at `NOW`.
fn both_with_ride() -> (FakeStore, Dev, Dev) {
    let s = FakeStore::new();
    let (mut a, mut b) = (Dev::new(), Dev::new());
    store(&a, &act("01A", NOW - 2 * HOUR, 10));
    a.sync(&s, NOW);
    b.sync(&s, NOW);
    (s, a, b)
}

/// Rename a device's ride 01A, at `updated_at`.
fn rename(d: &Dev, name: &str, updated_at: i64) -> Activity {
    let a = Activity { name: name.into(), updated_at, ..d.act("01A") };
    put(d, &a);
    a
}

fn set_rider_ftp(d: &Dev, ftp_w: f64, updated_at: i64) {
    storage::save_rider_settings(&d.db.conn(), ftp_w, 71.0, updated_at).unwrap();
}

fn put<T: Record>(d: &Dev, r: &T) {
    storage::put(&d.db.conn(), r).unwrap();
}

fn remote_json(s: &FakeStore, path: &str) -> serde_json::Value {
    serde_json::from_slice(&s.file(path).unwrap()).unwrap()
}

fn clean(r: &SyncReport) {
    assert!(r.errors.is_empty(), "errors: {:?}", r.errors);
}

#[test]
fn an_edit_on_a_reaches_b() {
    let s = FakeStore::new();
    let (mut a, mut b) = (Dev::new(), Dev::new());
    set_rider_ftp(&a, 262.0, 5);
    store(&a, &act("01A", NOW - 2 * HOUR, 10));

    let r = a.sync(&s, NOW);
    clean(&r);
    assert_eq!((r.pushed, r.fit_pushed, r.pulled), (2, 1, 0));
    assert_eq!(velo_sync::webdav::read_format(&s.file("format.json").unwrap()), Ok(1));
    assert_eq!(remote_json(&s, "settings/rider.json")["ftpW"], 262.0);
    assert_eq!(remote_json(&s, "activity/01A.json")["updatedAt"], 10);
    assert!(s.file("fit/01A.fit").is_some());

    let r = b.sync(&s, NOW);
    clean(&r);
    assert_eq!((r.pulled, r.fit_pulled, r.pushed), (2, 1, 0));
    assert_eq!(b.act("01A"), a.act("01A"));
    assert!(b.has_fit("01A"));
    assert_eq!(b.rides.ftp_w(), 262.0, "pulled settings reach the ride engine");

    // nothing moves when nothing changed
    let r = b.sync(&s, NOW + 1);
    assert_eq!((r.pulled, r.pushed, r.fit_pulled, r.fit_pushed), (0, 0, 0, 0));
    let r = a.sync(&s, NOW + 1);
    assert_eq!((r.pulled, r.pushed), (0, 0));

    // edit on A
    let mut x = a.act("01A");
    x.set_rpe(Some(7), 20).unwrap();
    put(&a, &x);
    assert_eq!(a.sync(&s, NOW + 2).pushed, 1);
    let r = b.sync(&s, NOW + 2);
    assert_eq!(r.pulled, 1);
    assert_eq!(b.act("01A").rpe, Some(7));
}

#[test]
fn threshold_entries_added_on_two_devices_merge() {
    let s = FakeStore::new();
    let (mut a, mut b) = (Dev::new(), Dev::new());
    put(&a, &ftp_entry("01A", 250.0, Day(20_000)));
    put(&b, &ftp_entry("01B", 290.0, Day(20_100)));
    clean(&a.sync(&s, NOW));
    clean(&b.sync(&s, NOW));
    clean(&a.sync(&s, NOW + 1));
    for d in [&a, &b] {
        let all = storage::list::<Threshold>(&d.db.conn()).unwrap();
        assert_eq!(all.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["01B", "01A"], "both entries on both devices");
    }
    assert_eq!(remote_json(&s, "threshold/01B.json")["value"], 290.0);
}

#[test]
fn a_tombstone_wins_and_removes_the_fit_everywhere() {
    let (s, mut a, mut b) = both_with_ride();
    assert!(b.has_fit("01A"));

    let mut x = a.act("01A");
    x.delete(30);
    put(&a, &x);
    let _ = std::fs::remove_file(storage::fit_path(a.db.dir(), "01A"));
    let r = a.sync(&s, NOW + 1);
    clean(&r);
    assert_eq!(r.pushed, 1);
    assert!(s.file("fit/01A.fit").is_none(), "remote FIT deleted");
    assert_eq!(remote_json(&s, "activity/01A.json")["deleted"], true);

    let r = b.sync(&s, NOW + 1);
    clean(&r);
    assert_eq!(r.pulled, 1);
    assert!(b.act("01A").deleted);
    assert!(!b.has_fit("01A"), "local FIT of a pulled tombstone removed");
    assert!(b.live().is_empty());
}

#[test]
fn concurrent_edits_newest_wins_on_both() {
    let (s, mut a, mut b) = both_with_ride();

    rename(&a, "A's name", 100);
    rename(&b, "B's name", 200);
    a.sync(&s, NOW + 1);
    let r = b.sync(&s, NOW + 1);
    clean(&r);
    assert_eq!((r.pulled, r.pushed), (0, 1), "A's older edit is fetched but loses; B's goes up");
    let r = a.sync(&s, NOW + 2);
    assert_eq!(r.pulled, 1);
    assert_eq!(a.act("01A").name, "B's name");
    assert_eq!(b.act("01A").name, "B's name");

    // the other way round: the older local edit takes the newer remote one
    rename(&a, "A again", 400);
    rename(&b, "B again", 300);
    a.sync(&s, NOW + 3);
    let r = b.sync(&s, NOW + 3);
    assert_eq!((r.pulled, r.pushed), (1, 0));
    assert_eq!(b.act("01A").name, "A again");
    assert_eq!(b.sync(&s, NOW + 4).pushed, 0);
}

#[test]
fn a_concurrent_writer_between_listing_and_put_412() {
    let (s, mut a, mut b) = both_with_ride();

    // B edits; another device writes a newer version just before B's PUT
    let x = rename(&b, "B", 300);
    let theirs = Activity { name: "Other".into(), updated_at: 400, ..x };
    s.state().interfere.insert("activity/01A.json".into(), serde_json::to_vec(&theirs).unwrap());
    let r = b.sync(&s, NOW + 1);
    clean(&r);
    assert_eq!((r.pushed, r.pulled), (0, 1), "412: re-got, the newer one stored");
    assert_eq!(b.act("01A").name, "Other");
    assert_eq!(remote_json(&s, "activity/01A.json")["name"], "Other");
    assert_eq!(b.sync(&s, NOW + 2).pulled, 0, "indexed with the server's etag");

    // an older concurrent version: B pushes again once and wins
    let x = rename(&b, "B wins", 600);
    let theirs = Activity { name: "Older".into(), updated_at: 500, ..x };
    s.state().interfere.insert("activity/01A.json".into(), serde_json::to_vec(&theirs).unwrap());
    let r = b.sync(&s, NOW + 3);
    clean(&r);
    assert_eq!(r.pushed, 1);
    assert_eq!(remote_json(&s, "activity/01A.json")["name"], "B wins");
    assert_eq!(b.act("01A").name, "B wins");
    let r = a.sync(&s, NOW + 4);
    assert_eq!(r.pulled, 1);
    assert_eq!(a.act("01A").name, "B wins");
}

#[test]
fn the_same_garmin_activity_on_both_merges_into_one() {
    let s = FakeStore::new();
    let (mut a, mut b) = (Dev::new(), Dev::new());
    store(&a, &Activity { garmin_id: Some(77), ..act("01A", NOW - 2 * HOUR, 10) });
    // outside the window, same garminId
    let other = act("01B", NOW - 2 * HOUR + 5 * 60_000, 10);
    store(&b, &Activity { garmin_id: Some(77), garmin_bike: Some("gb".into()), rpe: Some(6), bike_id: Some("bike1".into()), ..other });
    a.sync(&s, NOW);
    let r = b.sync(&s, NOW);
    clean(&r);
    assert_eq!(r.merged, 1);
    assert_eq!(b.live(), ["01A"], "the smaller id stays");
    let kept = b.act("01A");
    assert_eq!(kept.garmin_bike.as_deref(), Some("gb"));
    assert_eq!((kept.rpe, kept.bike_id.as_deref(), kept.garmin_id), (Some(6), Some("bike1"), Some(77)));
    assert!(b.act("01B").deleted);
    assert!(!b.has_fit("01B"));

    let r = a.sync(&s, NOW + 1);
    clean(&r);
    assert_eq!(r.merged, 0);
    assert_eq!(a.live(), ["01A"]);
    assert_eq!(a.act("01A").rpe, Some(6));
    assert!(s.file("fit/01B.fit").is_none());
}

#[test]
fn sessions_follow_a_merged_ride_to_the_one_that_stays() {
    let s = FakeStore::new();
    let (mut a, mut b) = (Dev::new(), Dev::new());
    let day = Day::of_ms(NOW - HOUR, TZ);
    store(&a, &act("01C", NOW - HOUR, 10));
    store(&b, &act("01D", NOW - HOUR + 60_000, 10));
    // On B, one session counted 01D and another refused it (and 01C already).
    let counted = PlannedSession { activity_id: Some("01D".into()), ..crate::testutil::session("s1", day, SessionKind::Event) };
    let refused = PlannedSession { refused: vec!["01C".into(), "01D".into(), "x".into()], ..crate::testutil::session("s2", day, SessionKind::Event) };
    let other = PlannedSession { activity_id: Some("x".into()), ..crate::testutil::session("s3", day, SessionKind::Event) };
    for x in [&counted, &refused, &other] {
        put(&b, x);
    }
    a.sync(&s, NOW);
    assert_eq!(b.sync(&s, NOW).merged, 1);
    let get = |d: &Dev, id: &str| crate::plan::get_session(&d.db.conn(), id).unwrap();
    let s1 = get(&b, "s1");
    assert_eq!(s1.activity_id.as_deref(), Some("01C"));
    assert!(s1.updated_at > counted.updated_at);
    assert_eq!(get(&b, "s2").refused, ["01C", "x"]);
    assert_eq!(get(&b, "s3"), other, "untouched");
    // A gets the rewritten sessions.
    a.sync(&s, NOW + 1);
    assert_eq!(get(&a, "s1").activity_id.as_deref(), Some("01C"));
    assert_eq!(get(&a, "s2").refused, ["01C", "x"]);
    assert_eq!(b.sync(&s, NOW + 2).pulled, 0, "converged");
}

#[test]
fn rides_of_the_same_time_merge_unless_garmin_knows_both() {
    // the Garmin id of each device's ride, and how many rides are left
    for (garmin_ids, left) in [((None, None), 1), ((Some(1), Some(2)), 2)] {
        let s = FakeStore::new();
        let (mut a, mut b) = (Dev::new(), Dev::new());
        store(&a, &Activity { garmin_id: garmin_ids.0, ..act("01C", NOW - HOUR, 10) });
        store(&b, &Activity { garmin_id: garmin_ids.1, ..act("01D", NOW - HOUR + 60_000, 10) });
        a.sync(&s, NOW);
        assert_eq!(b.sync(&s, NOW).merged, 2 - left);
        a.sync(&s, NOW + 1);
        for d in [&a, &b] {
            let mut live = d.live();
            live.sort();
            assert_eq!(live, ["01C", "01D"][..left as usize], "{garmin_ids:?}");
        }
    }
}

fn live_plans(d: &Dev) -> Vec<String> {
    storage::list::<Plan>(&d.db.conn()).unwrap().into_iter().map(|p| p.id).collect()
}

#[test]
fn two_plans_become_one() {
    let s = FakeStore::new();
    let (mut a, mut b) = (Dev::new(), Dev::new());
    for d in [&a, &b] {
        storage::save_rider_settings(&d.db.conn(), 250.0, 70.0, 1).unwrap();
    }
    let start = Day::of_ms(NOW, TZ).shift(1);
    let pa = crate::plan::create(&mut a.db.conn(), plan_request(start, 4), NOW - 1000, TZ).unwrap();
    let pb = crate::plan::create(&mut b.db.conn(), plan_request(start, 4), NOW, TZ).unwrap();
    a.sync(&s, NOW);
    let r = b.sync(&s, NOW);
    clean(&r);
    assert_eq!(r.merged, 1);
    assert_eq!(live_plans(&b), std::slice::from_ref(&pb.id), "the newest createdAt stays");
    a.sync(&s, NOW + 1);
    assert_eq!(live_plans(&a), std::slice::from_ref(&pb.id));
    let open_a: Vec<PlannedSession> = storage::list::<PlannedSession>(&a.db.conn())
        .unwrap()
        .into_iter()
        .filter(|x| x.plan_id.as_deref() == Some(pa.id.as_str()))
        .collect();
    assert!(open_a.is_empty(), "the deleted plan's sessions are tombstoned");
    assert_eq!(b.sync(&s, NOW + 2).pulled, 0, "converged");
}

#[test]
fn a_deleted_built_in_is_not_resurrected_by_a_fresh_seed() {
    let s = FakeStore::new();
    let (mut a, mut b) = (Dev::new(), Dev::new());
    crate::library::seed(&a.db.conn(), NOW).unwrap();
    let id = crate::library::BUILTINS[0].0;
    assert_eq!(storage::get::<StoredWorkout>(&a.db.conn(), id).unwrap().unwrap().updated_at, crate::library::SEED_UPDATED_AT);
    crate::library::delete(&a.db.conn(), id, NOW).unwrap();
    a.sync(&s, NOW);

    crate::library::seed(&b.db.conn(), NOW + 10).unwrap();
    let r = b.sync(&s, NOW + 10);
    clean(&r);
    assert!(storage::get::<StoredWorkout>(&b.db.conn(), id).unwrap().unwrap().deleted);
    assert_eq!(remote_json(&s, &format!("workout/{id}.json"))["deleted"], true);
    assert_eq!(r.pushed, 0, "B's seeds equal the remote ones: nothing to push");
    assert_eq!(a.sync(&s, NOW + 11).pulled, 0);
}

#[test]
fn pulled_records_are_not_local_changes() {
    let s = FakeStore::new();
    let (mut a, mut b) = (Dev::new(), Dev::new());
    store(&a, &act("01A", NOW - 2 * HOUR, 10));
    storage::save_rider_settings(&a.db.conn(), 250.0, 70.0, 5).unwrap();
    a.sync(&s, NOW);
    let before = storage::change_count();
    let r = b.sync(&s, NOW);
    assert_eq!(r.pulled, 2);
    assert_eq!(storage::change_count(), before, "put_synced does not start the debounce");
    assert_eq!(b.idx.pushed_through, before);
    put(&b, &act("01X", NOW - 30 * HOUR, 50));
    assert_eq!(storage::change_count(), before + 1);
}

#[test]
fn fit_files_push_fetch_and_delete() {
    let s = FakeStore::new();
    let (mut a, mut b) = (Dev::new(), Dev::new());
    store(&a, &act("01A", NOW - 30 * HOUR, 10));
    put(&a, &act("01N", NOW - 50 * HOUR, 10)); // no local file: nothing to push
    let r = a.sync(&s, NOW);
    assert_eq!(r.fit_pushed, 1);
    assert_eq!(s.files_in("fit"), ["fit/01A.fit"]);
    assert!(a.idx.fit.contains_key("01A"));

    let r = b.sync(&s, NOW);
    assert_eq!(r.fit_pulled, 1);
    assert_eq!(std::fs::read(storage::fit_path(b.db.dir(), "01A")).unwrap(), s.file("fit/01A.fit").unwrap());
    assert!(b.act("01A").analysis.is_some(), "the backfill analysed the fetched file");

    // a tombstone from B deletes the remote FIT
    let mut x = b.act("01A");
    x.delete(40);
    put(&b, &x);
    let r = b.sync(&s, NOW + 1);
    assert_eq!(r.pushed, 1);
    assert!(s.files_in("fit").is_empty());
    assert!(!b.idx.fit.contains_key("01A"));
    a.sync(&s, NOW + 1);
    assert!(!a.has_fit("01A"));

    // a FIT error is reported and retried next run
    store(&a, &act("01B", NOW - 3 * HOUR, 10));
    s.state().fail_path.insert("fit/01B.fit".into(), DavError::Http(507, "Insufficient Storage".into()));
    let r = a.sync(&s, NOW + 2);
    assert_eq!(r.fit_pushed, 0);
    assert_eq!(r.errors.len(), 1);
    assert!(r.errors[0].starts_with("FIT: fit/01B.fit"), "{:?}", r.errors);
    s.state().fail_path.clear();
    assert_eq!(a.sync(&s, NOW + 3).fit_pushed, 1);
}

#[test]
fn a_fit_file_filled_later_reaches_the_other_device() {
    let s = FakeStore::new();
    let (mut a, mut b) = (Dev::new(), Dev::new());
    store(&a, &act("01A", NOW - 30 * HOUR, 10));
    a.sync(&s, NOW);
    b.sync(&s, NOW);

    // A got the watch's heart rate (D-42)
    let path = storage::fit_path(a.db.dir(), "01A");
    let mut filled = act("01A", NOW - 30 * HOUR, 20);
    filled.watch_hr = Some(true);
    filled.name = "Filled".into();
    storage::mark_fit_changed(a.db.dir(), "01A").unwrap();
    storage::write_atomic(&path, &crate::testutil::fit(&filled)).unwrap();
    put(&a, &filled);
    let r = a.sync(&s, NOW + 1);
    assert_eq!((r.fit_pushed, r.fit_pulled), (1, 0));
    assert!(!storage::fit_changed(a.db.dir(), "01A"));

    assert_eq!(b.sync(&s, NOW + 2).fit_pulled, 1);
    assert_eq!(std::fs::read(storage::fit_path(b.db.dir(), "01A")).unwrap(), std::fs::read(&path).unwrap());
    for d in [&mut a, &mut b] {
        let r = d.sync(&s, NOW + 3);
        assert_eq!((r.fit_pushed, r.fit_pulled), (0, 0), "then nothing to do");
    }
}

#[test]
fn a_lost_connection_stops_with_one_line_and_the_next_sync_goes_on() {
    let s = FakeStore::new();
    let (mut a, mut b) = (Dev::new(), Dev::new());
    let ids: Vec<String> = (10..22).map(|n| format!("01{n}")).collect();
    for (k, id) in ids.iter().enumerate() {
        store(&a, &act(id, NOW - (k as i64 + 2) * 24 * HOUR, 10));
    }
    a.sync(&s, NOW);
    let gone = || DavError::Network("error sending request for url (https://x/y): dns error".into());
    let gets = |s: &FakeStore, dir: &str| s.state().calls.iter().filter(|c| c.starts_with(&format!("get {dir}/"))).count();

    // Gone during the FIT files, after the first four: the rest isn't tried.
    for id in &ids[4..] {
        s.state().fail_path.insert(format!("fit/{id}.fit"), gone());
    }
    let r = b.sync(&s, NOW + 1);
    assert_eq!(r.errors, [LOST]);
    assert!(r.interrupted);
    assert_eq!((r.pulled, r.fit_pulled, gets(&s, "fit")), (12, 4, 8));
    assert!(ids[..4].iter().all(|id| b.act(id).analysis.is_some()), "what came through is analysed");
    s.state().fail_path.clear();
    let r = b.sync(&s, NOW + 2);
    clean(&r);
    assert!(!r.interrupted);
    assert_eq!(r.fit_pulled, 8);

    // Gone from the start.
    s.state().fail.insert("mkcol", gone());
    let r = b.sync(&s, NOW + 3);
    assert_eq!((r.errors.as_slice(), r.interrupted), ([LOST.to_string()].as_slice(), true));
    s.state().fail.clear();

    // One file that drops doesn't hold the others back.
    let mut c = Dev::new();
    s.state().fail_path.insert("fit/0110.fit".into(), gone());
    let r = c.sync(&s, NOW + 4);
    assert_eq!((r.fit_pulled, r.errors.len(), r.interrupted), (11, 1, false));
    assert!(!r.errors[0].contains("https"), "{:?}", r.errors);
}

#[test]
fn push_pass_after_garmin_pushes_only() {
    let s = FakeStore::new();
    let (mut a, mut b) = (Dev::new(), Dev::new());
    store(&a, &act("01A", NOW - 2 * HOUR, 10));
    a.sync(&s, NOW);
    store(&b, &act("01B", NOW - 20 * HOUR, 10));
    let r = b.push_pass(&s, NOW);
    clean(&r);
    assert_eq!((r.pulled, r.pushed, r.fit_pushed), (0, 1, 1));
    assert!(b.live() == ["01B"], "nothing pulled in a push pass");
}

#[test]
fn unknown_kinds_ids_and_a_newer_format() {
    let s = FakeStore::new();
    let mut a = Dev::new();
    s.insert("format.json", velo_sync::webdav::format_json());
    s.insert("futureKind/x.json", b"{}".to_vec());
    s.insert("settings/futureSetting.json", b"{}".to_vec());
    s.insert("activity/bad.json", b"not json".to_vec());
    // the dead wellness kind is neither pulled nor pushed
    a.db.conn()
        .execute("INSERT INTO records (kind, id, updated_at, json) VALUES ('wellness', 'w1', 1, '{}')", [])
        .unwrap();
    let r = a.sync(&s, NOW);
    assert_eq!(r.errors.len(), 1, "{:?}", r.errors);
    assert!(r.errors[0].starts_with("Pull: activity/bad.json"));
    let calls = s.state().calls.clone();
    assert!(!calls.iter().any(|c| c.contains("futureKind") || c.contains("futureSetting") || c.contains("wellness")), "{calls:?}");
    assert!(s.file("futureKind/x.json").is_some());
    // the unreadable file isn't fetched again until it changes
    let r = a.sync(&s, NOW + 1);
    assert!(r.errors.is_empty());

    s.insert("format.json", br#"{"format": 2, "app": "BikeTo"}"#.to_vec());
    store(&a, &act("01A", NOW - HOUR, 10));
    let r = a.sync(&s, NOW + 2);
    assert_eq!(r.errors, ["Sync: This folder was written by a newer BikeTo"]);
    assert_eq!(r.pushed, 0);
    assert!(s.file("activity/01A.json").is_none());
}

#[test]
fn a_wrong_password_stops_and_is_remembered() {
    let s = FakeStore::new();
    let mut a = Dev::new();
    store(&a, &act("01A", NOW - HOUR, 10));
    s.state().fail.insert("mkcol", DavError::Auth);
    let r = a.sync(&s, NOW);
    assert_eq!(r.errors, ["Sync: Wrong user or app password"]);
    assert!(a.idx.auth_failed);
    assert_eq!(a.idx.last_result.as_ref(), Some(&r));
    s.state().fail.clear();
    // an auth error in the middle (GET) stops too
    s.state().fail.insert("put", DavError::Auth);
    let r = a.sync(&s, NOW + 1);
    assert_eq!(r.errors, ["Sync: Wrong user or app password"]);
    s.state().fail.clear();
    let r = a.sync(&s, NOW + 2);
    clean(&r);
    assert!(!a.idx.auth_failed);
    assert_eq!(r.pushed, 1);
}

#[test]
fn garmin_ownership_follows_sign_in_and_take_over() {
    let s = FakeStore::new();
    let (mut a, mut b) = (Dev::new(), Dev::new());
    assert!(crate::garmin::may_run(&a.db, NOW).unwrap(), "no owner yet: A takes it");
    assert_eq!(crate::garmin::other_device(&a.db), None);
    a.sync(&s, NOW);
    b.sync(&s, NOW);
    let a_name = device(&a.db).name;
    assert_eq!(crate::garmin::other_device(&b.db), Some(a_name));
    assert!(!crate::garmin::may_run(&b.db, NOW).unwrap(), "B skips its Garmin runs");

    crate::garmin::take_ownership(&b.db, NOW + 10).unwrap();
    assert!(crate::garmin::may_run(&b.db, NOW + 10).unwrap());
    b.sync(&s, NOW + 10);
    a.sync(&s, NOW + 10);
    assert!(!crate::garmin::may_run(&a.db, NOW + 10).unwrap());

    // renaming the owner device renames it in the record
    let mut d = device(&b.db);
    d.name = "Tablet".into();
    crate::garmin::rename_owner(&b.db, &d, NOW + 20).unwrap();
    b.sync(&s, NOW + 20);
    a.sync(&s, NOW + 20);
    assert_eq!(crate::garmin::other_device(&a.db).as_deref(), Some("Tablet"));
}

#[test]
fn device_file_is_created_once() {
    let a = Dev::new();
    let d = device(&a.db);
    assert_eq!(d.id.len(), 26);
    assert!(!d.name.is_empty() && d.name.chars().count() <= 40);
    assert_eq!(device(&a.db), d);
}

#[test]
fn paths_and_known_records() {
    assert!(known("activity", "01A") && known("settings", "garminOwner") && known("garminLink", "s1"));
    assert!(!known("settings", "future") && !known("wellness", "x") && !known("activity", ""));
    assert_eq!(record_path("availability", "2026-11-21"), "availability/2026-11-21.json");
    assert_eq!(split_path("settings/rider.json"), Some(("settings", "rider")));
    assert_eq!(split_path("fit/a.fit"), None);
    let r = SyncReport { at: 1, pulled: 2, fit_pulled: 1, errors: vec!["Pull: x".into()], ..Default::default() };
    let v = serde_json::to_value(&r).unwrap();
    assert_eq!(v["fitPulled"], 1);
    assert_eq!(v["fitPushed"], 0);
    let idx = SyncIndex { pushed_through: 9, ..SyncIndex::new("https://h/BikeTo/") };
    let v = serde_json::to_value(&idx).unwrap();
    assert_eq!(v["remoteRoot"], "https://h/BikeTo/");
    assert!(v.get("pushedThrough").is_none());
    assert_eq!(v["authFailed"], false);
}

// ---------------------------------------------------------------------------
// Backup

fn live_raw(d: &Dev) -> Vec<(String, String, String)> {
    storage::list_raw(&d.db.conn()).unwrap().into_iter().filter(|r| !r.deleted).map(|r| (r.kind, r.id, r.json)).collect()
}

#[test]
fn backup_export_then_restore_into_an_empty_db() {
    let a = Dev::new();
    set_rider_ftp(&a, 262.0, 5);
    crate::library::seed(&a.db.conn(), NOW).unwrap();
    store(&a, &act("01A", NOW - 2 * HOUR, 10));
    let mut gone = act("01G", NOW - 30 * HOUR, 10);
    gone.delete(20);
    put(&a, &gone);
    let zip = backup::export_zip(&a.db).unwrap();

    let c = Dev::new();
    let before = storage::change_count();
    let r = backup::restore_zip(&c.db, &c.rides, &zip, NOW).unwrap();
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.records as usize, storage::list_raw(&a.db.conn()).unwrap().len(), "tombstones included");
    assert_eq!((r.applied, r.fit, r.merged), (r.records, 1, 0));
    assert_eq!(live_raw(&c), live_raw(&a));
    assert!(c.act("01G").deleted);
    assert_eq!(std::fs::read(storage::fit_path(c.db.dir(), "01A")).unwrap(), std::fs::read(storage::fit_path(a.db.dir(), "01A")).unwrap());
    assert_eq!(c.rides.ftp_w(), 262.0);
    assert!(storage::change_count() > before, "a restore counts as a local change");
}

#[test]
fn restoring_an_older_backup_changes_nothing_newer() {
    let a = Dev::new();
    store(&a, &act("01A", NOW - 2 * HOUR, 10));
    let zip = backup::export_zip(&a.db).unwrap();
    let mut x = a.act("01A");
    x.set_rpe(Some(8), 50).unwrap();
    put(&a, &x);
    let fit_before = std::fs::read(storage::fit_path(a.db.dir(), "01A")).unwrap();

    let r = backup::restore_zip(&a.db, &a.rides, &zip, NOW).unwrap();
    assert_eq!((r.records, r.applied, r.fit), (1, 0, 0));
    assert_eq!(a.act("01A").rpe, Some(8));
    assert_eq!(std::fs::read(storage::fit_path(a.db.dir(), "01A")).unwrap(), fit_before);
}

fn zip_of(path: &str, content: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    z.start_file(path, zip::write::SimpleFileOptions::default()).unwrap();
    z.write_all(content).unwrap();
    z.finish().unwrap().into_inner()
}

#[test]
fn restore_refuses_other_files() {
    let a = Dev::new();
    assert!(backup::restore_zip(&a.db, &a.rides, b"not a zip", NOW).unwrap_err().contains("not a zip"));
    let no_format = zip_of("activity/x.json", b"{}");
    assert!(backup::restore_zip(&a.db, &a.rides, &no_format, NOW).unwrap_err().contains("no format.json"));
    let newer = zip_of("format.json", br#"{"format":2}"#);
    assert!(backup::restore_zip(&a.db, &a.rides, &newer, NOW).unwrap_err().contains("newer"));
}

/// A server lock often lasts a moment: the push tries again before it complains.
#[test]
fn a_briefly_locked_file_is_pushed() {
    let s = FakeStore::new();
    let mut a = Dev::new();
    store(&a, &act("A", NOW, 10));
    store(&a, &act("B", NOW - HOUR * 9, 10));
    s.state().locked.insert("activity/A.json".into(), 2);
    let r = a.sync(&s, NOW);
    clean(&r);
    assert!(s.file("activity/A.json").is_some() && s.file("activity/B.json").is_some());
}

/// One that stays locked is reported once, stops nothing else, and goes through later.
#[test]
fn a_file_that_stays_locked_stops_nothing_else() {
    let s = FakeStore::new();
    let mut a = Dev::new();
    store(&a, &act("A", NOW, 10));
    store(&a, &act("B", NOW - HOUR * 9, 10));
    s.state().locked.insert("activity/A.json".into(), 1000);
    let r = a.sync(&s, NOW);
    assert_eq!(r.errors.len(), 1, "{:?}", r.errors);
    assert!(r.errors[0].contains("activity/A.json is locked on the server"), "{:?}", r.errors);
    assert!(s.file("activity/B.json").is_some() && s.file("fit/A.fit").is_some());
    assert_eq!(s.state().calls.iter().filter(|c| *c == "put activity/A.json").count(), 3);
    s.state().locked.clear();
    clean(&a.sync(&s, NOW + HOUR));
    assert!(s.file("activity/A.json").is_some());
}

// ---------------------------------------------------------------------------
// The rider's FTP and its history (D-50)

fn garmin_ftp(value: f64, updated_at: i64) -> Threshold {
    let from = Day::parse("2026-01-01").unwrap();
    Threshold { updated_at, source: velo_core::threshold::ThresholdSource::Garmin, ..ftp_entry("ftp", value, from) }
}

fn rider_ftp(d: &Dev) -> (f64, f64) {
    (storage::rider_settings(&d.db.conn()).unwrap().unwrap().ftp_w, d.rides.ftp_w())
}

#[test]
fn the_rider_ftp_follows_its_history_after_a_pull() {
    let s = FakeStore::new();
    let (mut a, mut b) = (Dev::new(), Dev::new());
    // A's newer history entry could not be sent: only its rider settings reach B.
    set_rider_ftp(&a, 296.0, 10);
    clean(&a.sync(&s, NOW));
    set_rider_ftp(&b, 270.0, 5);
    put(&b, &garmin_ftp(270.0, 5));
    clean(&b.sync(&s, NOW));
    assert_eq!(rider_ftp(&b), (270.0, 270.0), "what the history says today");
    // Corrected here only: nothing goes back and forth between the two.
    assert_eq!(remote_json(&s, "settings/rider.json")["ftpW"], 296.0);
    let r = b.sync(&s, NOW + 1);
    assert_eq!((r.pushed, r.pulled), (0, 0));
    // The entry arrives on its own later: the FTP follows.
    put(&a, &garmin_ftp(296.0, 20));
    clean(&a.sync(&s, NOW + 2));
    clean(&b.sync(&s, NOW + 3));
    assert_eq!(rider_ftp(&b), (296.0, 296.0));
}

#[test]
fn the_rider_ftp_follows_its_history_after_a_restore() {
    let (a, b) = (Dev::new(), Dev::new());
    set_rider_ftp(&a, 296.0, 10);
    let zip = crate::backup::export_zip(&a.db).unwrap();
    set_rider_ftp(&b, 270.0, 5);
    put(&b, &garmin_ftp(270.0, 5));
    crate::backup::restore_zip(&b.db, &b.rides, &zip, NOW).unwrap();
    assert_eq!(rider_ftp(&b), (270.0, 270.0));
}

#[test]
fn a_rider_ftp_that_left_its_history_is_put_right_at_startup() {
    let d = Dev::new();
    set_rider_ftp(&d, 296.0, 10);
    put(&d, &garmin_ftp(270.0, 5));
    crate::settings::load_into(&d.db.conn(), &d.rides);
    assert_eq!(rider_ftp(&d), (270.0, 270.0));
}

/// A ride analysed by an older app.
fn outdated(d: &Dev, id: &str) -> Activity {
    let mut a = d.act(id);
    let x = a.analysis.as_mut().unwrap();
    (x.version, x.fields, x.zone_s) = (5, 0, None);
    a
}

fn version(d: &Dev, id: &str) -> u32 {
    d.act(id).analysis.unwrap().version
}

#[test]
fn a_pulled_ride_does_not_re_read_the_others() {
    let (s, mut a, mut b) = both_with_ride();
    // B was just updated: its rides wait for the re-read of the start.
    let old = outdated(&b, "01A");
    storage::put_derived(&b.db.conn(), &old).unwrap();
    store(&a, &act("01B", NOW - HOUR, 20));
    a.sync(&s, NOW + 1);
    let r = b.sync(&s, NOW + 2);
    assert_eq!((r.pulled, r.fit_pulled), (1, 1));
    assert_eq!((version(&b, "01A"), version(&b, "01B")), (5, velo_core::analytics::ANALYSIS_VERSION));
}

#[test]
fn disconnecting_stops_the_run_and_the_reading() {
    let stop = std::sync::Arc::new(AtomicBool::new(false));
    assert_eq!(block_on(until(&stop, async { 1 })), Some(1));
    let other = stop.clone();
    let t = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(50));
        other.store(true, Ordering::SeqCst);
    });
    assert_eq!(block_on(until(&stop, std::future::pending::<u8>())), None);
    t.join().unwrap();

    // A stopped run says so, and the next one does its work.
    let (s, mut b) = (FakeStore::new(), Dev::new());
    store(&b, &act("01B", NOW - HOUR, 10));
    let r = block_on(run(&s, &b.db, &b.rides, &mut b.idx, NOW, true, &|_, _| {}, &AtomicBool::new(true)));
    assert!(r.stopped && r.errors.is_empty());
    assert!(b.idx.last_result.as_ref().unwrap().stopped);
    let r = b.sync(&s, NOW + 1);
    assert!(!r.stopped);
    assert_eq!((r.pushed, r.fit_pushed), (1, 1));

    let (_, a, _) = both_with_ride();
    let old = outdated(&a, "01A");
    storage::put_derived(&a.db.conn(), &old).unwrap();
    let ids = || BTreeSet::from(["01A".to_string()]);
    assert_eq!(analytics::analyse_pulled(&a.db, NOW, ids(), &|| false), 0);
    assert_eq!(analytics::analyse_pulled(&a.db, NOW, ids(), &|| true), 1);
}

#[test]
fn an_older_analysis_on_the_server_does_not_replace_ours() {
    let (s, a, _) = both_with_ride();
    let ours = a.act("01A");
    let theirs = Activity { name: "Renamed".into(), ..outdated(&a, "01A") };
    // The same ride at the same time, saved by an app of before: only its analysis is older.
    let same = serde_json::to_vec(&Activity { name: ours.name.clone(), ..theirs.clone() }).unwrap();
    assert!(!apply_record(&a.db, "activity", "01A", &same).unwrap().written);
    assert_eq!(a.act("01A"), ours);
    // What else differs still comes from the server, so that devices agree.
    assert!(apply_record(&a.db, "activity", "01A", &serde_json::to_vec(&theirs).unwrap()).unwrap().written);
    assert_eq!(a.act("01A"), Activity { name: "Renamed".into(), ..ours });
    drop(s);
}
