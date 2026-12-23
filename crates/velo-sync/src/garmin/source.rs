//! What the sync needs from Garmin, as a trait: [`Client`] talks to Garmin Connect,
//! tests use a fake (`fake::FakeSource` with the `test-util` feature).

use super::client::q;
use super::model::{GarminThresholds, parse_ftp, parse_lthr, parse_max_hr, fit_from_zip, parse_activity_list, parse_gear_activities, parse_gear_list, parse_readiness, parse_weights, parse_workout_list, Readiness, RemoteActivity, RemoteGear, RemoteWorkout, WeighIn};
use super::{Client, Error, Result};
use serde_json::{json, Value};
use std::future::Future;

/// A 404 on a removal means the rider already removed it in Garmin Connect: done.
pub fn gone_is_ok(r: Result<()>) -> Result<()> {
    match r {
        Err(Error::Http { status: 404, .. }) => Ok(()),
        other => other,
    }
}

/// Garmin Connect as the sync sees it. Dates are `"YYYY-MM-DD"`.
pub trait GarminSource: Send {
    /// A page of the activity list, newest first.
    fn activities(&mut self, start: u32, limit: u32) -> impl Future<Output = Result<Vec<RemoteActivity>>> + Send;
    /// The original FIT file (unzipped).
    fn fit(&mut self, id: i64) -> impl Future<Output = Result<Vec<u8>>> + Send;
    /// The rider's bikes (D-60).
    fn gear(&mut self) -> impl Future<Output = Result<Vec<RemoteGear>>> + Send;
    /// Ids of the activities done with a bike, a page at a time, newest first.
    fn gear_activities(&mut self, uuid: &str, start: u32, limit: u32) -> impl Future<Output = Result<Vec<i64>>> + Send;
    fn weights(&mut self, from: &str, to: &str) -> impl Future<Output = Result<Vec<WeighIn>>> + Send;
    fn readiness(&mut self, day: &str) -> impl Future<Output = Result<Option<Readiness>>> + Send;
    /// FTP, LTHR and max HR (D-51). One failing endpoint leaves its value `None`; only an
    /// auth error fails the call.
    fn thresholds(&mut self) -> impl Future<Output = Result<GarminThresholds>> + Send;
    /// A page of the rider's own workouts.
    fn workouts(&mut self, start: u32, limit: u32) -> impl Future<Output = Result<Vec<RemoteWorkout>>> + Send;
    fn create_workout(&mut self, body: &Value) -> impl Future<Output = Result<i64>> + Send;
    fn update_workout(&mut self, id: i64, body: &Value) -> impl Future<Output = Result<()>> + Send;
    /// A workout already gone counts as deleted.
    fn delete_workout(&mut self, id: i64) -> impl Future<Output = Result<()>> + Send;
    fn schedule(&mut self, workout_id: i64, date: &str) -> impl Future<Output = Result<i64>> + Send;
    /// A schedule already gone counts as removed.
    fn unschedule(&mut self, schedule_id: i64) -> impl Future<Output = Result<()>> + Send;
}

/// The structure of an answer (key names, no values): the first-pull log must not carry
/// the account's personal data (`user-settings` holds birth date, weight, ...).
pub(super) fn shape(v: &Value) -> String {
    match v {
        Value::Object(o) => {
            let mut keys: Vec<&str> = o.keys().map(String::as_str).collect();
            keys.sort_unstable();
            format!("object with keys [{}]", keys.join(", "))
        }
        Value::Array(a) => format!("array of {}{}", a.len(), a.first().map_or(String::new(), |f| format!(", first is {}", shape(f)))),
        Value::Null => "null".into(),
        _ => "a plain value".into(),
    }
}

/// The FIT file of a download, see [`fit_from_zip`].
pub(crate) fn fit_download(bytes: &[u8]) -> Result<Vec<u8>> {
    fit_from_zip(bytes).map_err(Error::NoFit)
}

impl GarminSource for Client {
    async fn activities(&mut self, start: u32, limit: u32) -> Result<Vec<RemoteActivity>> {
        let v = self.get_json(&format!("/activitylist-service/activities/search/activities?start={start}&limit={limit}")).await?;
        Ok(parse_activity_list(&v))
    }

    async fn fit(&mut self, id: i64) -> Result<Vec<u8>> {
        let bytes = self.get_bytes(&format!("/download-service/files/activity/{id}")).await?;
        fit_download(&bytes)
    }

    async fn gear(&mut self) -> Result<Vec<RemoteGear>> {
        let me = self.get_json("/userprofile-service/socialProfile").await?;
        let id = me["profileId"].as_i64().ok_or_else(|| Error::Net("Garmin did not say who is signed in".into()))?;
        let v = self.get_json(&format!("/gear-service/gear/filterGear?userProfilePk={id}")).await?;
        parse_gear_list(&v)
    }

    async fn gear_activities(&mut self, uuid: &str, start: u32, limit: u32) -> Result<Vec<i64>> {
        let v = self.get_json(&format!("/activitylist-service/activities/{}/gear?start={start}&limit={limit}", q(uuid))).await?;
        parse_gear_activities(&v)
    }

    async fn weights(&mut self, from: &str, to: &str) -> Result<Vec<WeighIn>> {
        let v = self.get_json(&format!("/weight-service/weight/dateRange?startDate={}&endDate={}", q(from), q(to))).await?;
        Ok(parse_weights(&v))
    }

    async fn readiness(&mut self, day: &str) -> Result<Option<Readiness>> {
        let v = self.get_json(&format!("/metrics-service/metrics/trainingreadiness/{}", q(day))).await?;
        Ok(parse_readiness(&v, day))
    }

    async fn thresholds(&mut self) -> Result<GarminThresholds> {
        fn keep(r: Result<Value>, name: &str, raw: &mut Vec<String>) -> Result<Option<Value>> {
            match r {
                Ok(v) => {
                    raw.push(format!("{name}: {}", shape(&v)));
                    Ok(Some(v))
                }
                Err(e) if e.is_auth() => Err(e),
                Err(e) => {
                    raw.push(format!("{name}: {e}"));
                    Ok(None)
                }
            }
        }
        let mut t = GarminThresholds::default();
        let r = self.get_json("/biometric-service/biometric/latestFunctionalThresholdPower/CYCLING").await;
        if let Some(v) = keep(r, "ftp", &mut t.raw)? {
            (t.ftp_w, t.ftp_day) = parse_ftp(&v);
        }
        let r = self.get_json("/userprofile-service/userprofile/user-settings").await;
        if let Some(v) = keep(r, "lthr", &mut t.raw)? {
            t.lthr_bpm = parse_lthr(&v);
        }
        let r = self.get_json("/biometric-service/heartRateZones").await;
        if let Some(v) = keep(r, "maxHr", &mut t.raw)? {
            t.max_hr = parse_max_hr(&v);
        }
        Ok(t)
    }

    async fn workouts(&mut self, start: u32, limit: u32) -> Result<Vec<RemoteWorkout>> {
        let v = self
            .get_json(&format!("/workout-service/workouts?start={start}&limit={limit}&myWorkoutsOnly=true&sharedWorkoutsOnly=false"))
            .await?;
        Ok(parse_workout_list(&v))
    }

    async fn create_workout(&mut self, body: &Value) -> Result<i64> {
        let v = self.post_json("/workout-service/workout", body).await?;
        v["workoutId"].as_i64().ok_or_else(|| Error::Net("Garmin did not return the new workout's id".into()))
    }

    async fn update_workout(&mut self, id: i64, body: &Value) -> Result<()> {
        let mut body = body.clone();
        if let Some(o) = body.as_object_mut() {
            o.insert("workoutId".into(), id.into());
        }
        self.put_json(&format!("/workout-service/workout/{id}"), &body).await
    }

    async fn delete_workout(&mut self, id: i64) -> Result<()> {
        gone_is_ok(self.delete(&format!("/workout-service/workout/{id}")).await)
    }

    async fn schedule(&mut self, workout_id: i64, date: &str) -> Result<i64> {
        let v = self.post_json(&format!("/workout-service/schedule/{workout_id}"), &json!({ "date": date })).await?;
        v["workoutScheduleId"].as_i64().ok_or_else(|| Error::Net("Garmin did not return the schedule id".into()))
    }

    async fn unschedule(&mut self, schedule_id: i64) -> Result<()> {
        gone_is_ok(self.delete(&format!("/workout-service/schedule/{schedule_id}")).await)
    }
}

/// An in-memory Garmin for tests: activities, FIT files, weigh-ins, readiness, and
/// the workouts and schedules the sync creates. `fail` makes calls fail by name.
#[cfg(any(test, feature = "test-util"))]
pub mod fake {
    use super::*;
    use std::collections::BTreeMap;

    #[derive(Default, Debug)]
    pub struct FakeSource {
        /// Newest first, as Garmin lists them.
        pub activities: Vec<RemoteActivity>,
        pub fits: BTreeMap<i64, Vec<u8>>,
        /// Gear uuid → the activities done with it, newest first.
        pub gear: BTreeMap<String, Vec<i64>>,
        pub weights: Vec<WeighIn>,
        pub readiness: BTreeMap<String, Readiness>,
        pub thresholds: GarminThresholds,
        pub workouts: BTreeMap<i64, Value>,
        /// schedule id → (workout id, date).
        pub schedules: BTreeMap<i64, (i64, String)>,
        /// Method name → error returned by every call of that method.
        pub fail: BTreeMap<&'static str, Error>,
        /// Activity id → error returned when its FIT file is downloaded.
        pub fit_errors: BTreeMap<i64, Error>,
        /// Calls, in order (`"name arg"`).
        pub calls: Vec<String>,
        pub next_id: i64,
    }

    impl FakeSource {
        fn id(&mut self) -> i64 {
            self.next_id += 1;
            1_000 + self.next_id
        }

        fn call(&mut self, name: &'static str, arg: impl std::fmt::Display) -> Result<()> {
            self.calls.push(format!("{name} {arg}"));
            match self.fail.get(name) {
                Some(e) => Err(e.clone()),
                None => Ok(()),
            }
        }

        fn not_found() -> Error {
            Error::Http { status: 404, message: "not found".into() }
        }
    }

    impl GarminSource for FakeSource {
        async fn activities(&mut self, start: u32, limit: u32) -> Result<Vec<RemoteActivity>> {
            self.call("activities", start)?;
            Ok(self.activities.iter().skip(start as usize).take(limit as usize).cloned().collect())
        }

        async fn fit(&mut self, id: i64) -> Result<Vec<u8>> {
            self.call("fit", id)?;
            if let Some(e) = self.fit_errors.get(&id) {
                return Err(e.clone());
            }
            self.fits.get(&id).cloned().ok_or_else(Self::not_found)
        }

        async fn gear(&mut self) -> Result<Vec<RemoteGear>> {
            self.call("gear", "")?;
            Ok(self.gear.keys().map(|u| RemoteGear { uuid: u.clone(), name: format!("Bike {u}"), retired: false }).collect())
        }

        async fn gear_activities(&mut self, uuid: &str, start: u32, limit: u32) -> Result<Vec<i64>> {
            self.call("gear_activities", format!("{uuid} {start}"))?;
            let l = self.gear.get(uuid).ok_or_else(Self::not_found)?;
            Ok(l.iter().skip(start as usize).take(limit as usize).copied().collect())
        }

        async fn weights(&mut self, from: &str, to: &str) -> Result<Vec<WeighIn>> {
            self.call("weights", format!("{from}..{to}"))?;
            Ok(self.weights.iter().filter(|w| w.day.as_str() >= from && w.day.as_str() <= to).cloned().collect())
        }

        async fn readiness(&mut self, day: &str) -> Result<Option<Readiness>> {
            self.call("readiness", day)?;
            Ok(self.readiness.get(day).cloned())
        }

        async fn thresholds(&mut self) -> Result<GarminThresholds> {
            self.call("thresholds", "")?;
            Ok(self.thresholds.clone())
        }

        async fn workouts(&mut self, start: u32, limit: u32) -> Result<Vec<RemoteWorkout>> {
            self.call("workouts", start)?;
            Ok(self
                .workouts
                .iter()
                .skip(start as usize)
                .take(limit as usize)
                .map(|(&id, w)| RemoteWorkout {
                    id,
                    name: w["workoutName"].as_str().unwrap_or_default().to_string(),
                    description: w["description"].as_str().unwrap_or_default().to_string(),
                })
                .collect())
        }

        async fn create_workout(&mut self, body: &Value) -> Result<i64> {
            self.call("create_workout", body["workoutName"].as_str().unwrap_or_default())?;
            let id = self.id();
            self.workouts.insert(id, body.clone());
            Ok(id)
        }

        async fn update_workout(&mut self, id: i64, body: &Value) -> Result<()> {
            self.call("update_workout", id)?;
            match self.workouts.get_mut(&id) {
                Some(w) => {
                    *w = body.clone();
                    Ok(())
                }
                None => Err(Self::not_found()),
            }
        }

        async fn delete_workout(&mut self, id: i64) -> Result<()> {
            self.call("delete_workout", id)?;
            self.workouts.remove(&id);
            self.schedules.retain(|_, (w, _)| *w != id);
            Ok(())
        }

        async fn schedule(&mut self, workout_id: i64, date: &str) -> Result<i64> {
            self.call("schedule", format!("{workout_id} {date}"))?;
            if !self.workouts.contains_key(&workout_id) {
                return Err(Self::not_found());
            }
            let id = self.id();
            self.schedules.insert(id, (workout_id, date.to_string()));
            Ok(id)
        }

        async fn unschedule(&mut self, schedule_id: i64) -> Result<()> {
            self.call("unschedule", schedule_id)?;
            self.schedules.remove(&schedule_id);
            Ok(())
        }
    }
}
