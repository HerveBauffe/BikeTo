//! Training profile: what the rider trains for and how much time they have.
//!
//! Asked once (Settings → Training profile, or the generator's setup steps) and stored
//! in `settings/training` (D-32). The workout generator uses it for "Pick for me", for
//! the choice of interval formats, the work dose and cadence drills; the Phase-4 plan
//! generator will take it as its wizard input.
//!
//! Our own model: the questions follow zwo-workout-builder's UX idea (time per week,
//! goal, rider type, weak spots, cadence drills), but no code or data comes from it (D-05).
//!
//! JSON (camelCase): `{weeklyHours, experience, goal, riderType, weakSpots, cadenceDrills,
//! strength, equipment}`.

use serde::{Deserialize, Serialize};

use crate::strength::Equipment;

/// Hours per week the profile accepts (0.5-hour steps).
pub const WEEKLY_HOURS_RANGE: (f64, f64) = (2.0, 20.0);
/// Weak spots one profile may list.
pub const MAX_WEAK_SPOTS: usize = 3;

/// Experience with structured training.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Experience {
    /// Never followed a structured plan.
    None,
    /// Less than a year.
    UnderOne,
    /// One to three years.
    #[default]
    OneToThree,
    /// More than three years.
    ThreePlus,
}

impl Experience {
    pub const ALL: [Experience; 4] =
        [Experience::None, Experience::UnderOne, Experience::OneToThree, Experience::ThreePlus];

    /// Years of structured training used by the generator's hardness model.
    pub fn years(self) -> f64 {
        match self {
            Experience::None => 0.0,
            Experience::UnderOne => 0.5,
            Experience::OneToThree => 2.0,
            Experience::ThreePlus => 5.0,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Experience::None => "New to structured training",
            Experience::UnderOne => "Less than a year",
            Experience::OneToThree => "1–3 years",
            Experience::ThreePlus => "3+ years",
        }
    }
}

/// What the training is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Goal {
    RaiseFtp,
    LongRides,
    Climbing,
    Crits,
    TimeTrial,
    GravelMtb,
    MaintainFitness,
    #[default]
    GeneralFitness,
}

impl Goal {
    pub const ALL: [Goal; 8] = [
        Goal::RaiseFtp,
        Goal::LongRides,
        Goal::Climbing,
        Goal::Crits,
        Goal::TimeTrial,
        Goal::GravelMtb,
        Goal::MaintainFitness,
        Goal::GeneralFitness,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Goal::RaiseFtp => "Raise FTP",
            Goal::LongRides => "Long rides",
            Goal::Climbing => "Climbing",
            Goal::Crits => "Crits",
            Goal::TimeTrial => "Time trial",
            Goal::GravelMtb => "Gravel / MTB",
            Goal::MaintainFitness => "Maintain fitness",
            Goal::GeneralFitness => "General fitness",
        }
    }

    /// The abilities this goal leans on, used to prefer interval formats that train them.
    pub fn abilities(self) -> &'static [WeakSpot] {
        use WeakSpot as W;
        match self {
            Goal::RaiseFtp => &[W::SustainedPower, W::Vo2max],
            Goal::LongRides => &[W::Endurance],
            Goal::Climbing => &[W::SustainedPower, W::LowCadence],
            Goal::Crits => &[W::Surges, W::Sprint],
            Goal::TimeTrial => &[W::SustainedPower, W::Endurance],
            Goal::GravelMtb => &[W::Surges, W::LowCadence, W::Endurance],
            Goal::MaintainFitness | Goal::GeneralFitness => &[],
        }
    }
}

/// The kind of rider, i.e. where the rider is already strong.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RiderType {
    /// No marked strength or weakness.
    #[default]
    AllRounder,
    /// Light, strong on long climbs.
    Climber,
    /// Explosive, wins from a bunch kick.
    Sprinter,
    /// Strong on the flat and against the clock.
    Rouleur,
    /// Punchy on short, steep efforts of a few minutes.
    Puncheur,
    /// Steady for hours, slow to react to changes of pace.
    Diesel,
}

impl RiderType {
    pub const ALL: [RiderType; 6] = [
        RiderType::AllRounder,
        RiderType::Climber,
        RiderType::Sprinter,
        RiderType::Rouleur,
        RiderType::Puncheur,
        RiderType::Diesel,
    ];

    pub fn label(self) -> &'static str {
        match self {
            RiderType::AllRounder => "All-rounder",
            RiderType::Climber => "Climber",
            RiderType::Sprinter => "Sprinter",
            RiderType::Rouleur => "Rouleur / TT",
            RiderType::Puncheur => "Puncheur",
            RiderType::Diesel => "Diesel",
        }
    }

    /// Abilities that are already strengths: the generator serves them a little less.
    pub fn strengths(self) -> &'static [WeakSpot] {
        use WeakSpot as W;
        match self {
            RiderType::AllRounder => &[],
            RiderType::Climber => &[W::SustainedPower],
            RiderType::Sprinter => &[W::Sprint],
            RiderType::Rouleur => &[W::SustainedPower, W::Endurance],
            RiderType::Puncheur => &[W::Vo2max, W::Surges],
            RiderType::Diesel => &[W::Endurance],
        }
    }
}

/// An ability the rider wants to improve (also used to tag what an interval format trains).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WeakSpot {
    /// Short all-out efforts (10–30 s).
    Sprint,
    /// Short climbs, 2–6 min efforts.
    Vo2max,
    /// Threshold: 10–60 min efforts.
    SustainedPower,
    /// Durability over long rides.
    Endurance,
    /// Repeated accelerations.
    Surges,
    /// Spinning fast and smooth.
    HighCadence,
    /// Torque at low cadence (steep climbs, rough terrain).
    LowCadence,
}

impl WeakSpot {
    pub const ALL: [WeakSpot; 7] = [
        WeakSpot::Sprint,
        WeakSpot::Vo2max,
        WeakSpot::SustainedPower,
        WeakSpot::Endurance,
        WeakSpot::Surges,
        WeakSpot::HighCadence,
        WeakSpot::LowCadence,
    ];

    pub fn label(self) -> &'static str {
        match self {
            WeakSpot::Sprint => "Sprint",
            WeakSpot::Vo2max => "Short climbs (VO2max)",
            WeakSpot::SustainedPower => "Sustained power",
            WeakSpot::Endurance => "Endurance",
            WeakSpot::Surges => "Repeated surges",
            WeakSpot::HighCadence => "High cadence",
            WeakSpot::LowCadence => "Low-cadence torque",
        }
    }
}

/// The rider's training profile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TrainingProfile {
    /// Riding time available per week, 2–20 h in 0.5 h steps.
    pub weekly_hours: f64,
    pub experience: Experience,
    pub goal: Goal,
    pub rider_type: RiderType,
    /// Up to [`MAX_WEAK_SPOTS`], no duplicates.
    pub weak_spots: Vec<WeakSpot>,
    /// Add short high-cadence drills to easy rides (recovery, endurance).
    pub cadence_drills: bool,
    /// Strength sessions in the plan (D-63).
    pub strength: bool,
    /// What they are done with; `None` until the rider says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub equipment: Option<Equipment>,
}

impl Default for TrainingProfile {
    /// 6 h/week, 1–3 years (= the generator's former fixed defaults), general fitness,
    /// all-rounder, no weak spot, no cadence drills, strength on.
    fn default() -> Self {
        TrainingProfile {
            weekly_hours: 6.0,
            experience: Experience::OneToThree,
            goal: Goal::GeneralFitness,
            rider_type: RiderType::AllRounder,
            weak_spots: Vec::new(),
            cadence_drills: false,
            strength: true,
            equipment: None,
        }
    }
}

impl TrainingProfile {
    /// Hours clamped to 2–20 and rounded to 0.5 h (a bad number becomes the default);
    /// weak spots deduplicated and cut to three.
    pub fn sanitized(mut self) -> Self {
        let h = if self.weekly_hours.is_finite() { self.weekly_hours } else { Self::default().weekly_hours };
        self.weekly_hours = ((h * 2.0).round() / 2.0).clamp(WEEKLY_HOURS_RANGE.0, WEEKLY_HOURS_RANGE.1);
        let mut seen = Vec::new();
        for w in self.weak_spots {
            if !seen.contains(&w) && seen.len() < MAX_WEAK_SPOTS {
                seen.push(w);
            }
        }
        self.weak_spots = seen;
        self.equipment = self.equipment.map(Equipment::sanitized);
        self
    }

    /// The equipment to plan with.
    pub fn gear(&self) -> Equipment {
        self.equipment.clone().unwrap_or_default()
    }

    /// Whether the profile asks for low-cadence work (climbing or gravel goal, or the weak spot).
    pub fn wants_low_cadence(&self) -> bool {
        matches!(self.goal, Goal::Climbing | Goal::GravelMtb) || self.weak_spots.contains(&WeakSpot::LowCadence)
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_old_generator_defaults() {
        let p = TrainingProfile::default();
        assert_eq!(p.weekly_hours, 6.0);
        assert_eq!(p.experience.years(), 2.0);
        assert_eq!(p.goal, Goal::GeneralFitness);
        assert!(p.weak_spots.is_empty() && !p.cadence_drills);
    }

    #[test]
    fn serde_is_camel_case_and_tolerates_missing_fields() {
        let p = TrainingProfile {
            weekly_hours: 8.5,
            experience: Experience::ThreePlus,
            goal: Goal::RaiseFtp,
            rider_type: RiderType::Rouleur,
            weak_spots: vec![WeakSpot::SustainedPower, WeakSpot::LowCadence],
            cadence_drills: true,
            strength: false,
            equipment: None,
        };
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!(
            v,
            serde_json::json!({
                "weeklyHours": 8.5, "experience": "threePlus", "goal": "raiseFtp", "riderType": "rouleur",
                "weakSpots": ["sustainedPower", "lowCadence"], "cadenceDrills": true, "strength": false
            })
        );
        assert_eq!(serde_json::from_value::<TrainingProfile>(v).unwrap(), p);
        let partial: TrainingProfile = serde_json::from_str(r#"{"goal":"gravelMtb"}"#).unwrap();
        assert_eq!(partial, TrainingProfile { goal: Goal::GravelMtb, ..Default::default() });
        assert!(partial.strength, "profiles saved before strength existed have it on");
        for g in Goal::ALL {
            let s = serde_json::to_string(&g).unwrap();
            assert_eq!(serde_json::from_str::<Goal>(&s).unwrap(), g);
        }
    }

    #[test]
    fn sanitized_clamps_and_dedups() {
        use WeakSpot as W;
        let p = TrainingProfile {
            weekly_hours: 30.0,
            weak_spots: vec![W::Sprint, W::Sprint, W::Surges, W::Endurance, W::Vo2max],
            ..Default::default()
        }
        .sanitized();
        assert_eq!(p.weekly_hours, 20.0);
        assert_eq!(p.weak_spots, vec![W::Sprint, W::Surges, W::Endurance]);
        let p = TrainingProfile { weekly_hours: 7.3, ..Default::default() }.sanitized();
        assert_eq!(p.weekly_hours, 7.5);
        assert_eq!(TrainingProfile { weekly_hours: 0.5, ..Default::default() }.sanitized().weekly_hours, 2.0);
        assert_eq!(TrainingProfile { weekly_hours: f64::NAN, ..Default::default() }.sanitized().weekly_hours, 6.0);
    }

    #[test]
    fn cadence_wishes() {
        let base = TrainingProfile::default();
        assert!(!base.wants_low_cadence());
        assert!(TrainingProfile { goal: Goal::Climbing, ..base.clone() }.wants_low_cadence());
        assert!(TrainingProfile { weak_spots: vec![WeakSpot::LowCadence], ..base }.wants_low_cadence());
    }
}
