//! The exercises: one or two ladders per movement, each from an easy step to a hard one.
//! Names are Garmin's own, so the watch names them in its language and counts the reps. It
//! only animates Garmin's premade workouts: the note says the starting position and
//! the movement.

use super::{PlannedExercise, StrengthSession, Work};

pub type LadderId = &'static str;

/// A movement of a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Jump,
    Squat,
    SingleLeg,
    Hinge,
    Calf,
    Front,
    Trunk,
    LegRaise,
    Pull,
    Side,
    Back,
    Hip,
    Push,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Step {
    /// Garmin's `CATEGORY/NAME`.
    pub exercise: &'static str,
    pub label: &'static str,
    pub cue: &'static str,
    /// Held for a time instead of counted in reps.
    pub hold: bool,
    pub per_side: bool,
    /// First target (reps or s), and the last one before the next step.
    pub from: u16,
    pub to: u16,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Ladder {
    /// Never shown or stored.
    pub id: LadderId,
    pub slot: Slot,
    pub rest_s: u16,
    pub steps: &'static [Step],
}

/// A level adds this many reps, or seconds to a hold.
const REPS_NOTCH: u16 = 2;
const HOLD_NOTCH_S: u16 = 5;
/// Time a rep takes (s).
const REP_S: u32 = 4;

const fn reps(exercise: &'static str, label: &'static str, cue: &'static str) -> Step {
    Step { exercise, label, cue, hold: false, per_side: false, from: 8, to: 14 }
}

const fn hold(exercise: &'static str, label: &'static str, cue: &'static str) -> Step {
    Step { hold: true, from: 20, to: 45, ..reps(exercise, label, cue) }
}

/// Jumps stay few and fresh.
const fn jump(exercise: &'static str, label: &'static str, cue: &'static str) -> Step {
    Step { from: 4, to: 6, ..reps(exercise, label, cue) }
}

const fn sides(s: Step) -> Step {
    Step { per_side: true, ..s }
}

pub static LADDERS: &[Ladder] = &[
    Ladder {
        id: "jump",
        slot: Slot::Jump,
        rest_s: 90,
        steps: &[
            jump("PLYO/BODY_WEIGHT_JUMP_SQUAT", "Jump squat", "Stand with feet shoulder-width apart. Squat down, jump as high as you can and land softly. Get steady before the next one."),
            sides(jump("PLYO/ALTERNATING_JUMP_LUNGE", "Jump lunge", "In a lunge, one foot in front, knees bent. Jump and switch legs in the air. Land softly, chest up.")),
        ],
    },
    Ladder {
        id: "jump-side",
        slot: Slot::Jump,
        rest_s: 90,
        steps: &[
            jump("PLYO/LATERAL_PLYO_SQUATS", "Side jump squat", "In a squat, feet shoulder-width apart. Make a small jump to the side, land quietly in a squat, then jump back the other way."),
            sides(jump("PLYO/LATERAL_LEAP_AND_HOP", "Side leap and hop", "Stand on one leg. Leap sideways onto the other leg, then make a small hop on that foot. Go back the other way.")),
        ],
    },
    Ladder {
        id: "squat",
        slot: Slot::Squat,
        rest_s: 75,
        steps: &[
            reps("SQUAT/AIR_SQUAT", "Air squat", "Stand with feet shoulder-width apart. Sit back and down for 3 s until your thighs are level, then stand up fast. Heels stay down."),
            sides(reps("SQUAT/PARTIAL_SINGLE_LEG_SQUAT", "Half single-leg squat", "Stand on one leg, the other lifted in front. Bend the standing leg halfway, then stand up. Keep the knee in line with the foot.")),
            sides(reps("SQUAT/SINGLE_LEG_BENCH_SQUAT", "Single-leg squat to a chair", "Back to a chair, on one leg, the other straight in front. Go down until you just touch the chair without sitting, then stand up.")),
            sides(reps("SQUAT/PISTOL_SQUAT", "Pistol squat", "On one leg, the other straight in front. Go down as low as you can, then stand up. Hold on to a wall if you need to.")),
        ],
    },
    Ladder {
        id: "squat-wide",
        slot: Slot::Squat,
        rest_s: 75,
        steps: &[
            reps("SQUAT/SUMO_SQUAT", "Sumo squat", "Stand with feet very wide, toes turned out. Go down with a straight back, pushing your knees outwards, then stand up."),
            sides(reps("SQUAT/STAGGERED_SQUAT", "Staggered squat", "Stand with one foot half a step back, on its toes. Squat with your weight on the front leg. Finish one side, then switch.")),
        ],
    },
    Ladder {
        id: "lunge",
        slot: Slot::SingleLeg,
        rest_s: 75,
        steps: &[
            sides(reps("LUNGE/LUNGE", "Lunge", "Stand tall. Take a big step forward, lower the back knee close to the floor, then push back to the start. Alternate legs.")),
            sides(reps("LUNGE/WALKING_LUNGE", "Walking lunge", "Stand tall. Take a big step forward, back knee close to the floor, then step through with the other leg. Chest up.")),
            sides(reps("LUNGE/SIDE_LUNGE", "Side lunge", "Stand tall. Take a big step to the side and bend that leg, hips back, the other leg straight. Come back, then alternate.")),
        ],
    },
    Ladder {
        id: "step-up",
        slot: Slot::SingleLeg,
        rest_s: 75,
        steps: &[
            sides(reps("SQUAT/STEP_UP", "Step-up", "Face a high step or a stable chair, one foot on it. Step up by pushing with that leg only, then come down slowly.")),
            sides(reps("SQUAT/BOX_STEP_SQUAT", "Slow step-down", "Stand on a step, one foot over the edge. Bend the standing leg for 3 s until your heel just touches the floor, then stand up.")),
        ],
    },
    Ladder {
        id: "bridge",
        slot: Slot::Hinge,
        rest_s: 75,
        steps: &[
            reps("HIP_RAISE/HIP_RAISE", "Hip raise", "On your back, knees bent, feet on the floor. Squeeze your glutes to lift your hips, hold 1 s at the top, then lower."),
            sides(reps("HIP_RAISE/MARCHING_HIP_RAISE", "Marching hip raise", "On your back, knees bent, hips up. Bring one knee towards your chest, put the foot down, then alternate. Hips stay high.")),
            sides(reps("HIP_RAISE/SINGLE_LEG_HIP_RAISE", "Single-leg hip raise", "On your back, one foot on the floor, the other leg straight in the air. Lift your hips, hold 1 s, lower. Keep your hips level.")),
            sides(reps(
                "HIP_RAISE/SINGLE_LEG_HIP_RAISE_WITH_FOOT_ON_BENCH",
                "Single-leg hip raise, foot on a chair",
                "On your back, one heel on a chair, the other leg in the air. Push through the heel to lift your hips, then lower slowly.",
            )),
        ],
    },
    Ladder {
        id: "leg-curl",
        slot: Slot::Hinge,
        rest_s: 75,
        steps: &[
            reps("LEG_CURL/SLIDING_LEG_CURL", "Sliding leg curl", "On your back, heels on a towel, hips up. Slide your heels away slowly, then pull them back towards your hips."),
            sides(reps("LEG_CURL/SINGLE_LEG_SLIDING_LEG_CURL", "Single-leg sliding curl", "On your back, one heel on a towel, the other leg in the air. Hips up, slide the heel away slowly, then pull it back.")),
        ],
    },
    Ladder {
        id: "calf",
        slot: Slot::Calf,
        rest_s: 45,
        steps: &[
            reps("CALF_RAISE/STANDING_CALF_RAISE", "Calf raise", "Balls of your feet on a step, heels over the edge. Lower your heels, then rise onto your toes. Slowly."),
            sides(reps("CALF_RAISE/SINGLE_LEG_STANDING_CALF_RAISE", "Single-leg calf raise", "Ball of one foot on a step, heel over the edge, hand on the wall. Lower the heel, then rise onto your toes. Slowly.")),
        ],
    },
    Ladder {
        id: "calf-bent",
        slot: Slot::Calf,
        rest_s: 45,
        steps: &[sides(reps(
            "CALF_RAISE/SINGLE_LEG_BENT_KNEE_CALF_RAISE",
            "Bent-knee calf raise",
            "Stand on one leg, knee bent, hand on the wall. Rise onto your toes, then lower. The knee stays bent the whole time.",
        ))],
    },
    Ladder {
        id: "plank",
        slot: Slot::Front,
        rest_s: 45,
        steps: &[
            hold("PLANK/KNEELING_PLANK", "Kneeling plank", "Face down, resting on your forearms and knees. Keep a straight line from head to knees, stomach tight."),
            hold("PLANK/PLANK", "Plank", "Face down, resting on your forearms and toes. Keep your body straight, stomach and glutes tight, without letting your back sag."),
            sides(reps("PLANK/PLANK_WITH_LEG_LIFT", "Plank with leg lift", "In a plank on your forearms. Lift one straight leg a few centimetres, put it down, then alternate. Your hips don't move.")),
            sides(reps(
                "PLANK/WIDE_STANCE_PLANK_WITH_OPPOSITE_ARM_AND_LEG_LIFT",
                "Plank, opposite arm and leg",
                "In a plank, feet wide. Lift one arm and the opposite leg, put them down, then alternate. Slowly, without tipping over.",
            )),
        ],
    },
    Ladder {
        id: "dead-bug",
        slot: Slot::Trunk,
        rest_s: 45,
        steps: &[
            sides(reps("HIP_STABILITY/DEAD_BUG", "Dead bug", "On your back, arms up, knees at 90° in the air. Reach one arm and the opposite leg near the floor, return, alternate. Lower back flat.")),
            reps("HYPEREXTENSION/HOLLOW_HOLD_AND_ROLL", "Hollow hold and roll", "On your back, straight arms and legs off the floor. Hold, then roll in one piece onto your front and back, touching nothing down."),
        ],
    },
    Ladder {
        id: "curl-up",
        slot: Slot::Trunk,
        rest_s: 45,
        steps: &[
            reps("CRUNCH/MCGILL_CURL_UP", "McGill curl-up", "On your back, one leg bent, the other straight, hands under your lower back. Lift your head and shoulders slightly, then lower."),
            reps("CRUNCH/HOLLOW_ROCK", "Hollow rock", "On your back, straight arms and legs off the floor, lower back flat. Rock back and forth while keeping this shape."),
        ],
    },
    Ladder {
        id: "leg-raise",
        slot: Slot::LegRaise,
        rest_s: 45,
        steps: &[
            reps("LEG_RAISE/LYING_STRAIGHT_LEG_RAISE", "Lying leg raise", "On your back, legs straight. Raise them to vertical, then lower them slowly. Stop before your lower back arches."),
            reps("LEG_RAISE/HANGING_KNEE_RAISE", "Hanging knee raise", "Hang from the bar, arms straight. Bring your knees up towards your chest, then lower for 2 s, without swinging."),
            reps("LEG_RAISE/HANGING_LEG_RAISE", "Hanging leg raise", "Hang from the bar, arms straight. Raise your straight legs until they are level, then lower slowly, without swinging."),
        ],
    },
    Ladder {
        id: "pull-up",
        slot: Slot::Pull,
        rest_s: 90,
        steps: &[
            reps("PULL_UP/JUMPING_PULL_UPS", "Jumping pull-up", "Stand under the bar, hands on it. Jump to bring your chin over the bar, then slow your way down for 3 s."),
            reps("PULL_UP/CHIN_UP", "Chin-up", "Hang from the bar, palms facing you. Pull until your chin is over the bar, then lower until your arms are straight."),
            reps("PULL_UP/PULL_UP", "Pull-up", "Hang from the bar, palms facing away, arms straight. Pull until your chin is over the bar, then lower."),
        ],
    },
    Ladder {
        id: "side-plank",
        slot: Slot::Side,
        rest_s: 45,
        steps: &[
            sides(hold("PLANK/SIDE_PLANK", "Side plank", "On your side, resting on your forearm, elbow under the shoulder, legs straight. Lift your hips and hold your body straight.")),
            sides(reps("PLANK/SIDE_PLANK_WITH_LEG_LIFT", "Side plank with leg lift", "In a side plank on your forearm. Raise the top leg, then lower it. Your hips stay high. Finish one side.")),
            sides(hold("PLANK/SIDE_PLANK_WITH_FEET_ON_BENCH", "Side plank, feet on a chair", "On your side, forearm on the floor, feet on a stable chair. Lift your hips and hold your body straight.")),
        ],
    },
    Ladder {
        id: "bird-dog",
        slot: Slot::Back,
        rest_s: 45,
        steps: &[
            sides(reps("HYPEREXTENSION/KNEELING_SUPERMAN", "Bird dog", "On hands and knees. Reach one arm forward and the opposite leg back, return, then alternate. Back flat, hips still.")),
            sides(reps(
                "HYPEREXTENSION/BACK_EXTENSION_WITH_OPPOSITE_ARM_AND_LEG_REACH",
                "Lying arm and leg reach",
                "Lie face down, arms straight ahead. Lift one arm and the opposite leg, put them down, then alternate. Look at the floor.",
            )),
        ],
    },
    Ladder {
        id: "superman",
        slot: Slot::Back,
        rest_s: 45,
        steps: &[reps("HYPEREXTENSION/SUPERMAN_FROM_FLOOR", "Superman", "Lie face down, arms straight ahead. Lift your chest, arms and thighs together, then lower. Look at the floor.")],
    },
    Ladder {
        id: "hip-outer",
        slot: Slot::Hip,
        rest_s: 45,
        steps: &[
            sides(reps("HIP_STABILITY/SIDE_LYING_LEG_RAISE", "Side-lying leg raise", "Lie on your side, legs straight. Raise the top leg, toes pointing forward, then lower it slowly.")),
            sides(reps("HIP_STABILITY/FIRE_HYDRANT_KICKS", "Fire hydrant kick", "On hands and knees. Raise a bent knee to the side, straighten the leg, bend it, then lower. Back still. Finish one side.")),
        ],
    },
    Ladder {
        id: "hip-inner",
        slot: Slot::Hip,
        rest_s: 45,
        steps: &[sides(reps("HIP_STABILITY/INNER_THIGH_LIFT", "Inner thigh lift", "Lie on your side, top foot on the floor in front of you. Raise the straight bottom leg, then lower it slowly."))],
    },
    Ladder {
        id: "push-up",
        slot: Slot::Push,
        rest_s: 45,
        steps: &[
            reps("PUSH_UP/INCLINE_PUSH_UP", "Incline push-up", "Hands on a chair that can't slip or on a wall, body straight. Bend your arms to bring your chest close, then push back."),
            reps("PUSH_UP/PUSH_UP", "Push-up", "On your hands and toes, body straight. Lower your chest close to the floor, elbows near your body, then push up."),
            reps("PUSH_UP/DECLINE_PUSH_UP", "Decline push-up", "Hands on the floor, feet on a stable chair, body straight. Lower your chest close to the floor, then push up. Stomach tight."),
        ],
    },
    Ladder {
        id: "floor-raise",
        slot: Slot::Push,
        rest_s: 45,
        steps: &[
            reps("SHOULDER_STABILITY/FLOOR_Y_RAISE", "Floor Y raise", "Lie face down, arms ahead in a Y, thumbs up. Lift your arms, then lower them slowly. Forehead close to the floor."),
            reps("SHOULDER_STABILITY/FLOOR_T_RAISE", "Floor T raise", "Lie face down, arms out in a T. Squeeze your shoulder blades to lift your arms, then lower them slowly. Forehead near the floor."),
        ],
    },
];

const LEGS: &[Slot] = &[Slot::Jump, Slot::Squat, Slot::SingleLeg, Slot::Hinge, Slot::Calf];
const CORE_A: &[Slot] = &[Slot::Front, Slot::Trunk, Slot::LegRaise, Slot::Pull];
const CORE_B: &[Slot] = &[Slot::Side, Slot::Back, Slot::Hip, Slot::Push];

/// The ladder of a session's exercise; `None` for the warm-up.
pub fn ladder_of(exercise: &str) -> Option<&'static Ladder> {
    LADDERS.iter().find(|l| l.steps.iter().any(|s| s.exercise == exercise))
}

impl Step {
    fn notch(&self) -> u16 {
        if self.hold { HOLD_NOTCH_S } else { REPS_NOTCH }
    }

    /// Levels spent on this step.
    fn levels(&self) -> u16 {
        (self.to - self.from) / self.notch() + 1
    }
}

/// The last level: the hardest step at its last target.
pub fn top_level(l: &Ladder) -> u16 {
    l.steps.iter().map(Step::levels).sum::<u16>() - 1
}

/// The step and target (reps or s) of a level; past the top, the top.
pub fn at_level(l: &Ladder, level: u16) -> (&'static Step, u16) {
    let mut left = level.min(top_level(l));
    for s in l.steps {
        if left < s.levels() {
            return (s, s.from + left * s.notch());
        }
        left -= s.levels();
    }
    unreachable!("the level is within the ladder")
}

fn planned(s: &Step, target: u16, sets: u8, rest_s: u16) -> PlannedExercise {
    PlannedExercise {
        exercise: s.exercise.into(),
        label: s.label.into(),
        cue: s.cue.into(),
        sets,
        work: if s.hold { Work::Seconds(target) } else { Work::Reps(target) },
        per_side: s.per_side,
        rest_s,
    }
}

/// The exercises of a session: a warm-up, then one per movement. A movement with two
/// ladders takes turns by training block (`block`: recovery weeks before the session's week).
pub fn build(kind: StrengthSession, block: usize, sets: u8, level: &dyn Fn(LadderId) -> u16) -> Vec<PlannedExercise> {
    let circles = sides(reps("HIP_STABILITY/HIP_CIRCLES", "Hip circles", "Warm-up. On hands and knees, make big slow circles with one bent knee. Finish one side, then switch."));
    let camel = reps("WARM_UP/CAT_CAMEL", "Cat-camel", "Warm-up. On hands and knees, slowly round your back towards the ceiling, then gently arch it while lifting your head.");
    let mut out = vec![planned(&circles, 8, 1, 10), planned(&camel, 10, 1, 10)];
    let slots = match kind {
        StrengthSession::Legs | StrengthSession::ShortLegs => LEGS,
        StrengthSession::CoreA => CORE_A,
        StrengthSession::CoreB => CORE_B,
    };
    for slot in slots {
        let ladders: Vec<&'static Ladder> = LADDERS.iter().filter(|l| l.slot == *slot).collect();
        let l = ladders[block % ladders.len()];
        let (step, target) = at_level(l, level(l.id));
        out.push(planned(step, target, sets, l.rest_s));
    }
    out
}

/// Length with the rests, to the nearest 5 min.
pub fn duration_min(ex: &[PlannedExercise]) -> u32 {
    let s: u32 = ex
        .iter()
        .map(|e| {
            let once = match e.work {
                Work::Reps(n) => u32::from(n) * REP_S,
                Work::Seconds(n) => u32::from(n),
            };
            u32::from(e.sets) * (once * if e.per_side { 2 } else { 1 } + u32::from(e.rest_s))
        })
        .sum();
    (s + 150) / 300 * 5
}
