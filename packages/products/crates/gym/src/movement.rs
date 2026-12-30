use std::collections::BTreeMap;

use crate::errors::ValueError;
use crate::ids::MovementId;
use crate::values::{Kg, Name};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pattern {
    Squat,
    Hinge,
    Press,
    Pull,
    Carry,
    Core,
    Isolation,
}

impl Pattern {
    pub fn all() -> [Pattern; 7] {
        [
            Pattern::Squat,
            Pattern::Hinge,
            Pattern::Press,
            Pattern::Pull,
            Pattern::Carry,
            Pattern::Core,
            Pattern::Isolation,
        ]
    }

    pub fn name(self) -> &'static str {
        match self {
            Pattern::Squat => "squat",
            Pattern::Hinge => "hinge",
            Pattern::Press => "press",
            Pattern::Pull => "pull",
            Pattern::Carry => "carry",
            Pattern::Core => "core",
            Pattern::Isolation => "isolation",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Equipment {
    Barbell,
    Dumbbell,
    Machine,
    Cable,
    Bodyweight,
    Kettlebell,
    Other,
}

impl Equipment {
    pub fn all() -> [Equipment; 7] {
        [
            Equipment::Barbell,
            Equipment::Dumbbell,
            Equipment::Machine,
            Equipment::Cable,
            Equipment::Bodyweight,
            Equipment::Kettlebell,
            Equipment::Other,
        ]
    }

    pub fn name(self) -> &'static str {
        match self {
            Equipment::Barbell => "barbell",
            Equipment::Dumbbell => "dumbbell",
            Equipment::Machine => "machine",
            Equipment::Cable => "cable",
            Equipment::Bodyweight => "bodyweight",
            Equipment::Kettlebell => "kettlebell",
            Equipment::Other => "other",
        }
    }

    // The step of a new movement whose maker names none.
    pub fn step(self) -> Step {
        let kg = match self {
            Equipment::Machine => 5.0,
            Equipment::Kettlebell => 4.0,
            Equipment::Dumbbell => 2.0,
            Equipment::Barbell | Equipment::Cable | Equipment::Bodyweight | Equipment::Other => 2.5,
        };
        Step(Kg::new(kg))
    }
}

// How many dumbbells a load is lifted by: a pair unless the movement says one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadCount {
    One,
    Pair,
}

impl LoadCount {
    pub fn new(count: i64) -> Result<LoadCount, ValueError> {
        match count {
            1 => Ok(LoadCount::One),
            2 => Ok(LoadCount::Pair),
            _ => Err(ValueError::Range {
                quantity: "a dumbbell movement's loads",
                range: 1..=2,
            }),
        }
    }

    pub fn count(self) -> u32 {
        match self {
            LoadCount::One => 1,
            LoadCount::Pair => 2,
        }
    }
}

// What a movement is loaded with, and by how many where that is dumbbells: nothing else is counted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Loading {
    equipment: Equipment,
    dumbbells: Option<LoadCount>,
}

impl Loading {
    // A count said beside any other equipment says nothing.
    pub fn new(equipment: Equipment, load_count: i64) -> Result<Loading, ValueError> {
        let dumbbells = match equipment {
            Equipment::Dumbbell => Some(LoadCount::new(load_count)?),
            Equipment::Barbell
            | Equipment::Machine
            | Equipment::Cable
            | Equipment::Bodyweight
            | Equipment::Kettlebell
            | Equipment::Other => None,
        };

        Ok(Loading {
            equipment,
            dumbbells,
        })
    }

    pub fn equipment(self) -> Equipment {
        self.equipment
    }

    pub fn dumbbells(self) -> Option<LoadCount> {
        self.dumbbells
    }

    // What the number of a load says of what is lifted.
    pub fn unit(self) -> LoadUnit {
        match self.equipment {
            Equipment::Barbell => LoadUnit::Total,
            Equipment::Dumbbell => match self.dumbbells {
                Some(LoadCount::Pair) => LoadUnit::Each,
                Some(LoadCount::One) | None => LoadUnit::Plain,
            },
            Equipment::Bodyweight => LoadUnit::Added,
            Equipment::Machine | Equipment::Cable | Equipment::Kettlebell | Equipment::Other => {
                LoadUnit::Plain
            }
        }
    }

    // A bar or a pair of dumbbells carries nothing below zero; one dumbbell and every other loading may assist.
    pub fn takes_assistance(self) -> bool {
        match self.equipment {
            Equipment::Barbell => false,
            Equipment::Dumbbell => self.dumbbells == Some(LoadCount::One),
            Equipment::Machine
            | Equipment::Cable
            | Equipment::Bodyweight
            | Equipment::Kettlebell
            | Equipment::Other => true,
        }
    }
}

// How a load is read: of each dumbbell, of the bar with its plates, over the body's own weight, or as it stands. A load means the same on two movements only where they read it alike.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadUnit {
    Each,
    Total,
    Added,
    Plain,
}

// The smallest change of load a movement takes, in kilograms.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Step(Kg);

impl Step {
    pub const MIN_KG: f64 = 0.01;
    pub const MAX_KG: f64 = 99.99;

    pub fn new(kg: f64) -> Result<Step, ValueError> {
        if !(Step::MIN_KG..=Step::MAX_KG).contains(&kg) {
            return Err(ValueError::Step);
        }

        Ok(Step(Kg::new(kg)))
    }

    pub fn kg(self) -> f64 {
        self.0.get()
    }
}

// A movement every account has, compiled into the service.
#[derive(Clone, Debug, PartialEq)]
pub struct SeedMovement {
    id: MovementId,
    name: Name,
    pattern: Pattern,
    equipment: Equipment,
    step: Step,
    load_count: Option<LoadCount>,
}

impl SeedMovement {
    pub fn new(
        id: MovementId,
        name: Name,
        pattern: Pattern,
        equipment: Equipment,
        step: Step,
        load_count: Option<LoadCount>,
    ) -> SeedMovement {
        SeedMovement {
            id,
            name,
            pattern,
            equipment,
            step,
            load_count,
        }
    }

    pub fn id(&self) -> &MovementId {
        &self.id
    }

    pub fn name(&self) -> &Name {
        &self.name
    }
}

#[derive(Debug)]
pub struct Seeds(BTreeMap<MovementId, SeedMovement>);

impl Seeds {
    pub fn new(seeds: Vec<SeedMovement>) -> Seeds {
        Seeds(seeds.into_iter().map(|seed| (seed.id.clone(), seed)).collect())
    }

    pub fn find(&self, id: &MovementId) -> Option<&SeedMovement> {
        self.0.get(id)
    }

    pub fn all(&self) -> impl Iterator<Item = &SeedMovement> {
        self.0.values()
    }
}

// A movement a person or an agent added to the account.
#[derive(Clone, Debug, PartialEq)]
pub struct OwnMovement {
    id: MovementId,
    name: Name,
    pattern: Pattern,
    equipment: Equipment,
    step: Step,
    aliases: Aliases,
}

impl OwnMovement {
    pub fn new(
        id: MovementId,
        name: Name,
        pattern: Pattern,
        equipment: Equipment,
        step: Step,
        aliases: Aliases,
    ) -> OwnMovement {
        OwnMovement {
            id,
            name,
            pattern,
            equipment,
            step,
            aliases,
        }
    }

    pub fn id(&self) -> &MovementId {
        &self.id
    }

    pub fn name(&self) -> &Name {
        &self.name
    }

    pub fn aliases(&self) -> &Aliases {
        &self.aliases
    }

    pub fn pattern(&self) -> Pattern {
        self.pattern
    }

    pub fn equipment(&self) -> Equipment {
        self.equipment
    }

    pub fn step(&self) -> Step {
        self.step
    }

    pub fn with_name(self, name: Name) -> OwnMovement {
        OwnMovement { name, ..self }
    }

    pub fn with_aliases(self, aliases: Aliases) -> OwnMovement {
        OwnMovement { aliases, ..self }
    }
}

// What an account says over a movement: a seed's name and equipment, or an own movement's equipment alone.
#[derive(Clone, Debug, PartialEq)]
pub struct MovementOverride {
    movement: MovementId,
    name: Option<Name>,
    equipment: Option<Equipment>,
    load_count: Option<LoadCount>,
    aliases: Aliases,
}

impl MovementOverride {
    pub fn new(
        movement: MovementId,
        name: Option<Name>,
        equipment: Option<Equipment>,
        load_count: Option<LoadCount>,
        aliases: Aliases,
    ) -> MovementOverride {
        MovementOverride {
            movement,
            name,
            equipment,
            load_count,
            aliases,
        }
    }

    pub fn movement(&self) -> &MovementId {
        &self.movement
    }

    pub fn name(&self) -> Option<&Name> {
        self.name.as_ref()
    }

    pub fn aliases(&self) -> &Aliases {
        &self.aliases
    }

    pub fn with_aliases(self, aliases: Aliases) -> MovementOverride {
        MovementOverride { aliases, ..self }
    }
}

// The names a movement went by, the newest first, so a search by an old one still finds it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Aliases(Vec<Name>);

impl Aliases {
    pub const MAX_COUNT: usize = 5;

    pub fn new(names: Vec<Name>) -> Aliases {
        Aliases(names)
    }

    pub fn names(&self) -> &[Name] {
        &self.0
    }

    pub fn renamed(&self, before: &Name, after: &Name) -> Aliases {
        let kept = self.0.iter().filter(|name| *name != before && *name != after);
        Aliases([before].into_iter().chain(kept).take(Aliases::MAX_COUNT).cloned().collect())
    }
}

// A movement as the account sees it: a seed or its own, with its override laid over it.
#[derive(Clone, Debug, PartialEq)]
pub struct Movement {
    id: MovementId,
    name: Name,
    pattern: Pattern,
    equipment: Equipment,
    step: Step,
    load_count: LoadCount,
    aliases: Aliases,
    is_own: bool,
}

impl Movement {
    pub fn seed(seed: &SeedMovement, said: Option<&MovementOverride>) -> Movement {
        Movement {
            id: seed.id.clone(),
            name: said.and_then(MovementOverride::name).unwrap_or(&seed.name).clone(),
            pattern: seed.pattern,
            equipment: said.and_then(|said| said.equipment).unwrap_or(seed.equipment),
            step: seed.step,
            load_count: said
                .and_then(|said| said.load_count)
                .or(seed.load_count)
                .unwrap_or(LoadCount::Pair),
            aliases: said.map(|said| said.aliases.clone()).unwrap_or_default(),
            is_own: false,
        }
    }

    pub fn own(own: &OwnMovement, said: Option<&MovementOverride>) -> Movement {
        Movement {
            id: own.id.clone(),
            name: own.name.clone(),
            pattern: own.pattern,
            equipment: said.and_then(|said| said.equipment).unwrap_or(own.equipment),
            step: own.step,
            load_count: said.and_then(|said| said.load_count).unwrap_or(LoadCount::Pair),
            aliases: own.aliases.clone(),
            is_own: true,
        }
    }

    // As an edit leaves it: what it does not name stands, and a new name keeps the one before it among the aliases.
    pub fn edited(
        self,
        name: Option<&Name>,
        equipment: Option<Equipment>,
        load_count: Option<LoadCount>,
    ) -> Movement {
        let aliases = match name.filter(|name| **name != self.name) {
            Some(name) => self.aliases.renamed(&self.name, name),
            None => self.aliases,
        };

        Movement {
            name: name.cloned().unwrap_or(self.name),
            equipment: equipment.unwrap_or(self.equipment),
            load_count: load_count.unwrap_or(self.load_count),
            aliases,
            ..self
        }
    }

    // Found by these names too, which it went by before those it holds.
    pub fn with_former_names(self, former: &Aliases) -> Movement {
        let mut names: Vec<Name> = Vec::new();
        for name in former.0.iter().chain(&self.aliases.0) {
            if *name != self.name && !names.contains(name) {
                names.push(name.clone());
            }
        }
        names.truncate(Aliases::MAX_COUNT);

        Movement {
            aliases: Aliases(names),
            ..self
        }
    }

    pub fn id(&self) -> &MovementId {
        &self.id
    }

    pub fn name(&self) -> &Name {
        &self.name
    }

    pub fn pattern(&self) -> Pattern {
        self.pattern
    }

    pub fn equipment(&self) -> Equipment {
        self.equipment
    }

    pub fn step(&self) -> Step {
        self.step
    }

    pub fn aliases(&self) -> &Aliases {
        &self.aliases
    }

    pub fn is_own(&self) -> bool {
        self.is_own
    }

    pub fn loading(&self) -> Loading {
        let is_dumbbell = self.equipment == Equipment::Dumbbell;
        Loading {
            equipment: self.equipment,
            dumbbells: is_dumbbell.then_some(self.load_count),
        }
    }

    // The dumbbells a lift counts, which no other equipment has.
    pub fn dumbbells(&self) -> Option<LoadCount> {
        self.loading().dumbbells()
    }

    pub fn takes_assistance(&self) -> bool {
        self.loading().takes_assistance()
    }
}

// The movements a write or a read names, by id: every seed, and what the account holds of its own.
#[derive(Clone, Debug)]
pub struct Movements<'a> {
    seeds: &'a Seeds,
    own: BTreeMap<MovementId, OwnMovement>,
    overrides: BTreeMap<MovementId, MovementOverride>,
}

impl<'a> Movements<'a> {
    pub fn new(
        seeds: &'a Seeds,
        own: Vec<OwnMovement>,
        overrides: Vec<MovementOverride>,
    ) -> Movements<'a> {
        Movements {
            seeds,
            own: own.into_iter().map(|own| (own.id.clone(), own)).collect(),
            overrides: overrides.into_iter().map(|said| (said.movement.clone(), said)).collect(),
        }
    }

    pub fn find(&self, id: &MovementId) -> Option<Movement> {
        let said = self.overrides.get(id);
        if let Some(seed) = self.seeds.find(id) {
            return Some(Movement::seed(seed, said));
        }

        self.own.get(id).map(|own| Movement::own(own, said))
    }

    // Every movement there is to log, by what it trains, then by its name.
    pub fn all(&self) -> Vec<Movement> {
        let seeds = self.seeds.all().map(|seed| Movement::seed(seed, self.overrides.get(&seed.id)));
        let own = self.own.values().map(|own| Movement::own(own, self.overrides.get(&own.id)));

        let mut movements: Vec<Movement> = seeds.chain(own).collect();
        order::sort_by(&mut movements, |left, right| {
            let left_key = (left.pattern.name(), left.name.as_str(), &left.id);
            left_key.cmp(&(right.pattern.name(), right.name.as_str(), &right.id))
        });
        movements
    }

    pub fn seed(&self, id: &MovementId) -> Option<&SeedMovement> {
        self.seeds.find(id)
    }

    pub fn own(&self, id: &MovementId) -> Option<&OwnMovement> {
        self.own.get(id)
    }

    pub fn put_own(&mut self, own: OwnMovement) {
        self.own.insert(own.id.clone(), own);
    }

    pub fn remove_own(&mut self, id: &MovementId) {
        self.own.remove(id);
    }

    pub fn put_override(&mut self, said: MovementOverride) {
        self.overrides.insert(said.movement.clone(), said);
    }

    // An own movement holds its aliases itself, a seed's are held in its override.
    pub fn put_aliases(&mut self, id: &MovementId, aliases: &Aliases) {
        self.own
            .entry(id.clone())
            .and_modify(|own| *own = own.clone().with_aliases(aliases.clone()));
        if self.seeds.find(id).is_some() {
            self.overrides
                .entry(id.clone())
                .and_modify(|said| *said = said.clone().with_aliases(aliases.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_override_lays_a_name_and_equipment_over_a_seed_and_equipment_alone_over_an_own_movement()
    {
        let press = MovementId::new("bench-press").unwrap();
        let carry = MovementId::new("own-carry").unwrap();
        let seeds = Seeds::new(vec![SeedMovement::new(
            press.clone(),
            Name::new("Bench Press"),
            Pattern::Press,
            Equipment::Barbell,
            Step::new(2.5).unwrap(),
            None,
        )]);
        let own = OwnMovement::new(
            carry.clone(),
            Name::new("Carry"),
            Pattern::Carry,
            Equipment::Other,
            Step::new(1.0).unwrap(),
            Aliases::default(),
        );
        let press_said = MovementOverride::new(
            press.clone(),
            Some(Name::new("Flat Press")),
            Some(Equipment::Dumbbell),
            None,
            Aliases::new(vec![Name::new("Bench Press")]),
        );
        let carry_said = MovementOverride::new(
            carry.clone(),
            None,
            Some(Equipment::Dumbbell),
            Some(LoadCount::One),
            Aliases::default(),
        );

        let movements = Movements::new(&seeds, vec![own], vec![press_said, carry_said]);
        let shown_press = movements.find(&press).unwrap();
        let shown_carry = movements.find(&carry).unwrap();

        assert_eq!(shown_press.name().as_str(), "Flat Press");
        assert_eq!(shown_press.dumbbells(), Some(LoadCount::Pair));
        assert_eq!(shown_press.aliases().names(), [Name::new("Bench Press")]);
        assert!(!shown_press.takes_assistance());

        assert_eq!(shown_carry.name().as_str(), "Carry");
        assert_eq!(shown_carry.dumbbells(), Some(LoadCount::One));
        assert!(shown_carry.takes_assistance());
        assert!(shown_carry.is_own());

        assert_eq!(
            movements.find(&MovementId::new("unheard-of").unwrap()),
            None
        );
    }

    #[test]
    fn movements_stand_by_what_they_train_and_then_by_the_name_a_person_gave_them() {
        let seed = |id: &str, name: &str, pattern: Pattern| {
            SeedMovement::new(
                MovementId::new(id).unwrap(),
                Name::new(name),
                pattern,
                Equipment::Barbell,
                Step::new(2.5).unwrap(),
                None,
            )
        };
        let seeds = Seeds::new(vec![
            seed("bench-press", "Bench Press", Pattern::Press),
            seed("back-squat", "Back Squat", Pattern::Squat),
            seed("overhead-press", "Overhead Press", Pattern::Press),
        ]);
        let own = OwnMovement::new(
            MovementId::new("own-carry").unwrap(),
            Name::new("Carry"),
            Pattern::Carry,
            Equipment::Other,
            Step::new(1.0).unwrap(),
            Aliases::default(),
        );
        let renamed = MovementOverride::new(
            MovementId::new("overhead-press").unwrap(),
            Some(Name::new("Army Press")),
            None,
            None,
            Aliases::default(),
        );

        let movements = Movements::new(&seeds, vec![own], vec![renamed]).all();

        let names: Vec<&str> = movements.iter().map(|movement| movement.name().as_str()).collect();
        assert_eq!(names, ["Carry", "Army Press", "Bench Press", "Back Squat"]);
    }

    #[test]
    fn a_rename_leads_with_the_old_name_drops_the_new_one_and_forgets_the_oldest() {
        let names =
            |texts: &[&str]| Aliases::new(texts.iter().map(|text| Name::new(text)).collect());
        let aliases = names(&["Fifth", "Fourth", "Third", "Second", "First"]);

        let renamed = aliases.renamed(&Name::new("Sixth"), &Name::new("Third"));
        assert_eq!(
            renamed,
            names(&["Sixth", "Fifth", "Fourth", "Second", "First"])
        );

        let renamed_again = renamed.renamed(&Name::new("Third"), &Name::new("Seventh"));
        assert_eq!(
            renamed_again,
            names(&["Third", "Sixth", "Fifth", "Fourth", "Second"])
        );
    }

    #[test]
    fn former_names_lead_the_held_ones_each_once_and_never_the_movement_s_own() {
        let names =
            |texts: &[&str]| Aliases::new(texts.iter().map(|text| Name::new(text)).collect());
        let own = OwnMovement::new(
            MovementId::new("bigpress").unwrap(),
            Name::new("Big press"),
            Pattern::Press,
            Equipment::Barbell,
            Equipment::Barbell.step(),
            names(&["Second", "Third", "Fourth", "Fifth", "Sixth"]),
        );

        let former = names(&["First", "Big press", "Second"]);
        let movement = Movement::own(&own, None).with_former_names(&former);
        assert_eq!(
            movement.aliases(),
            &names(&["First", "Second", "Third", "Fourth", "Fifth"])
        );
    }
}
