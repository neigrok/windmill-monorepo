use crate::errors::{Refusal, ValueError};
use crate::ids::MovementId;
use crate::movement::{Equipment, LoadCount, Movement, Movements};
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
    movement: Movement,
    own_name: Option<Name>,
    seed_name: Option<Name>,
    equipment: Option<Equipment>,
    load_count: Option<LoadCount>,
}

impl MovementEdit {
    // As the edit leaves it.
    pub fn movement(&self) -> &Movement {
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
            movement: movement.edited(self.name.as_ref(), self.equipment, self.load_count),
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
            Aliases::new(vec![Name::new("Old row")]),
        );
        let movements = Movements::new(&seeds, vec![row], vec![]);

        let edited = [own, seed].map(|movement| {
            let dumbbell = Some(Equipment::Dumbbell);
            let one = Some(LoadCount::One);
            let update = UpdateMovement::new(movement, Some(" New name "), dumbbell, one).unwrap();
            let edit = update.run(&movements).unwrap();

            let left = edit.movement();
            let aliases: Vec<String> =
                left.aliases().names().iter().map(|name| name.as_str().to_owned()).collect();
            (
                edit.own_name().map(|name| name.as_str().to_owned()),
                edit.seed_name().map(|name| name.as_str().to_owned()),
                left.name().as_str().to_owned(),
                left.dumbbells(),
                aliases,
            )
        });

        let new_name = || "New name".to_owned();
        let one = Some(LoadCount::One);
        let old_names = vec!["Row".to_owned(), "Old row".to_owned()];
        assert_eq!(
            edited,
            [
                (Some(new_name()), None, new_name(), one, old_names),
                (
                    None,
                    Some(new_name()),
                    new_name(),
                    one,
                    vec!["Bench press".to_owned()]
                ),
            ]
        );
    }
}
