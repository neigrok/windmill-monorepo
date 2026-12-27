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
