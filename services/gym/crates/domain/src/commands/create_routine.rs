use crate::errors::{RecordRef, Refusal, ValueError};
use crate::ids::RoutineId;
use crate::intent::{Creation, Named};
use crate::movement::Movements;
use crate::plan::PlanEntry;
use crate::proposal::Door;
use crate::routine::Routine;
use crate::rules::routines::found_routine;
use crate::values::Name;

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
            value: position,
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

    pub fn run(
        &self,
        held: &Named<Routine>,
        movements: &Movements,
    ) -> Result<Creation<Routine>, Refusal> {
        let named = RecordRef::Routine(self.0.id().clone());
        if held.holds(named, &self.0, Routine::reads_as)? {
            return Ok(Creation::Standing);
        }

        found_routine(&self.0, false, movements)?;
        Ok(Creation::New(self.0.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::MovementId;
    use crate::movement::{Equipment, Pattern, SeedMovement, Seeds};
    use crate::plan::Targets;
    use crate::values::Revision;

    fn line(movement: &str) -> PlanEntry {
        PlanEntry::new(MovementId::new(movement).unwrap(), Targets::default())
    }

    fn create(name: &str, position: i64, movements: &[&str]) -> CreateRoutine {
        let id = RoutineId::new("push-day-1").unwrap();
        let entries = movements.iter().map(|movement| line(movement)).collect();
        CreateRoutine::new(id, name, position, entries).unwrap()
    }

    #[test]
    fn a_day_sent_again_stands_and_another_one_under_its_id_is_refused() {
        let bench = SeedMovement::new(
            MovementId::new("bench-press").unwrap(),
            Name::new("Bench press"),
            Pattern::Press,
            Equipment::Barbell,
            Equipment::Barbell.step(),
            None,
        );
        let seeds = Seeds::new(vec![bench]);
        let movements = Movements::new(&seeds, vec![], vec![]);
        let run = |create: CreateRoutine, held: &Named<Routine>| create.run(held, &movements);

        let Ok(Creation::New(made)) = run(create("Push", 1, &["bench-press"]), &Named::Unknown)
        else {
            panic!("a new day is made");
        };
        assert_eq!(made.created_door(), Some(Door::Mcp));

        let held = Named::Alive(made.with_revision(Revision::FIRST));
        assert_eq!(
            run(create("Push", 1, &["bench-press"]), &held),
            Ok(Creation::Standing)
        );

        let named = RecordRef::Routine(RoutineId::new("push-day-1").unwrap());
        for other in [
            create("Pull", 1, &["bench-press"]),
            create("Push", 2, &["bench-press"]),
            create("Push", 1, &["bench-press", "bench-press"]),
        ] {
            assert_eq!(run(other, &held), Err(Refusal::IdTaken(named.clone())));
        }
    }
}
