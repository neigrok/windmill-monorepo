use crate::errors::{RecordRef, Refusal, ValueError};
use crate::ids::RoutineId;
use crate::intent::Named;
use crate::movement::Movements;
use crate::plan::PlanEntry;
use crate::proposal::Door;
use crate::routine::Routine;
use crate::rules::routines::found_routine;
use crate::values::{Name, Revision};

// A new day of the program, which lands without asking: it takes nothing away.
#[derive(Clone, Debug, PartialEq)]
pub struct CreateRoutine(Routine);

impl CreateRoutine {
    pub fn new(
        id: RoutineId,
        name: &str,
        position: i64,
        entries: Vec<PlanEntry>,
    ) -> Result<CreateRoutine, ValueError> {
        let place = u32::try_from(position).ok().filter(|at| Routine::POSITIONS.contains(at));
        let place = place.ok_or(ValueError::Range {
            quantity: "a routine's position",
            range: Routine::POSITIONS,
        })?;

        let routine = Routine::new(id, Name::entered(name)?, entries)
            .with_position(place)
            .with_created_door(Door::Mcp);
        Ok(CreateRoutine(routine))
    }

    pub fn routine(&self) -> &Routine {
        &self.0
    }

    // The day as it lands, at its first revision.
    pub fn run(&self, held: &Named<Routine>, movements: &Movements) -> Result<Routine, Refusal> {
        held.refuse_taken(RecordRef::Routine(self.0.id().clone()))?;
        found_routine(&self.0, false, movements)?;

        Ok(self.0.clone().with_revision(Revision::FIRST))
    }
}
