//! A ride in one headline and two facts at most. Plain rules on what was planned and what was
//! ridden; it informs and never changes the plan (D-34). When there is nothing to say, it says nothing.

use serde::Serialize;

use super::compare::{Comparison, count, sentence};
use super::efforts::{EffortSource, Efforts};
use crate::activity::Activity;
use crate::plan::expected_rpe;

/// A planned effort is on target within this share of its watts, or this many (as D-55).
const ON_TARGET: f64 = 0.05;
const ON_TARGET_W: f64 = 10.0;
/// It counts as done from this share of its time.
const DONE: f64 = 0.8;
/// This share of the efforts off target makes the headline.
const MANY: f64 = 0.25;
/// A ride went as planned within this share of its load.
const AS_PLANNED: f64 = 0.15;
/// The effort is worth a word this far from what the load suggests.
const RPE_GAP: f64 = 2.0;
/// The watts for a given heart rate are worth a word this far from the usual.
const USUAL_W: f64 = 8.0;

#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Verdict {
    pub headline: String,
    pub facts: Vec<String>,
}

pub struct VerdictInput<'a> {
    pub activity: &'a Activity,
    pub efforts: Option<&'a Efforts>,
    /// Planned time (s) and TSS of the session it stands for.
    pub planned: Option<(u32, f64)>,
    pub comparison: Option<&'a Comparison>,
    /// Watts per beat of the other rides of the last six weeks, same place, and the heart
    /// rate to give them for.
    pub usual: Option<(f64, u32)>,
}

pub fn verdict(input: &VerdictInput) -> Option<Verdict> {
    let a = input.activity;
    let mut facts: Vec<String> = Vec::new();
    let aerobic = aerobic(input);
    let headline = if let Some(e) = input.efforts.filter(|e| e.source == EffortSource::Plan) {
        let (headline, fact) = planned_efforts(e, !a.sport.is_outdoor_cycling())?;
        facts.extend(fact);
        headline
    } else if let Some(says) = input.planned.and_then(|(s, tss)| as_planned(a, s, tss)) {
        says
    } else if let Some(r) = set(input) {
        format!("{} × {} at {:.0} W.", r.count, length(rounded(r.length_s)), r.watts)
    } else {
        // Nothing planned, no efforts: the steady part, if any.
        return aerobic.map(|(says, _)| Verdict { headline: says, facts: feeling(a).into_iter().collect() });
    };
    facts.extend(input.comparison.and_then(|c| {
        let says = c.says.as_deref()?;
        Some(format!("Against last time: {}", lower_first(says)))
    }));
    facts.extend(feeling(a));
    facts.extend(aerobic.filter(|(_, unusual)| *unusual).map(|(says, _)| says));
    facts.truncate(2);
    Some(Verdict { headline, facts })
}

/// The repeated efforts of a ride without a plan; on the road only laps tell them.
fn set(input: &VerdictInput) -> Option<super::efforts::Reps> {
    let outdoors = input.activity.sport.is_outdoor_cycling();
    let e = input.efforts.filter(|e| e.is_set() && !(outdoors && e.source == EffortSource::Power))?;
    e.reps(input.activity.ftp_w?).filter(|r| r.count >= 3)
}

/// The headline of a workout with efforts, and the watts behind it.
fn planned_efforts(e: &Efforts, indoors: bool) -> Option<(String, Option<String>)> {
    let main: Vec<_> = e.main.iter().map(|&i| &e.list[i]).collect();
    let n = main.len() as u32;
    let ridden = |s: u32, planned: Option<u32>| planned.is_none_or(|p| f64::from(s) >= DONE * f64::from(p));
    let done: Vec<_> = main.iter().filter(|x| ridden(x.ridden_s, x.planned_s)).collect();
    let off = |sign: f64| {
        done.iter()
            .filter(|x| {
                x.avg_w.zip(x.target_w).is_some_and(|(w, t)| (w - t) * sign > ON_TARGET_W.max(ON_TARGET * t))
            })
            .count() as u32
    };
    let (under, over) = (off(-1.0), off(1.0));
    let of = |k: u32| {
        match n {
            1 => "the effort".to_string(),
            2 if k == 2 => "both efforts".to_string(),
            n if k == n => format!("all {} efforts", count(n)),
            n => format!("{} of {} efforts", count(k), count(n)),
        }
    };
    let was = |k: u32| if k == 1 { "was" } else { "were" };
    let many = |k: u32| f64::from(k) >= MANY * f64::from(n) && k > 0;
    let skipped = n - done.len() as u32;
    let headline = if many(skipped) {
        match done.len() {
            0 => sentence("you left the efforts out"),
            k => sentence(&format!("you did {}", of(k as u32))),
        }
    } else if many(under) {
        let s = format!("{} {} under the plan", of(under), was(under));
        if indoors { format!("Not your best legs: {s}.") } else { sentence(&s) }
    } else if many(over) {
        sentence(&format!("strong: {} {} over the plan", of(over), was(over)))
    } else {
        // Of all the hard steps, not only the main set.
        let left_out = e.list.iter().filter(|x| !ridden(x.ridden_s, x.planned_s)).count() as u32;
        let judged = done.iter().any(|x| x.target_w.is_some() && x.avg_w.is_some());
        let off = under + over;
        match (left_out, judged) {
            (0, false) => "Every effort done.".into(),
            (0, true) if n == 1 => "On target.".into(),
            (0, true) if off == 0 => "Every effort done, on target.".into(),
            (0, true) => format!("Every effort done, {} of {} on target.", count(n - off), count(n)),
            (k, _) => {
                let rest = if judged && off == 0 { "on target" } else { "done" };
                sentence(&format!("{} effort{} left out, the rest {rest}", count(k), if k == 1 { "" } else { "s" }))
            }
        }
    };
    let watts = |f: &dyn Fn(&super::efforts::Effort) -> Option<f64>| -> Option<f64> {
        let v: Vec<(f64, f64)> = done.iter().filter_map(|x| Some((f(x)?, f64::from(x.ridden_s)))).collect();
        let time: f64 = v.iter().map(|x| x.1).sum();
        (time > 0.0).then(|| v.iter().map(|x| x.0 * x.1).sum::<f64>() / time)
    };
    let fact = watts(&|x| x.avg_w).zip(watts(&|x| x.target_w)).map(|(w, t)| format!("{w:.0} W on average, {t:.0} W planned."));
    (n > 0).then_some((headline, fact))
}

/// The headline of a planned ride without efforts.
fn as_planned(a: &Activity, planned_s: u32, planned_tss: f64) -> Option<String> {
    // Heart-rate TSS reads higher than the plan's, which is in power: not comparable.
    let load = a.tss.filter(|t| t.is_finite() && planned_tss > 0.0)?;
    let ratio = load / planned_tss;
    let short = f64::from(a.moving_s) < (1.0 - AS_PLANNED) * f64::from(planned_s);
    Some(if ratio > 1.0 + AS_PLANNED {
        format!("More than planned: {load:.0} TSS, for {planned_tss:.0}.")
    } else if ratio >= 1.0 - AS_PLANNED {
        "As planned.".into()
    } else if short {
        format!("Shorter than planned: {} of {}.", length(a.moving_s / 60 * 60), length(planned_s))
    } else {
        format!("Less than planned: {load:.0} TSS, for {planned_tss:.0}.")
    })
}

/// The steady watts of the ride against the usual, and whether they differ.
fn aerobic(input: &VerdictInput) -> Option<(String, bool)> {
    let (usual, bpm) = input.usual?;
    let watts = input.activity.analysis.as_ref()?.aerobic? * f64::from(bpm);
    let diff = watts - usual * f64::from(bpm);
    let unusual = diff.abs() >= USUAL_W;
    let how = if unusual {
        format!("{:.0} W {} than usual", diff.abs(), if diff > 0.0 { "more" } else { "less" })
    } else {
        "about your usual".into()
    };
    Some((format!("At {bpm} bpm you rode {watts:.0} W, {how}."), unusual))
}

fn feeling(a: &Activity) -> Option<String> {
    let rpe = f64::from(a.rpe?);
    let expected = expected_rpe(a)?;
    let gap = rpe - expected;
    (gap.abs() >= RPE_GAP).then(|| {
        format!("It felt {} than its load suggests: {rpe:.0} out of 10, for about {expected:.0}.", if gap > 0.0 { "harder" } else { "easier" })
    })
}

fn lower_first(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_lowercase().chain(c).collect())
}

/// An effort's length as one says it: long ones to 15 s.
fn rounded(s: u32) -> u32 {
    if s >= 120 { (s + 7) / 15 * 15 } else { s }
}

/// "40 s", "3 min", "1 min 30", "1 h 05".
fn length(s: u32) -> String {
    match (s / 3600, s / 60 % 60, s % 60) {
        (0, 0, s) => format!("{s} s"),
        (0, m, 0) => format!("{m} min"),
        (0, m, s) => format!("{m} min {s:02}"),
        (h, 0, _) => format!("{h} h"),
        (h, m, _) => format!("{h} h {m:02}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::activity::Sport;
    use crate::analytics::RideAnalysis;
    use crate::analytics::compare::{RideSide, compare};
    use crate::analytics::efforts::Effort;
    use crate::analytics::testutil::{act, d};

    fn ride() -> Activity {
        let mut a = act("a", d("2026-12-22"), Some(79.0), 5400);
        a.ftp_w = Some(296.0);
        a.intensity_factor = Some(0.73);
        a
    }

    /// Efforts of 180 s, planned at 320 W, ridden at these watts (0 = left out).
    fn efforts(source: EffortSource, watts: &[f64]) -> Efforts {
        let list = watts
            .iter()
            .map(|&w| Effort {
                start: 0,
                end: 180,
                ridden_s: if w > 0.0 { 180 } else { 0 },
                planned_s: Some(180),
                avg_w: (w > 0.0).then_some(w),
                target_w: Some(320.0),
                max_hr: None,
            })
            .collect::<Vec<_>>();
        Efforts { source, main: (0..list.len()).collect(), list }
    }

    fn input<'a>(a: &'a Activity, e: Option<&'a Efforts>) -> VerdictInput<'a> {
        VerdictInput { activity: a, efforts: e, planned: Some((5400, 90.0)), comparison: None, usual: None }
    }

    fn headline(a: &Activity, watts: &[f64]) -> String {
        verdict(&input(a, Some(&efforts(EffortSource::Plan, watts)))).unwrap().headline
    }

    #[test]
    fn planned_efforts() {
        let mut a = ride();
        assert_eq!(headline(&a, &[310.0, 287.0, 287.0, 287.0, 287.0, 316.0]), "Not your best legs: four of six efforts were under the plan.");
        assert_eq!(headline(&a, &[320.0; 6]), "Every effort done, on target.");
        assert_eq!(headline(&a, &[320.0, 320.0, 320.0, 320.0, 300.0]), "Every effort done, four of five on target.");
        assert_eq!(headline(&a, &[320.0, 320.0, 320.0, 320.0, 0.0]), "One effort left out, the rest on target.");
        assert_eq!(headline(&a, &[320.0, 320.0, 320.0, 0.0]), "You did three of four efforts.");
        assert_eq!(headline(&a, &[0.0; 4]), "You left the efforts out.");
        assert_eq!(headline(&a, &[345.0; 4]), "Strong: all four efforts were over the plan.");
        assert_eq!(headline(&a, &[287.0]), "Not your best legs: the effort was under the plan.");
        a.sport = Sport::Cycling;
        assert_eq!(headline(&a, &[287.0, 287.0]), "Both efforts were under the plan.");
    }

    #[test]
    fn efforts_outside_the_main_set_and_without_a_target() {
        let a = ride();
        let says = |e: &Efforts| verdict(&input(&a, Some(e))).unwrap().headline;
        let mut e = efforts(EffortSource::Plan, &[320.0, 320.0, 320.0, 0.0, 0.0]);
        e.main = vec![0, 1, 2];
        assert_eq!(says(&e), "Two efforts left out, the rest on target.");
        let mut e = efforts(EffortSource::Plan, &[320.0; 4]);
        e.list.iter_mut().for_each(|x| x.target_w = None);
        assert_eq!(says(&e), "Every effort done.");
    }

    #[test]
    fn two_facts_at_most() {
        let mut a = ride();
        a.rpe = Some(8);
        let e = efforts(EffortSource::Plan, &[290.0; 6]);
        let side = |n: f64| {
            let mut x = ride();
            x.avg_power_w = Some(n);
            RideSide::new(&x, None)
        };
        let c = compare(side(200.0), side(200.0));
        let mut i = input(&a, Some(&e));
        let v = verdict(&i).unwrap();
        assert_eq!(v.facts, ["290 W on average, 320 W planned.", "It felt harder than its load suggests: 8 out of 10, for about 5."]);
        i.comparison = Some(&c);
        assert_eq!(verdict(&i).unwrap().facts[1], "Against last time: the same power.");
        assert_eq!(verdict(&i).unwrap().facts.len(), 2);
    }

    #[test]
    fn rides_without_efforts() {
        let mut a = ride();
        let says = |a: &Activity, s, tss| verdict(&VerdictInput { planned: Some((s, tss)), ..input(a, None) }).map(|v| v.headline);
        assert_eq!(says(&a, 5400, 80.0).unwrap(), "As planned.");
        assert_eq!(says(&a, 5400, 60.0).unwrap(), "More than planned: 79 TSS, for 60.");
        assert_eq!(says(&a, 7200, 110.0).unwrap(), "Shorter than planned: 1 h 30 of 2 h.");
        assert_eq!(says(&a, 5400, 100.0).unwrap(), "Less than planned: 79 TSS, for 100.");
        a.tss = None;
        assert_eq!(says(&a, 5400, 100.0), None);
    }

    #[test]
    fn unplanned() {
        let mut a = ride();
        let none = VerdictInput { planned: None, ..input(&a, None) };
        assert_eq!(verdict(&none), None);
        let e = efforts(EffortSource::Power, &[298.0; 6]);
        assert_eq!(verdict(&VerdictInput { planned: None, ..input(&a, Some(&e)) }).unwrap().headline, "6 × 3 min at 298 W.");
        a.analysis = Some(RideAnalysis { aerobic: Some(1.4), ..Default::default() });
        let steady = |usual| verdict(&VerdictInput { planned: None, usual: Some((usual, 150)), ..input(&a, None) }).unwrap().headline;
        assert_eq!(steady(1.3), "At 150 bpm you rode 210 W, 15 W more than usual.");
        assert_eq!(steady(1.38), "At 150 bpm you rode 210 W, about your usual.");
    }
}
