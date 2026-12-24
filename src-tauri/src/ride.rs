//! The ride engine on a tokio task (D-04).
//!
//! One ride at a time lives in [`Rides`]. While it is loaded, a task ticks the
//! `velo_core` engine every 250 ms on a monotonic clock, feeds it the latest trainer
//! data and emits:
//!  - `ride:state`    [`RideState`] every tick
//!  - `ride:cue`      [`Cue`] when a text cue fires
//!  - `ride:finished` [`RideState`] once, when the ride reaches `Finished`
//!
//! The engine's [`TrainerCommand`]s go to a second task that writes them to the
//! trainer, so a slow or failing Bluetooth write never delays the clock.

use crate::devices::{self, Devices};
use crate::phone::{self, Msg};
use crate::storage::{self, Db, JournalMeta, RideSource};
use serde::Serialize;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::async_runtime::{self, JoinHandle};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::watch;
use velo_ble::ftms::{BikeData, Target};
use velo_core::alerts::{Notices, Sounds};
use velo_core::program::Program;
use velo_core::ride::{Command, Cue, Inputs, RideConfig, RideEngine, RideState, Sample, Status, TickOutput, TrainerCommand};
use velo_core::workout::{self, Block, Rep, SegmentKind, Step, Timeline, Workout};

/// Tick period of the ride task.
const TICK: Duration = Duration::from_millis(250);
/// Trainer data older than this counts as missing.
const STALE: Duration = Duration::from_secs(3);
/// Length of the open-ended free ride.
const FREE_RIDE_S: u32 = 4 * 3600;
/// How often a failed trainer command is retried.
const RETRY: Duration = Duration::from_secs(1);

/// A segment for the workout chart (camelCase for the UI; powers are fractions of FTP).
#[derive(Serialize, Clone, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ChartSegment {
    start_s: u32,
    duration_s: u32,
    kind: &'static str,
    power_start: Option<f64>,
    power_end: Option<f64>,
    cadence: Option<u16>,
    rep: Option<Rep>,
}

#[derive(Serialize, Clone, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct RideInfo {
    name: String,
    description: String,
    duration_s: f64,
    ftp_w: f64,
    segments: Vec<ChartSegment>,
    /// The same segments as display steps (velo_core `Timeline::steps`, one per segment).
    steps: Vec<Step>,
    cues: Vec<Cue>,
    estimated_tss: f64,
}

/// One point of the chart's actual-power trace (workout second, watts).
#[derive(Serialize, Clone, Copy, PartialEq, Debug)]
pub struct TracePoint {
    t: u32,
    w: f64,
}

/// `recovery_continue` result: the ride, and the power trace recorded before the crash.
#[derive(Serialize, Clone, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ContinuedRide {
    info: RideInfo,
    trace: Vec<TracePoint>,
}

/// The chart trace of recorded samples, built like the UI builds it live: one point per
/// sample with power; a skip back rewrites the part of the trace after the landing second.
fn trace_from_samples(samples: &[Sample]) -> Vec<TracePoint> {
    let mut out: Vec<TracePoint> = Vec::with_capacity(samples.len());
    for s in samples {
        let Some(w) = s.power_w else { continue };
        while out.last().is_some_and(|p| p.t >= s.t_s) {
            out.pop();
        }
        out.push(TracePoint { t: s.t_s, w });
    }
    out
}

fn kind_name(k: SegmentKind) -> &'static str {
    match k {
        SegmentKind::Steady => "steady",
        SegmentKind::Warmup => "warmup",
        SegmentKind::Cooldown => "cooldown",
        SegmentKind::Ramp => "ramp",
        SegmentKind::IntervalOn => "intervalOn",
        SegmentKind::IntervalOff => "intervalOff",
        SegmentKind::FreeRide => "freeRide",
        SegmentKind::MaxEffort => "maxEffort",
    }
}

pub(crate) fn chart_segments(t: &Timeline) -> Vec<ChartSegment> {
    t.segments()
        .iter()
        .map(|s| ChartSegment {
            start_s: s.start_s,
            duration_s: s.duration_s,
            kind: kind_name(s.kind),
            power_start: s.power_start,
            power_end: s.power_end,
            cadence: s.cadence,
            rep: s.rep,
        })
        .collect()
}

/// `estimated_tss` is passed in: an open-ended free ride has no meaningful estimate (0).
fn ride_info(w: &Workout, t: &Timeline, ftp_w: f64, estimated_tss: f64) -> RideInfo {
    RideInfo {
        name: w.name.clone(),
        description: w.description.clone(),
        duration_s: t.duration_s(),
        ftp_w,
        segments: chart_segments(t),
        steps: t.steps(),
        cues: t.cues().iter().map(|(time_s, message)| Cue { time_s: *time_s, message: message.clone() }).collect(),
        estimated_tss,
    }
}

/// The open-ended free ride: one long free-ride segment (flat-road simulation, or
/// virtual gears once the rider shifts).
fn free_ride_workout() -> Workout {
    Workout { name: "Free ride".into(), blocks: vec![Block::free_ride(FREE_RIDE_S)], ..Default::default() }
}

/// Engine inputs from the latest trainer data and heart rate strap reading; data older than
/// [`STALE`] counts as missing. The strap's heart rate wins over the one the trainer relays.
fn inputs_from(latest: Option<(Instant, BikeData)>, strap_hr: Option<(Instant, u16)>, now: Instant) -> Inputs {
    let fresh = |at: Instant| now.saturating_duration_since(at) <= STALE;
    let strap = strap_hr.filter(|(at, _)| fresh(*at)).map(|(_, bpm)| bpm.min(u16::from(u8::MAX)) as u8);
    match latest {
        Some((at, d)) if fresh(at) => Inputs {
            power_w: d.power_w.map(f64::from),
            cadence_rpm: d.cadence_rpm.map(f64::from),
            speed_kmh: d.speed_kmh.map(f64::from),
            hr_bpm: strap.or(d.hr_bpm),
        },
        _ => Inputs { hr_bpm: strap, ..Inputs::default() },
    }
}

fn target(c: TrainerCommand) -> Target {
    match c {
        TrainerCommand::SetTargetPower(w) => Target::Watts(w),
        TrainerCommand::FreeRide => Target::Free,
    }
}

/// The loaded ride.
struct Active {
    id: u64,
    engine: RideEngine<Timeline>,
    epoch: Instant,
    /// 1 Hz recording, journaled and saved by the recorder.
    samples: Vec<Sample>,
    recorder: crate::recorder::Recorder,
    info: RideInfo,
    /// The state last emitted, for a page that comes back ([`ride_current`]).
    state: Option<RideState>,
    sounds: Sounds,
    notices: Notices,
    /// The rider wants sounds (Settings › Ride).
    audible: bool,
    finished_sent: bool,
    trainer: watch::Sender<Option<TrainerCommand>>,
    ticker: JoinHandle<()>,
    writer: JoinHandle<()>,
}

/// What to emit once the lock is released.
#[derive(Default)]
struct Emits {
    state: Option<RideState>,
    cues: Vec<Cue>,
    finished: bool,
    phone: Vec<Msg>,
}

impl Active {
    fn now_ms(&self) -> u64 {
        self.epoch.elapsed().as_millis() as u64
    }

    /// Keep samples, forward the trainer command, and collect what to emit.
    fn absorb(&mut self, out: TickOutput, trainer: bool) -> Emits {
        self.samples.extend(out.samples);
        self.recorder.observe(&out.state, &self.samples);
        if let Some(c) = out.command {
            self.trainer.send_replace(Some(c));
        }
        let finished = out.state.status == Status::Finished && !self.finished_sent;
        self.finished_sent |= finished;
        let phone = self.phone(&out.state, trainer, finished);
        self.state = Some(out.state);
        Emits { state: Some(out.state), cues: out.cues, finished, phone }
    }

    /// What the phone plays and shows for this state; the service goes once the ride is saved.
    fn phone(&mut self, s: &RideState, trainer: bool, finished: bool) -> Vec<Msg> {
        let now = self.now_ms();
        let mut out: Vec<Msg> = self.sounds.observe(s, &self.info.steps, trainer, now).into_iter().filter(|_| self.audible).map(Msg::Sound).collect();
        if finished {
            out.push(Msg::Stop);
        } else if s.status != Status::Finished {
            out.extend(self.notices.observe(s, &self.info.steps, self.info.ftp_w, trainer, now).map(Msg::Update));
        }
        out
    }
}

fn emit(app: &AppHandle, e: Emits) {
    for m in e.phone {
        phone::send(app, m);
    }
    for cue in &e.cues {
        let _ = app.emit("ride:cue", cue);
    }
    if let Some(state) = e.state {
        let _ = app.emit("ride:state", &state);
        if e.finished {
            let _ = app.emit("ride:finished", &state);
        }
    }
}

#[derive(Default)]
struct Inner {
    active: Option<Active>,
    next_id: u64,
}

/// Managed state: the loaded ride and the rider settings.
pub struct Rides {
    inner: Mutex<Inner>,
    config: Mutex<RideConfig>,
    phone: Mutex<PhonePrefs>,
}

/// How the phone behaves during a ride (Settings › Ride).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct PhonePrefs {
    pub sounds: bool,
    pub keep_screen_on: bool,
}

impl Default for Rides {
    fn default() -> Self {
        Self {
            inner: Mutex::new(Inner::default()),
            config: Mutex::new(RideConfig::default()),
            phone: Mutex::new(PhonePrefs { sounds: true, keep_screen_on: true }),
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Writes the engine's trainer commands. A failed write is retried every [`RETRY`]
/// until it succeeds or a newer command replaces it. The current command is sent again
/// whenever the trainer (re)connects, since the trainer forgets its target on a drop.
async fn trainer_writer(app: AppHandle, mut rx: watch::Receiver<Option<TrainerCommand>>) {
    let mut ready = app.state::<Devices>().trainer_ready();
    ready.mark_unchanged();
    let mut failed = false;
    loop {
        tokio::select! {
            changed = rx.changed() => {
                if changed.is_err() {
                    return; // ride unloaded
                }
            }
            Ok(()) = ready.changed() => {} // trainer (re)connected: send the current command again
            _ = tokio::time::sleep(RETRY), if failed => {} // retry the same command
        }
        let Some(c) = *rx.borrow_and_update() else { continue };
        let devices = app.state::<Devices>();
        match devices::write_target(&devices, target(c)).await {
            Ok(_) => failed = false,
            Err(e) => {
                if !failed {
                    log::warn!("trainer command {c:?} failed: {e}");
                }
                failed = true;
            }
        }
    }
}

async fn ticker(app: AppHandle, id: u64) {
    let mut interval = tokio::time::interval(TICK);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        interval.tick().await;
        let devices = app.state::<Devices>();
        let inputs = inputs_from(devices.latest_bike_data(), devices.latest_hr(), Instant::now());
        let trainer = devices.trainer_connected();
        let emits = {
            let rides = app.state::<Rides>();
            let mut inner = lock(&rides.inner);
            let Some(a) = inner.active.as_mut().filter(|a| a.id == id) else { return };
            let now = a.now_ms();
            let out = a.engine.tick(now, &inputs);
            a.absorb(out, trainer)
        };
        emit(&app, emits);
    }
}

/// Stop the ride's tasks. Returns whether a ride was loaded.
fn stop(inner: &mut Inner) -> bool {
    match inner.active.take() {
        Some(a) => {
            a.ticker.abort();
            a.writer.abort();
            true
        }
        None => false,
    }
}

/// Release ERG if a trainer is connected (best effort).
async fn release(app: &AppHandle) {
    if let Err(e) = devices::write_target(&app.state::<Devices>(), Target::Free).await {
        log::debug!("release ERG: {e}");
    }
}

/// Replace the loaded ride (if any) with this one and start its tasks.
/// Returns whether a ride was replaced.
fn install(
    app: &AppHandle,
    inner: &mut Inner,
    engine: RideEngine<Timeline>,
    samples: Vec<Sample>,
    recorder: crate::recorder::Recorder,
    info: RideInfo,
) -> bool {
    let had = stop(inner);
    crate::gateway::stop(app);
    let prefs = *lock(&app.state::<Rides>().phone);
    phone::send(app, Msg::Start { name: info.name.clone(), keep_screen_on: prefs.keep_screen_on });
    inner.next_id += 1;
    let id = inner.next_id;
    let (tx, rx) = watch::channel(None);
    inner.active = Some(Active {
        id,
        engine,
        epoch: Instant::now(),
        samples,
        recorder,
        info,
        state: None,
        sounds: Sounds::default(),
        notices: Notices::default(),
        audible: prefs.sounds,
        finished_sent: false,
        trainer: tx,
        ticker: async_runtime::spawn(ticker(app.clone(), id)),
        writer: async_runtime::spawn(trainer_writer(app.clone(), rx)),
    });
    had
}

fn estimate(w: &Workout, source: &RideSource) -> f64 {
    match source {
        RideSource::FreeRide => 0.0,
        RideSource::Zwo { .. } => workout::estimate_tss(w),
    }
}

/// Parse a journaled ride's workout.
fn workout_of(source: &RideSource) -> Result<Workout, String> {
    match source {
        RideSource::Zwo { xml } => velo_core::zwo::parse(xml).map_err(|e| e.to_string()),
        RideSource::FreeRide => Ok(free_ride_workout()),
    }
}

/// What a loaded ride is linked to: the library workout and the planned session, stored
/// on the saved activity (`workoutId`, `sessionId`; D-35) and kept in the journal meta.
#[derive(Default)]
struct Links {
    workout_id: Option<String>,
    session_id: Option<String>,
}

async fn load(app: AppHandle, rides: &Rides, w: Workout, source: RideSource, links: Links) -> RideInfo {
    let cfg = *lock(&rides.config);
    let timeline = w.timeline();
    let info = ride_info(&w, &timeline, cfg.ftp_w, estimate(&w, &source));
    let had = {
        let recorder = crate::recorder::Recorder::new(
            app.clone(),
            &info.name,
            cfg.ftp_w,
            info.estimated_tss,
            source,
            timeline.duration_s(),
        )
        .for_ride(links.workout_id, links.session_id);
        let engine = RideEngine::new(timeline, cfg);
        install(&app, &mut lock(&rides.inner), engine, Vec::new(), recorder, info.clone())
    };
    if had {
        release(&app).await;
    }
    info
}

/// A journaled ride rebuilt to continue: the engine (paused at the journal's position)
/// and the chart info.
struct Rebuilt {
    engine: RideEngine<Timeline>,
    info: RideInfo,
}

/// Rebuild a journaled ride. The ride keeps the FTP it was started with; the other
/// settings are the current ones (`cfg`).
fn rebuild(meta: &JournalMeta, samples: &[Sample], cfg: RideConfig) -> Result<Rebuilt, String> {
    let resume = meta.resume.as_ref().ok_or("This ride was recorded by an older version and cannot be continued")?;
    if !meta.can_continue() {
        return Err("This ride had reached the end of its workout: save it instead".into());
    }
    let w = workout_of(&resume.source)?;
    let timeline = w.timeline();
    let cfg = RideConfig { ftp_w: if meta.ftp_w > 0.0 { meta.ftp_w } else { cfg.ftp_w }, ..cfg };
    let info = ride_info(&w, &timeline, cfg.ftp_w, estimate(&w, &resume.source));
    // the second at the position is already in the journal when the last sample is it
    let recorded = samples.last().is_some_and(|s| i64::from(s.t_s) == resume.at.elapsed_s.floor() as i64);
    let engine = RideEngine::restore(timeline, cfg, &resume.at, recorded);
    Ok(Rebuilt { engine, info })
}

/// The indoor form of `w` (D-46) as the ride program: played from its ZWO form so the
/// journal can rebuild it after a crash.
pub(crate) fn indoor_program(db: &Db, w: &Workout, session_id: Option<&str>, workout_id: Option<&str>) -> Result<(Workout, RideSource), String> {
    let conn = db.conn();
    let ctx = crate::editor::indoor_ctx(&conn, w, session_id, workout_id);
    crate::library::ride_program(&workout::indoor_form(w, &ctx).0)
}

/// Load a library workout (`workout` record) as the current ride, in its indoor form
/// (D-46). It is played from its ZWO form so the journal can rebuild it after a crash;
/// the finished ride sets the workout's `lastRiddenAt`.
#[tauri::command]
pub async fn ride_load_workout(app: AppHandle, rides: State<'_, Rides>, db: State<'_, Db>, id: String) -> Result<RideInfo, String> {
    let stored = crate::library::get_live(&db.conn(), &id)?;
    let (w, source) = indoor_program(&db, &stored.workout, None, Some(&id))?;
    Ok(load(app, &rides, w, source, Links { workout_id: Some(id), session_id: None }).await)
}

/// Load a planned session (`session` record) as the current ride: its embedded workout
/// (a ramp test without one plays `plan::ramp_test`), or the library workout of a
/// `library` session, in its indoor form (D-46). Played from the ZWO form like a library
/// workout, so the journal can rebuild it. The saved activity gets `sessionId` (and
/// `workoutId` for library sessions).
#[tauri::command]
pub async fn ride_load_session(app: AppHandle, rides: State<'_, Rides>, db: State<'_, Db>, id: String) -> Result<RideInfo, String> {
    let (w, workout_id) = crate::plan::session_workout(&db.conn(), &id)?;
    let (w, source) = indoor_program(&db, &w, Some(&id), workout_id.as_deref())?;
    Ok(load(app, &rides, w, source, Links { workout_id, session_id: Some(id) }).await)
}

/// Load an open-ended free ride as the current ride.
#[tauri::command]
pub async fn ride_load_free_ride(app: AppHandle, rides: State<'_, Rides>) -> Result<RideInfo, String> {
    Ok(load(app, &rides, free_ride_workout(), RideSource::FreeRide, Links::default()).await)
}

/// Continue an unfinished ride from the journal as the current ride (replacing any
/// loaded ride): same ride id, journal and start time; paused at the last journaled
/// position. Returns the ride and the power trace recorded so far.
#[tauri::command]
pub async fn recovery_continue(app: AppHandle, rides: State<'_, Rides>, db: State<'_, Db>, ride_id: String) -> Result<ContinuedRide, String> {
    let cfg = *lock(&rides.config);
    let (meta, samples) = {
        let conn = db.conn();
        let meta = storage::journal_meta(&conn, &ride_id)?.ok_or("Unfinished ride not found")?;
        (meta, storage::journal_samples(&conn, &ride_id)?)
    };
    let Rebuilt { engine, info } = rebuild(&meta, &samples, cfg)?;
    let trace = trace_from_samples(&samples);
    let had = {
        let mut inner = lock(&rides.inner);
        // checked under the ride lock: two continues of the same ride cannot both pass
        if crate::recorder::is_live(&ride_id) {
            return Err("This ride is already loaded".into());
        }
        let recorder = crate::recorder::Recorder::resume(app.clone(), meta, samples.len());
        install(&app, &mut inner, engine, samples, recorder, info.clone())
    };
    if had {
        release(&app).await;
    }
    log::info!("continuing ride {ride_id}");
    Ok(ContinuedRide { info, trace })
}

/// Apply a user command to the loaded ride; any trainer command is sent right away.
#[tauri::command]
pub fn ride_command(app: AppHandle, rides: State<'_, Rides>, command: Command) -> Result<RideState, String> {
    apply(&app, &rides, command)
}

/// The notification's button.
#[cfg(target_os = "android")]
pub fn toggle_pause(app: &AppHandle) {
    if let Err(e) = apply(app, &app.state::<Rides>(), Command::TogglePause) {
        log::info!("pause from the notification: {e}");
    }
}

/// `ride_current` result: the loaded ride as a page needs it to show it again.
#[derive(Serialize, Clone, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct CurrentRide {
    info: RideInfo,
    state: Option<RideState>,
    trace: Vec<TracePoint>,
}

/// The loaded ride, for a page that was hidden or reloaded while it went on; null when there is
/// none or it is finished (its summary comes from the saved activity).
#[tauri::command]
pub fn ride_current(rides: State<'_, Rides>) -> Option<CurrentRide> {
    let inner = lock(&rides.inner);
    let a = inner.active.as_ref().filter(|a| a.engine.status() != Status::Finished)?;
    Some(CurrentRide { info: a.info.clone(), state: a.state, trace: trace_from_samples(&a.samples) })
}

fn apply(app: &AppHandle, rides: &Rides, command: Command) -> Result<RideState, String> {
    let trainer = app.state::<Devices>().trainer_connected();
    let emits = {
        let mut inner = lock(&rides.inner);
        let a = inner.active.as_mut().ok_or("No ride loaded")?;
        let now = a.now_ms();
        let out = a.engine.apply(command, now);
        a.absorb(out, trainer)
    };
    let state = emits.state.expect("absorb always sets the state");
    emit(app, emits);
    Ok(state)
}

/// Unload the ride: stop its tasks and release ERG.
#[tauri::command]
pub async fn ride_unload(app: AppHandle, rides: State<'_, Rides>) -> Result<(), String> {
    let had = stop(&mut lock(&rides.inner));
    if had {
        phone::send(&app, Msg::Stop);
        release(&app).await;
    }
    Ok(())
}

impl Rides {
    /// Is a ride loaded.
    pub fn loaded(&self) -> bool {
        lock(&self.inner).active.is_some()
    }

    /// Set the rider settings used by the next loaded ride (also used at startup).
    pub fn set_rider(&self, ftp_w: f64, weight_kg: f64) {
        let mut c = lock(&self.config);
        c.ftp_w = ftp_w;
        c.weight_kg = weight_kg;
    }

    /// A ride is loaded and not finished (ready, running or paused): background work
    /// such as the Garmin sync waits until it is over.
    pub fn riding(&self) -> bool {
        lock(&self.inner).active.as_ref().is_some_and(|a| a.engine.status() != Status::Finished)
    }

    /// The rider FTP the next ride uses (the stored one, else the default).
    pub fn ftp_w(&self) -> f64 {
        lock(&self.config).ftp_w
    }

    /// How the phone behaves during the next loaded ride.
    pub fn set_phone(&self, p: PhonePrefs) {
        *lock(&self.phone) = p;
    }

    /// Change the config used by the next loaded ride (Settings › Ride preferences).
    pub fn update_config(&self, f: impl FnOnce(RideConfig) -> RideConfig) {
        let mut c = lock(&self.config);
        *c = f(*c);
    }
}

/// Hand the rider's FTP and weight to the ride engine for the next loaded ride. It never
/// writes: the rider fields are derived from the threshold history (D-50), and a stale
/// value from the page must not undo a Garmin entry. When the rider is stored, the stored
/// FTP and weight are what the engine gets; the arguments only seed a first run.
#[tauri::command]
pub fn ride_settings_set(
    rides: State<'_, Rides>,
    db: State<'_, crate::storage::Db>,
    ftp_w: f64,
    weight_kg: f64,
) -> Result<(), String> {
    if !(ftp_w.is_finite() && ftp_w > 0.0 && weight_kg.is_finite() && weight_kg > 0.0) {
        return Err("FTP and weight must be positive".into());
    }
    let (ftp_w, weight_kg) = pick_rider(crate::storage::rider_settings(&db.conn())?, ftp_w, weight_kg);
    rides.set_rider(ftp_w, weight_kg);
    Ok(())
}

/// The FTP and weight the engine uses: the stored rider's, else the page's.
fn pick_rider(stored: Option<crate::storage::RiderSettings>, ftp_w: f64, weight_kg: f64) -> (f64, f64) {
    stored.map_or((ftp_w, weight_kg), |r| (r.ftp_w, r.weight_kg))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::ResumeInfo;
    use crate::testutil::{meta, rider, sample, TempDir};
    use velo_core::ride::{Mode, Snapshot};

    #[test]
    fn engine_takes_the_stored_rider_not_a_stale_page_value() {
        let stored = storage::RiderSettings { weight_kg: 68.0, ..rider(290.0) };
        assert_eq!(pick_rider(Some(stored), 250.0, 70.0), (290.0, 68.0), "a stale FTP from the page is ignored");
        assert_eq!(pick_rider(None, 250.0, 70.0), (250.0, 70.0), "first run: the page's values");
    }

    #[test]
    fn stale_data_is_missing() {
        let t0 = Instant::now();
        let d = BikeData { speed_kmh: Some(30.5), cadence_rpm: Some(90.0), power_w: Some(200), hr_bpm: Some(140) };
        let fresh = inputs_from(Some((t0, d)), None, t0 + Duration::from_millis(2900));
        assert_eq!(fresh.power_w, Some(200.0));
        assert_eq!(fresh.cadence_rpm, Some(90.0));
        assert_eq!(fresh.speed_kmh, Some(30.5));
        assert_eq!(fresh.hr_bpm, Some(140), "trainer-relayed HR without a strap");
        assert_eq!(inputs_from(Some((t0, d)), None, t0 + Duration::from_millis(3100)), Inputs::default());
        assert_eq!(inputs_from(None, None, t0), Inputs::default());
        // a timestamp after `now` (clock read order) is fresh, not a panic
        assert_eq!(inputs_from(Some((t0 + Duration::from_millis(5), d)), None, t0).power_w, Some(200.0));
    }

    #[test]
    fn strap_heart_rate_wins_while_fresh() {
        let t0 = Instant::now();
        let d = BikeData { power_w: Some(200), hr_bpm: Some(140), ..Default::default() };
        let now = t0 + Duration::from_secs(10);
        let strap = |age_ms: u64, bpm: u16| Some((now - Duration::from_millis(age_ms), bpm));
        assert_eq!(inputs_from(Some((now, d)), strap(500, 152), now).hr_bpm, Some(152));
        assert_eq!(inputs_from(Some((now, d)), strap(3100, 152), now).hr_bpm, Some(140), "stale strap: trainer HR");
        let no_trainer_hr = BikeData { hr_bpm: None, ..d };
        assert_eq!(inputs_from(Some((now, no_trainer_hr)), strap(3100, 152), now).hr_bpm, None);
        // the strap alone still feeds HR when trainer data is missing or stale
        let only_hr = inputs_from(Some((t0, d)), strap(0, 120), now);
        assert_eq!(only_hr, Inputs { hr_bpm: Some(120), ..Inputs::default() });
        assert_eq!(inputs_from(None, strap(0, 300), now).hr_bpm, Some(255), "clamped to u8");
    }

    #[test]
    fn free_ride_is_one_long_free_segment() {
        let w = free_ride_workout();
        let t = w.timeline();
        assert_eq!(t.duration_s(), FREE_RIDE_S as f64);
        assert_eq!(t.segment_count(), 1);
        assert_eq!(t.power_at(100.0), None);
        let mut e = RideEngine::new(t, RideConfig::default());
        let out = e.apply(Command::Start, 0);
        assert_eq!(out.state.mode, Mode::FreeRide);
        assert_eq!(out.command, Some(TrainerCommand::FreeRide));
        let out = e.apply(Command::ShiftUp, 500);
        assert_eq!(out.state.mode, Mode::VirtualGears);
    }

    #[test]
    fn ride_info_dto_is_camel_case() {
        let xml = r#"<workout_file><name>Test</name><description>Desc</description><workout>
            <Warmup Duration="60" PowerLow="0.5" PowerHigh="0.7"/>
            <IntervalsT Repeat="2" OnDuration="30" OffDuration="30" OnPower="1.1" OffPower="0.5" Cadence="95"/>
            <FreeRide Duration="60"><textevent timeoffset="10" message="Go"/></FreeRide>
        </workout></workout_file>"#;
        let w = velo_core::zwo::parse(xml).unwrap();
        let t = w.timeline();
        let info = ride_info(&w, &t, 250.0, workout::estimate_tss(&w));
        let j = serde_json::to_value(&info).unwrap();
        assert_eq!(j["name"], "Test");
        assert_eq!(j["description"], "Desc");
        assert_eq!(j["durationS"], 240.0);
        assert_eq!(j["ftpW"], 250.0);
        assert!(j["estimatedTss"].as_f64().unwrap() > 0.0);
        let segs = j["segments"].as_array().unwrap();
        assert_eq!(segs.len(), 6);
        assert_eq!(segs[0]["kind"], "warmup");
        assert_eq!(segs[0]["powerStart"], 0.5);
        assert_eq!(segs[0]["powerEnd"], 0.7);
        assert_eq!(segs[0]["rep"], serde_json::Value::Null);
        assert_eq!(segs[1]["kind"], "intervalOn");
        assert_eq!(segs[1]["startS"], 60);
        assert_eq!(segs[1]["durationS"], 30);
        assert_eq!(segs[1]["rep"], serde_json::json!({ "index": 1, "count": 2 }));
        assert_eq!(segs[2]["kind"], "intervalOff");
        assert_eq!(segs[5]["kind"], "freeRide");
        assert_eq!(segs[5]["powerStart"], serde_json::Value::Null);
        assert_eq!(j["cues"], serde_json::json!([{ "timeS": 190.0, "message": "Go" }]));
        let steps = j["steps"].as_array().unwrap();
        assert_eq!(steps.len(), segs.len());
        assert_eq!(steps[0]["target"], serde_json::json!({ "kind": "ramp", "from": 0.5, "to": 0.7 }));
        assert_eq!(steps[1]["target"], serde_json::json!({ "kind": "steady", "power": 1.1 }));
        assert_eq!(steps[1]["cadence"], 95);
        assert_eq!(steps[1]["rep"], serde_json::json!({ "index": 1, "count": 2 }));
        assert_eq!(steps[2]["rep"], serde_json::Value::Null);
        assert_eq!(steps[5]["target"], serde_json::json!({ "kind": "freeRide" }));
    }

    #[test]
    fn every_kind_has_a_camel_case_name() {
        use SegmentKind::*;
        for k in [Steady, Warmup, Cooldown, Ramp, IntervalOn, IntervalOff, FreeRide, MaxEffort] {
            let snake = serde_json::to_value(k).unwrap();
            assert_eq!(kind_name(k).to_lowercase(), snake.as_str().unwrap().replace('_', ""));
        }
    }

    #[test]
    fn trainer_commands_map_to_targets() {
        assert_eq!(target(TrainerCommand::SetTargetPower(210)), Target::Watts(210));
        assert_eq!(target(TrainerCommand::FreeRide), Target::Free);
    }

    const XML: &str = r#"<workout_file><name>Cont</name><workout>
        <SteadyState Duration="120" Power="0.6"/>
        <SteadyState Duration="120" Power="0.8"/>
    </workout></workout_file>"#;

    fn resumable(ride_id: &str, source: RideSource, workout_duration_s: f64, at: Snapshot) -> JournalMeta {
        JournalMeta { resume: Some(ResumeInfo { source, workout_duration_s, at }), ..meta(ride_id) }
    }

    fn zwo(xml: &str) -> RideSource {
        RideSource::Zwo { xml: xml.into() }
    }

    fn riding() -> Inputs {
        Inputs { power_w: Some(180.0), cadence_rpm: Some(90.0), speed_kmh: Some(30.0), hr_bpm: Some(140) }
    }

    /// Tick `e` every 250 ms over `(from, to]`, journaling like the recorder does.
    fn ride_for(
        e: &mut RideEngine<Timeline>,
        plan: &mut crate::recorder::Plan,
        conn: &mut rusqlite::Connection,
        samples: &mut Vec<Sample>,
        t0: Instant,
        from: u64,
        to: u64,
    ) -> RideState {
        use crate::recorder::Step;
        let mut last = None;
        for ms in (from + 250..=to).step_by(250) {
            let out = e.tick(ms, &riding());
            samples.extend(out.samples);
            if let Step::Flush { from } = plan.step(&out.state, samples.len(), t0 + Duration::from_millis(ms), 1_000_000 + ms as i64) {
                storage::journal_write(conn, &plan.meta, from, &samples[from..], ms as i64).unwrap();
            }
            last = Some(out.state);
        }
        last.unwrap()
    }

    #[test]
    fn trace_follows_skips_back() {
        let smp = |t: u32, w: Option<f64>| Sample { power_w: w, ..sample(t) };
        let tr = trace_from_samples(&[smp(0, Some(100.0)), smp(1, None), smp(2, Some(120.0)), smp(3, Some(130.0)), smp(2, Some(90.0)), smp(10, Some(200.0))]);
        assert_eq!(tr, vec![TracePoint { t: 0, w: 100.0 }, TracePoint { t: 2, w: 90.0 }, TracePoint { t: 10, w: 200.0 }]);
        let j = serde_json::to_value(ContinuedRide { info: ride_info(&free_ride_workout(), &free_ride_workout().timeline(), 200.0, 0.0), trace: tr }).unwrap();
        assert_eq!(j["trace"][1], serde_json::json!({ "t": 2, "w": 90.0 }));
        assert_eq!(j["info"]["durationS"], FREE_RIDE_S as f64);
    }

    #[test]
    fn continue_after_a_crash_makes_one_activity() {
        use crate::recorder::{finalize, Plan};
        let dir = TempDir::new();
        let mut conn = storage::open_in_memory().unwrap();
        let cfg = RideConfig { ftp_w: 250.0, ..RideConfig::default() };
        let w = velo_core::zwo::parse(XML).unwrap();
        let t = w.timeline();
        let meta = JournalMeta { ftp_w: 250.0, ..resumable("ride", zwo(XML), t.duration_s(), Snapshot::default()) };
        let mut plan = Plan::new(meta);
        let mut e = RideEngine::new(t, cfg);
        let mut samples = Vec::new();
        let t0 = Instant::now();
        e.tick(0, &riding());
        samples.extend(e.apply(Command::Start, 0).samples);
        samples.extend(e.apply(Command::AdjustIntensity(-7), 0).samples);
        let before = ride_for(&mut e, &mut plan, &mut conn, &mut samples, t0, 0, 92_100);
        assert_eq!(before.status, Status::Running);
        let start_time = plan.meta.start_time_ms;
        // crash: whatever was not flushed is lost
        drop(e);
        let meta = storage::journal_meta(&conn, "ride").unwrap().unwrap();
        let journaled = storage::journal_samples(&conn, "ride").unwrap();
        assert_eq!(journaled.len(), 91, "last flush at 90.25 s");
        assert_eq!(journaled.last().unwrap().t_s, 90);
        assert!(meta.can_continue());

        // continue: the current FTP setting changed meanwhile; the ride keeps its own
        let Rebuilt { mut engine, info } = rebuild(&meta, &journaled, RideConfig { ftp_w: 300.0, ..cfg }).unwrap();
        assert_eq!(info.ftp_w, 250.0);
        assert_eq!(info.name, "Cont");
        let s = engine.tick(0, &Inputs::default()).state;
        assert_eq!(s.status, Status::Paused);
        assert_eq!(s.elapsed_s, 90.25);
        assert_eq!(s.intensity_pct, 93);
        assert_eq!(s.moving_s, 90.25);
        assert_eq!(s.base_target_power_w, Some((0.6 * 93.0 / 100.0 * 250.0_f64).round() as i32));

        let mut samples = journaled;
        let mut plan = Plan::resumed(meta, samples.len(), t0);
        engine.apply(Command::Resume, 1000);
        let end = ride_for(&mut engine, &mut plan, &mut conn, &mut samples, t0, 1000, 200_000);
        assert_eq!(end.status, Status::Finished);
        assert_eq!(plan.meta.start_time_ms, start_time, "start time kept");
        // workout seconds: 0..=90 before, 91..239 after; no repeat, no gap
        let ts: Vec<u32> = samples.iter().map(|s| s.t_s).collect();
        assert_eq!(ts, (0..240).collect::<Vec<_>>());
        // the journal holds them all too, in order
        let j: Vec<u32> = storage::journal_samples(&conn, "ride").unwrap().iter().map(|s| s.t_s).collect();
        assert!(j.len() >= 235 && j == ts[..j.len()], "journal continued after index 90");
        let a = finalize(&mut conn, &dir, &plan.meta, &samples, 7).unwrap().unwrap();
        assert_eq!(a.moving_s, 240);
        assert_eq!(a.start_time, start_time);
        assert!(a.duration_s >= 240, "total time goes on: {}", a.duration_s);
        assert!(storage::journal_pending(&conn).unwrap().is_empty());
        assert_eq!(storage::list::<velo_core::activity::Activity>(&conn).unwrap().len(), 1);
    }

    #[test]
    fn continue_a_free_ride_keeps_gear_and_virtual_shifting() {
        let at = Snapshot { elapsed_s: 600.4, moving_s: 600.4, total_s: 700.0, intensity_pct: 100, gear: 19, virtual_shifting: true };
        let meta = resumable("free", RideSource::FreeRide, FREE_RIDE_S as f64, at);
        let Rebuilt { mut engine, info } = rebuild(&meta, &[], RideConfig::default()).unwrap();
        assert_eq!(info.estimated_tss, 0.0);
        assert_eq!(info.duration_s, FREE_RIDE_S as f64);
        let o = engine.tick(0, &riding());
        assert_eq!(o.state.status, Status::Paused);
        assert_eq!(o.state.mode, Mode::VirtualGears);
        assert_eq!(o.state.gear, 19);
        assert_eq!(o.samples.iter().map(|s| s.t_s).collect::<Vec<_>>(), vec![600], "no journaled sample at 600");
    }

    #[test]
    fn continue_is_refused_for_old_or_finished_journals() {
        let refusal = |m: &JournalMeta| rebuild(m, &[], RideConfig::default()).err().unwrap();
        assert!(refusal(&meta("old")).contains("older version"));
        let done = resumable("done", zwo(XML), 240.0, Snapshot { elapsed_s: 239.99, ..Snapshot::default() });
        assert!(refusal(&done).contains("end"));
        refusal(&resumable("bad", zwo("nope"), 240.0, Snapshot::default()));
    }
}
