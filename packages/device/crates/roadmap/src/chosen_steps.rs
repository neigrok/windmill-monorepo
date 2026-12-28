use std::collections::BTreeSet;

use product_roadmap::ids::StepId;
use product_roadmap::records::Hue;

use crate::board::BoardRow;

// The steps of a Board that a person has chosen, to be changed or deleted at once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChosenSteps {
    steps: Vec<StepId>,
    is_everything: bool,
    hues: Vec<Hue>,
}

impl ChosenSteps {
    // Those of the rows that are ticked, or all of them but for those. A step ticked that has left the Board is not chosen.
    pub fn new(rows: &[&BoardRow], ticked: &BTreeSet<StepId>, is_all_but: bool) -> ChosenSteps {
        let chosen = rows.iter().filter(|row| ticked.contains(row.step()) != is_all_but);
        let chosen: Vec<&BoardRow> = chosen.copied().collect();

        let worn: BTreeSet<Hue> = chosen.iter().map(|row| row.hue()).collect();
        ChosenSteps {
            steps: chosen.iter().map(|row| row.step().clone()).collect(),
            is_everything: chosen.len() == rows.len(),
            hues: Hue::palette().into_iter().filter(|hue| worn.contains(hue)).collect(),
        }
    }

    pub fn steps(&self) -> &[StepId] {
        &self.steps
    }

    pub fn is_everything(&self) -> bool {
        self.is_everything
    }

    // Each hue that one of them wears, once.
    pub fn hues(&self) -> &[Hue] {
        &self.hues
    }
}
