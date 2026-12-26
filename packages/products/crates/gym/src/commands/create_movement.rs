use crate::errors::{RecordRef, Refusal, ValueError};
use crate::ids::MovementId;
use crate::intent::Named;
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

    pub fn movement(&self) -> &OwnMovement {
        &self.0
    }

    // A seed keeps its id as any record does.
    pub fn run(&self, held: &Named<OwnMovement>, seeds: &Seeds) -> Result<OwnMovement, Refusal> {
        let named = RecordRef::Movement(self.id().clone());
        if seeds.find(self.id()).is_some() {
            return Err(Refusal::IdTaken(named));
        }

        held.refuse_taken(named)?;
        Ok(self.0.clone())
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
