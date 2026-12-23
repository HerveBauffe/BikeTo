//! The automatic plan (D-34): everything from today on is laid out again around what was
//! ridden, the time available and the sessions the rider fixed. Running it twice changes
//! nothing the second time, and two devices with the same data get the same plan.

use std::collections::{BTreeMap, BTreeSet};

use super::actions::{ease_from_kind, kind_rank};
use super::availability::{Availability, slot_in_force};
use super::matching::links;
use super::projection::step_back;
use super::generate::{CurrentLoad, GenInput, Held, Live, generate_from, hardness, plan_name, ridden_light};
use super::signals::rpe_excess;
use super::{
    DaySlot, GridChange, Plan, PlanAnchor, PlanError, PlannedSession, Role, SessionKind,
    SessionStatus, fixed, session_states,
};
use crate::activity::Activity;
use crate::analytics::day::Day;
use crate::analytics::load::{Fitness, form_pct};
use crate::generator::{RiderProfile, WorkoutKind as K};
use crate::profile::TrainingProfile;
use crate::workout::Workout;

/// TSS per hour assumed for a ride without any load.
const RIDE_TSS_H: f64 = 45.0;
/// An unplanned ride this intense (IF, for 40 min or more) is a hard session, one this big
/// (TSS) a long ride.
const HARD_IF: f64 = 0.85;
/// A ride that isn't the key's own stands for it from this share of its TSS.
const KEY_DONE: f64 = 0.5;
const LONG_TSS: f64 = 150.0;
/// Real Form % this many points under the anchor's projection: more tired than planned.
const TIRED_POINTS: f64 = 5.0;
/// And this many over it: clearly fresher.
const FRESH_POINTS: f64 = 10.0;

#[derive(Debug, Clone)]
pub struct ReplanInput<'a> {
    pub plan: &'a Plan,
    /// Live sessions over the plan's span (this plan's and manual ones).
    pub sessions: &'a [PlannedSession],
    /// Every live activity over the plan's span, plus those the sessions link to.
    pub activities: &'a [Activity],
    /// Library workouts by id, for the library sessions.
    pub library: &'a BTreeMap<String, Workout>,
    pub overrides: &'a [Availability],
    pub tz_offset_min: i32,
    pub today: Day,
    pub profile: TrainingProfile,
    pub rider: RiderProfile,
    /// The load the plan started from.
    pub current: CurrentLoad,
    /// The Dashboard's fitness of `today` (its `date`), every activity counted; `None`:
    /// the plan follows [`CurrentLoad`] and the rides it sees.
    pub fitness: Option<Fitness>,
    /// Why today should be easy ([`super::fatigue`]).
    pub fatigue: Option<String>,
    /// [`super::recent_zones`] of every activity (the ones above cover the plan's span only).
    pub recent_zones: Option<[f64; 4]>,
    /// `false` for a preview.
    pub with_workouts: bool,
}

/// What [`replan`] changes (records to write).
#[derive(Debug, Clone, PartialEq)]
pub struct Replan {
    /// The plan with its week targets.
    pub plan: Plan,
    /// New or changed sessions. A changed one keeps its id; `updated_at` is the stored one
    /// plus 1, so whatever the rider does on another device wins. A new one has an id made
    /// from its date and the plan's `created_at`.
    pub write: Vec<PlannedSession>,
    /// Ids of sessions to delete.
    pub remove: Vec<String>,
}

/// Last day of a plan: the last race, else the last week's Sunday.
pub fn last_day(plan: &Plan) -> Day {
    match plan.request.targets().last() {
        Some(e) => e.date,
        None => plan.weeks.last().map_or(plan.request.start, |w| w.start.shift(6)),
    }
}

/// `plan` with a new usual week from `from` on.
pub fn with_grid(plan: &Plan, grid: [DaySlot; 7], rest_days: Option<u8>, from: Day) -> Plan {
    let mut p = plan.clone();
    p.request.rest_days = rest_days;
    if *plan.grid_on(from) != grid || plan.grid_changes.iter().any(|c| c.from >= from) {
        if p.grid_changes.is_empty() {
            let first = plan.weeks.first().map_or(plan.request.start.week_start(), |w| w.start);
            p.grid_changes.push(GridChange { from: first, grid: plan.request.grid });
        }
        p.grid_changes.retain(|c| c.from < from);
        p.grid_changes.push(GridChange { from, grid });
    }
    p.request.grid = grid;
    p
}

/// Lays the plan out again from today (tomorrow once today was ridden).
///
/// What stays: past days, done sessions, skipped ones (the day stays free), the ones the
/// rider moved or changed ([`PlannedSession::pinned`]) and manual ones. Everything else of
/// the plan is placed again: a missed key (today's too, once today was ridden without it)
/// finds another day of its week, a longer or shorter day gets a session that fits, and the
/// load follows what was ridden. With `fatigue`, a hard session of today is eased; it stays
/// its week's key.
pub fn replan(input: &ReplanInput) -> Result<Replan, PlanError> {
    let plan = input.plan;
    let today = input.today;
    let end = last_day(plan);
    // Strength is placed afterwards, around the rides (D-63): it never moves one.
    let rides: Vec<PlannedSession> = input.sessions.iter().filter(|s| !s.is_strength()).cloned().collect();
    let states = session_states(&rides, input.activities, input.library, input.tz_offset_min, today);
    let sessions: Vec<&PlannedSession> = rides.iter().filter(|s| !s.deleted).collect();
    let ours = |s: &PlannedSession| s.plan_id.as_deref() == Some(plan.id.as_str());
    // A ride the session refused does not count as its link.
    let linked = |s: &PlannedSession| input.activities.iter().any(|a| !a.deleted && links(s, a));
    let done = |i: usize| states[i].status == SessionStatus::Done;

    // Rides by day: TSS, and the kind of ride the hardest one was.
    let mut ridden: BTreeMap<Day, (f64, Role, u32)> = BTreeMap::new();
    for a in input.activities.iter().filter(|a| !a.deleted && a.sport.is_cycling()) {
        let hours = f64::from(a.moving_s) / 3600.0;
        let tss = a.load().unwrap_or(hours * RIDE_TSS_H);
        let intense = hours >= 0.66 && a.intensity_factor.is_some_and(|f| f >= HARD_IF);
        let (role, hard) = match () {
            _ if intense => (Role::Key, 100),
            _ if tss >= LONG_TSS => (Role::Long, hardness(Role::Long, K::Endurance)),
            _ => (Role::Easy, 0),
        };
        let e = ridden.entry(Day::of_ms(a.start_time, input.tz_offset_min)).or_insert((0.0, Role::Easy, 0));
        e.0 += tss;
        if hard > e.2 {
            (e.1, e.2) = (role, hard);
        }
    }
    let from = if ridden.contains_key(&today) { today.shift(1) } else { today };
    let unchanged = || Replan { plan: plan.clone(), write: Vec::new(), remove: Vec::new() };
    if from > end {
        return Ok(unchanged());
    }

    // Settled days.
    let mut held: BTreeMap<Day, Held> = ridden
        .iter()
        .filter(|(d, _)| **d <= today)
        .map(|(d, (tss, role, hardness))| {
            (*d, Held { date: *d, rides: true, role: *role, kind: None, hardness: *hardness, tss: *tss })
        })
        .collect();
    let mut replaceable: Vec<PlannedSession> = Vec::new();
    let mut settled: Vec<PlannedSession> = Vec::new();
    for (i, s) in sessions.iter().enumerate() {
        if s.plan_id.is_some() && !ours(s) {
            continue;
        }
        let hard = if s.is_hard() { hardness(s.role, kind_of(s)) } else { 0 };
        // An eased key is still its week's key.
        let role = s.role;
        if done(i) {
            // The ride counts as what it was planned to be; a harder one stays hard.
            if let Some(h) = held.get_mut(&s.date)
                && hard >= h.hardness
                && (s.role != Role::Key || linked(s) || h.tss >= KEY_DONE * s.target_tss)
            {
                h.role = role;
                h.kind = Some(kind_of(s));
                h.hardness = hard;
            }
            settled.push((*s).clone());
            continue;
        }
        let is_fixed = fixed(s);
        // Today's, the day already ridden: the plan's is missed, the rider's still stands.
        if (s.date < from && !(s.date == today && is_fixed)) || (s.skipped && s.plan_id.is_none()) {
            continue;
        }
        if !is_fixed {
            replaceable.push((*s).clone());
            continue;
        }
        if !s.skipped {
            settled.push((*s).clone());
        }
        let h = Held {
            date: s.date,
            rides: !s.skipped,
            role,
            kind: Some(kind_of(s)),
            hardness: hard,
            tss: if s.skipped { 0.0 } else { s.target_tss },
        };
        held.entry(s.date)
            .and_modify(|x| {
                // Several sessions that day: the hardest one, all the load.
                let tss = x.tss + h.tss;
                if h.rides && (!x.rides || h.hardness > x.hardness) {
                    *x = h;
                }
                x.tss = tss;
            })
            .or_insert(h);
    }
    let held: Vec<Held> = held.into_values().collect();

    // Fitness at the end of `from − 1`: today's, or yesterday's when today is still ahead.
    let fitness = input.fitness.and_then(|f| match from.since(f.date) {
        1 => Some(f),
        0 => Some(step_back(f, f.load)),
        _ => None,
    });
    // The plan as it stood when this week began (D-35), else as stored.
    let week = today.week_start();
    let frozen = plan.anchor.as_ref().filter(|a| a.week_start == week);
    let as_stored = PlanAnchor {
        week_start: week,
        phases: plan.weeks.iter().map(|w| w.phase).collect(),
        form_pct: [0.0; 7],
        tired: false,
        fresh: false,
        light: false,
    };
    // Real Form % going into today, as the Dashboard shows it.
    let real = input
        .fitness
        .filter(|f| f.date == today)
        .map(|f| form_pct(f.tsb, step_back(f, f.load).ctl));
    let gap = frozen.zip(real).map(|(a, r)| r - a.form_pct[today.weekday() as usize]);
    // Once either fires this week it holds until the week ends; tired wins.
    let tired = rpe_excess(input.activities, input.tz_offset_min, today).is_some()
        || gap.is_some_and(|g| g <= -TIRED_POINTS)
        || frozen.is_some_and(|a| a.tired);
    let fresh = !tired && (gap.is_some_and(|g| g >= FRESH_POINTS) || frozen.is_some_and(|a| a.fresh));
    let slot = |d: Day| slot_in_force(plan, input.overrides, d);
    let gen_input = GenInput {
        request: plan.request.clone(),
        profile: input.profile.clone(),
        rider: input.rider.clone(),
        current: input.current.clone(),
        with_workouts: input.with_workouts,
        recent_zones: input.recent_zones,
    };
    let lay_out = |easy: Option<Day>, easy_key: bool| {
        let live = Live {
            from,
            slot: &slot,
            held: &held,
            easy,
            easy_key,
            stored: &replaceable,
            settled: &settled,
            fitness,
            weeks: &plan.weeks,
            anchor: Some(frozen.unwrap_or(&as_stored)),
            tired,
            fresh,
        };
        generate_from(&gen_input, Some(&live))
    };
    // This week rides light so far (D-53): it holds for the rest of the week once it does.
    let light = frozen.is_some_and(|a| a.light) || {
        let live = Live {
            from,
            slot: &slot,
            held: &held,
            easy: None,
            easy_key: false,
            stored: &replaceable,
            settled: &settled,
            fitness,
            weeks: &plan.weeks,
            anchor: None,
            tired,
            fresh,
        };
        ridden_light(&live, week)
    };
    let (mut draft, mut form_in) = lay_out(None, false)?;
    if let Some(why) = &input.fatigue {
        // Already eased this morning: it stays as it is.
        let before = replaceable.iter().find(|s| s.date == today && s.auto_note.is_some());
        let hard = draft
            .sessions
            .iter()
            .find(|s| s.date == today && s.role != Role::Event && (s.is_hard() || kind_rank(kind_of(s)) >= 2));
        let eased = match (before, hard) {
            (Some(b), _) => Some(b.clone()),
            (None, Some(x)) => {
                let mut e = ease_from_kind(x, Some(K::Tempo), &input.rider, &input.profile);
                e.auto_note = Some(why.clone());
                Some(e)
            }
            _ => None,
        };
        if let Some(e) = eased {
            (draft, form_in) = lay_out(Some(today), e.role == Role::Key)?;
            draft.sessions.retain(|s| s.date != today);
            draft.sessions.push(e);
            draft.sessions.sort_by_key(|s| s.date);
        }
    }

    // Ids: a session replaces the stored one of its day.
    let mut write = Vec::new();
    let mut now: Vec<PlannedSession> = Vec::new();
    let mut used: BTreeSet<String> = BTreeSet::new();
    let all_ids: BTreeSet<&str> = input.sessions.iter().map(|s| s.id.as_str()).collect();
    for s in draft.sessions.into_iter().filter(|s| s.date >= from) {
        let mut s = PlannedSession { plan_id: Some(plan.id.clone()), ..s };
        match replaceable.iter().find(|o| o.date == s.date && !used.contains(&o.id)) {
            Some(o) => {
                s.id = o.id.clone();
                s.updated_at = o.updated_at;
                if s != *o {
                    s.updated_at = o.updated_at + 1;
                    write.push(s.clone());
                }
            }
            None => {
                s.id = (1..)
                    .map(|k| match k {
                        1 => format!("{}-{}", plan.id, s.date),
                        k => format!("{}-{}-{k}", plan.id, s.date),
                    })
                    .find(|id| !all_ids.contains(id.as_str()) && !used.contains(id))
                    .expect("a free id");
                s.updated_at = plan.created_at;
                write.push(s.clone());
            }
        }
        used.insert(s.id.clone());
        now.push(s);
    }
    let remove = replaceable.iter().filter(|o| !used.contains(&o.id)).map(|o| o.id.clone()).collect();

    // Week targets: what the plan holds now (past weeks keep theirs).
    let kept = sessions.iter().copied().filter(|s| {
        // A missed one (today's too, once the day is ridden) is made up by another.
        let missed = s.date < from && states.iter().any(|x| x.id == s.id && x.status == SessionStatus::Missed);
        ours(s) && !s.skipped && !missed && !replaceable.iter().any(|o| o.id == s.id)
    });
    let all: Vec<&PlannedSession> = kept.chain(now.iter()).collect();
    let mut p = plan.clone();
    p.name = if plan.request.events.is_empty() {
        plan.name.clone()
    } else {
        plan_name(&plan.request, draft.weeks.len() as u32)
    };
    p.weeks = draft
        .weeks
        .into_iter()
        .map(|mut w| {
            let last = w.start.shift(6);
            if last < from {
                return plan.week_of(w.start).cloned().unwrap_or(w);
            }
            let (tss, min) = all
                .iter()
                .filter(|s| s.date >= w.start && s.date <= last)
                .fold((0.0, 0), |(t, m), s| (t + s.target_tss, m + s.duration_min));
            w.target_tss = (tss * 10.0f64).round() / 10.0;
            w.target_min = min;
            w
        })
        .collect();
    // Frozen for the rest of the week (a change of races refreshes it): the phases as they
    // were stored when the week began, so a rerun moves nothing further, and the projected
    // Form % with today's the real one, so later runs compare like with like.
    p.anchor = match frozen.filter(|a| a.phases.len() == p.weeks.len()) {
        Some(a) => Some(PlanAnchor { tired, fresh, light, ..a.clone() }),
        None => Some(PlanAnchor {
            week_start: week,
            phases: if as_stored.phases.len() == p.weeks.len() {
                as_stored.phases.clone()
            } else {
                p.weeks.iter().map(|w| w.phase).collect()
            },
            form_pct: std::array::from_fn(|k| {
                let day = week.shift(k as i32);
                let today_real = real.filter(|_| day == today);
                today_real.or_else(|| form_in.get(&day).copied()).or(real).unwrap_or(0.0)
            }),
            tired,
            fresh,
            light,
        }),
    };
    Ok(Replan { plan: p, write, remove })
}

fn kind_of(s: &PlannedSession) -> K {
    match s.kind {
        SessionKind::Workout { workout_kind } => workout_kind,
        _ => K::Threshold,
    }
}

