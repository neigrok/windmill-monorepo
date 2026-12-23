use crate::errors::Refusal;
use crate::ids::{MovementId, RoutineId};
use crate::movement::Movements;
use crate::plan::PlanEntry;

// The lines a write enters, beside the ones held before it, by which each is judged or left as it stood.
pub struct EnteredLines<'a> {
    held: &'a [PlanEntry],
    entered: &'a [PlanEntry],
    movements: &'a Movements<'a>,
}

impl<'a> EnteredLines<'a> {
    pub fn new(
        held: &'a [PlanEntry],
        entered: &'a [PlanEntry],
        movements: &'a Movements<'a>,
    ) -> EnteredLines<'a> {
        EnteredLines {
            held,
            entered,
            movements,
        }
    }

    // What a routine may hold, whoever writes it.
    pub fn refuse_in_routine(&self, routine: &RoutineId) -> Result<(), Refusal> {
        if self.entered.is_empty() {
            return Err(Refusal::RoutineEmpty(routine.clone()));
        }

        self.refuse_empty_schemes()?;
        self.refuse_unknown_movements()?;
        self.refuse_loads_past_bound()?;
        self.refuse_loads_below_floor()
    }

    pub fn refuse_empty_schemes(&self) -> Result<(), Refusal> {
        for entry in self.entered {
            if entry.targets().sets().is_some_and(<[_]>::is_empty) {
                return Err(Refusal::SchemeEmpty(entry.movement().clone()));
            }
        }

        Ok(())
    }

    pub fn refuse_unknown_movements(&self) -> Result<(), Refusal> {
        for entry in self.entered {
            if self.movements.find(entry.movement()).is_none() {
                return Err(Refusal::UnknownMovement(entry.movement().clone()));
            }
        }

        Ok(())
    }

    // A plan may keep the repeats of a movement it froze with, and adds none.
    pub fn refuse_added_repeats(&self) -> Result<(), Refusal> {
        let line_count = |lines: &[PlanEntry], movement: &MovementId| {
            lines.iter().filter(|line| line.movement() == movement).count()
        };

        for entry in self.entered {
            let allowed_count = line_count(self.held, entry.movement()).max(1);
            if line_count(self.entered, entry.movement()) > allowed_count {
                return Err(Refusal::PlanRepeats(entry.movement().clone()));
            }
        }

        Ok(())
    }

    pub fn refuse_loads_past_bound(&self) -> Result<(), Refusal> {
        for entry in self.newly_set() {
            for load in entry.targets().loads() {
                load.entered().map_err(Refusal::LoadBound)?;
            }
        }

        Ok(())
    }

    pub fn refuse_loads_below_floor(&self) -> Result<(), Refusal> {
        for entry in self.newly_set() {
            let is_floored = self
                .movements
                .find(entry.movement())
                .is_some_and(|movement| !movement.takes_assistance());
            if !is_floored {
                continue;
            }

            for load in entry.targets().loads() {
                let load = load.entered().map_err(Refusal::LoadBound)?;
                if load.is_assisted() {
                    return Err(Refusal::LoadFloor {
                        movement: entry.movement().clone(),
                        load,
                    });
                }
            }
        }

        Ok(())
    }

    // A line whose sets some held line of its movement had already keeps them, whatever the bounds say of them today.
    fn newly_set(&self) -> impl Iterator<Item = &'a PlanEntry> {
        self.entered.iter().filter(|entry| {
            !self.held.iter().any(|line| {
                line.movement() == entry.movement()
                    && line.targets().sets() == entry.targets().sets()
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::movement::{Aliases, Step};
    use crate::movement::{Equipment, LoadCount, MovementOverride, Pattern, SeedMovement, Seeds};
    use crate::plan::{SetTarget, Targets};
    use crate::values::{HeldLoad, Name};

    fn seed(id: &str, equipment: Equipment, load_count: Option<LoadCount>) -> SeedMovement {
        SeedMovement::new(
            MovementId::new(id).unwrap(),
            Name::new(id),
            Pattern::Press,
            equipment,
            Step::new(2.5).unwrap(),
            load_count,
        )
    }

    fn line(movement: &str, loads: &[f64]) -> PlanEntry {
        let targets = loads
            .iter()
            .map(|kg| SetTarget::new(None, Some(HeldLoad::new(*kg).unwrap())))
            .collect();
        PlanEntry::new(
            MovementId::new(movement).unwrap(),
            Targets::new(Some(targets), None),
        )
    }

    #[test]
    fn a_load_is_bound_as_it_is_entered_and_stands_where_the_line_had_it() {
        let seeds = Seeds::new(vec![seed("machine", Equipment::Machine, None)]);
        let movements = Movements::new(&seeds, vec![], vec![]);
        let held = [line("machine", &[2_500.0])];

        let kept = [line("machine", &[2_500.0])];
        let entered = [line("machine", &[2_500.0, 100.0])];

        assert_eq!(
            EnteredLines::new(&held, &kept, &movements).refuse_loads_past_bound(),
            Ok(())
        );
        let refusal =
            EnteredLines::new(&held, &entered, &movements).refuse_loads_past_bound().unwrap_err();
        assert_eq!(refusal.code(), "invalid");
        assert_eq!(
            refusal.to_string(),
            "a load lies within 2000 kg either way, and 2500 does not"
        );
    }

    #[test]
    fn a_bar_and_a_pair_of_dumbbells_take_no_load_below_zero_and_every_other_loading_does() {
        let seeds = Seeds::new(vec![
            seed("barbell", Equipment::Barbell, None),
            seed("pair", Equipment::Dumbbell, None),
            seed("single", Equipment::Dumbbell, Some(LoadCount::One)),
            seed("machine", Equipment::Machine, None),
            seed("said-single", Equipment::Dumbbell, None),
        ]);
        let said = MovementOverride::new(
            MovementId::new("said-single").unwrap(),
            None,
            None,
            Some(LoadCount::One),
            Aliases::default(),
        );
        let movements = Movements::new(&seeds, vec![], vec![said]);

        let refused: Vec<String> = ["barbell", "pair", "single", "machine", "said-single"]
            .into_iter()
            .filter_map(|movement| {
                let entered = [line(movement, &[0.0, -20.0])];
                EnteredLines::new(&[], &entered, &movements).refuse_loads_below_floor().err()
            })
            .map(|refusal| refusal.to_string())
            .collect();

        assert_eq!(
            refused,
            [
                "movement barbell is loaded with 0 kg or more, and -20 is not",
                "movement pair is loaded with 0 kg or more, and -20 is not",
            ]
        );
    }

    #[test]
    fn an_assisted_target_a_line_held_stands_when_the_movement_turns_to_a_bar() {
        let seeds = Seeds::new(vec![seed("barbell", Equipment::Barbell, None)]);
        let movements = Movements::new(&seeds, vec![], vec![]);
        let held = [line("barbell", &[-20.0])];

        let kept_beside_new = [line("barbell", &[60.0]), line("barbell", &[-20.0])];

        let lines = EnteredLines::new(&held, &kept_beside_new, &movements);
        assert_eq!(lines.refuse_loads_below_floor(), Ok(()));
    }

    #[test]
    fn a_plan_keeps_the_repeats_it_had_and_adds_none() {
        let seeds = Seeds::new(vec![seed("barbell", Equipment::Barbell, None)]);
        let movements = Movements::new(&seeds, vec![], vec![]);
        let once = [line("barbell", &[60.0])];
        let twice = [line("barbell", &[60.0]), line("barbell", &[80.0])];

        assert_eq!(
            EnteredLines::new(&twice, &twice, &movements).refuse_added_repeats(),
            Ok(())
        );
        assert_eq!(
            EnteredLines::new(&[], &once, &movements).refuse_added_repeats(),
            Ok(())
        );
        assert_eq!(
            EnteredLines::new(&once, &twice, &movements).refuse_added_repeats(),
            Err(Refusal::PlanRepeats(MovementId::new("barbell").unwrap()))
        );
    }
}
