//! Load insights (D-57): each load metric of the dashboard judged against its
//! optimal range. Strain has no universal range, so it is compared with the
//! rider's own last 12 weeks. The words shown for each status live in the frontend.

use serde::{Deserialize, Serialize};

use super::dashboard::Dashboard;
use super::load::{DayLoad, FormBand, MONOTONY_HIGH, strain};

/// 7-day blocks before the current one that make the strain reference.
pub const STRAIN_BLOCKS: usize = 12;
/// Fewer loaded blocks than this: no strain reference.
pub const STRAIN_MIN_BLOCKS: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Metric {
    Form,
    Ramp,
    Monotony,
    Strain,
    RestDays,
}

/// `Low` to `High` is about how much load the metric shows, not its number:
/// a very negative form and a week without rest days are both `High`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Low,
    Good,
    Caution,
    High,
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Insight {
    pub metric: Metric,
    /// `None` when the metric can't be computed (e.g. monotony of an empty week).
    pub value: Option<f64>,
    /// What the value is judged against, for strain only (the rider's usual week).
    pub reference: Option<f64>,
    /// Form only: Form % going into today, the number the status is judged on.
    pub pct: Option<f64>,
    /// `None` without a value, or for strain without a reference.
    pub status: Option<Status>,
}

pub fn form_status(band: FormBand) -> Status {
    match band {
        FormBand::Transition | FormBand::Fresh | FormBand::Neutral => Status::Low,
        FormBand::Optimal => Status::Good,
        FormBand::Overreaching => Status::High,
    }
}

/// CTL change per week: 0–5 good, up to 8 caution.
pub fn ramp_status(ctl_per_week: f64) -> Status {
    if ctl_per_week < 0.0 {
        Status::Low
    } else if ctl_per_week <= 5.0 {
        Status::Good
    } else if ctl_per_week <= 8.0 {
        Status::Caution
    } else {
        Status::High
    }
}

/// Under 1.5 good, up to 2.0 caution.
pub fn monotony_status(m: f64) -> Status {
    if m < 1.5 {
        Status::Good
    } else if m <= MONOTONY_HIGH {
        Status::Caution
    } else {
        Status::High
    }
}

/// The rider's usual strain: the mean over the 12 whole 7-day blocks before the
/// current 7 days, leaving out blocks without load. `days` ends today. `None`
/// with fewer than 4 loaded blocks.
pub fn strain_reference(days: &[DayLoad]) -> Option<f64> {
    let before = &days[..days.len().saturating_sub(7)];
    let strains: Vec<f64> = before
        .rchunks_exact(7)
        .take(STRAIN_BLOCKS)
        .filter_map(strain)
        .collect();
    (strains.len() >= STRAIN_MIN_BLOCKS).then(|| strains.iter().sum::<f64>() / strains.len() as f64)
}

/// Ratio to the reference: 0.8–1.2 good, up to 1.5 caution.
pub fn strain_status(strain: f64, reference: f64) -> Status {
    let ratio = strain / reference;
    if ratio < 0.8 {
        Status::Low
    } else if ratio <= 1.2 {
        Status::Good
    } else if ratio <= 1.5 {
        Status::Caution
    } else {
        Status::High
    }
}

/// Rest days in the last 7: 1 or 2 is good.
pub fn rest_status(last7: u32) -> Status {
    match last7 {
        0 => Status::High,
        1 | 2 => Status::Good,
        _ => Status::Low,
    }
}

/// One insight per [`Metric`], in order. `days` is the daily load series ending today.
pub fn insights(dash: &Dashboard, days: &[DayLoad]) -> Vec<Insight> {
    let form = dash.form.as_ref();
    let reference = strain_reference(days);
    let make = |metric, value, status| Insight {
        metric,
        value,
        reference: None,
        pct: None,
        status,
    };
    vec![
        Insight {
            pct: form.map(|f| f.form_pct),
            ..make(
                Metric::Form,
                form.map(|f| f.tsb),
                form.map(|f| form_status(f.band)),
            )
        },
        make(
            Metric::Ramp,
            form.map(|f| f.ramp_per_week),
            form.map(|f| ramp_status(f.ramp_per_week)),
        ),
        make(
            Metric::Monotony,
            dash.monotony,
            dash.monotony.map(monotony_status),
        ),
        Insight {
            reference,
            ..make(
                Metric::Strain,
                dash.strain,
                dash.strain.zip(reference).map(|(s, r)| strain_status(s, r)),
            )
        },
        make(
            Metric::RestDays,
            Some(f64::from(dash.rest.last7)),
            Some(rest_status(dash.rest.last7)),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analytics::load::strain;
    use crate::analytics::testutil::load_days as days;

    /// A week with two rides of `x`.
    fn week(x: f64) -> [f64; 7] {
        [x, 0.0, 0.0, x, 0.0, 0.0, 0.0]
    }

    #[test]
    fn insight_status_edges() {
        fn check<T: Copy + std::fmt::Debug>(status: impl Fn(T) -> Status, cases: &[(T, Status)]) {
            for &(value, expected) in cases {
                assert_eq!(status(value), expected, "{value:?}");
            }
        }
        use Status::*;
        check(monotony_status, &[(1.49, Good), (1.5, Caution), (2.0, Caution), (2.01, High)]);
        check(
            ramp_status,
            &[(-0.1, Low), (0.0, Good), (5.0, Good), (5.1, Caution), (8.0, Caution), (8.1, High)],
        );
        check(rest_status, &[(0, High), (1, Good), (2, Good), (3, Low)]);
        // Against a reference strain of 1000.
        check(
            |v| strain_status(v, 1000.0),
            &[
                (799.0, Low),
                (800.0, Good),
                (1200.0, Good),
                (1201.0, Caution),
                (1500.0, Caution),
                (1501.0, High),
            ],
        );
    }

    #[test]
    fn insight_strain_reference_needs_four_loaded_weeks() {
        let of = |weeks: &[f64]| {
            let loads: Vec<f64> = weeks.iter().flat_map(|&x| week(x)).collect();
            strain_reference(&days(&loads))
        };
        // The last week is the current one and never counts.
        assert_eq!(of(&[50.0, 50.0, 0.0, 50.0, 999.0]), None);
        assert_eq!(strain_reference(&days(&[])), None);
        let mean = (strain(&days(&week(40.0))).unwrap()
            + strain(&days(&week(60.0))).unwrap() * 2.0
            + strain(&days(&week(80.0))).unwrap())
            / 4.0;
        // Empty weeks are left out of the mean.
        let r = of(&[40.0, 0.0, 60.0, 60.0, 0.0, 80.0, 999.0]).unwrap();
        assert!((r - mean).abs() < 1e-9);
        // Only the 12 weeks before the current one; a partial oldest block is dropped.
        let mut loads = vec![5000.0, 0.0, 5000.0];
        loads.extend(week(5000.0));
        loads.extend(
            [40.0, 60.0, 60.0, 80.0]
                .repeat(3)
                .iter()
                .flat_map(|&x| week(x)),
        );
        loads.extend(week(999.0));
        assert!((strain_reference(&days(&loads)).unwrap() - mean).abs() < 1e-9);
        let partial: Vec<f64> = [5000.0, 0.0, 5000.0]
            .into_iter()
            .chain([50.0, 50.0, 50.0, 999.0].into_iter().flat_map(week))
            .collect();
        assert_eq!(strain_reference(&days(&partial)), None);
    }

    #[test]
    fn insight_form_mapping() {
        use {FormBand as F, Status as S};
        for (b, s) in [
            (F::Optimal, S::Good),
            (F::Neutral, S::Low),
            (F::Fresh, S::Low),
            (F::Transition, S::Low),
            (F::Overreaching, S::High),
        ] {
            assert_eq!(form_status(b), s, "{b:?}");
        }
    }
}
