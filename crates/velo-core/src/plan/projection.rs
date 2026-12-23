//! Fitness projection with the planned load (Dashboard, dashed after today).

use super::{PlannedSession, SessionState, SessionStatus};
use crate::analytics::day::Day;
use crate::analytics::load::{ATL_DAYS, CTL_DAYS, Fitness, smoothing};

/// `days + 1` entries: today, then the next `days` days. Today's entry is
/// `fitness_today` (zeros when `None`) plus the planned TSS of today's sessions not
/// done, skipped or missed (a day ridden without it: replan makes it up later); each
/// later day's load is the planned target TSS of its sessions that are neither done nor
/// skipped, with CTL/ATL continued as in `fitness_series`.
pub fn projection(
    fitness_today: Option<Fitness>,
    sessions: &[PlannedSession],
    states: &[SessionState],
    today: Day,
    days: u32,
) -> Vec<Fitness> {
    let (kc, ka) = (smoothing(CTL_DAYS), smoothing(ATL_DAYS));
    let open = |s: &PlannedSession| {
        !s.deleted
            && !s.skipped
            && !states.iter().any(|st| {
                st.id == s.id && matches!(st.status, SessionStatus::Done | SessionStatus::Skipped | SessionStatus::Missed)
            })
    };
    let planned = |d: Day| -> f64 {
        sessions
            .iter()
            .filter(|s| s.date == d && open(s))
            .map(|s| s.target_tss.max(0.0))
            .sum()
    };
    let mut f = fitness_today.unwrap_or(Fitness {
        date: today,
        ..Default::default()
    });
    f.date = today;
    // `ctl += (load − ctl) × k` is linear in the load: adding Δ to today adds Δ × k.
    let extra = planned(today);
    f.load += extra;
    f.ctl += extra * kc;
    f.atl += extra * ka;
    let mut out = Vec::with_capacity(days as usize + 1);
    out.push(f);
    let (mut ctl, mut atl) = (f.ctl, f.atl);
    for i in 1..=days as i32 {
        let date = today.shift(i);
        let load = planned(date);
        let tsb = ctl - atl;
        ctl += (load - ctl) * kc;
        atl += (load - atl) * ka;
        out.push(Fitness {
            date,
            load,
            ctl,
            atl,
            tsb,
        });
    }
    out
}

/// The next day: CTL and ATL with `load` that day, `tsb` the form going into it (`f`'s
/// CTL − ATL). The same model as the Dashboard (`fitness_series`).
pub fn step(f: Fitness, load: f64) -> Fitness {
    let (kc, ka) = (smoothing(CTL_DAYS), smoothing(ATL_DAYS));
    Fitness {
        date: f.date.shift(1),
        load,
        ctl: f.ctl + (load - f.ctl) * kc,
        atl: f.atl + (load - f.atl) * ka,
        tsb: f.ctl - f.atl,
    }
}

/// [`step`] once per load, from `start`: one entry per load.
pub fn run(start: Fitness, loads: &[f64]) -> Vec<Fitness> {
    let mut f = start;
    loads
        .iter()
        .map(|l| {
            f = step(f, *l);
            f
        })
        .collect()
}

/// The day before `f`, `f`'s day having carried `load` (the inverse of [`step`]). Its
/// own `tsb` is not known: CTL − ATL of that day stands for it.
pub fn step_back(f: Fitness, load: f64) -> Fitness {
    let (kc, ka) = (smoothing(CTL_DAYS), smoothing(ATL_DAYS));
    let ctl = (f.ctl - load * kc) / (1.0 - kc);
    let atl = (f.atl - load * ka) / (1.0 - ka);
    Fitness { date: f.date.shift(-1), load: 0.0, ctl, atl, tsb: ctl - atl }
}
