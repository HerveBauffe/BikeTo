//! A ride against an earlier one: the same workout, else the same kind of efforts, indoors
//! with indoors.

use serde::Serialize;

use super::efforts::{Reps, same_length};
use crate::activity::Activity;

/// How far back a ride is looked for (ms): a year.
const REACH_MS: i64 = 365 * 86_400_000;
/// Efforts alike: watts within this share. Not the zone, which moves with the FTP.
const SAME_POWER: f64 = 0.12;
/// Differences under these are called the same.
const SAME_W: f64 = 3.0;
const SAME_BPM: f64 = 3.0;

/// One of the two rides.
#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RideSide {
    pub id: String,
    pub start_time: i64,
    pub name: String,
    pub moving_s: u32,
    pub avg_w: Option<f64>,
    pub avg_hr: Option<f64>,
    pub rpe: Option<u8>,
    pub reps: Option<Reps>,
}

#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Comparison {
    pub now: RideSide,
    pub then: RideSide,
    /// The difference in a sentence.
    pub says: Option<String>,
}

impl RideSide {
    pub fn new(a: &Activity, reps: Option<Reps>) -> RideSide {
        RideSide {
            id: a.id.clone(),
            start_time: a.start_time,
            name: a.name.clone(),
            moving_s: a.moving_s,
            avg_w: a.avg_power_w,
            avg_hr: a.avg_hr_bpm,
            rpe: a.rpe,
            reps,
        }
    }
}

/// The latest earlier ride with the same workout, else with efforts alike.
pub fn best_match<'a>(now: &Activity, reps: Option<&Reps>, all: &'a [Activity]) -> Option<&'a Activity> {
    let latest = |alike: &dyn Fn(&Activity) -> bool| {
        all.iter()
            .filter(|a| !a.deleted && a.id != now.id && a.sport.is_cycling())
            .filter(|a| a.sport.is_outdoor_cycling() == now.sport.is_outdoor_cycling())
            .filter(|a| a.start_time < now.start_time && now.start_time - a.start_time <= REACH_MS)
            .filter(|a| a.avg_power_w.is_some() && alike(a))
            .max_by_key(|a| a.start_time)
    };
    let name = now.workout_name.as_deref().filter(|n| !n.is_empty());
    name.and_then(|n| latest(&|a| a.workout_name.as_deref() == Some(n))).or_else(|| {
        // On the road, the efforts found in the power are the road's.
        let r = reps.filter(|_| !now.sport.is_outdoor_cycling())?;
        latest(&|a| {
            a.analysis.as_ref().and_then(|x| x.reps).is_some_and(|x| {
                same_length(x.length_s, r.length_s) && (x.watts - r.watts).abs() <= SAME_POWER * r.watts
            })
        })
    })
}

pub fn compare(now: RideSide, then: RideSide) -> Comparison {
    let says = says(&now, &then);
    Comparison { now, then, says }
}

fn says(now: &RideSide, then: &RideSide) -> Option<String> {
    let watts = |d: f64| match d {
        d if d.abs() < SAME_W => "the same power".to_string(),
        d => format!("{:.0} W {}", d.abs(), if d > 0.0 { "more" } else { "less" }),
    };
    let beats = |a: Option<f64>, b: Option<f64>| {
        a.zip(b).map(|(a, b)| match a - b {
            d if d.abs() < SAME_BPM => "the same heart rate".to_string(),
            d => format!("a heart rate {:.0} bpm {}", d.abs(), if d > 0.0 { "higher" } else { "lower" }),
        })
    };
    let mut parts = Vec::new();
    match (&now.reps, &then.reps) {
        (Some(a), Some(b)) if same_length(a.length_s, b.length_s) => {
            parts.push(match i64::from(a.count) - i64::from(b.count) {
                0 => "as many efforts".to_string(),
                d => format!("{} {} effort{}", count(d.unsigned_abs() as u32), if d > 0 { "more" } else { "fewer" }, if d.abs() > 1 { "s" } else { "" }),
            });
            parts.push(watts(a.watts - b.watts));
            parts.extend(beats(a.max_hr, b.max_hr));
        }
        // Different efforts: the averages would compare two different things.
        (Some(_), _) | (_, Some(_)) => return None,
        _ => {
            parts.push(watts(now.avg_w? - then.avg_w?));
            parts.extend(beats(now.avg_hr, then.avg_hr));
        }
    }
    Some(sentence(&parts.join(", ")))
}

/// Small numbers in words.
pub(super) fn count(n: u32) -> String {
    const WORDS: [&str; 10] = ["no", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine"];
    WORDS.get(n as usize).map_or_else(|| n.to_string(), |w| w.to_string())
}

/// `s` with a capital and a full stop.
pub(super) fn sentence(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect::<String>() + ".")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::activity::Sport;
    use crate::analytics::RideAnalysis;
    use crate::analytics::testutil::{act, d};

    fn reps(count: u32, length_s: u32, watts: f64, hr: f64) -> Reps {
        Reps { count, length_s, watts, zone: 4, max_hr: Some(hr) }
    }

    fn ride(id: &str, day: &str, r: Option<Reps>, name: Option<&str>) -> Activity {
        let mut a = act(id, d(day), Some(80.0), 3600);
        a.avg_power_w = Some(200.0);
        a.avg_hr_bpm = Some(150.0);
        a.workout_name = name.map(Into::into);
        a.analysis = Some(RideAnalysis { reps: r, ..Default::default() });
        a
    }

    #[test]
    fn the_same_workout_then_efforts_alike() {
        let six = reps(6, 180, 298.0, 188.0);
        let now = ride("now", "2026-12-22", Some(six), Some("VO2 6x3"));
        let mut all = vec![
            now.clone(),
            ride("four", "2026-11-17", Some(reps(4, 182, 302.0, 189.0)), None),
            ride("short", "2026-12-18", Some(reps(21, 40, 322.0, 185.0)), None),
            ride("weaker", "2026-12-01", Some(reps(6, 180, 250.0, 180.0)), None),
            ride("later", "2026-12-24", Some(six), None),
            ride("old", "2025-12-01", Some(six), None),
        ];
        let id = |all: &[Activity]| best_match(&now, Some(&six), all).map(|a| a.id.clone());
        assert_eq!(id(&all).as_deref(), Some("four"));
        // The same workout wins, even if older; an outdoor one doesn't count.
        all.push(ride("same", "2026-10-01", None, Some("VO2 6x3")));
        assert_eq!(id(&all).as_deref(), Some("same"));
        all.last_mut().unwrap().sport = Sport::Cycling;
        assert_eq!(id(&all).as_deref(), Some("four"));
        assert_eq!(best_match(&ride("z2", "2026-12-20", None, None), None, &all), None);
    }

    #[test]
    fn in_a_sentence() {
        let side = |r, w, hr| {
            let mut a = ride("x", "2026-12-22", None, None);
            (a.avg_power_w, a.avg_hr_bpm) = (w, hr);
            RideSide::new(&a, r)
        };
        let says = |a: RideSide, b: RideSide| compare(a, b).says;
        let r = |n, w, hr| side(Some(reps(n, 180, w, hr)), Some(200.0), Some(150.0));
        assert_eq!(says(r(6, 298.0, 188.0), r(4, 299.0, 189.0)).unwrap(), "Two more efforts, the same power, the same heart rate.");
        assert_eq!(says(r(5, 310.0, 180.0), r(6, 298.0, 188.0)).unwrap(), "One fewer effort, 12 W more, a heart rate 8 bpm lower.");
        assert_eq!(says(side(None, Some(190.0), None), side(None, Some(200.0), Some(150.0))).unwrap(), "10 W less.");
        assert_eq!(says(side(None, None, None), side(None, Some(200.0), None)), None);
        assert_eq!(says(r(6, 298.0, 188.0), side(None, Some(200.0), None)), None);
    }
}
