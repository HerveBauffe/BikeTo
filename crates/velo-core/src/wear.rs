//! Bikes, components and maintenance tasks (D-38).
//!
//! Records, validation, default-bike resolution, component timelines through nesting,
//! usage and task status. Everything is computed on the fly from the activity list;
//! nothing here is stored. Pure: `now` (ms) and the UTC offset are passed in.
//!
//! Ideas from Dreeve's wear tracking (AGPL): re-implemented, no code copied.

use std::collections::{BTreeSet, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::activity::{Activity, Sport};
use crate::analytics::Day;

/// Longest bike, component or task name (chars).
pub const NAME_MAX: usize = 60;
/// Deepest nesting below a bike (a tube in a tyre on a wheel = 3).
pub const MAX_DEPTH: u32 = 3;
pub const SOON_AT: f64 = 0.8;
pub const DUE_AT: f64 = 0.98;

pub type Result<T> = std::result::Result<T, String>;

// ---------------------------------------------------------------------------
// Records

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RideType {
    Indoor,
    Road,
    Gravel,
    Mtb,
}

impl RideType {
    pub const ALL: [RideType; 4] = [RideType::Indoor, RideType::Road, RideType::Gravel, RideType::Mtb];

    /// `None` for non-cycling sports.
    pub fn of(sport: Sport) -> Option<RideType> {
        match sport {
            Sport::IndoorCycling => Some(RideType::Indoor),
            Sport::Cycling => Some(RideType::Road),
            Sport::GravelCycling => Some(RideType::Gravel),
            Sport::MountainBiking => Some(RideType::Mtb),
            _ => None,
        }
    }

    pub fn sport(self) -> Sport {
        match self {
            RideType::Indoor => Sport::IndoorCycling,
            RideType::Road => Sport::Cycling,
            RideType::Gravel => Sport::GravelCycling,
            RideType::Mtb => Sport::MountainBiking,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BikeKind {
    Indoor,
    Road,
    Gravel,
    Mtb,
    Other,
}

/// The bike is the default for `ride_type` from `from` (local date) on.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DefaultFrom {
    pub ride_type: RideType,
    pub from: Day,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bike {
    pub id: String,
    pub updated_at: i64,
    #[serde(default)]
    pub deleted: bool,
    pub created_at: i64,
    pub name: String,
    pub kind: BikeKind,
    #[serde(default)]
    pub notes: Option<String>,
    /// Usage before tracking.
    #[serde(default)]
    pub start_km: f64,
    #[serde(default)]
    pub start_hours: f64,
    #[serde(default)]
    pub defaults: Vec<DefaultFrom>,
    #[serde(default)]
    pub retired_at: Option<i64>,
    /// The Garmin Connect gear (uuids) that stands for this bike (D-60).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub garmin_gear: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ComponentKind {
    Chain,
    Cassette,
    Chainring,
    Crankset,
    Derailleur,
    Wheel,
    Tyre,
    Tube,
    BrakePads,
    Rotor,
    Cables,
    BarTape,
    Saddle,
    Pedals,
    BottomBracket,
    Headset,
    Battery,
    Other,
}

/// Where a component is installed, or what a task maintains: `{bike: id}` or
/// `{component: id}`.
#[derive(Clone, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Parent {
    Bike(String),
    Component(String),
}

/// A task's target has the same shape.
pub type Target = Parent;

/// One installation, `[from, to)` in ms; `to: None` = still installed.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Install {
    pub parent: Parent,
    pub from: i64,
    pub to: Option<i64>,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Component {
    pub id: String,
    pub updated_at: i64,
    #[serde(default)]
    pub deleted: bool,
    pub created_at: i64,
    pub name: String,
    pub kind: ComponentKind,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub start_km: f64,
    #[serde(default)]
    pub start_hours: f64,
    /// Sorted by `from`; only the last one may be open.
    #[serde(default)]
    pub installs: Vec<Install>,
    #[serde(default)]
    pub retired_at: Option<i64>,
}

impl Component {
    /// The open install, if any.
    pub fn current(&self) -> Option<&Install> {
        self.installs.last().filter(|i| i.to.is_none())
    }

    /// Close the open install at `at` (an install starting at `at` is dropped).
    fn close(&mut self, at: i64) -> Result<()> {
        if let Some(open) = self.current() {
            if at < open.from {
                return Err("The date is before the current installation".into());
            }
            if at == open.from {
                self.installs.pop();
            } else if let Some(last) = self.installs.last_mut() {
                last.to = Some(at);
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Unit {
    Km,
    Hours,
    Days,
    DaysUsed,
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Interval {
    pub unit: Unit,
    pub value: f64,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    pub id: String,
    pub at: i64,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: String,
    pub updated_at: i64,
    #[serde(default)]
    pub deleted: bool,
    pub created_at: i64,
    pub target: Target,
    pub name: String,
    pub interval: Interval,
    /// Counting start while the log is empty.
    pub since: i64,
    /// Sorted by `at`; the last entry is the last time it was done.
    #[serde(default)]
    pub log: Vec<LogEntry>,
}

impl Task {
    /// When counting starts: the last log entry, else `since`.
    pub fn last_done(&self) -> i64 {
        self.log.iter().map(|l| l.at).max().unwrap_or(self.since)
    }
}

// ---------------------------------------------------------------------------
// Validation

/// Trimmed, non-empty, at most [`NAME_MAX`] characters.
pub fn clean_name(name: &str) -> Result<String> {
    let n = name.trim();
    if n.is_empty() {
        return Err("The name can't be empty".into());
    }
    if n.chars().count() > NAME_MAX {
        return Err(format!("The name is longer than {NAME_MAX} characters"));
    }
    Ok(n.to_string())
}

/// Trimmed; empty = `None`.
pub fn clean_notes(notes: Option<&str>) -> Option<String> {
    notes.map(str::trim).filter(|n| !n.is_empty()).map(str::to_string)
}

fn check_start(km: f64, hours: f64) -> Result<()> {
    if !(km.is_finite() && km >= 0.0 && hours.is_finite() && hours >= 0.0) {
        return Err("Starting distance and hours must be 0 or more".into());
    }
    Ok(())
}

/// Name, start usage and at most one default per ride type.
pub fn validate_bike(b: &Bike) -> Result<()> {
    clean_name(&b.name)?;
    check_start(b.start_km, b.start_hours)?;
    let mut seen = HashSet::new();
    for d in &b.defaults {
        if !seen.insert(d.ride_type) {
            return Err("A bike can be the default only once per ride type".into());
        }
    }
    Ok(())
}

/// Installs sorted, `from < to`, no overlap, at most one open and only last.
pub fn validate_installs(installs: &[Install]) -> Result<()> {
    for (i, ins) in installs.iter().enumerate() {
        if let Some(to) = ins.to
            && to <= ins.from
        {
            return Err("An installation must end after it starts".into());
        }
        if ins.to.is_none() && i + 1 != installs.len() {
            return Err("Only the last installation can be open".into());
        }
        if let Some(next) = installs.get(i + 1) {
            if next.from < ins.from {
                return Err("Installations must be in date order".into());
            }
            if ins.to.is_none_or(|to| next.from < to) {
                return Err("Installations can't overlap".into());
            }
        }
    }
    Ok(())
}

/// One component on its own: name, start usage, installs, retirement, not its own parent.
pub fn validate_component(c: &Component) -> Result<()> {
    clean_name(&c.name)?;
    check_start(c.start_km, c.start_hours)?;
    validate_installs(&c.installs)?;
    if c.installs.iter().any(|i| i.parent == Parent::Component(c.id.clone())) {
        return Err("A component can't be inside itself".into());
    }
    if c.retired_at.is_some() && c.current().is_some() {
        return Err("A retired component can't be installed".into());
    }
    Ok(())
}

/// The whole gear after a change: every component valid, open installs in live parents,
/// no cycle and at most [`MAX_DEPTH`] levels below a bike at any time.
pub fn validate_gear(bikes: &[Bike], comps: &[Component]) -> Result<()> {
    let live_bikes: HashSet<&str> = bikes.iter().filter(|b| !b.deleted).map(|b| b.id.as_str()).collect();
    let live: Vec<&Component> = comps.iter().filter(|c| !c.deleted).collect();
    let ids: HashSet<&str> = live.iter().map(|c| c.id.as_str()).collect();
    for c in &live {
        validate_component(c)?;
        if let Some(open) = c.current() {
            let ok = match &open.parent {
                Parent::Bike(b) => live_bikes.contains(b.as_str()),
                Parent::Component(p) => ids.contains(p.as_str()),
            };
            if !ok {
                return Err("The bike or component to install in doesn't exist".into());
            }
        }
    }
    let by_id = index(&live);
    for c in &live {
        let segs = timeline(&c.id, &by_id, &mut Vec::new())?;
        if segs.iter().any(|s| s.depth > MAX_DEPTH) {
            return Err(format!("Components can be nested at most {MAX_DEPTH} levels deep"));
        }
    }
    Ok(())
}

/// Interval value > 0 and a name.
pub fn validate_task(t: &Task) -> Result<()> {
    clean_name(&t.name)?;
    if !(t.interval.value.is_finite() && t.interval.value > 0.0) {
        return Err("The interval must be more than 0".into());
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Default bike

fn retired_day(b: &Bike, tz: i32) -> Option<Day> {
    b.retired_at.map(|ms| Day::of_ms(ms, tz))
}

/// The default bike for `ride_type` on `day`: among live bikes with a default for it
/// from `day` or earlier and not retired by then, the latest `from` (ties: latest
/// `createdAt`).
pub fn default_bike(bikes: &[Bike], ride_type: RideType, day: Day, tz: i32) -> Option<&Bike> {
    bikes
        .iter()
        .filter(|b| !b.deleted && retired_day(b, tz).is_none_or(|r| day < r))
        .filter_map(|b| {
            let d = b.defaults.iter().find(|d| d.ride_type == ride_type && d.from <= day)?;
            Some((d.from, b.created_at, b))
        })
        .max_by(|x, y| (x.0, x.1).cmp(&(y.0, y.1)).then_with(|| x.2.id.cmp(&y.2.id)))
        .map(|x| x.2)
}

/// The bike to assign to a new activity (D-38): the default for its ride type on its
/// date; `None` for non-cycling sports or without a default.
pub fn auto_bike(bikes: &[Bike], sport: Sport, start_ms: i64, tz: i32) -> Option<String> {
    let rt = RideType::of(sport)?;
    default_bike(bikes, rt, Day::of_ms(start_ms, tz), tz).map(|b| b.id.clone())
}

/// Backfill candidates for a bike: indices of live cycling activities of a ride type in
/// its defaults, dated on/after that entry's `from`, for which it is the default on that
/// date and that aren't already on it. `(unassigned, on another bike)`.
pub fn backfill_matches(bike_id: &str, bikes: &[Bike], acts: &[Activity], tz: i32) -> (Vec<usize>, Vec<usize>) {
    let mut unassigned = Vec::new();
    let mut other = Vec::new();
    let Some(bike) = bikes.iter().find(|b| b.id == bike_id && !b.deleted) else {
        return (unassigned, other);
    };
    for (i, a) in acts.iter().enumerate() {
        if a.deleted || a.bike_id.as_deref() == Some(bike_id) {
            continue;
        }
        let Some(rt) = RideType::of(a.sport) else { continue };
        let day = Day::of_ms(a.start_time, tz);
        if !bike.defaults.iter().any(|d| d.ride_type == rt && d.from <= day) {
            continue;
        }
        if default_bike(bikes, rt, day, tz).is_none_or(|b| b.id != bike_id) {
            continue;
        }
        if a.bike_id.is_none() { unassigned.push(i) } else { other.push(i) }
    }
    (unassigned, other)
}

// ---------------------------------------------------------------------------
// Timelines

/// A component on a bike during `[from, to)`, `depth` levels below it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Seg {
    pub bike_id: String,
    pub from: i64,
    pub to: Option<i64>,
    pub depth: u32,
}

impl Seg {
    pub fn contains(&self, t: i64) -> bool {
        t >= self.from && self.to.is_none_or(|to| t < to)
    }
}

fn index<'a>(comps: &[&'a Component]) -> HashMap<&'a str, &'a Component> {
    comps.iter().map(|c| (c.id.as_str(), *c)).collect()
}

fn min_to(a: Option<i64>, b: Option<i64>) -> Option<i64> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.min(y)),
        (x, None) => x,
        (None, y) => y,
    }
}

/// The bike intervals of a component, through its parents. Unknown (deleted) parents
/// give nothing; a cycle is an error.
pub fn timeline(id: &str, comps: &HashMap<&str, &Component>, stack: &mut Vec<String>) -> Result<Vec<Seg>> {
    if stack.iter().any(|s| s == id) {
        return Err("A component can't be inside itself".into());
    }
    let Some(c) = comps.get(id) else { return Ok(Vec::new()) };
    stack.push(id.to_string());
    let mut out = Vec::new();
    for ins in &c.installs {
        match &ins.parent {
            Parent::Bike(b) => out.push(Seg { bike_id: b.clone(), from: ins.from, to: ins.to, depth: 1 }),
            Parent::Component(p) => {
                for s in timeline(p, comps, stack)? {
                    let from = ins.from.max(s.from);
                    let to = min_to(ins.to, s.to);
                    if to.is_none_or(|t| from < t) {
                        out.push(Seg { bike_id: s.bike_id, from, to, depth: s.depth + 1 });
                    }
                }
            }
        }
    }
    stack.pop();
    Ok(out)
}

// ---------------------------------------------------------------------------
// Usage

#[derive(Clone, PartialEq, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub km: f64,
    pub hours: f64,
    pub rides: u32,
    pub days_used: u32,
    pub last_ride: Option<i64>,
}

#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KmHours {
    pub km: f64,
    pub hours: f64,
}

fn km(a: &Activity) -> f64 {
    a.distance_m.filter(|d| d.is_finite() && *d > 0.0).unwrap_or(0.0) / 1000.0
}

fn hours(a: &Activity) -> f64 {
    f64::from(a.moving_s) / 3600.0
}

/// Usage of a set of activities, plus starting values.
pub fn usage_of<'a>(acts: impl IntoIterator<Item = &'a Activity>, start_km: f64, start_hours: f64, tz: i32) -> Usage {
    let mut u = Usage { km: start_km, hours: start_hours, ..Usage::default() };
    let mut days = BTreeSet::new();
    for a in acts {
        u.km += km(a);
        u.hours += hours(a);
        u.rides += 1;
        days.insert(Day::of_ms(a.start_time, tz));
        u.last_ride = Some(u.last_ride.map_or(a.start_time, |l| l.max(a.start_time)));
    }
    u.days_used = days.len() as u32;
    u
}

// ---------------------------------------------------------------------------
// Views

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Ok,
    Soon,
    Due,
    Overdue,
    Inactive,
}

impl Status {
    /// `ok` < 0.8 ≤ `soon` < 0.98 ≤ `due` ≤ 1.0 < `overdue`.
    pub fn of(progress: f64) -> Status {
        if progress > 1.0 {
            Status::Overdue
        } else if progress >= DUE_AT {
            Status::Due
        } else if progress >= SOON_AT {
            Status::Soon
        } else {
            Status::Ok
        }
    }

    pub fn is_alert(self) -> bool {
        matches!(self, Status::Due | Status::Overdue)
    }

    fn rank(self) -> u8 {
        match self {
            Status::Inactive => 0,
            Status::Ok => 1,
            Status::Soon => 2,
            Status::Due => 3,
            Status::Overdue => 4,
        }
    }
}

#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BikeView {
    #[serde(flatten)]
    pub bike: Bike,
    pub usage: Usage,
    /// Ride types it is the default for today.
    pub default_now: Vec<RideType>,
    /// Installed now, directly on the bike.
    pub component_ids: Vec<String>,
    /// Its tasks and those of components on it now.
    pub due_count: u32,
    pub overdue_count: u32,
}

#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComponentView {
    #[serde(flatten)]
    pub component: Component,
    pub usage: Usage,
    pub since_install: Option<KmHours>,
    pub parent: Option<Parent>,
    /// Bike it is on now, through nesting.
    pub bike_id: Option<String>,
    /// Names of where it is now ("Road bike › Rear wheel"); "" when spare.
    pub path: String,
    pub child_ids: Vec<String>,
}

#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskView {
    #[serde(flatten)]
    pub task: Task,
    pub target_name: String,
    pub bike_id: Option<String>,
    pub last_done: i64,
    pub used: f64,
    pub progress: f64,
    pub remaining: f64,
    pub status: Status,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GearOverview {
    pub bikes: Vec<BikeView>,
    pub components: Vec<ComponentView>,
    pub tasks: Vec<TaskView>,
    pub alerts: Vec<TaskView>,
}

/// Inputs of [`overview`]; deleted records are ignored.
pub struct GearInput<'a> {
    pub bikes: &'a [Bike],
    pub components: &'a [Component],
    pub tasks: &'a [Task],
    pub activities: &'a [Activity],
    pub now_ms: i64,
    pub tz_offset_min: i32,
}

/// Live cycling activities by bike.
fn rides_by_bike(acts: &[Activity]) -> HashMap<&str, Vec<&Activity>> {
    let mut m: HashMap<&str, Vec<&Activity>> = HashMap::new();
    for a in acts.iter().filter(|a| !a.deleted && a.sport.is_cycling()) {
        if let Some(b) = a.bike_id.as_deref() {
            m.entry(b).or_default().push(a);
        }
    }
    m
}

fn in_segs<'a>(segs: &'a [Seg], rides: &'a HashMap<&str, Vec<&'a Activity>>) -> impl Iterator<Item = &'a Activity> + 'a {
    let mut seen = HashSet::new();
    segs.iter()
        .flat_map(move |s| {
            rides
                .get(s.bike_id.as_str())
                .into_iter()
                .flatten()
                .filter(move |a| s.contains(a.start_time))
                .copied()
        })
        .filter(move |a| seen.insert(a.id.as_str()))
}

fn by_name(a: &str, b: &str) -> std::cmp::Ordering {
    a.to_lowercase().cmp(&b.to_lowercase()).then_with(|| a.cmp(b))
}

/// Everything the Gear screens show.
pub fn overview(input: &GearInput) -> GearOverview {
    let tz = input.tz_offset_min;
    let today = Day::of_ms(input.now_ms, tz);
    let bikes: Vec<&Bike> = input.bikes.iter().filter(|b| !b.deleted).collect();
    let comps: Vec<&Component> = input.components.iter().filter(|c| !c.deleted).collect();
    let bike_by_id: HashMap<&str, &Bike> = bikes.iter().map(|b| (b.id.as_str(), *b)).collect();
    let comp_by_id = index(&comps);
    let rides = rides_by_bike(input.activities);
    let segs: HashMap<&str, Vec<Seg>> = comps
        .iter()
        .map(|c| (c.id.as_str(), timeline(&c.id, &comp_by_id, &mut Vec::new()).unwrap_or_default()))
        .collect();

    // Where each component is now.
    let now_bike = |id: &str| -> Option<String> {
        segs.get(id)?.iter().find(|s| s.to.is_none()).map(|s| s.bike_id.clone())
    };
    let path_of = |c: &Component| -> String {
        let mut names = Vec::new();
        let mut cur = c.current().map(|i| i.parent.clone());
        let mut guard = 0;
        while let Some(p) = cur {
            guard += 1;
            if guard > 16 {
                break;
            }
            match p {
                Parent::Bike(b) => {
                    names.push(bike_by_id.get(b.as_str()).map_or("?".to_string(), |b| b.name.clone()));
                    cur = None;
                }
                Parent::Component(id) => {
                    let pc = comp_by_id.get(id.as_str());
                    names.push(pc.map_or("?".to_string(), |c| c.name.clone()));
                    cur = pc.and_then(|c| c.current().map(|i| i.parent.clone()));
                }
            }
        }
        names.reverse();
        names.join(" › ")
    };

    let mut components: Vec<ComponentView> = comps
        .iter()
        .map(|c| {
            let s = &segs[c.id.as_str()];
            let usage = usage_of(in_segs(s, &rides), c.start_km, c.start_hours, tz);
            let since_install = c.current().map(|open| {
                let mut kh = KmHours::default();
                for a in in_segs(s, &rides).filter(|a| a.start_time >= open.from) {
                    kh.km += km(a);
                    kh.hours += hours(a);
                }
                kh
            });
            let child_ids = comps
                .iter()
                .filter(|x| x.current().is_some_and(|i| i.parent == Parent::Component(c.id.clone())))
                .map(|x| x.id.clone())
                .collect();
            ComponentView {
                component: (*c).clone(),
                usage,
                since_install,
                parent: c.current().map(|i| i.parent.clone()),
                bike_id: now_bike(&c.id),
                path: path_of(c),
                child_ids,
            }
        })
        .collect();
    components.sort_by(|a, b| by_name(&a.path, &b.path).then_with(|| by_name(&a.component.name, &b.component.name)));

    // Tasks.
    let mut tasks: Vec<TaskView> = input
        .tasks
        .iter()
        .filter(|t| !t.deleted)
        .filter_map(|t| {
            let last_done = t.last_done();
            let (name, bike_id, retired, acts): (String, Option<String>, bool, Vec<&Activity>) = match &t.target {
                Parent::Bike(b) => {
                    let bike = bike_by_id.get(b.as_str())?;
                    let acts = rides.get(b.as_str()).map(|v| v.to_vec()).unwrap_or_default();
                    (bike.name.clone(), Some(b.clone()), bike.retired_at.is_some(), acts)
                }
                Parent::Component(id) => {
                    let c = comp_by_id.get(id.as_str())?;
                    let bike_id = now_bike(id);
                    let bike_retired = bike_id
                        .as_deref()
                        .and_then(|b| bike_by_id.get(b))
                        .is_some_and(|b| b.retired_at.is_some());
                    let acts = in_segs(&segs[id.as_str()], &rides).collect();
                    (c.name.clone(), bike_id, c.retired_at.is_some() || bike_retired, acts)
                }
            };
            let after: Vec<&Activity> = acts.into_iter().filter(|a| a.start_time > last_done).collect();
            let used = match t.interval.unit {
                Unit::Km => after.iter().map(|a| km(a)).sum(),
                Unit::Hours => after.iter().map(|a| hours(a)).sum(),
                Unit::Days => f64::from(today.since(Day::of_ms(last_done, tz)).max(0)),
                Unit::DaysUsed => {
                    after.iter().map(|a| Day::of_ms(a.start_time, tz)).collect::<BTreeSet<_>>().len() as f64
                }
            };
            let value = t.interval.value;
            let progress = if value > 0.0 { used / value } else { 0.0 };
            Some(TaskView {
                task: t.clone(),
                target_name: name,
                bike_id,
                last_done,
                used,
                progress,
                remaining: value - used,
                status: if retired { Status::Inactive } else { Status::of(progress) },
            })
        })
        .collect();
    tasks.sort_by(|a, b| {
        (a.status == Status::Inactive)
            .cmp(&(b.status == Status::Inactive))
            .then(b.progress.total_cmp(&a.progress))
            .then_with(|| by_name(&a.task.name, &b.task.name))
    });
    let mut alerts: Vec<TaskView> = tasks.iter().filter(|t| t.status.is_alert()).cloned().collect();
    alerts.sort_by(|a, b| b.status.rank().cmp(&a.status.rank()).then(b.progress.total_cmp(&a.progress)));

    // Bikes.
    let mut bikes_out: Vec<BikeView> = bikes
        .iter()
        .map(|b| {
            let usage = usage_of(rides.get(b.id.as_str()).into_iter().flatten().copied(), b.start_km, b.start_hours, tz);
            let default_now = RideType::ALL
                .into_iter()
                .filter(|rt| default_bike(input.bikes, *rt, today, tz).is_some_and(|d| d.id == b.id))
                .collect();
            let component_ids = components
                .iter()
                .filter(|c| c.parent == Some(Parent::Bike(b.id.clone())))
                .map(|c| c.component.id.clone())
                .collect();
            let mine = tasks.iter().filter(|t| t.bike_id.as_deref() == Some(b.id.as_str()));
            let (mut due, mut overdue) = (0, 0);
            for t in mine {
                match t.status {
                    Status::Due => due += 1,
                    Status::Overdue => overdue += 1,
                    _ => {}
                }
            }
            BikeView {
                bike: (*b).clone(),
                usage,
                default_now,
                component_ids,
                due_count: due,
                overdue_count: overdue,
            }
        })
        .collect();
    bikes_out.sort_by(|a, b| {
        a.bike
            .retired_at
            .is_some()
            .cmp(&b.bike.retired_at.is_some())
            .then_with(|| by_name(&a.bike.name, &b.bike.name))
    });

    GearOverview { bikes: bikes_out, components, tasks, alerts }
}

/// Tasks of `bike_id` that crossed into `due`/`overdue` between two overviews (the
/// Summary after a ride).
pub fn new_alerts(before: &GearOverview, after: &GearOverview, bike_id: &str) -> Vec<TaskView> {
    let prev: HashMap<&str, Status> = before.tasks.iter().map(|t| (t.task.id.as_str(), t.status)).collect();
    after
        .alerts
        .iter()
        .filter(|t| t.bike_id.as_deref() == Some(bike_id))
        .filter(|t| prev.get(t.task.id.as_str()).is_none_or(|p| p.rank() < t.status.rank()))
        .cloned()
        .collect()
}

// ---------------------------------------------------------------------------
// Edits (pure; the caller stamps `updatedAt` and validates the whole gear)

/// Close the open install at `at` and open one in `parent` (`None` = spare).
pub fn install(c: &mut Component, parent: Option<Parent>, at: i64) -> Result<()> {
    if c.retired_at.is_some() && parent.is_some() {
        return Err("A retired component can't be installed".into());
    }
    if c.current().is_none()
        && let Some(last) = c.installs.last()
        && last.to.is_some_and(|to| at < to)
    {
        return Err("The date is before the last removal".into());
    }
    c.close(at)?;
    if let Some(parent) = parent {
        if parent == Parent::Component(c.id.clone()) {
            return Err("A component can't be inside itself".into());
        }
        c.installs.push(Install { parent, from: at, to: None });
    }
    Ok(())
}

/// Retire at `at` (closes the open install).
pub fn retire(c: &mut Component, at: i64) -> Result<()> {
    c.close(at)?;
    c.retired_at = Some(at);
    Ok(())
}

/// Result of [`replace`]: the retired old one, the new one, children moved to it.
pub struct Replaced {
    pub old: Component,
    pub new: Component,
    pub children: Vec<Component>,
    pub tasks: Vec<Task>,
}

/// Replace `old` by a new component of the same kind at `at`: the old one is retired,
/// the new one takes its place, the old one's children move to the new one, and the old
/// one's tasks are copied (`since = at`, empty log) when `copy_tasks`. Ids of the new
/// tasks come from `new_id`.
#[allow(clippy::too_many_arguments)]
pub fn replace(
    old: &Component,
    comps: &[Component],
    tasks: &[Task],
    new_id: String,
    name: &str,
    at: i64,
    copy_tasks: bool,
    now_ms: i64,
    mut task_id: impl FnMut() -> String,
) -> Result<Replaced> {
    if old.retired_at.is_some() {
        return Err("This component is already retired".into());
    }
    let name = clean_name(name)?;
    let place = old.current().map(|i| i.parent.clone());
    let mut retired = old.clone();
    retire(&mut retired, at)?;
    let mut new = Component {
        id: new_id.clone(),
        updated_at: now_ms,
        deleted: false,
        created_at: now_ms,
        name,
        kind: old.kind,
        notes: None,
        start_km: 0.0,
        start_hours: 0.0,
        installs: Vec::new(),
        retired_at: None,
    };
    install(&mut new, place, at)?;
    let mut children = Vec::new();
    for c in comps.iter().filter(|c| !c.deleted && c.current().is_some_and(|i| i.parent == Parent::Component(old.id.clone()))) {
        let mut c = c.clone();
        install(&mut c, Some(Parent::Component(new_id.clone())), at)?;
        children.push(c);
    }
    let tasks = if copy_tasks {
        tasks
            .iter()
            .filter(|t| !t.deleted && t.target == Parent::Component(old.id.clone()))
            .map(|t| Task {
                id: task_id(),
                updated_at: now_ms,
                deleted: false,
                created_at: now_ms,
                target: Parent::Component(new_id.clone()),
                name: t.name.clone(),
                interval: t.interval,
                since: at,
                log: Vec::new(),
            })
            .collect()
    } else {
        Vec::new()
    };
    Ok(Replaced { old: retired, new, children, tasks })
}

#[cfg(test)]
mod tests;
