use crate::errors::{Refusal, ValueError};
use crate::ids::MovementId;
use crate::movement::{Equipment, LoadCount, Movements};
use crate::values::Name;

// What a movement is called and loaded with, as an agent was told to change it. What it leaves out stays.
#[derive(Clone, Debug, PartialEq)]
pub struct UpdateMovement {
    movement: MovementId,
    name: Option<Name>,
    equipment: Option<Equipment>,
    load_count: Option<LoadCount>,
}

// The same change by where a movement keeps it: an own name on the movement, all else in what the account says over it.
#[derive(Clone, Debug, PartialEq)]
pub struct MovementEdit {
    movement: MovementId,
    own_name: Option<Name>,
    seed_name: Option<Name>,
    equipment: Option<Equipment>,
    load_count: Option<LoadCount>,
}

impl MovementEdit {
    pub fn movement(&self) -> &MovementId {
        &self.movement
    }

    pub fn own_name(&self) -> Option<&Name> {
        self.own_name.as_ref()
    }

    pub fn seed_name(&self) -> Option<&Name> {
        self.seed_name.as_ref()
    }

    pub fn equipment(&self) -> Option<Equipment> {
        self.equipment
    }

    pub fn load_count(&self) -> Option<LoadCount> {
        self.load_count
    }
}

impl UpdateMovement {
    pub fn new(
        movement: MovementId,
        name: Option<&str>,
        equipment: Option<Equipment>,
        load_count: Option<LoadCount>,
    ) -> Result<UpdateMovement, ValueError> {
        if name.is_none() && equipment.is_none() && load_count.is_none() {
            return Err(ValueError::EditEmpty);
        }

        Ok(UpdateMovement {
            movement,
            name: name.map(Name::entered).transpose()?,
            equipment,
            load_count,
        })
    }

    pub fn movement(&self) -> &MovementId {
        &self.movement
    }

    pub fn name(&self) -> Option<&Name> {
        self.name.as_ref()
    }

    pub fn equipment(&self) -> Option<Equipment> {
        self.equipment
    }

    pub fn load_count(&self) -> Option<LoadCount> {
        self.load_count
    }

    pub fn run(&self, movements: &Movements) -> Result<MovementEdit, Refusal> {
        let Some(movement) = movements.find(&self.movement) else {
            return Err(Refusal::UnknownMovement(self.movement.clone()));
        };

        let (own_name, seed_name) = match movement.is_own() {
            true => (self.name.clone(), None),
            false => (None, self.name.clone()),
        };
        Ok(MovementEdit {
            movement: self.movement.clone(),
            own_name,
            seed_name,
            equipment: self.equipment,
            load_count: self.load_count,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::movement::{Aliases, OwnMovement, Pattern, SeedMovement, Seeds};

    #[test]
    fn an_own_movement_keeps_its_name_itself_and_a_seed_has_it_said_over_it() {
        let own = MovementId::new("john-row").unwrap();
        let seed = MovementId::new("bench-press").unwrap();
        let equipment = Equipment::Barbell;
        let seeds = Seeds::new(vec![SeedMovement::new(
            seed.clone(),
            Name::new("Bench press"),
            Pattern::Press,
            equipment,
            equipment.step(),
            None,
        )]);
        let row = OwnMovement::new(
            own.clone(),
            Name::new("Row"),
            Pattern::Pull,
            equipment,
            equipment.step(),
            Aliases::default(),
        );
        let movements = Movements::new(&seeds, vec![row], vec![]);

        let edit = |movement: &MovementId| {
            let dumbbell = Some(Equipment::Dumbbell);
            let one = Some(LoadCount::One);
            UpdateMovement::new(movement.clone(), Some(" New name "), dumbbell, one)
                .unwrap()
                .run(&movements)
                .unwrap()
        };
        let named =
            |own_name: Option<&str>, seed_name: Option<&str>, movement: &MovementId| MovementEdit {
                movement: movement.clone(),
                own_name: own_name.map(Name::new),
                seed_name: seed_name.map(Name::new),
                equipment: Some(Equipment::Dumbbell),
                load_count: Some(LoadCount::One),
            };
        assert_eq!(edit(&own), named(Some("New name"), None, &own));
        assert_eq!(edit(&seed), named(None, Some("New name"), &seed));
    }
}
