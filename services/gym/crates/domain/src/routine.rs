use std::ops::RangeInclusive;

use crate::ids::{MovementId, RoutineId};
use crate::plan::PlanEntry;
use crate::proposal::Door;
use crate::values::{Name, Revision};

#[derive(Clone, Debug, PartialEq)]
pub struct Routine {
    id: RoutineId,
    name: Name,
    position: u32,
    entries: Vec<PlanEntry>,
    created_door: Option<Door>,
    revision: Option<Revision>,
}

impl Routine {
    pub const POSITIONS: RangeInclusive<u32> = 0..=2_147_483_647;

    pub fn new(id: RoutineId, name: Name, entries: Vec<PlanEntry>) -> Routine {
        Routine {
            id,
            name,
            position: 0,
            entries,
            created_door: None,
            revision: None,
        }
    }

    pub fn id(&self) -> &RoutineId {
        &self.id
    }

    pub fn name(&self) -> &Name {
        &self.name
    }

    pub fn position(&self) -> u32 {
        self.position
    }

    pub fn entries(&self) -> &[PlanEntry] {
        &self.entries
    }

    // Who made it, where that was not the person on a device.
    pub fn created_door(&self) -> Option<Door> {
        self.created_door
    }

    // A created or an imported routine always has one, and its name and lines change over no other.
    pub fn revision(&self) -> Option<Revision> {
        self.revision
    }

    // Whether it is the same day of the program: its name, its place and its lines.
    pub fn reads_as(&self, other: &Routine) -> bool {
        self.name == other.name && self.position == other.position && self.entries == other.entries
    }

    pub fn asks_for(&self, movement: &MovementId) -> bool {
        self.entries.iter().any(|entry| entry.movement() == movement)
    }

    pub fn with_name(self, name: Name) -> Routine {
        Routine { name, ..self }
    }

    pub fn with_position(self, position: u32) -> Routine {
        Routine { position, ..self }
    }

    pub fn with_entries(self, entries: Vec<PlanEntry>) -> Routine {
        Routine { entries, ..self }
    }

    pub fn with_created_door(self, created_door: Door) -> Routine {
        Routine {
            created_door: Some(created_door),
            ..self
        }
    }

    pub fn with_revision(self, revision: Revision) -> Routine {
        Routine {
            revision: Some(revision),
            ..self
        }
    }
}

// A routine as Coach made it, kept so the conversation shows what it made after the person has changed it.
#[derive(Clone, Debug, PartialEq)]
pub struct RoutineCreation {
    routine: RoutineId,
    name: Name,
    position: u32,
    entries: Vec<PlanEntry>,
}

impl RoutineCreation {
    pub const REVISION: Revision = Revision::FIRST;

    pub fn new(routine: &Routine) -> RoutineCreation {
        RoutineCreation {
            routine: routine.id.clone(),
            name: routine.name.clone(),
            position: routine.position,
            entries: routine.entries.clone(),
        }
    }

    pub fn routine(&self) -> &RoutineId {
        &self.routine
    }

    pub fn name(&self) -> &Name {
        &self.name
    }

    pub fn position(&self) -> u32 {
        self.position
    }

    // In the routine's order, which the wire counts from one.
    pub fn entries(&self) -> &[PlanEntry] {
        &self.entries
    }
}
