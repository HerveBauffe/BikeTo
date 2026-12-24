//! Where the strength sessions go: a second pass over the rides once they are laid out
//! (D-63). It never moves a ride.

use std::collections::{BTreeMap, BTreeSet};

use super::{Equipment, Levels, StrengthSession, build, duration_min};
use crate::activity::Activity;
use crate::analytics::day::Day;
use crate::plan::{Phase, Plan, PlannedSession, Role, SessionKind, SessionState, SessionStatus, last_day};

/// What a day's riding is for strength, the strongest last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RideDay {
    Easy,
    Hard,
    Long,
    Race,
}

/// The days with a ride: sessions neither skipped nor missed, days ridden without one, and
/// the plan's races.
pub fn ride_days(
    plan: &Plan,
    rides: &[PlannedSession],
    states: &[SessionState],
    activities: &[Activity],
    tz_offset_min: i32,
) -> BTreeMap<Day, RideDay> {
    let mut out: BTreeMap<Day, RideDay> = BTreeMap::new();
    let mut add = |d: Day, k: RideDay| {
        let e = out.entry(d).or_insert(k);
        *e = k.max(*e);
    };
    for s in rides.iter().filter(|s| !s.deleted && !s.is_strength()) {
        let gone = states.iter().any(|x| x.id == s.id && matches!(x.status, SessionStatus::Skipped | SessionStatus::Missed));
        if gone {
            continue;
        }
        add(s.date, match s.role {
            Role::Event => RideDay::Race,
            _ if !s.is_hard() => RideDay::Easy,
            Role::Long => RideDay::Long,
            _ => RideDay::Hard,
        });
    }
    for a in activities.iter().filter(|a| !a.deleted && a.sport.is_cycling()) {
        add(Day::of_ms(a.start_time, tz_offset_min), RideDay::Easy);
    }
    for e in plan.request.targets() {
        add(e.date, RideDay::Race);
    }
    out
}

pub struct StrengthInput<'a> {
    pub plan: &'a Plan,
    pub days: &'a BTreeMap<Day, RideDay>,
    /// Every live strength session, those of earlier plans included...
    pub sessions: &'a [PlannedSession],
    /// ...and their states, in the same order.
    pub states: &'a [SessionState],
    pub levels: &'a Levels,
    pub gear: &'a Equipment,
    pub today: Day,
    /// The rider is tired (D-34): no legs today.
    pub tired: bool,
    /// The rider wants strength in the plan.
    pub enabled: bool,
}

/// Records to write and ids to delete, as [`crate::plan::Replan`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StrengthLayout {
    pub write: Vec<PlannedSession>,
    pub remove: Vec<String>,
}

/// Legs, and core with the upper body: each has its own weekly count and spacing.
const GROUPS: [bool; 2] = [true, false];
/// Days between two sessions of a group, at least.
const APART: i32 = 2;
/// A taper keeps its core session out of this many days before the race.
const TAPER_CORE_FREE: i32 = 3;
/// Leg sessions done with 2 sets at the start, against the soreness.
const GENTLE_LEGS: usize = 2;

/// Sessions a week of `phase` holds: legs, or core.
fn count(phase: Phase, legs: bool) -> usize {
    match (phase, legs) {
        (Phase::Base, true) => 2,
        (Phase::Build | Phase::Peak | Phase::Recovery, true) => 1,
        (Phase::Taper, true) => 0,
        (Phase::Base | Phase::Build | Phase::Peak, false) => 2,
        (Phase::Recovery | Phase::Taper, false) => 1,
    }
}

fn kind_of(s: &PlannedSession) -> Option<StrengthSession> {
    match s.kind {
        SessionKind::Strength { session, .. } => Some(session),
        _ => None,
    }
}

/// Lays out the strength sessions from today to the plan's end, week by week, legs first,
/// one a day at most: a core session without a day of its own is left out that week.
/// Done, skipped and pinned ones stay and count in the week they are in; a missed one is
/// placed again only in its own week. An open one keeps its day while that day still fits,
/// so a second run changes nothing. Everything open gets the present exercises.
pub fn lay_out(input: &StrengthInput) -> StrengthLayout {
    let (plan, today) = (input.plan, input.today);
    let mut settled: Vec<&PlannedSession> = Vec::new();
    let mut open: Vec<&PlannedSession> = Vec::new();
    let mut pinned: Vec<&PlannedSession> = Vec::new();
    for (s, st) in input.sessions.iter().zip(input.states) {
        let ours = s.plan_id.as_deref() == Some(plan.id.as_str());
        let fixed = s.pinned && s.date >= today;
        if st.status == SessionStatus::Done || s.skipped || fixed {
            settled.push(s);
            if ours && fixed && !s.skipped && st.status != SessionStatus::Done {
                pinned.push(s);
            }
        } else if ours && s.date >= today {
            open.push(s);
        }
    }
    let mut out = StrengthLayout::default();
    if !input.enabled {
        out.remove = open.iter().map(|s| s.id.clone()).collect();
        return out;
    }

    let mut used_ids: BTreeSet<String> = input.sessions.iter().map(|s| s.id.clone()).collect();
    // Days taken, by group.
    let taken = |legs: bool| {
        settled.iter().filter(move |s| !s.skipped && kind_of(s).is_some_and(|k| k.is_legs() == legs)).map(|s| s.date).collect::<Vec<Day>>()
    };
    let mut days_of = [taken(true), taken(false)];
    let write = |s: PlannedSession, old: Option<&PlannedSession>, out: &mut StrengthLayout| match old {
        Some(o) if *o == s => {}
        Some(o) => out.write.push(PlannedSession { updated_at: o.updated_at + 1, ..s }),
        None => out.write.push(s),
    };
    for s in pinned {
        let kind = kind_of(s).expect("a strength session");
        write(filled(input, kind, s.date, s.clone()), Some(s), &mut out);
    }

    let end = last_day(plan);
    for w in plan.weeks.iter().filter(|w| w.start.shift(6) >= today) {
        for (g, legs) in GROUPS.into_iter().enumerate() {
            let in_week = |s: &&&PlannedSession| s.date.week_start() == w.start && kind_of(s).is_some_and(|k| k.is_legs() == legs);
            let held: Vec<StrengthSession> = settled.iter().filter(in_week).filter_map(|s| kind_of(s)).collect();
            let wanted = count(w.phase, legs).saturating_sub(held.len());
            let mut mine: Vec<&PlannedSession> = open.iter().filter(in_week).copied().collect();
            mine.sort_by_key(|s| (s.date, s.id.clone()));

            // One strength session a day: a day the other group holds is taken.
            let pool = |legs: bool| -> Vec<Day> {
                let (own, other) = if legs { (&days_of[0], &days_of[1]) } else { (&days_of[1], &days_of[0]) };
                (0..7)
                    .map(|k| w.start.shift(k))
                    .filter(|d| *d >= today && *d <= end)
                    .filter(|d| if legs { legs_fit(input, *d) } else { core_fits(input, w.phase, *d) })
                    .filter(|d| own.iter().all(|o| d.since(*o).abs() >= APART) && !other.contains(d))
                    .collect()
            };
            let core_pool = pool(false);
            let chosen = pick(&pool(legs), wanted, |set| {
                let kept = set.iter().filter(|d| mine.iter().any(|s| s.date == **d)).count();
                if !legs {
                    return (kept, 0, 0);
                }
                let hard = set.iter().filter(|d| input.days.get(d) == Some(&RideDay::Hard)).count();
                // Between equals, the days that leave the most room for core.
                let left: Vec<Day> = core_pool.iter().filter(|d| !set.contains(d)).copied().collect();
                (kept, hard, pick(&left, count(w.phase, false), |_| (0, 0, 0)).len())
            });

            let mut kinds: Vec<StrengthSession> = match (legs, w.phase) {
                (true, Phase::Recovery) => vec![StrengthSession::ShortLegs],
                (true, _) => vec![StrengthSession::Legs; 2],
                (false, Phase::Recovery | Phase::Taper) if w.index.is_multiple_of(2) => vec![StrengthSession::CoreB],
                (false, _) => vec![StrengthSession::CoreA, StrengthSession::CoreB],
            };
            if !legs {
                kinds.retain(|k| !held.contains(k));
            }
            // The stored session of the day, else a leftover one, else a new one.
            let mut stay: BTreeMap<Day, &PlannedSession> = BTreeMap::new();
            let mut spare: Vec<&PlannedSession> = Vec::new();
            for s in mine {
                if chosen.contains(&s.date) && !stay.contains_key(&s.date) {
                    stay.insert(s.date, s);
                } else {
                    spare.push(s);
                }
            }
            // A session that keeps its day keeps what it is; the others share the rest.
            let mut kept: BTreeMap<Day, StrengthSession> = BTreeMap::new();
            for (day, s) in &stay {
                if let Some(i) = kinds.iter().position(|k| Some(*k) == kind_of(s)) {
                    kept.insert(*day, kinds.remove(i));
                }
            }
            for day in &chosen {
                let kind = kept.get(day).copied().unwrap_or_else(|| kinds.remove(0));
                let old = stay.remove(day).or_else(|| (!spare.is_empty()).then(|| spare.remove(0)));
                let base = old.cloned().unwrap_or_else(|| {
                    let group = if legs { "legs" } else { "core" };
                    let id = (1..)
                        .map(|n| format!("{}-{}-{group}{n}", plan.id, w.start))
                        .find(|id| !used_ids.contains(id))
                        .expect("a free id");
                    used_ids.insert(id.clone());
                    blank(plan, id)
                });
                write(filled(input, kind, *day, PlannedSession { date: *day, planned_date: *day, ..base }), old, &mut out);
            }
            out.remove.extend(spare.into_iter().chain(stay.into_values()).map(|s| s.id.clone()));
            days_of[g].extend(chosen);
        }
    }
    // The plan got shorter: nothing stays after its weeks.
    out.remove.extend(open.iter().filter(|s| plan.week_of(s.date).is_none()).map(|s| s.id.clone()));
    out
}

/// A day for legs: a ride that isn't long, no hard or long ride the day after, and clear
/// of the races as the hard rides are (D-61).
fn legs_fit(input: &StrengthInput, d: Day) -> bool {
    matches!(input.days.get(&d), Some(RideDay::Easy | RideDay::Hard))
        && !input.days.get(&d.shift(1)).is_some_and(|k| *k > RideDay::Easy)
        && !(input.tired && d == input.today)
        && input.plan.request.targets().iter().all(|r| {
            let (_, before, after) = r.priority.window();
            !(-after..=before).contains(&r.date.since(d))
        })
}

fn core_fits(input: &StrengthInput, phase: Phase, d: Day) -> bool {
    input.days.get(&d).is_some_and(|k| *k != RideDay::Race)
        && (phase != Phase::Taper
            || input.plan.request.targets().iter().all(|r| !(0..=TAPER_CORE_FREE).contains(&r.date.since(d))))
}

/// Up to `wanted` days of `pool` far enough apart: the most of them, then the best `score`,
/// then the earliest.
fn pick(pool: &[Day], wanted: usize, score: impl Fn(&[Day]) -> (usize, usize, usize)) -> Vec<Day> {
    let mut best: Vec<Day> = Vec::new();
    for mask in 1u32..(1 << pool.len()) {
        if mask.count_ones() as usize > wanted {
            continue;
        }
        let set: Vec<Day> = pool.iter().enumerate().filter(|(i, _)| mask & (1 << i) != 0).map(|(_, d)| *d).collect();
        if set.windows(2).any(|p| p[1].since(p[0]) < APART) {
            continue;
        }
        let better = (set.len(), score(&set)).cmp(&(best.len(), score(&best))).then_with(|| best.cmp(&set));
        if better.is_gt() {
            best = set;
        }
    }
    best
}

fn blank(plan: &Plan, id: String) -> PlannedSession {
    PlannedSession {
        id,
        updated_at: plan.created_at,
        deleted: false,
        plan_id: Some(plan.id.clone()),
        date: plan.request.start,
        planned_date: plan.request.start,
        role: Role::Strength,
        kind: SessionKind::Strength { session: StrengthSession::Legs, exercises: Vec::new() },
        title: String::new(),
        duration_min: 0,
        target_tss: 0.0,
        intensity: 1,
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

/// The training block of `day`: the recovery weeks before its week.
pub fn block(plan: &Plan, day: Day) -> usize {
    let monday = day.week_start();
    plan.weeks.iter().filter(|w| w.phase == Phase::Recovery && w.start < monday).count()
}

/// `s` as session `kind` with the exercises of the rider's present level on `day`.
fn filled(input: &StrengthInput, kind: StrengthSession, day: Day, s: PlannedSession) -> PlannedSession {
    let block = block(input.plan, day);
    let gentle = kind == StrengthSession::ShortLegs || (kind.is_legs() && input.levels.done_legs() < GENTLE_LEGS);
    let exercises = build(kind, block, if gentle { 2 } else { 3 }, input.gear, &|id| input.levels.of(id));
    PlannedSession {
        title: kind.title().into(),
        duration_min: duration_min(&exercises),
        kind: SessionKind::Strength { session: kind, exercises },
        ..s
    }
}
