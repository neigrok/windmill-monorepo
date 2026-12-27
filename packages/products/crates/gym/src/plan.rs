use std::ops::RangeInclusive;

use crate::ids::MovementId;
use crate::values::{HeldLoad, RestSeconds, TargetReps, Words};

// What a plan asks of one set; either half may be left to the lifter.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SetTarget {
    reps: Option<TargetReps>,
    load: Option<HeldLoad>,
}

impl SetTarget {
    pub fn new(reps: Option<TargetReps>, load: Option<HeldLoad>) -> SetTarget {
        SetTarget { reps, load }
    }

    pub fn reps(&self) -> Option<TargetReps> {
        self.reps
    }

    pub fn load(&self) -> Option<HeldLoad> {
        self.load
    }
}

// What a line asks of its movement. A line without sets is open; a list of none is no plan, and no write enters it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Targets {
    sets: Option<Vec<SetTarget>>,
    rest: Option<RestSeconds>,
}

impl Targets {
    // How many sets a scheme lists: a line of none is open, and has no list.
    pub const SCHEME: RangeInclusive<usize> = 1..=20;

    pub fn new(sets: Option<Vec<SetTarget>>, rest: Option<RestSeconds>) -> Targets {
        Targets { sets, rest }
    }

    pub fn sets(&self) -> Option<&[SetTarget]> {
        self.sets.as_deref()
    }

    pub fn rest(&self) -> Option<RestSeconds> {
        self.rest
    }

    pub fn loads(&self) -> impl Iterator<Item = HeldLoad> {
        self.sets.iter().flatten().filter_map(SetTarget::load)
    }

    // Whether every set is asked the same, its load to the cent. A line that asks nothing of its sets is straight too.
    pub fn is_straight(&self) -> bool {
        let asked = |target: &SetTarget| (target.reps, target.load.map(HeldLoad::in_cents));
        let mut sets = self.sets.iter().flatten().map(asked);

        match sets.next() {
            Some(first) => sets.all(|other| other == first),
            None => true,
        }
    }

    pub fn with_sets(self, sets: Option<Vec<SetTarget>>) -> Targets {
        Targets { sets, ..self }
    }

    pub fn with_rest(self, rest: Option<RestSeconds>) -> Targets {
        Targets { rest, ..self }
    }

    // What another movement takes over where its loads are read otherwise: the reps and the rest.
    pub fn without_loads(self) -> Targets {
        let sets = self.sets.map(|sets| {
            let opened = sets.into_iter().map(|target| SetTarget::new(target.reps, None));
            opened.collect()
        });

        Targets { sets, ..self }
    }

    pub fn in_cents(self) -> Targets {
        let sets = self.sets.map(|sets| {
            let rounded = sets.into_iter().map(|target| {
                let load = target.load.map(HeldLoad::in_cents);
                SetTarget::new(target.reps, load)
            });
            rounded.collect()
        });

        Targets { sets, ..self }
    }
}

// A line of a routine, of a workout's frozen plan or of a document a proposal asks for.
#[derive(Clone, Debug, PartialEq)]
pub struct PlanEntry {
    movement: MovementId,
    targets: Targets,
}

impl PlanEntry {
    pub fn new(movement: MovementId, targets: Targets) -> PlanEntry {
        PlanEntry { movement, targets }
    }

    pub fn movement(&self) -> &MovementId {
        &self.movement
    }

    pub fn targets(&self) -> &Targets {
        &self.targets
    }

    // Whether one of these lines asked the same sets of the same movement already.
    pub fn is_held_in(&self, lines: &[PlanEntry]) -> bool {
        lines.iter().any(|line| {
            line.movement == self.movement && line.targets.sets() == self.targets.sets()
        })
    }
}

// A workout's plan: the lines it froze at its start, or was revised to since, under its routine's name that day.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    routine_name: Words,
    entries: Vec<PlanEntry>,
}

impl Plan {
    pub fn new(routine_name: String, entries: Vec<PlanEntry>) -> Plan {
        Plan {
            routine_name: Words::new(routine_name),
            entries,
        }
    }

    pub fn routine_name(&self) -> &str {
        self.routine_name.as_str()
    }

    pub fn entries(&self) -> &[PlanEntry] {
        &self.entries
    }

    pub fn with_entries(&self, entries: Vec<PlanEntry>) -> Plan {
        Plan {
            routine_name: self.routine_name.clone(),
            entries,
        }
    }
}
