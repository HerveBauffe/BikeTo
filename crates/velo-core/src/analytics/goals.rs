//! Rolling 7-day goals (distance, time, TSS), record `settings/goals` (D-33).

use serde::{Deserialize, Serialize};

use super::load::DayLoad;

/// Weekly targets; `None` (or ≤ 0) = no goal. Stored as `settings/goals`.
#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Goals {
    pub updated_at: i64,
    #[serde(default)]
    pub weekly_distance_km: Option<f64>,
    #[serde(default)]
    pub weekly_hours: Option<f64>,
    #[serde(default)]
    pub weekly_tss: Option<f64>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GoalKind {
    /// km
    Distance,
    /// hours (moving time)
    Time,
    /// load (TSS / hrTSS)
    Tss,
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoalProgress {
    pub kind: GoalKind,
    pub target: f64,
    pub done: f64,
    /// `done / target × 100`, not capped (over 100 when exceeded).
    pub pct: f64,
}

/// Progress on each set goal over the last 7 entries of `last7` (the rolling
/// 7 days, today included). Order: distance, time, TSS.
pub fn goal_progress(goals: &Goals, last7: &[DayLoad]) -> Vec<GoalProgress> {
    let days = &last7[last7.len().saturating_sub(7)..];
    let km = days.iter().map(|d| d.distance_m).sum::<f64>() / 1000.0;
    let hours = days.iter().map(|d| f64::from(d.moving_s)).sum::<f64>() / 3600.0;
    let tss = days.iter().map(|d| d.load).sum::<f64>();
    [
        (GoalKind::Distance, goals.weekly_distance_km, km),
        (GoalKind::Time, goals.weekly_hours, hours),
        (GoalKind::Tss, goals.weekly_tss, tss),
    ]
    .into_iter()
    .filter_map(|(kind, target, done)| {
        let target = target.filter(|t| t.is_finite() && *t > 0.0)?;
        Some(GoalProgress {
            kind,
            target,
            done,
            pct: done / target * 100.0,
        })
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analytics::Day;

    #[test]
    fn progress() {
        let mut days: Vec<DayLoad> = (0..9)
            .map(|i| DayLoad {
                date: Day(i),
                ..Default::default()
            })
            .collect();
        days[0].load = 1000.0; // older than 7 days: ignored
        days[3].distance_m = 40_000.0;
        days[3].moving_s = 5400;
        days[3].load = 80.0;
        days[8].distance_m = 20_000.0;
        days[8].moving_s = 3600;
        days[8].load = 70.0;
        let goals = Goals {
            updated_at: 1,
            weekly_distance_km: Some(120.0),
            weekly_hours: Some(5.0),
            weekly_tss: Some(300.0),
        };
        let p = goal_progress(&goals, &days);
        assert_eq!(p.len(), 3);
        assert_eq!(
            (p[0].kind, p[0].done, p[0].pct),
            (GoalKind::Distance, 60.0, 50.0)
        );
        assert_eq!(
            (p[1].kind, p[1].done, p[1].pct),
            (GoalKind::Time, 2.5, 50.0)
        );
        assert_eq!(
            (p[2].kind, p[2].done, p[2].pct),
            (GoalKind::Tss, 150.0, 50.0)
        );
        // Unset and non-positive goals are skipped; exceeding is not capped.
        let g = Goals {
            weekly_hours: Some(1.0),
            weekly_tss: Some(0.0),
            ..Default::default()
        };
        let p = goal_progress(&g, &days);
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].pct, 250.0);
        assert!(goal_progress(&Goals::default(), &days).is_empty());
        assert_eq!(goal_progress(&goals, &[])[0].done, 0.0);
    }

    #[test]
    fn serde_shape() {
        let g: Goals = serde_json::from_str(r#"{"updatedAt": 2, "weeklyHours": 6}"#).unwrap();
        assert_eq!(
            g,
            Goals {
                updated_at: 2,
                weekly_hours: Some(6.0),
                ..Default::default()
            }
        );
        let v = serde_json::to_value(goal_progress(&g, &[])).unwrap();
        assert_eq!(v[0]["kind"], "time");
    }
}
