//! What a ride and a training block taught (the logic is in `velo_core::analytics`): the
//! efforts of a ride, the earlier ride it compares with and its verdict; the review of the
//! blocks that are over. Reads only: nothing here changes the plan.

use crate::analytics::{blocking, ensure_backfill, planned_fit};
use crate::storage::{self, Db};
use serde::Serialize;
use tauri::{AppHandle, Manager};
use velo_core::activity::Activity;
use velo_core::analytics::block::{self, BlockReview};
use velo_core::analytics::compare::{Comparison, RideSide, best_match, compare};
use velo_core::analytics::efforts::{self, EffortSource, Efforts};
use velo_core::analytics::verdict::{Verdict, VerdictInput, verdict};
use velo_core::analytics::{CurvePoint, Day, aerobic, fit_import, power_curve_between};
use velo_core::plan::{PlannedSession, SessionKind};

type Result<T> = std::result::Result<T, String>;

/// `ride_insight` result; every part is missing when there is nothing to say.
#[derive(Clone, PartialEq, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RideInsight {
    pub efforts: Option<Efforts>,
    pub comparison: Option<Comparison>,
    pub verdict: Option<Verdict>,
}

/// A ride's efforts and the time (s) and TSS planned for it.
#[derive(Default)]
struct Ridden {
    efforts: Option<Efforts>,
    planned: Option<(u32, f64)>,
    /// A test isn't judged: its result is the FTP.
    test: bool,
}

fn ridden(db: &Db, a: &Activity, tz: i32) -> Result<Ridden> {
    let p = planned_fit(db, &a.id, tz)?;
    let session = p.session_id.as_deref().and_then(|id| crate::plan::get_session(&db.conn(), id).ok());
    if session.as_ref().is_some_and(|s| matches!(s.kind, SessionKind::FtpTest)) {
        return Ok(Ridden { test: true, ..Default::default() });
    }
    let planned = session.map(|s| (s.duration_min * 60, s.target_tss));
    if let Some(w) = p.workout {
        // An easy workout has no efforts, whatever a hill did to it.
        return Ok(Ridden { efforts: w.efforts, planned, test: false });
    }
    let found = a.ftp_w.and_then(|ftp| {
        let d = fit_import::decode(&std::fs::read(storage::fit_path(db.dir(), &a.id)).ok()?).ok()?;
        d.samples.iter().any(|s| s.power_w.is_some()).then_some(())?;
        let power: Vec<f64> = d.samples.iter().map(|s| s.power_w.unwrap_or(0.0).max(0.0)).collect();
        let hr: Vec<Option<f64>> = d.samples.iter().map(|s| s.hr_bpm.filter(|h| *h > 0).map(f64::from)).collect();
        efforts::find(&power, &hr, &d.laps, ftp, a.sport.is_outdoor_cycling())
    });
    Ok(Ridden { efforts: found, planned, test: false })
}

fn side(a: &Activity, r: &Ridden) -> RideSide {
    let set = r.efforts.as_ref().filter(|e| e.is_set() && !(a.sport.is_outdoor_cycling() && e.source == EffortSource::Power));
    let reps = set.zip(a.ftp_w).and_then(|(e, ftp)| e.reps(ftp));
    RideSide::new(a, reps)
}

fn get(db: &Db, id: &str) -> Result<Activity> {
    storage::get::<Activity>(&db.conn(), id)?.filter(|a| !a.deleted).ok_or_else(|| "Activity not found".into())
}

pub fn insight_for(db: &Db, id: &str, tz: i32) -> Result<RideInsight> {
    let a = get(db, id)?;
    if !a.sport.is_cycling() {
        return Ok(RideInsight::default());
    }
    let r = ridden(db, &a, tz)?;
    if r.test {
        return Ok(RideInsight::default());
    }
    let (all, th) = {
        let conn = db.conn();
        (storage::list::<Activity>(&conn)?, crate::thresholds::snapshot(&conn))
    };
    let now = side(&a, &r);
    let comparison = match best_match(&a, now.reps.as_ref(), &all) {
        // An earlier ride that can't be read takes nothing from this one.
        Some(b) => ridden(db, b, tz)
            .inspect_err(|e| log::warn!("ride_insight: cannot compare with {}: {e}", b.id))
            .ok()
            .map(|r| compare(now, side(b, &r))),
        None => None,
    }
    // The two rides turn out to be different things.
    .filter(|c| c.says.is_some());
    let day = Day::of_ms(a.start_time, tz);
    let usual = aerobic::level(&all, tz, day, !a.sport.is_outdoor_cycling(), Some(&a.id))
        // today's reference, as on Progress
        .zip(th.hr_profile_at(Day::of_ms(storage::now_ms(), tz)).map(|hr| aerobic::reference_bpm(&hr)));
    let v = verdict(&VerdictInput {
        activity: &a,
        efforts: r.efforts.as_ref(),
        planned: r.planned,
        comparison: comparison.as_ref(),
        usual,
    });
    Ok(RideInsight { efforts: r.efforts, comparison, verdict: v })
}

#[tauri::command]
pub async fn ride_insight(app: AppHandle, id: String, tz_offset_min: i32) -> Result<RideInsight> {
    blocking(app, move |app| {
        ensure_backfill(app);
        insight_for(&app.state::<Db>(), &id, tz_offset_min)
    })
    .await
}

fn compare_for(db: &Db, id: &str, other: &str, tz: i32) -> Result<Comparison> {
    let (a, b) = (get(db, id)?, get(db, other)?);
    Ok(compare(side(&a, &ridden(db, &a, tz)?), side(&b, &ridden(db, &b, tz)?)))
}

/// The ride against one the rider picked.
#[tauri::command]
pub async fn ride_compare(app: AppHandle, id: String, other: String, tz_offset_min: i32) -> Result<Comparison> {
    blocking(app, move |app| compare_for(&app.state::<Db>(), &id, &other, tz_offset_min)).await
}

/// The best power per duration from `from` to `to`, both included; `None` = no limit.
#[tauri::command]
pub async fn power_curve_period(app: AppHandle, from: Option<Day>, to: Option<Day>, tz_offset_min: i32) -> Result<Vec<CurvePoint>> {
    blocking(app, move |app| {
        ensure_backfill(app);
        let acts = storage::list::<Activity>(&app.state::<Db>().conn())?;
        Ok(power_curve_between(&acts, from.map(|d| d.start_ms(tz_offset_min)), to.map(|d| d.shift(1).start_ms(tz_offset_min))))
    })
    .await
}

fn reviews_for(db: &Db, now_ms: i64, tz: i32) -> Result<Vec<BlockReview>> {
    let conn = db.conn();
    let Some(plan) = crate::plan::active_plan(&conn)? else { return Ok(Vec::new()) };
    let acts = storage::list::<Activity>(&conn)?;
    let sessions: Vec<PlannedSession> = storage::list(&conn)?;
    let today = Day::of_ms(now_ms, tz);
    let hr = crate::thresholds::snapshot(&conn).hr_profile_at(today);
    drop(conn);
    Ok(block::reviews(&plan.weeks, &sessions, &acts, tz, today, hr.as_ref()))
}

/// The finished blocks of the active plan, oldest first.
#[tauri::command]
pub async fn block_reviews(app: AppHandle, tz_offset_min: i32) -> Result<Vec<BlockReview>> {
    blocking(app, move |app| {
        ensure_backfill(app);
        reviews_for(&app.state::<Db>(), storage::now_ms(), tz_offset_min)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{DAY_MS, NOW, activity, endurance, new_activity, sample, session, store_with_fit, test_db};
    use velo_core::activity::{NewActivity, Source, Sport};
    use velo_core::ride::Sample;

    /// A stored indoor ride: ten easy minutes, then `n` × 3 min at `w` with 3 min easy.
    fn store_reps(db: &Db, id: &str, start: i64, n: usize, w: f64) -> Activity {
        let watts: Vec<f64> = std::iter::repeat_n(120.0, 600)
            .chain((0..n).flat_map(|_| std::iter::repeat_n(w, 180).chain(std::iter::repeat_n(110.0, 180))))
            .collect();
        let samples: Vec<Sample> = watts.iter().enumerate().map(|(t, &w)| Sample { power_w: Some(w), ..sample(t as u32) }).collect();
        let a = Activity::from_samples(NewActivity { ftp_w: Some(250.0), ..new_activity(id, Sport::IndoorCycling, Source::App, start) }, &samples).unwrap();
        storage::put(&db.conn(), &a).unwrap();
        storage::write_atomic(&storage::fit_path(db.dir(), id), &velo_core::fit::encode_activity(&a, &samples, start)).unwrap();
        a
    }

    #[test]
    fn a_ride_its_efforts_and_the_one_before() {
        let db = test_db();
        store_reps(&db, "before", NOW - 30 * DAY_MS, 4, 270.0);
        store_reps(&db, "now", NOW, 6, 272.0);
        let i = insight_for(&db, "now", 0).unwrap();
        let e = i.efforts.unwrap();
        assert_eq!((e.source, e.main.len()), (EffortSource::Power, 6));
        let c = i.comparison.unwrap();
        assert_eq!((c.then.id.as_str(), c.then.reps.unwrap().count), ("before", 4));
        assert!(c.says.unwrap().starts_with("Two more efforts, the same power"));
        assert!(i.verdict.unwrap().headline.starts_with("6 × 3 min at 27"));
        // Picked by hand, the other way round.
        assert!(compare_for(&db, "before", "now", 0).unwrap().says.unwrap().starts_with("Two fewer efforts"));
        assert!(compare_for(&db, "now", "gone", 0).is_err());
    }

    #[test]
    fn nothing_to_say() {
        let db = test_db();
        // No file (synced without it), another sport, a test.
        storage::put(&db.conn(), &activity("nofile", Sport::IndoorCycling, Source::App, NOW)).unwrap();
        store_with_fit(&db, &activity("run", Sport::Running, Source::Garmin, NOW));
        storage::put(&db.conn(), &session("s1", Day::of_ms(NOW, 0), SessionKind::FtpTest)).unwrap();
        let test = Activity { session_id: Some("s1".into()), ..store_reps(&db, "test", NOW, 5, 270.0) };
        storage::put(&db.conn(), &test).unwrap();
        for id in ["nofile", "run", "test"] {
            assert_eq!(insight_for(&db, id, 0).unwrap(), RideInsight::default(), "{id}");
        }
        assert!(insight_for(&db, "gone", 0).is_err());
    }

    #[test]
    fn a_planned_easy_ride_is_judged_on_its_load() {
        let db = test_db();
        storage::put(&db.conn(), &session("s1", Day::of_ms(NOW, 0), endurance())).unwrap();
        let a = Activity { session_id: Some("s1".into()), tss: Some(50.0), ..activity("a", Sport::Cycling, Source::Garmin, NOW) };
        store_with_fit(&db, &a);
        assert_eq!(insight_for(&db, "a", 0).unwrap().verdict.unwrap().headline, "As planned.");
    }

    #[test]
    fn blocks_need_a_plan() {
        let db = test_db();
        assert!(reviews_for(&db, NOW, 0).unwrap().is_empty());
    }
}
