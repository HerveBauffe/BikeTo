//! What the rider can train with (D-63), and the loads it makes.

use serde::{Deserialize, Serialize};

/// What an exercise can't be done without.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    PullUpBar,
    /// A bench, a stable chair or a step.
    Bench,
    Band,
    /// One dumbbell or kettlebell.
    Weight,
    Kettlebell,
    Barbell,
    Rack,
}

/// The loads a barbell can take, the bar included (kg).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Barbell {
    pub from: f64,
    pub to: f64,
}

/// Stored in the training profile; weights in kg, each that of one dumbbell or kettlebell.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Equipment {
    pub pull_up_bar: bool,
    pub bench: bool,
    pub band: bool,
    pub dumbbells: Vec<f64>,
    pub kettlebells: Vec<f64>,
    pub barbell: Option<Barbell>,
    /// To squat under the barbell.
    pub rack: bool,
}

impl Default for Equipment {
    /// Until the rider says: a pull-up bar and a chair.
    fn default() -> Self {
        Equipment { pull_up_bar: true, bench: true, band: false, dumbbells: vec![], kettlebells: vec![], barbell: None, rack: false }
    }
}

/// The weights a rider may enter (kg), and how many of a kind.
const WEIGHT_KG: (f64, f64) = (1.0, 100.0);
const BARBELL_KG: (f64, f64) = (5.0, 300.0);
const MAX_WEIGHTS: usize = 40;
/// Between two loads of the barbell.
const BARBELL_STEP_G: u32 = 5000;

fn grams(kg: f64) -> u32 {
    (kg * 1000.0).round() as u32
}

/// In half kilos, sorted, without repeats.
fn weights(list: Vec<f64>) -> Vec<f64> {
    let mut v: Vec<f64> =
        list.into_iter().filter(|k| k.is_finite()).map(|k| ((k * 2.0).round() / 2.0).clamp(WEIGHT_KG.0, WEIGHT_KG.1)).collect();
    v.sort_by(f64::total_cmp);
    v.dedup();
    v.truncate(MAX_WEIGHTS);
    v
}

impl Equipment {
    pub fn sanitized(self) -> Self {
        let barbell = self.barbell.filter(|b| b.from.is_finite() && b.to.is_finite()).map(|b| {
            let from = b.from.clamp(BARBELL_KG.0, BARBELL_KG.1);
            Barbell { from, to: b.to.clamp(from, BARBELL_KG.1) }
        });
        Equipment {
            rack: self.rack && barbell.is_some(),
            barbell,
            dumbbells: weights(self.dumbbells),
            kettlebells: weights(self.kettlebells),
            ..self
        }
    }

    pub(super) fn has(&self, n: Need) -> bool {
        match n {
            Need::PullUpBar => self.pull_up_bar,
            Need::Bench => self.bench,
            Need::Band => self.band,
            Need::Weight | Need::Kettlebell | Need::Barbell => !self.loads(n).is_empty(),
            Need::Rack => self.rack,
        }
    }

    /// The loads (g) of a kind of weight, lightest first.
    pub(super) fn loads(&self, n: Need) -> Vec<u32> {
        let mut v: Vec<u32> = match n {
            Need::Weight => self.dumbbells.iter().chain(&self.kettlebells).map(|k| grams(*k)).collect(),
            Need::Kettlebell => self.kettlebells.iter().map(|k| grams(*k)).collect(),
            Need::Barbell => {
                self.barbell.iter().flat_map(|b| (grams(b.from)..=grams(b.to)).step_by(BARBELL_STEP_G as usize)).collect()
            }
            _ => vec![],
        };
        v.sort_unstable();
        v.dedup();
        v
    }
}
