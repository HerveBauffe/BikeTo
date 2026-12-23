//! Whether a ride is close enough to a planned session to count as it (D-35).
//! Pure: the caller picks the candidate rides and the session's workout.

use super::{PlannedSession, SessionKind};
use crate::activity::Activity;
use crate::hr_zones::HR_ZONE_COUNT;
use crate::strength::StrengthSession;
use crate::workout::{Workout, estimate_if};
use crate::zones::{ZONE_COUNT, zone_index};

/// Zones from this index up (Z3, tempo and above) count as hard work.
const HARD_ZONE: usize = 2;
/// A zone is the workout's main zone with at least this many planned seconds...
const MAIN_MIN_S: f64 = 120.0;
/// ...and at least this share of the workout.
const MAIN_MIN_SHARE: f64 = 0.05;
/// The ride must spend this share of the planned time at or above the main zone.
const HARD_SHARE: f64 = 0.5;
/// Strength: the recording lasts at least this share of the planned duration.
const STRENGTH_MIN_DURATION: f64 = 0.5;
/// Easy sessions: the ride lasts at least this share of the planned duration...
const EASY_MIN_DURATION: f64 = 0.5;
/// ...and its intensity factor is at most the planned one plus this.
const EASY_IF_MARGIN: f64 = 0.10;
/// HR Z4, threshold. HR lags on short efforts, so without power a hard zone is checked
/// one HR zone lower, but not below this one.
const HR_THRESHOLD_ZONE: usize = 3;

/// The HR zone to check for power zone `z` when the ride has no power: one zone lower,
/// down to threshold (tempo and threshold keep their own).
fn hr_zone_for(z: usize) -> usize {
    let z = z.min(HR_ZONE_COUNT - 1);
    z.saturating_sub(1).max(z.min(HR_THRESHOLD_ZONE))
}

pub(super) fn same_name(a: &str, b: &str) -> bool {
    let (a, b) = (a.trim(), b.trim());
    !a.is_empty() && a.eq_ignore_ascii_case(b)
}

/// Planned seconds per zone, from each segment's mean target power. Segments
/// without a power target are skipped.
fn planned_zone_s(w: &Workout) -> [f64; ZONE_COUNT] {
    let mut out = [0.0; ZONE_COUNT];
    for s in w.timeline().segments() {
        let Some(a) = s.power_start else { continue };
        let b = s.power_end.unwrap_or(a);
        out[zone_index((a + b) / 2.0)] += f64::from(s.duration_s);
    }
    out
}

/// The highest hard zone with enough planned time, if any.
fn main_zone(zone_s: &[f64; ZONE_COUNT], total_s: f64) -> Option<usize> {
    let need = MAIN_MIN_S.max(total_s * MAIN_MIN_SHARE);
    (HARD_ZONE..ZONE_COUNT).rev().find(|&z| zone_s[z] >= need)
}

/// Does `a` resemble the session `s`? `workout` is the session's workout: the
/// embedded one, or the library one for `SessionKind::Library`.
pub fn resembles(s: &PlannedSession, workout: Option<&Workout>, a: &Activity) -> bool {
    if let Some(name) = a.workout_name.as_deref()
        && (same_name(name, &s.title) || workout.is_some_and(|w| same_name(name, &w.name)))
    {
        return true;
    }
    match s.kind {
        SessionKind::Event => return true,
        SessionKind::GroupRide { .. } => return a.sport.is_outdoor_cycling(),
        SessionKind::FtpTest => return false,
        SessionKind::Strength { session, .. } => {
            // Another session's recording is not this one, however long; legs are legs.
            let other = a.workout_name.as_deref().and_then(StrengthSession::from_title);
            if other.is_some_and(|o| o != session && !(o.is_legs() && session.is_legs())) {
                return false;
            }
            return f64::from(a.moving_s) >= STRENGTH_MIN_DURATION * 60.0 * f64::from(s.duration_min);
        }
        _ => {}
    }
    let Some(w) = workout else { return false };
    let total_s = f64::from(w.total_duration_s());
    if total_s <= 0.0 {
        return false;
    }
    let planned = planned_zone_s(w);
    let Some(z) = main_zone(&planned, total_s) else {
        let planned_if = estimate_if(w);
        let has_zones = a
            .analysis
            .as_ref()
            .is_some_and(|an| an.zone_s.is_some() || an.hr_zone_s.is_some());
        // A ride with no intensity data at all never matches by itself.
        if a.intensity_factor.is_none() && !has_zones {
            return false;
        }
        return f64::from(a.moving_s) >= EASY_MIN_DURATION * total_s
            && a.intensity_factor.is_none_or(|i| i <= planned_if + EASY_IF_MARGIN);
    };
    let need = HARD_SHARE * planned[z..].iter().sum::<f64>();
    let Some(an) = a.analysis.as_ref() else { return false };
    let ridden: u32 = if let Some(zs) = an.zone_s {
        zs[z..].iter().sum()
    } else if let Some(hz) = an.hr_zone_s {
        hz[hr_zone_for(z)..].iter().sum()
    } else {
        return false;
    };
    f64::from(ridden) >= need
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::activity::Sport;
    use crate::analytics::Day;
    use crate::analytics::RideAnalysis;
    use crate::analytics::testutil::act;
    use crate::plan::{GroupFeel, Role};
    use crate::workout::Block;

    fn session(kind: SessionKind, title: &str) -> PlannedSession {
        let date = Day::parse("2026-12-16").unwrap();
        PlannedSession {
            id: "s".into(),
            updated_at: 1,
            deleted: false,
            plan_id: None,
            date,
            planned_date: date,
            role: Role::Key,
            kind,
            title: title.into(),
            duration_min: 60,
            target_tss: 60.0,
            intensity: 4,
            workout: None,
            format_id: None,
            skipped: false,
            activity_id: None,
            eased_from: None,
            pinned: false,
            auto_note: None,
            for_event: None,
            asked_tss: None,
            refused: Vec::new(),
            feedback: None,
        }
    }

    fn workout_session(w: &Workout) -> PlannedSession {
        session(
            SessionKind::Workout { workout_kind: crate::generator::WorkoutKind::Vo2max },
            &w.name,
        )
    }

    fn vo2() -> Workout {
        Workout {
            name: "VO2 5x3".into(),
            blocks: vec![
                Block::steady(600, 0.55),
                Block::intervals(5, 180, 1.15, 180, 0.5),
                Block::steady(300, 0.5),
            ],
            ..Default::default()
        }
    }

    fn endurance() -> Workout {
        Workout {
            name: "Endurance".into(),
            blocks: vec![Block::steady(5400, 0.65), Block::intervals(6, 10, 1.5, 50, 0.5)],
            ..Default::default()
        }
    }

    fn ride(moving_s: u32, if_: Option<f64>, zone_s: Option<[u32; 6]>) -> Activity {
        let mut a = act("r", Day::parse("2026-12-16").unwrap(), Some(50.0), moving_s);
        a.intensity_factor = if_;
        a.analysis = Some(RideAnalysis { zone_s, ..Default::default() });
        a
    }

    #[test]
    fn vo2_not_matched_by_easy_group_ride() {
        let w = vo2();
        let a = ride(7200, Some(0.55), Some([3000, 4000, 200, 0, 0, 0]));
        assert!(!resembles(&workout_session(&w), Some(&w), &a));
    }

    #[test]
    fn vo2_matched_by_ride_with_enough_z5() {
        let w = vo2();
        let a = ride(5400, Some(0.8), Some([2000, 2000, 500, 400, 480, 20]));
        assert!(resembles(&workout_session(&w), Some(&w), &a));
        // Just under half of the planned 900 s at Z5+.
        let a = ride(5400, Some(0.8), Some([2000, 2000, 500, 400, 440, 0]));
        assert!(!resembles(&workout_session(&w), Some(&w), &a));
    }

    #[test]
    fn name_match_wins() {
        let w = vo2();
        let mut a = ride(3600, None, None);
        a.analysis = None;
        a.workout_name = Some("  vo2 5X3 ".into());
        assert!(resembles(&workout_session(&w), Some(&w), &a));
    }

    #[test]
    fn endurance_with_sprint_drills_is_easy() {
        let w = endurance();
        let s = workout_session(&w);
        assert!(resembles(&s, Some(&w), &ride(3600, Some(0.62), None)));
        assert!(!resembles(&s, Some(&w), &ride(1800, Some(0.62), None)));
        assert!(!resembles(&s, Some(&w), &ride(5400, Some(0.85), None)));
    }

    #[test]
    fn easy_no_data_no_match() {
        let w = endurance();
        let s = workout_session(&w);
        let mut a = ride(5400, None, None);
        assert!(!resembles(&s, Some(&w), &a));
        a.analysis = None;
        assert!(!resembles(&s, Some(&w), &a));
    }

    #[test]
    fn easy_hr_only_ride_matches_on_length() {
        let w = endurance();
        let s = workout_session(&w);
        let mut a = ride(4000, None, None);
        a.analysis = Some(RideAnalysis {
            hr_zone_s: Some([1000, 3000, 0, 0, 0]),
            ..Default::default()
        });
        assert!(resembles(&s, Some(&w), &a));
        a.moving_s = 1000;
        assert!(!resembles(&s, Some(&w), &a));
    }

    #[test]
    fn workout_session_without_workout_is_false() {
        let s = workout_session(&endurance());
        assert!(!resembles(&s, None, &ride(5400, Some(0.6), Some([0, 5400, 0, 0, 0, 0]))));
    }

    #[test]
    fn no_power_uses_hr_zones() {
        let w = vo2();
        let mut a = ride(5400, None, None);
        a.analysis = Some(RideAnalysis {
            hr_zone_s: Some([1000, 1000, 500, 600, 500]),
            ..Default::default()
        });
        assert!(resembles(&workout_session(&w), Some(&w), &a));
        a.analysis = Some(RideAnalysis {
            hr_zone_s: Some([3000, 2000, 300, 100, 0]),
            ..Default::default()
        });
        assert!(!resembles(&workout_session(&w), Some(&w), &a));
    }

    #[test]
    fn hr_only_vo2_counts_threshold_hr() {
        // VO2 intervals mostly show as HR Z4: 500 s at Z4+ is over half the planned 900 s.
        let w = vo2();
        let mut a = ride(5400, None, None);
        a.analysis = Some(RideAnalysis {
            hr_zone_s: Some([1000, 1000, 500, 400, 100]),
            ..Default::default()
        });
        assert!(resembles(&workout_session(&w), Some(&w), &a));
        // Tempo HR alone is not enough.
        a.analysis = Some(RideAnalysis {
            hr_zone_s: Some([1000, 1000, 2000, 300, 100]),
            ..Default::default()
        });
        assert!(!resembles(&workout_session(&w), Some(&w), &a));
    }

    #[test]
    fn hr_zone_for_power_zone() {
        // Z3 tempo and Z4 threshold keep their HR zone; VO2 and above drop to HR Z4.
        assert_eq!([2, 3, 4, 5].map(hr_zone_for), [2, 3, 3, 3]);
    }

    #[test]
    fn no_data_no_match() {
        let w = vo2();
        let mut a = ride(5400, None, None);
        assert!(!resembles(&workout_session(&w), Some(&w), &a));
        a.analysis = None;
        assert!(!resembles(&workout_session(&w), Some(&w), &a));
    }

    #[test]
    fn group_ride_needs_outdoor() {
        let s = session(SessionKind::GroupRide { feel: GroupFeel::Hard }, "Group");
        let mut a = ride(3600, None, None);
        a.sport = Sport::IndoorCycling;
        assert!(!resembles(&s, None, &a));
        a.sport = Sport::Cycling;
        assert!(resembles(&s, None, &a));
    }

    #[test]
    fn event_any_ride() {
        let s = session(SessionKind::Event, "Race");
        assert!(resembles(&s, None, &ride(600, None, None)));
    }

    #[test]
    fn ftp_test_name_only() {
        let s = session(SessionKind::FtpTest, "Ramp test");
        let mut a = ride(3600, Some(1.0), Some([0, 0, 0, 0, 3000, 600]));
        assert!(!resembles(&s, None, &a));
        a.workout_name = Some("ramp test".into());
        assert!(resembles(&s, None, &a));
    }
}
