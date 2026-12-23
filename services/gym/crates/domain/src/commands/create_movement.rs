use crate::errors::{RecordRef, Refusal, ValueError};
use crate::ids::MovementId;
use crate::intent::{Creation, Named};
use crate::movement::{Aliases, Equipment, OwnMovement, Pattern, Seeds, Step};
use crate::values::Name;

// A movement an agent adds beside the seeds, under the id it minted.
#[derive(Clone, Debug, PartialEq)]
pub struct CreateMovement(OwnMovement);

impl CreateMovement {
    pub fn new(
        id: MovementId,
        name: &str,
        pattern: Pattern,
        equipment: Equipment,
        step: Option<Step>,
    ) -> Result<CreateMovement, ValueError> {
        let name = Name::entered(name)?;
        let step = step.unwrap_or(equipment.step());

        let movement = OwnMovement::new(id, name, pattern, equipment, step, Aliases::default());
        Ok(CreateMovement(movement))
    }

    pub fn id(&self) -> &MovementId {
        self.0.id()
    }

    // A seed keeps its id as any record does.
    pub fn run(
        &self,
        held: &Named<OwnMovement>,
        seeds: &Seeds,
    ) -> Result<Creation<OwnMovement>, Refusal> {
        let named = RecordRef::Movement(self.id().clone());
        if seeds.find(self.id()).is_some() {
            return Err(Refusal::IdTaken(named));
        }

        match held.holds(named, &self.0, OwnMovement::was_made_as)? {
            true => Ok(Creation::Standing),
            false => Ok(Creation::New(self.0.clone())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(text: &str) -> MovementId {
        MovementId::new(text).unwrap()
    }

    fn create(name: &str, equipment: Equipment) -> CreateMovement {
        CreateMovement::new(id("john-row"), name, Pattern::Pull, equipment, None).unwrap()
    }

    #[test]
    fn a_create_sent_again_finds_its_movement_under_the_name_it_was_given_since() {
        let seeds = Seeds::new(vec![]);
        let row = create("Row", Equipment::Cable);
        let Ok(Creation::New(made)) = row.run(&Named::Unknown, &seeds) else {
            panic!("a new movement is made");
        };
        assert_eq!(made.step().kg(), 2.5);

        let renamed = made
            .clone()
            .with_aliases(made.aliases().renamed(made.name(), &Name::new("Cable row")))
            .with_name(Name::new("Cable row"));
        let held = Named::Alive(renamed);
        assert_eq!(row.run(&held, &seeds), Ok(Creation::Standing));

        let taken = Err(Refusal::IdTaken(RecordRef::Movement(id("john-row"))));
        let other_name = create("Another row", Equipment::Cable);
        let other_equipment = create("Row", Equipment::Machine);
        assert_eq!(other_name.run(&held, &seeds), taken);
        assert_eq!(other_equipment.run(&held, &seeds), taken);
    }

    #[test]
    fn a_seed_keeps_its_id() {
        let seed = crate::movement::SeedMovement::new(
            id("john-row"),
            Name::new("Row"),
            Pattern::Pull,
            Equipment::Cable,
            Equipment::Cable.step(),
            None,
        );

        let answer = create("Row", Equipment::Cable).run(&Named::Unknown, &Seeds::new(vec![seed]));
        assert_eq!(
            answer,
            Err(Refusal::IdTaken(RecordRef::Movement(id("john-row"))))
        );
    }
}
