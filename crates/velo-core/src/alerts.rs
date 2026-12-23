//! What the phone says while a ride runs with its screen off: which sound to play, and what the
//! notification shows. Pure: fed with the ride's state on every tick, the platform side performs it.

use crate::ride::{RideState, Status};
use crate::workout::{Step, StepTarget};
use serde::Serialize;

/// Steps shorter than this get no countdown, only the tone.
const COUNTDOWN_MIN_STEP_S: u32 = 10;
/// The trainer alert is repeated this often until the trainer is back.
const LOST_REPEAT_MS: u64 = 30_000;
/// A drift of the step's end above this (a seek, a pause) updates the notification's countdown.
const END_DRIFT_MS: u64 = 1_200;
/// Targets closer than this (fraction of FTP) sound the same.
const SAME_POWER: f64 = 0.01;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Sound {
    /// 3, 2 and 1 s before a step ends.
    Count,
    StepHarder,
    StepEasier,
    StepSame,
    TrainerLost,
    TrainerBack,
    WorkoutDone,
}

/// Decides the sounds of one ride.
#[derive(Default, Debug)]
pub struct Sounds {
    segment: Option<usize>,
    /// The last countdown second announced in the current step.
    counted: Option<u32>,
    trainer: Option<bool>,
    lost_at: Option<u64>,
    done: bool,
}

impl Sounds {
    /// `trainer`: is it connected. Call on every tick, and after every command.
    pub fn observe(&mut self, s: &RideState, steps: &[Step], trainer: bool, now_ms: u64) -> Vec<Sound> {
        let mut out = Vec::new();
        self.trainer_alert(s, trainer, now_ms, &mut out);
        if s.status == Status::Finished {
            if !std::mem::replace(&mut self.done, true) && s.workout_remaining_s <= 0.5 {
                out.push(Sound::WorkoutDone);
            }
            return out;
        }
        if s.status != Status::Running {
            return out;
        }
        let Some(i) = s.segment_index else { return out };
        if self.segment != Some(i) {
            if let Some(tone) = self.segment.and_then(|p| Some(change(steps.get(p)?, steps.get(i)?))) {
                out.push(tone);
            }
            self.segment = Some(i);
            self.counted = None;
        }
        let left = s.segment_remaining_s.ceil().max(0.0) as u32;
        if left > 3 {
            self.counted = None; // a seek back in the step counts down again
        } else if left > 0
            && steps.get(i).is_some_and(|x| x.duration_s >= COUNTDOWN_MIN_STEP_S)
            && self.counted.is_none_or(|c| left < c)
        {
            self.counted = Some(left);
            out.push(Sound::Count);
        }
        out
    }

    fn trainer_alert(&mut self, s: &RideState, connected: bool, now_ms: u64, out: &mut Vec<Sound>) {
        let riding = !matches!(s.status, Status::Ready | Status::Finished);
        let was = self.trainer.replace(connected);
        if connected {
            if self.lost_at.take().is_some() && riding {
                out.push(Sound::TrainerBack);
            }
        } else if riding {
            // Only a drop is news: a ride started without a trainer stays silent.
            let due = match self.lost_at {
                Some(at) => now_ms.saturating_sub(at) >= LOST_REPEAT_MS,
                None => was == Some(true),
            };
            if due {
                self.lost_at = Some(now_ms);
                out.push(Sound::TrainerLost);
            }
        }
    }
}

/// How hard a step is where it is entered (`start`) or left; no target counts as easy, all-out as
/// the hardest.
fn effort(t: &StepTarget, start: bool) -> f64 {
    match *t {
        StepTarget::Steady { power } => power,
        StepTarget::Ramp { from, to } => if start { from } else { to },
        StepTarget::FreeRide => 0.0,
        StepTarget::MaxEffort => f64::INFINITY,
    }
}

fn change(from: &Step, to: &Step) -> Sound {
    let (a, b) = (effort(&from.target, false), effort(&to.target, true));
    if a == b || (a - b).abs() < SAME_POWER {
        Sound::StepSame
    } else if b > a {
        Sound::StepHarder
    } else {
        Sound::StepEasier
    }
}

/// The ride notification.
#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Notice {
    pub title: String,
    pub text: String,
    /// Time left in the step, counted down by the phone; `None` while it doesn't run.
    pub ends_in_ms: Option<u64>,
    /// The button offers Resume, else Pause; `None`: no button (not started yet).
    pub paused: Option<bool>,
}

/// Says when the notification has something new to show, so it isn't rewritten on every tick.
#[derive(Default, Debug)]
pub struct Notices {
    shown: Option<(Notice, Option<u64>)>,
}

impl Notices {
    pub fn observe(&mut self, s: &RideState, steps: &[Step], ftp_w: f64, trainer: bool, now_ms: u64) -> Option<Notice> {
        let n = notice(s, steps, ftp_w, trainer);
        let end = n.ends_in_ms.map(|ms| now_ms + ms);
        if let Some((old, old_end)) = &self.shown {
            let same_end = match (*old_end, end) {
                (Some(a), Some(b)) => a.abs_diff(b) <= END_DRIFT_MS,
                (a, b) => a == b,
            };
            if same_end && old.title == n.title && old.text == n.text && old.paused == n.paused {
                return None;
            }
        }
        self.shown = Some((n.clone(), end));
        Some(n)
    }
}

fn notice(s: &RideState, steps: &[Step], ftp_w: f64, trainer: bool) -> Notice {
    let watts = ftp_w * f64::from(s.intensity_pct) / 100.0;
    let i = s.segment_index.unwrap_or(0);
    let step = steps.get(i);
    let title = step.map_or_else(|| "Ride".into(), |x| step_label(x, watts));
    let next = steps.get(i + 1).map_or_else(
        || if steps.len() > 1 { "Last step".into() } else { String::new() },
        |x| format!("Next: {}, {}", step_label(x, watts), duration(x.duration_s)),
    );
    let (text, paused) = match s.status {
        Status::Ready => ("Ready, start pedaling".into(), None),
        Status::Paused => ("Paused".into(), Some(true)),
        Status::AutoPaused => ("Paused, pedal to resume".into(), Some(true)),
        Status::Finished => ("Finished".into(), None),
        Status::Running if !trainer => ("Trainer disconnected, reconnecting".into(), Some(false)),
        Status::Running => (next, Some(false)),
    };
    let counts = s.status == Status::Running && steps.len() > 1;
    Notice { title, text, ends_in_ms: counts.then(|| (s.segment_remaining_s.max(0.0) * 1000.0) as u64), paused }
}

/// "245 W, 2/4", "150 to 200 W", "Free ride", "All out".
fn step_label(x: &Step, watts: f64) -> String {
    let w = |p: f64| (p * watts).round() as i64;
    let base = match x.target {
        StepTarget::Steady { power } => format!("{} W", w(power)),
        StepTarget::Ramp { from, to } => format!("{} to {} W", w(from), w(to)),
        StepTarget::FreeRide => "Free ride".into(),
        StepTarget::MaxEffort => "All out".into(),
    };
    match x.rep {
        Some(r) => format!("{base}, {}/{}", r.index, r.count),
        None => base,
    }
}

/// "30 s", "8 min", "1 min 30".
fn duration(s: u32) -> String {
    match (s / 60, s % 60) {
        (0, r) => format!("{r} s"),
        (m, 0) => format!("{m} min"),
        (m, r) => format!("{m} min {r:02}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ride::{Command, Inputs, RideConfig, RideEngine, TickOutput};
    use crate::workout::Timeline;

    const XML: &str = r#"<workout_file><name>T</name><workout>
        <Warmup Duration="20" PowerLow="0.4" PowerHigh="0.6"/>
        <IntervalsT Repeat="2" OnDuration="30" OffDuration="8" OnPower="1.0" OffPower="0.5"/>
        <SteadyState Duration="20" Power="0.5"/>
    </workout></workout_file>"#;

    struct Ride {
        engine: RideEngine<Timeline>,
        steps: Vec<Step>,
        sounds: Sounds,
        notices: Notices,
        now: u64,
        trainer: bool,
    }

    impl Ride {
        fn new() -> Self {
            let t = crate::zwo::parse(XML).unwrap().timeline();
            let steps = t.steps();
            let cfg = RideConfig { auto_pause: false, ftp_w: 250.0, ..RideConfig::default() };
            Self { engine: RideEngine::new(t, cfg), steps, sounds: Sounds::default(), notices: Notices::default(), now: 0, trainer: true }
        }
        fn see(&mut self, out: &TickOutput) -> (Vec<Sound>, Option<Notice>) {
            let n = self.notices.observe(&out.state, &self.steps, 250.0, self.trainer, self.now);
            (self.sounds.observe(&out.state, &self.steps, self.trainer, self.now), n)
        }
        fn command(&mut self, c: Command) -> (Vec<Sound>, Option<Notice>) {
            let out = self.engine.apply(c, self.now);
            self.see(&out)
        }
        /// Ride for `secs`, returning each sound with the second it was played, and the notices.
        fn ride(&mut self, secs: u64) -> (Vec<(u64, Sound)>, Vec<Notice>) {
            let (mut sounds, mut notices) = (vec![], vec![]);
            let inputs = Inputs { power_w: Some(150.0), cadence_rpm: Some(85.0), ..Inputs::default() };
            for _ in 0..secs * 4 {
                self.now += 250;
                let out = self.engine.tick(self.now, &inputs);
                let (s, n) = self.see(&out);
                sounds.extend(s.into_iter().map(|x| (self.now / 1000, x)));
                notices.extend(n);
            }
            (sounds, notices)
        }
    }

    #[test]
    fn counts_down_then_tells_the_direction() {
        use Sound::*;
        let mut r = Ride::new();
        assert!(r.command(Command::Start).0.is_empty(), "no tone at the start");
        let kinds: Vec<Sound> = r.ride(22).0.into_iter().map(|x| x.1).collect();
        assert_eq!(kinds, [Count, Count, Count, StepHarder]);
        let kinds: Vec<Sound> = r.ride(40).0.into_iter().map(|x| x.1).collect();
        assert_eq!(kinds, [Count, Count, Count, StepEasier, StepHarder], "an 8 s step has no countdown");
    }

    #[test]
    fn countdown_beeps_are_a_second_apart() {
        let mut r = Ride::new();
        r.command(Command::Start);
        let at: Vec<u64> = r.ride(21).0.iter().map(|x| x.0).collect();
        assert_eq!(at, [17, 18, 19, 20]);
    }

    #[test]
    fn the_end_has_its_own_phrase_but_a_stop_does_not() {
        let mut r = Ride::new();
        r.command(Command::Start);
        let all = r.ride(130).0;
        assert_eq!(all.iter().filter(|x| x.1 == Sound::WorkoutDone).count(), 1);
        assert_eq!(all.last().unwrap().1, Sound::WorkoutDone);
        let mut r = Ride::new();
        r.command(Command::Start);
        r.ride(5);
        assert!(r.command(Command::Stop).0.is_empty());
    }

    #[test]
    fn paused_is_silent_except_for_the_trainer() {
        let mut r = Ride::new();
        r.command(Command::Start);
        r.ride(18);
        r.command(Command::Pause);
        assert!(r.ride(40).0.is_empty());
        r.trainer = false;
        assert_eq!(r.ride(1).0, [(58, Sound::TrainerLost)]);
    }

    #[test]
    fn a_lost_trainer_is_repeated_until_it_is_back() {
        let mut r = Ride::new();
        r.command(Command::Start);
        r.command(Command::Pause);
        r.ride(1);
        r.trainer = false;
        let kinds: Vec<Sound> = r.ride(65).0.into_iter().map(|x| x.1).collect();
        assert_eq!(kinds, [Sound::TrainerLost; 3], "at once, after 30 s and after 60 s");
        r.trainer = true;
        assert_eq!(r.ride(5).0.len(), 1);
    }

    #[test]
    fn no_trainer_from_the_start_is_not_an_alert() {
        let mut r = Ride::new();
        r.trainer = false;
        r.command(Command::Start);
        assert!(r.ride(10).0.is_empty());
    }

    #[test]
    fn the_notice_changes_only_with_the_step() {
        let mut r = Ride::new();
        let ready = r.command(Command::SetVirtualShifting(false)).1.unwrap();
        assert_eq!((ready.text.as_str(), ready.paused, ready.ends_in_ms), ("Ready, start pedaling", None, None));
        let n = r.command(Command::Start).1.unwrap();
        assert_eq!((n.title.as_str(), n.text.as_str()), ("100 to 150 W", "Next: 250 W, 1/2, 30 s"));
        assert_eq!(n.paused, Some(false));
        let seen = r.ride(35).1;
        assert_eq!(seen.len(), 1, "{seen:?}");
        assert_eq!(seen[0].title, "250 W, 1/2");
        assert_eq!(seen[0].text, "Next: 125 W, 8 s");
        assert!(seen[0].ends_in_ms.unwrap().abs_diff(30_000) <= 250);
        let p = r.command(Command::Pause).1.unwrap();
        assert_eq!((p.text.as_str(), p.paused, p.ends_in_ms), ("Paused", Some(true), None));
        assert!(r.command(Command::Resume).1.unwrap().ends_in_ms.is_some());
        assert!(r.command(Command::SeekBy(-10.0)).1.is_some(), "a seek moves the countdown");
    }

    #[test]
    fn a_lost_trainer_shows() {
        let mut r = Ride::new();
        r.command(Command::Start);
        r.ride(2);
        r.trainer = false;
        assert_eq!(r.ride(1).1[0].text, "Trainer disconnected, reconnecting");
    }

    #[test]
    fn the_last_step_and_durations_read_well() {
        let mut r = Ride::new();
        r.command(Command::Start);
        assert_eq!(r.ride(100).1.last().unwrap().text, "Last step");
        assert_eq!((duration(45), duration(480), duration(90)), ("45 s".into(), "8 min".into(), "1 min 30".into()));
    }
}
