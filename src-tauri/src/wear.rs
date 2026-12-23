//! Bikes, components and maintenance (D-38).
//!
//! The model, validation and usage math live in `velo_core::wear`; this module loads and
//! saves the `bike`, `component` and `maintenance` records (`sort_key` = `createdAt`),
//! assigns default bikes to new activities and runs the commands. Functions below the
//! commands take a `&Connection` plus the clock and UTC offset, so they are tested on an
//! in-memory database.
//!
//! - Writes stamp `updatedAt = max(now, previous + 1)`, so an edit always wins (D-09).
//! - Days use the device's UTC offset (D-33). The recorder and the FIT import have none,
//!   so the last offset any command received is remembered ([`note_tz`]).

use crate::storage::{self, Record};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicI32, Ordering};
use crate::plan::blocking;
use velo_core::activity::{Activity, Sport};
use velo_core::wear::{
    self, Bike, BikeKind, Component, ComponentKind, DefaultFrom, GearInput, GearOverview, Install, Interval, LogEntry,
    Parent, Task, TaskView, Target,
};

pub type Result<T> = std::result::Result<T, String>;

impl Record for Bike {
    const KIND: &'static str = "bike";
    fn id(&self) -> std::borrow::Cow<'_, str> {
        self.id.as_str().into()
    }
    fn updated_at(&self) -> i64 {
        self.updated_at
    }
    fn deleted(&self) -> bool {
        self.deleted
    }
    fn sort_key(&self) -> i64 {
        self.created_at
    }
}

impl Record for Component {
    const KIND: &'static str = "component";
    fn id(&self) -> std::borrow::Cow<'_, str> {
        self.id.as_str().into()
    }
    fn updated_at(&self) -> i64 {
        self.updated_at
    }
    fn deleted(&self) -> bool {
        self.deleted
    }
    fn sort_key(&self) -> i64 {
        self.created_at
    }
}

impl Record for Task {
    const KIND: &'static str = "maintenance";
    fn id(&self) -> std::borrow::Cow<'_, str> {
        self.id.as_str().into()
    }
    fn updated_at(&self) -> i64 {
        self.updated_at
    }
    fn deleted(&self) -> bool {
        self.deleted
    }
    fn sort_key(&self) -> i64 {
        self.created_at
    }
}

fn stamp(now_ms: i64, prev: i64) -> i64 {
    now_ms.max(prev + 1)
}

fn new_id() -> String {
    ulid::Ulid::generate().to_string()
}

// ---------------------------------------------------------------------------
// UTC offset

/// Last device UTC offset seen (minutes east of UTC).
static TZ: AtomicI32 = AtomicI32::new(0);
/// Where the last offset is kept between launches (this device only, not synced).
static TZ_FILE: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// The offset stored in `path`, when it holds a sane one.
fn read_tz(path: &std::path::Path) -> Option<i32> {
    std::fs::read_to_string(path).ok()?.trim().parse::<i32>().ok().filter(|t| (-14 * 60..=14 * 60).contains(t))
}

/// At startup: remember where the offset is persisted and load the one from last launch,
/// so day bucketing (the threshold history, background re-analysis) is right before the
/// frontend sends its own.
pub fn load_tz(dir: &std::path::Path) {
    let path = dir.join("tz_offset");
    if let Some(t) = read_tz(&path) {
        TZ.store(t, Ordering::Relaxed);
    }
    let _ = TZ_FILE.set(path);
}

/// Remember the device's UTC offset (called by commands that receive one); a changed
/// offset is written to disk.
pub fn note_tz(tz_offset_min: i32) {
    if TZ.swap(tz_offset_min, Ordering::Relaxed) != tz_offset_min
        && let Some(p) = TZ_FILE.get()
    {
        let _ = std::fs::write(p, tz_offset_min.to_string());
    }
}

/// The given offset (remembered), else the last one seen (0 before any).
pub fn tz(given: Option<i32>) -> i32 {
    match given {
        Some(t) => {
            note_tz(t);
            t
        }
        None => TZ.load(Ordering::Relaxed),
    }
}

// ---------------------------------------------------------------------------
// Loading

/// Live gear records.
pub struct Gear {
    pub bikes: Vec<Bike>,
    pub components: Vec<Component>,
    pub tasks: Vec<Task>,
}

pub fn load(conn: &Connection) -> Result<Gear> {
    Ok(Gear { bikes: storage::list(conn)?, components: storage::list(conn)?, tasks: storage::list(conn)? })
}

fn get_bike(conn: &Connection, id: &str) -> Result<Bike> {
    storage::get::<Bike>(conn, id)?.filter(|b| !b.deleted).ok_or_else(|| "Bike not found".into())
}

fn get_component(conn: &Connection, id: &str) -> Result<Component> {
    storage::get::<Component>(conn, id)?.filter(|c| !c.deleted).ok_or_else(|| "Component not found".into())
}

fn get_task(conn: &Connection, id: &str) -> Result<Task> {
    storage::get::<Task>(conn, id)?.filter(|t| !t.deleted).ok_or_else(|| "Task not found".into())
}

pub fn overview(conn: &Connection, now_ms: i64, tz: i32) -> Result<GearOverview> {
    let g = load(conn)?;
    let acts = storage::list::<Activity>(conn)?;
    Ok(wear::overview(&GearInput {
        bikes: &g.bikes,
        components: &g.components,
        tasks: &g.tasks,
        activities: &acts,
        now_ms,
        tz_offset_min: tz,
    }))
}

/// Validate the gear with `changed` components replacing (or added to) the stored ones.
fn check_gear(g: &Gear, changed: &[&Component]) -> Result<()> {
    let mut comps: Vec<Component> = g.components.iter().filter(|c| !changed.iter().any(|x| x.id == c.id)).cloned().collect();
    comps.extend(changed.iter().map(|c| (*c).clone()));
    wear::validate_gear(&g.bikes, &comps)
}

// ---------------------------------------------------------------------------
// Auto-assign and ride alerts

/// The default bike for a new activity (D-38), when it has none and is a cycling one.
pub fn auto_assign(conn: &Connection, a: &mut Activity, tz: i32) -> Result<()> {
    if a.bike_id.is_none() && a.sport.is_cycling() {
        let bikes = storage::list::<Bike>(conn)?;
        a.bike_id = wear::auto_bike(&bikes, a.sport, a.start_time, tz);
    }
    Ok(())
}

/// Tasks of the stored activity's bike that became due/overdue with it.
pub fn ride_alerts(conn: &Connection, a: &Activity, now_ms: i64, tz: i32) -> Result<Vec<TaskView>> {
    let Some(bike_id) = a.bike_id.as_deref() else { return Ok(Vec::new()) };
    let g = load(conn)?;
    let acts = storage::list::<Activity>(conn)?;
    let without: Vec<Activity> = acts.iter().filter(|x| x.id != a.id).cloned().collect();
    let view = |acts: &[Activity]| {
        wear::overview(&GearInput {
            bikes: &g.bikes,
            components: &g.components,
            tasks: &g.tasks,
            activities: acts,
            now_ms,
            tz_offset_min: tz,
        })
    };
    Ok(wear::new_alerts(&view(&without), &view(&acts), bike_id))
}

// ---------------------------------------------------------------------------
// Bikes

#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BikeInput {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    pub kind: BikeKind,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub start_km: f64,
    #[serde(default)]
    pub start_hours: f64,
    #[serde(default)]
    pub defaults: Vec<DefaultFrom>,
    #[serde(default)]
    pub retired_at: Option<i64>,
}

pub fn save_bike(conn: &Connection, input: BikeInput, now_ms: i64) -> Result<Bike> {
    let prev = input.id.as_deref().map(|id| get_bike(conn, id)).transpose()?;
    let mut defaults = input.defaults;
    defaults.sort_by_key(|d| d.ride_type);
    let b = Bike {
        id: prev.as_ref().map_or_else(new_id, |p| p.id.clone()),
        updated_at: prev.as_ref().map_or(now_ms, |p| stamp(now_ms, p.updated_at)),
        deleted: false,
        created_at: prev.as_ref().map_or(now_ms, |p| p.created_at),
        name: wear::clean_name(&input.name)?,
        kind: input.kind,
        notes: wear::clean_notes(input.notes.as_deref()),
        start_km: input.start_km,
        start_hours: input.start_hours,
        defaults,
        retired_at: input.retired_at,
        garmin_gear: prev.map(|p| p.garmin_gear).unwrap_or_default(),
    };
    wear::validate_bike(&b)?;
    storage::put(conn, &b)?;
    Ok(b)
}

/// Tombstone a bike: its activities lose it, components directly on it go spare now, its
/// tasks are tombstoned.
pub fn delete_bike(conn: &mut Connection, id: &str, now_ms: i64) -> Result<()> {
    let mut b = get_bike(conn, id)?;
    let g = load(conn)?;
    let acts = storage::list::<Activity>(conn)?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    b.deleted = true;
    b.updated_at = stamp(now_ms, b.updated_at);
    storage::put(&tx, &b)?;
    for mut a in acts.into_iter().filter(|a| a.bike_id.as_deref() == Some(id)) {
        a.bike_id = None;
        a.updated_at = stamp(now_ms, a.updated_at);
        storage::put(&tx, &a)?;
    }
    let parent = Parent::Bike(id.to_string());
    close_children(&tx, &g.components, &parent, now_ms)?;
    tombstone_tasks(&tx, &g.tasks, &parent, now_ms)?;
    tx.commit().map_err(|e| e.to_string())
}

/// Components installed now directly in `parent` go spare at `now_ms`.
fn close_children(conn: &Connection, comps: &[Component], parent: &Parent, now_ms: i64) -> Result<()> {
    for c in comps.iter().filter(|c| c.current().is_some_and(|i| &i.parent == parent)) {
        let mut c = c.clone();
        let at = now_ms.max(c.current().map_or(now_ms, |i| i.from));
        wear::install(&mut c, None, at)?;
        c.updated_at = stamp(now_ms, c.updated_at);
        storage::put(conn, &c)?;
    }
    Ok(())
}

fn tombstone_tasks(conn: &Connection, tasks: &[Task], target: &Target, now_ms: i64) -> Result<()> {
    for t in tasks.iter().filter(|t| &t.target == target) {
        let mut t = t.clone();
        t.deleted = true;
        t.updated_at = stamp(now_ms, t.updated_at);
        storage::put(conn, &t)?;
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackfillPreview {
    pub unassigned: usize,
    pub other_bike: usize,
}

pub fn backfill_preview(conn: &Connection, id: &str, tz: i32) -> Result<BackfillPreview> {
    let bikes = storage::list::<Bike>(conn)?;
    get_bike(conn, id)?;
    let acts = storage::list::<Activity>(conn)?;
    let (u, o) = wear::backfill_matches(id, &bikes, &acts, tz);
    Ok(BackfillPreview { unassigned: u.len(), other_bike: o.len() })
}

/// Assign the bike to its matching past rides; `overwrite` also takes rides set to
/// another bike. Returns the number changed.
pub fn backfill(conn: &mut Connection, id: &str, overwrite: bool, now_ms: i64, tz: i32) -> Result<usize> {
    let bikes = storage::list::<Bike>(conn)?;
    get_bike(conn, id)?;
    let acts = storage::list::<Activity>(conn)?;
    let (mut idx, other) = wear::backfill_matches(id, &bikes, &acts, tz);
    if overwrite {
        idx.extend(other);
    }
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    for i in &idx {
        let mut a = acts[*i].clone();
        a.bike_id = Some(id.to_string());
        a.updated_at = stamp(now_ms, a.updated_at);
        storage::put(&tx, &a)?;
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(idx.len())
}

// ---------------------------------------------------------------------------
// Components

#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComponentInput {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    pub kind: ComponentKind,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub start_km: f64,
    #[serde(default)]
    pub start_hours: f64,
    /// New component only: install right away.
    #[serde(default)]
    pub parent: Option<Parent>,
    #[serde(default)]
    pub at: Option<i64>,
}

pub fn save_component(conn: &Connection, input: ComponentInput, now_ms: i64) -> Result<Component> {
    let g = load(conn)?;
    let c = match input.id.as_deref() {
        Some(id) => {
            let prev = get_component(conn, id)?;
            Component {
                updated_at: stamp(now_ms, prev.updated_at),
                name: wear::clean_name(&input.name)?,
                kind: input.kind,
                notes: wear::clean_notes(input.notes.as_deref()),
                start_km: input.start_km,
                start_hours: input.start_hours,
                ..prev
            }
        }
        None => {
            let mut c = Component {
                id: new_id(),
                updated_at: now_ms,
                deleted: false,
                created_at: now_ms,
                name: wear::clean_name(&input.name)?,
                kind: input.kind,
                notes: wear::clean_notes(input.notes.as_deref()),
                start_km: input.start_km,
                start_hours: input.start_hours,
                installs: Vec::new(),
                retired_at: None,
            };
            if let Some(p) = input.parent {
                wear::install(&mut c, Some(p), input.at.unwrap_or(now_ms))?;
            }
            c
        }
    };
    check_gear(&g, &[&c])?;
    storage::put(conn, &c)?;
    Ok(c)
}

/// Apply `f` to a stored component, validate the gear and save.
fn edit_component(conn: &Connection, id: &str, now_ms: i64, f: impl FnOnce(&mut Component) -> Result<()>) -> Result<Component> {
    let g = load(conn)?;
    let mut c = get_component(conn, id)?;
    f(&mut c)?;
    c.updated_at = stamp(now_ms, c.updated_at);
    check_gear(&g, &[&c])?;
    storage::put(conn, &c)?;
    Ok(c)
}

pub fn install_component(conn: &Connection, id: &str, parent: Option<Parent>, at: i64, now_ms: i64) -> Result<Component> {
    edit_component(conn, id, now_ms, |c| wear::install(c, parent, at))
}

pub fn set_installs(conn: &Connection, id: &str, mut installs: Vec<Install>, now_ms: i64) -> Result<Component> {
    installs.sort_by_key(|i| i.from);
    edit_component(conn, id, now_ms, |c| {
        c.installs = installs;
        Ok(())
    })
}

pub fn retire_component(conn: &Connection, id: &str, at: i64, now_ms: i64) -> Result<Component> {
    edit_component(conn, id, now_ms, |c| wear::retire(c, at))
}

pub fn replace_component(conn: &mut Connection, id: &str, name: &str, at: i64, copy_tasks: bool, now_ms: i64) -> Result<Component> {
    let g = load(conn)?;
    let old = get_component(conn, id)?;
    let mut r = wear::replace(&old, &g.components, &g.tasks, new_id(), name, at, copy_tasks, now_ms, new_id)?;
    r.old.updated_at = stamp(now_ms, r.old.updated_at);
    for c in &mut r.children {
        c.updated_at = stamp(now_ms, c.updated_at);
    }
    let mut changed: Vec<&Component> = vec![&r.old, &r.new];
    changed.extend(r.children.iter());
    check_gear(&g, &changed)?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    for c in changed {
        storage::put(&tx, c)?;
    }
    for t in &r.tasks {
        storage::put(&tx, t)?;
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(r.new)
}

/// Tombstone a component and its tasks; its children go spare now.
pub fn delete_component(conn: &mut Connection, id: &str, now_ms: i64) -> Result<()> {
    let mut c = get_component(conn, id)?;
    let g = load(conn)?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    c.deleted = true;
    c.updated_at = stamp(now_ms, c.updated_at);
    storage::put(&tx, &c)?;
    let parent = Parent::Component(id.to_string());
    close_children(&tx, &g.components, &parent, now_ms)?;
    tombstone_tasks(&tx, &g.tasks, &parent, now_ms)?;
    tx.commit().map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// Maintenance tasks

#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskInput {
    #[serde(default)]
    pub id: Option<String>,
    pub target: Target,
    pub name: String,
    pub interval: Interval,
    /// Counting start while the log is empty; default: creation (new) or unchanged.
    #[serde(default)]
    pub since: Option<i64>,
}

fn check_target(conn: &Connection, target: &Target) -> Result<()> {
    match target {
        Parent::Bike(id) => get_bike(conn, id).map(drop),
        Parent::Component(id) => get_component(conn, id).map(drop),
    }
}

pub fn save_task(conn: &Connection, input: TaskInput, now_ms: i64) -> Result<Task> {
    check_target(conn, &input.target)?;
    let prev = input.id.as_deref().map(|id| get_task(conn, id)).transpose()?;
    let t = Task {
        id: prev.as_ref().map_or_else(new_id, |p| p.id.clone()),
        updated_at: prev.as_ref().map_or(now_ms, |p| stamp(now_ms, p.updated_at)),
        deleted: false,
        created_at: prev.as_ref().map_or(now_ms, |p| p.created_at),
        target: input.target,
        name: wear::clean_name(&input.name)?,
        interval: input.interval,
        since: input.since.or(prev.as_ref().map(|p| p.since)).unwrap_or(now_ms),
        log: prev.map(|p| p.log).unwrap_or_default(),
    };
    wear::validate_task(&t)?;
    storage::put(conn, &t)?;
    Ok(t)
}

pub fn task_done(conn: &Connection, id: &str, at: i64, note: Option<String>, now_ms: i64) -> Result<Task> {
    let mut t = get_task(conn, id)?;
    t.log.push(LogEntry { id: new_id(), at, note: wear::clean_notes(note.as_deref()) });
    t.log.sort_by_key(|l| l.at);
    t.updated_at = stamp(now_ms, t.updated_at);
    storage::put(conn, &t)?;
    Ok(t)
}

pub fn task_log_delete(conn: &Connection, id: &str, log_id: &str, now_ms: i64) -> Result<Task> {
    let mut t = get_task(conn, id)?;
    let n = t.log.len();
    t.log.retain(|l| l.id != log_id);
    if t.log.len() == n {
        return Err("Log entry not found".into());
    }
    t.updated_at = stamp(now_ms, t.updated_at);
    storage::put(conn, &t)?;
    Ok(t)
}

pub fn delete_task(conn: &Connection, id: &str, now_ms: i64) -> Result<()> {
    let mut t = get_task(conn, id)?;
    t.deleted = true;
    t.updated_at = stamp(now_ms, t.updated_at);
    storage::put(conn, &t)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Activity bulk edits

/// Set (or clear) the bike of cycling activities; others are skipped. Returns the number changed.
pub fn set_bike(conn: &mut Connection, ids: &[String], bike_id: Option<String>, now_ms: i64) -> Result<usize> {
    if let Some(b) = bike_id.as_deref() {
        get_bike(conn, b)?;
    }
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let mut n = 0;
    for id in ids {
        let Some(mut a) = storage::get::<Activity>(&tx, id)?.filter(|a| !a.deleted) else { continue };
        if !a.sport.is_cycling() || a.bike_id == bike_id {
            continue;
        }
        a.bike_id = bike_id.clone();
        a.updated_at = stamp(now_ms, a.updated_at);
        storage::put(&tx, &a)?;
        n += 1;
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(n)
}

/// Change the ride type of cycling activities (cycling family only). A name equal to the
/// old sport's label follows the new one. Returns the number changed.
pub fn set_sport(conn: &mut Connection, ids: &[String], sport: Sport, now_ms: i64) -> Result<usize> {
    if !sport.is_cycling() {
        return Err("Only cycling ride types can be set".into());
    }
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let mut n = 0;
    for id in ids {
        let Some(mut a) = storage::get::<Activity>(&tx, id)?.filter(|a| !a.deleted) else { continue };
        if !a.sport.is_cycling() || a.sport == sport {
            continue;
        }
        if a.name == crate::analytics::sport_label(a.sport) {
            a.name = crate::analytics::sport_label(sport).to_string();
        }
        a.sport = sport;
        a.updated_at = stamp(now_ms, a.updated_at);
        storage::put(&tx, &a)?;
        n += 1;
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(n)
}

// ---------------------------------------------------------------------------
// Commands

#[tauri::command]
pub async fn gear_overview(app: tauri::AppHandle, tz_offset_min: Option<i32>) -> Result<GearOverview> {
    blocking(app, move |db| overview(&db.conn(), storage::now_ms(), tz(tz_offset_min))).await
}

#[tauri::command]
pub async fn bike_save(app: tauri::AppHandle, bike: BikeInput) -> Result<Bike> {
    blocking(app, move |db| save_bike(&db.conn(), bike, storage::now_ms())).await
}

#[tauri::command]
pub async fn bike_delete(app: tauri::AppHandle, id: String) -> Result<()> {
    blocking(app, move |db| delete_bike(&mut db.conn(), &id, storage::now_ms())).await
}

#[tauri::command]
pub async fn bike_backfill_preview(app: tauri::AppHandle, id: String, tz_offset_min: Option<i32>) -> Result<BackfillPreview> {
    blocking(app, move |db| backfill_preview(&db.conn(), &id, tz(tz_offset_min))).await
}

#[tauri::command]
pub async fn bike_backfill(app: tauri::AppHandle, id: String, overwrite: bool, tz_offset_min: Option<i32>) -> Result<usize> {
    blocking(app, move |db| backfill(&mut db.conn(), &id, overwrite, storage::now_ms(), tz(tz_offset_min))).await
}

#[tauri::command]
pub async fn component_save(app: tauri::AppHandle, component: ComponentInput) -> Result<Component> {
    blocking(app, move |db| save_component(&db.conn(), component, storage::now_ms())).await
}

#[tauri::command]
pub async fn component_install(app: tauri::AppHandle, id: String, parent: Option<Parent>, at: i64) -> Result<Component> {
    blocking(app, move |db| install_component(&db.conn(), &id, parent, at, storage::now_ms())).await
}

#[tauri::command]
pub async fn component_set_installs(app: tauri::AppHandle, id: String, installs: Vec<Install>) -> Result<Component> {
    blocking(app, move |db| set_installs(&db.conn(), &id, installs, storage::now_ms())).await
}

#[tauri::command]
pub async fn component_retire(app: tauri::AppHandle, id: String, at: i64) -> Result<Component> {
    blocking(app, move |db| retire_component(&db.conn(), &id, at, storage::now_ms())).await
}

#[tauri::command]
pub async fn component_replace(app: tauri::AppHandle, id: String, name: String, at: i64, copy_tasks: bool) -> Result<Component> {
    blocking(app, move |db| replace_component(&mut db.conn(), &id, &name, at, copy_tasks, storage::now_ms())).await
}

#[tauri::command]
pub async fn component_delete(app: tauri::AppHandle, id: String) -> Result<()> {
    blocking(app, move |db| delete_component(&mut db.conn(), &id, storage::now_ms())).await
}

#[tauri::command]
pub async fn maintenance_save(app: tauri::AppHandle, task: TaskInput) -> Result<Task> {
    blocking(app, move |db| save_task(&db.conn(), task, storage::now_ms())).await
}

#[tauri::command]
pub async fn maintenance_done(app: tauri::AppHandle, id: String, at: i64, note: Option<String>) -> Result<Task> {
    blocking(app, move |db| task_done(&db.conn(), &id, at, note, storage::now_ms())).await
}

#[tauri::command]
pub async fn maintenance_log_delete(app: tauri::AppHandle, id: String, log_id: String) -> Result<Task> {
    blocking(app, move |db| task_log_delete(&db.conn(), &id, &log_id, storage::now_ms())).await
}

#[tauri::command]
pub async fn maintenance_delete(app: tauri::AppHandle, id: String) -> Result<()> {
    blocking(app, move |db| delete_task(&db.conn(), &id, storage::now_ms())).await
}

#[tauri::command]
pub async fn activity_set_bike(app: tauri::AppHandle, ids: Vec<String>, bike_id: Option<String>) -> Result<usize> {
    blocking(app, move |db| set_bike(&mut db.conn(), &ids, bike_id, storage::now_ms())).await
}

#[tauri::command]
pub async fn activity_set_sport(app: tauri::AppHandle, ids: Vec<String>, sport: Sport) -> Result<usize> {
    blocking(app, move |db| set_sport(&mut db.conn(), &ids, sport, storage::now_ms())).await
}

#[cfg(test)]
mod tests;
