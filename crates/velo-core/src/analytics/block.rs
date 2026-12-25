//! A finished training block (loading weeks and the recovery or taper that ends them),
//! reviewed: the load against the plan, and what changed.

use serde::Serialize;

use super::aerobic;
use super::day::Day;
use super::load::{daily_loads, fitness_series};
use super::power::power_curve_between;
use super::ride::HrProfile;
use crate::activity::Activity;
use crate::plan::{Phase, PlanWeek, PlannedSession, SessionKind};

/// The bests looked at (s), against those of this many days before the block.
const BESTS_S: [u32; 3] = [60, 300, 1200];
const BEFORE_DAYS: i32 = 90;

#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockWeek {
    pub start: Day,
    pub phase: Phase,
    /// Ridden, and asked by the plan.
    pub tss: f64,
    pub planned_tss: f64,
}

/// Before the block, and at its end.
#[derive(Clone, Copy, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub before: f64,
    pub after: f64,
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AerobicChange {
    pub bpm: u32,
    pub indoors: bool,
    pub before: f64,
    pub after: f64,
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BestChange {
    pub duration_s: u32,
    /// Best of the 90 days before, and of the block.
    pub before: f64,
    pub after: f64,
}

/// Weeks of one phase in a row.
#[derive(Clone, Copy, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhaseRun {
    pub phase: Phase,
    pub start: Day,
    pub weeks: u32,
}

#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockReview {
    pub start: Day,
    /// Its last day, a Sunday.
    pub end: Day,
    /// The phase it trained.
    pub phase: Phase,
    pub headline: String,
    pub weeks: Vec<BlockWeek>,
    /// CTL.
    pub fitness: Change,
    pub aerobic: Option<AerobicChange>,
    pub bests: Vec<BestChange>,
    /// What the plan holds next: the next two phases.
    pub next: Vec<PhaseRun>,
}

fn easy(p: Phase) -> bool {
    matches!(p, Phase::Recovery | Phase::Taper)
}

/// What the plan asked for in a week. A race isn't in the week's own figure, and the days around
/// it are lighter, so a race week is the sum of its sessions.
fn asked(w: &PlanWeek, sessions: &[PlannedSession]) -> f64 {
    let end = w.start.shift(6);
    let mut of_week = sessions.iter().filter(|s| !s.deleted && !s.is_strength() && s.date >= w.start && s.date <= end).peekable();
    let race = of_week.clone().any(|s| matches!(s.kind, SessionKind::Event));
    if race && of_week.peek().is_some() {
        return of_week.map(|s| s.asked_tss.unwrap_or(s.target_tss)).sum();
    }
    // The target alone leaves the missed sessions out.
    w.asked_tss.unwrap_or(w.target_tss)
}

/// The blocks of a plan that are over, oldest first.
pub fn reviews(weeks: &[PlanWeek], sessions: &[PlannedSession], acts: &[Activity], tz_offset_min: i32, today: Day, hr: Option<&HrProfile>) -> Vec<BlockReview> {
    let mut out = Vec::new();
    let mut from = 0;
    for i in 0..weeks.len() {
        let last = i + 1 == weeks.len();
        // A race ends its block; the recovery week after it belongs to none.
        let closes = last || (easy(weeks[i].phase) && !easy(weeks[i + 1].phase)) || (weeks[i].phase == Phase::Taper && weeks[i + 1].phase == Phase::Recovery);
        if !closes {
            continue;
        }
        let block = &weeks[from..=i];
        from = i + 1;
        if weeks[i].start.shift(6) >= today {
            break;
        }
        if block.iter().all(|w| easy(w.phase)) {
            continue;
        }
        out.push(review(block, &weeks[i + 1..], sessions, acts, tz_offset_min, hr));
    }
    out
}

fn review(block: &[PlanWeek], after: &[PlanWeek], sessions: &[PlannedSession], acts: &[Activity], tz: i32, hr: Option<&HrProfile>) -> BlockReview {
    let (start, end) = (block[0].start, block[block.len() - 1].start.shift(6));
    let weeks: Vec<BlockWeek> = block
        .iter()
        .map(|w| {
            let (a, b) = (w.start.start_ms(tz), w.start.shift(7).start_ms(tz));
            let tss = acts
                .iter()
                .filter(|x| !x.deleted && x.sport.is_cycling() && x.start_time >= a && x.start_time < b)
                .filter_map(Activity::load)
                .sum();
            BlockWeek { start: w.start, phase: w.phase, tss, planned_tss: asked(w, sessions) }
        })
        .collect();

    let first = acts.iter().filter(|a| !a.deleted).map(|a| Day::of_ms(a.start_time, tz)).min().map_or(start, |f| f.min(start.shift(-1)));
    let series = fitness_series(&daily_loads(acts, tz, first, end), 0.0, 0.0);
    let ctl = |d: Day| series.get(d.since(first).max(0) as usize).map_or(0.0, |f| f.ctl);
    let fitness = Change { before: ctl(start.shift(-1)), after: ctl(end) };

    let aerobic = hr.and_then(|hr| {
        let bpm = aerobic::reference_bpm(hr);
        [true, false].into_iter().find_map(|indoors| {
            // Only the block's own rides after: six weeks would reach back into "before".
            let before = aerobic::level(acts, tz, start.shift(-1), indoors, None)? * f64::from(bpm);
            let after = aerobic::level_between(acts, tz, (start, end), indoors, None)? * f64::from(bpm);
            Some(AerobicChange { bpm, indoors, before, after })
        })
    });

    let ms = |d: Day| Some(d.start_ms(tz));
    let old = power_curve_between(acts, ms(start.shift(-BEFORE_DAYS)), ms(start));
    let new = power_curve_between(acts, ms(start), ms(end.shift(1)));
    let bests = BESTS_S
        .iter()
        .filter_map(|&d| {
            let at = |c: &[super::power::CurvePoint]| c.iter().find(|p| p.duration_s == d).map(|p| p.watts);
            Some(BestChange { duration_s: d, before: at(&old)?, after: at(&new)? })
        })
        .collect();

    let mut next: Vec<PhaseRun> = Vec::new();
    for w in after {
        let shown = next.len();
        match next.last_mut() {
            Some(r) if r.phase == w.phase => r.weeks += 1,
            _ if shown == 2 => break,
            _ => next.push(PhaseRun { phase: w.phase, start: w.start, weeks: 1 }),
        }
    }

    BlockReview {
        start,
        end,
        phase: block.iter().map(|w| w.phase).find(|p| !easy(*p)).unwrap_or(block[0].phase),
        headline: headline(&weeks, fitness),
        weeks,
        fitness,
        aerobic,
        bests,
        next,
    }
}

fn headline(weeks: &[BlockWeek], fitness: Change) -> String {
    let (done, asked) = weeks.iter().fold((0.0, 0.0), |(d, a), w| (d + w.tss, a + w.planned_tss));
    let share = if asked > 0.0 { done / asked } else { 1.0 };
    let load = match share {
        s if s >= 0.95 => "You did the whole block".to_string(),
        s if s >= 0.7 => format!("You did {:.0} % of the block", s * 100.0),
        s => format!("A light block, {:.0} % of its load", s * 100.0),
    };
    // As shown: rounded values.
    let d = fitness.after.round() - fitness.before.round();
    let fit = match d {
        d if d >= 2.0 => format!("your fitness rose by {d:.0}"),
        d if d <= -2.0 => format!("your fitness fell by {:.0}", -d),
        _ => "your fitness held".into(),
    };
    format!("{load}, and {fit}.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analytics::testutil::{act, bests, d};

    fn weeks(phases: &[Phase]) -> Vec<PlanWeek> {
        phases
            .iter()
            .enumerate()
            .map(|(i, &phase)| PlanWeek {
                index: i as u32 + 1,
                start: d("2026-11-23").shift(7 * i as i32),
                phase,
                target_tss: 300.0,
                target_min: 300,
                asked_tss: Some(400.0),
            })
            .collect()
    }

    use Phase::*;

    #[test]
    fn a_block_ends_with_its_recovery() {
        let w = weeks(&[Base, Base, Recovery, Base, Build, Build, Taper, Taper]);
        let r = |today: &str| reviews(&w, &[], &[], 0, d(today), None);
        assert!(r("2026-12-13").is_empty()); // its last Sunday
        assert_eq!(r("2026-12-14").len(), 1);
        let all = r("2027-02-01");
        assert_eq!(all.len(), 2);
        assert_eq!((all[0].start, all[0].end, all[0].phase), (d("2026-11-23"), d("2026-12-13"), Base));
        assert_eq!(all[0].next, [PhaseRun { phase: Base, start: d("2026-12-14"), weeks: 1 }, PhaseRun { phase: Build, start: d("2026-12-21"), weeks: 2 }]);
        assert_eq!((all[1].weeks.len(), all[1].next.len()), (5, 0));
        // A plan that ends without a recovery week.
        assert_eq!(reviews(&weeks(&[Base, Base]), &[], &[], 0, d("2027-01-01"), None).len(), 1);
        assert!(reviews(&[], &[], &[], 0, d("2027-01-01"), None).is_empty());
    }

    #[test]
    fn a_race_ends_its_block() {
        let w = weeks(&[Base, Taper, Recovery, Build, Taper, Recovery]);
        let all = reviews(&w, &[], &[], 0, d("2027-02-01"), None);
        let ends: Vec<_> = all.iter().map(|b| (b.weeks.len(), b.phase)).collect();
        // The recovery week after a race belongs to no block.
        assert_eq!(ends, [(2, Base), (2, Build)]);
        assert_eq!(all[0].end, d("2026-12-06"));
    }

    #[test]
    fn a_race_week_asks_for_its_sessions() {
        let w = weeks(&[Base, Taper]);
        let session = |id: &str, day: &str, tss: f64| PlannedSession {
            target_tss: tss,
            ..crate::plan::group_ride(id.into(), 0, d(day), id.into(), 60, crate::plan::GroupFeel::Easy)
        };
        let race = PlannedSession { kind: serde_json::from_str(r#"{"type":"event"}"#).unwrap(), ..session("race", "2026-12-06", 150.0) };
        let s = [session("base", "2026-11-24", 90.0), session("easy", "2026-12-01", 50.0), race];
        let r = reviews(&w, &s, &[], 0, d("2026-12-08"), None).remove(0);
        assert_eq!(r.weeks.iter().map(|w| w.planned_tss).collect::<Vec<_>>(), [400.0, 200.0]);
    }

    #[test]
    fn aerobic_change_of_the_block_only() {
        let w = weeks(&[Base, Base, Recovery]);
        let ride = |day: &str, ratio: f64| {
            let mut a = act(day, d(day), Some(50.0), 3600);
            a.analysis = Some(crate::analytics::RideAnalysis { aerobic: Some(ratio), ..Default::default() });
            a
        };
        let hr = HrProfile::resolve(Some(200), Some(50), Some(188), None, 2026).unwrap();
        let mut acts: Vec<Activity> = ["2026-11-02", "2026-11-05", "2026-11-09", "2026-11-12"].map(|x| ride(x, 1.2)).into();
        acts.extend(["2026-11-24", "2026-11-28"].map(|x| ride(x, 1.3)));
        let change = |acts: &[Activity]| reviews(&w, &[], acts, 0, d("2026-12-20"), Some(&hr)).remove(0).aerobic;
        assert_eq!(change(&acts), None); // two rides are too few
        acts.push(ride("2026-12-03", 1.3));
        let c = change(&acts).unwrap();
        assert_eq!((c.bpm, c.before.round(), c.after.round()), (150, 180.0, 195.0));
    }

    #[test]
    fn load_and_changes() {
        let w = weeks(&[Base, Recovery, Base]);
        let mut acts = vec![act("before", d("2026-11-01"), Some(100.0), 3600), act("in1", d("2026-11-24"), Some(400.0), 3600), act("in2", d("2026-12-06"), Some(320.0), 3600)];
        acts[0].analysis = Some(bests(&[(60, 500.0), (300, 350.0)]));
        acts[1].analysis = Some(bests(&[(60, 480.0), (300, 360.0), (1200, 270.0)]));
        let mut run = act("run", d("2026-11-25"), Some(90.0), 3600);
        run.sport = crate::activity::Sport::Running;
        acts.push(run);
        let r = reviews(&w, &[], &acts, 0, d("2026-12-08"), None).remove(0);
        assert_eq!(r.weeks.iter().map(|x| (x.tss, x.planned_tss)).collect::<Vec<_>>(), [(400.0, 400.0), (320.0, 400.0)]);
        assert!(r.headline.starts_with("You did 90 % of the block, and your fitness rose by"), "{}", r.headline);
        assert!(r.fitness.after > r.fitness.before);
        // No 20 min before the block: nothing to compare.
        assert_eq!(r.bests.iter().map(|b| (b.duration_s, b.before, b.after)).collect::<Vec<_>>(), [(60, 500.0, 480.0), (300, 350.0, 360.0)]);
        assert_eq!(r.aerobic, None);
    }

    #[test]
    fn headlines() {
        let week = |tss| BlockWeek { start: d("2026-11-23"), phase: Base, tss, planned_tss: 100.0 };
        let says = |tss, before, after| headline(&[week(tss)], Change { before, after });
        assert_eq!(says(98.0, 50.0, 50.4), "You did the whole block, and your fitness held.");
        assert_eq!(says(40.0, 54.0, 50.0), "A light block, 40 % of its load, and your fitness fell by 4.");
    }
}
