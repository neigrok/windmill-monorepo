use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use device_kit::draft::{Draft, RecordWrite};
use product_gym::errors::RecordRef;
use product_gym::ids::{MovementId, RoutineId};
use product_gym::movement::Loading;
use product_gym::plan::{PlanEntry, SetTarget, Targets};
use product_gym::routine::Routine;
use product_gym::values::{Load, Name};
use sync_core::id::RecordId;
use sync_core::json::Json;
use sync_core::number::Number;
use sync_replica::views::view::ViewKind;
use sync_replica_sqlite::function::LentStore;

use crate::catalogue::Catalogue;
use crate::errors::{ReadError, Refused, TargetPlace};
use crate::movement_edit::{HeldMovements, MovementEdit, NewMovement};
use crate::records::{GymScope, PlanLines};
use crate::routines::Routines;

// A movement that a routine's editor holds back until the routine is saved.
#[derive(Clone, Debug, PartialEq)]
pub enum StagedMovement {
    New(NewMovement),
    Edited(MovementEdit),
}

impl StagedMovement {
    pub fn id(&self) -> &MovementId {
        match self {
            StagedMovement::New(movement) => movement.id(),
            StagedMovement::Edited(edit) => edit.id(),
        }
    }

    fn loading(&self) -> Loading {
        match self {
            StagedMovement::New(movement) => movement.loading(),
            StagedMovement::Edited(edit) => edit.loading(),
        }
    }

    fn is_reloaded(&self) -> bool {
        match self {
            StagedMovement::New(_) => true,
            StagedMovement::Edited(edit) => edit.is_reloaded(),
        }
    }
}

// The routines as the phone holds them in the write's own turn: as they are drawn, and as they stand without what may still be undone.
#[derive(Debug)]
pub struct HeldRoutines {
    drawn: Routines,
    stored: Routines,
}

impl HeldRoutines {
    pub fn new(drawn: Routines, stored: Routines) -> HeldRoutines {
        HeldRoutines { drawn, stored }
    }

    pub fn read(store: &mut LentStore<'_, '_>) -> Result<HeldRoutines, ReadError> {
        Ok(HeldRoutines {
            drawn: Routines::read(store, ViewKind::Drawn)?,
            stored: Routines::read(store, ViewKind::Stored)?,
        })
    }

    pub fn drawn(&self) -> &Routines {
        &self.drawn
    }
}

// What a person changes of a routine, in the order a refusal names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RoutineField {
    Name,
    Position,
    Entries,
}

impl RoutineField {
    fn all() -> [RoutineField; 3] {
        [
            RoutineField::Name,
            RoutineField::Position,
            RoutineField::Entries,
        ]
    }

    fn name(self) -> &'static str {
        match self {
            RoutineField::Name => "name",
            RoutineField::Position => "position",
            RoutineField::Entries => "entries",
        }
    }

    fn differs(self, left: &Routine, right: &Routine) -> bool {
        match self {
            RoutineField::Name => left.name() != right.name(),
            RoutineField::Position => left.position() != right.position(),
            RoutineField::Entries => left.entries() != right.entries(),
        }
    }

    fn written(self, routine: &Routine) -> Json {
        match self {
            RoutineField::Name => Json::String(routine.name().as_str().into()),
            RoutineField::Position => Json::Number(Number::count(u64::from(routine.position()))),
            RoutineField::Entries => PlanLines::written(routine.entries()),
        }
    }
}

// A routine as its editor was opened, none for a new one, beside what the person made of it and of its movements.
#[derive(Clone, Debug, PartialEq)]
pub struct RoutineSave {
    opened: Option<Routine>,
    edited: Routine,
    movements: BTreeMap<MovementId, StagedMovement>,
}

impl RoutineSave {
    pub const LINES: RangeInclusive<usize> = 1..=50;

    pub fn new(
        opened: Option<Routine>,
        edited: Routine,
        movements: Vec<StagedMovement>,
    ) -> RoutineSave {
        let movements = movements.into_iter().map(|staged| (staged.id().clone(), staged));

        RoutineSave {
            opened,
            edited,
            movements: movements.collect(),
        }
    }

    // All that the save writes, the routine and its movements together, or none where it changes nothing.
    pub fn draft(
        &self,
        routines: &HeldRoutines,
        movements: &HeldMovements,
    ) -> Result<Option<Draft>, Refused> {
        let stored = self.refuse_misplaced(routines)?;
        let entered = self.entered()?;
        self.refuse_loads(movements.stored())?;

        let changed = self.changed_fields(&entered, stored)?;
        let mut is_changed = !changed.is_empty();
        let mut draft = self.routine_draft(&entered, &changed);

        let mut former_names = movements.former_names().clone();
        for staged in self.movements.values().filter(|staged| self.edited.asks_for(staged.id())) {
            match staged {
                StagedMovement::New(movement) => {
                    if movements.stored().find(movement.id()).is_some() {
                        return Err(Refused::Taken(RecordRef::Movement(movement.id().clone())));
                    }

                    draft = movement.drafted(draft);
                    is_changed = true;
                }
                StagedMovement::Edited(edit) => {
                    let sets_loads = self.sets_loads(edit.id());
                    let change = movements.change(edit, sets_loads)?;

                    let is_own = change.movement().is_own();
                    if is_own && (sets_loads || edit.is_reloaded()) {
                        let id = RecordId::named(edit.id().as_str());
                        draft = draft.guarding(GymScope::OWN_MOVEMENT, &id, &["equipment"]);
                    }
                    draft = change.drafted(draft);
                    former_names = change.renamed_in(former_names);
                    is_changed |= !change.is_empty();
                }
            }
        }

        let draft = former_names.drafted(draft, movements.former_names());
        Ok(is_changed.then_some(draft))
    }

    pub fn id(&self) -> &RoutineId {
        self.edited.id()
    }

    // The routine as it stands, none for a new one, whose id nothing else may have.
    fn refuse_misplaced<'h>(
        &self,
        routines: &'h HeldRoutines,
    ) -> Result<Option<&'h Routine>, Refused> {
        let routine = RecordRef::Routine(self.id().clone());
        let stored = routines.stored.find(self.id());

        match (&self.opened, stored) {
            (None, None) => Ok(None),
            (None, Some(_)) => Err(Refused::Taken(routine)),
            (Some(_), Some(_)) if routines.drawn.find(self.id()).is_some() => Ok(stored),
            (Some(_), Some(_) | None) => Err(Refused::Gone(routine)),
        }
    }

    // The routine by the rules of its own. What the editor left alone is not judged again.
    fn entered(&self) -> Result<Routine, Refused> {
        let is_kept = |field: RoutineField| {
            self.opened.as_ref().is_some_and(|opened| !field.differs(opened, &self.edited))
        };

        let name = match is_kept(RoutineField::Name) {
            true => self.edited.name().clone(),
            false => Name::typed(self.edited.name().as_str()).map_err(Refused::Name)?,
        };
        if !is_kept(RoutineField::Entries) {
            self.refuse_counts()?;
        }

        Ok(self.edited.clone().with_name(name))
    }

    fn refuse_counts(&self) -> Result<(), Refused> {
        let lines = self.edited.entries();
        if !RoutineSave::LINES.contains(&lines.len()) {
            return Err(Refused::LineCount);
        }

        let miscounted = lines.iter().position(|line| {
            line.targets().sets().is_some_and(|sets| !Targets::SCHEME.contains(&sets.len()))
        });
        match miscounted {
            Some(line) => Err(Refused::SetCount { line }),
            None => Ok(()),
        }
    }

    // A line that asks what it asked before keeps its loads whatever the bounds say of them today, unless its movement is loaded otherwise now.
    fn refuse_loads(&self, catalogue: &Catalogue) -> Result<(), Refused> {
        let held = self.opened.as_ref().map(Routine::entries).unwrap_or_default();
        let lines = self.edited.entries().iter().enumerate();

        for (line, entry) in lines.clone().filter(|(_, entry)| !entry.is_held_in(held)) {
            let is_past_bound = |kg: f64| kg.abs() > Load::MAX_KG;
            if let Some(set) = RoutineSave::first_set(entry, is_past_bound) {
                return Err(Refused::LoadBound(TargetPlace { line, set }));
            }
        }

        for (line, entry) in lines {
            let staged = self.movements.get(entry.movement());
            if entry.is_held_in(held) && !staged.is_some_and(StagedMovement::is_reloaded) {
                continue;
            }

            let stored = catalogue.find(entry.movement()).map(|movement| movement.loading());
            let loading = staged.map(StagedMovement::loading).or(stored);
            if loading.is_none_or(Loading::takes_assistance) {
                continue;
            }
            if let Some(set) = RoutineSave::first_set(entry, |kg| kg < 0.0) {
                return Err(Refused::LoadFloor(TargetPlace { line, set }));
            }
        }

        Ok(())
    }

    fn first_set(entry: &PlanEntry, breaks: impl Fn(f64) -> bool) -> Option<usize> {
        let mut sets = entry.targets().sets().unwrap_or_default().iter();
        sets.position(|set| set.load().is_some_and(|load| breaks(load.kg())))
    }

    // The fields that are not already as the editor left them. One that another changed since is not written over.
    fn changed_fields(
        &self,
        entered: &Routine,
        stored: Option<&Routine>,
    ) -> Result<Vec<RoutineField>, Refused> {
        let mut fields = RoutineField::all().to_vec();
        let (Some(opened), Some(stored)) = (&self.opened, stored) else {
            return Ok(fields);
        };

        fields.retain(|field| field.differs(entered, opened) && field.differs(entered, stored));
        if fields.iter().any(|field| field.differs(stored, opened)) {
            return Err(Refused::Stale(RecordRef::Routine(self.id().clone())));
        }

        Ok(fields)
    }

    fn routine_draft(&self, entered: &Routine, changed: &[RoutineField]) -> Draft {
        let id = RecordId::named(self.id().as_str());
        let written = |write: RecordWrite| {
            changed.iter().fold(write, |write, field| {
                write.with_value(field.name(), field.written(entered))
            })
        };

        if self.opened.is_none() {
            return Draft::new().with(written(RecordWrite::create(GymScope::ROUTINE, id)));
        }

        let guarded: Vec<&str> = changed.iter().map(|field| field.name()).collect();
        Draft::new()
            .guarding(GymScope::ROUTINE, &id, &guarded)
            .with(written(RecordWrite::update(GymScope::ROUTINE, id)))
    }

    // Whether the editor set other targets on a movement's line.
    fn sets_loads(&self, movement: &MovementId) -> bool {
        let opened = self.opened.as_ref().map(Routine::entries).unwrap_or_default();

        RoutineSave::targets(opened, movement)
            != RoutineSave::targets(self.edited.entries(), movement)
    }

    fn targets<'l>(lines: &'l [PlanEntry], movement: &MovementId) -> Option<&'l [SetTarget]> {
        lines.iter().find(|line| line.movement() == movement)?.targets().sets()
    }
}

#[cfg(test)]
mod tests {
    use product_gym::errors::ValueError;
    use product_gym::movement::{Aliases, Equipment, Movement, OwnMovement, Pattern};
    use product_gym::values::HeldLoad;
    use sync_core::declarations::registry::Registry;

    use super::*;
    use crate::cases::{Case, CaseFile};
    use crate::catalogue::FormerNames;
    use crate::seeds::SeedList;

    fn staged(change: &Json) -> StagedMovement {
        let current = change.get("current").unwrap();
        let movement = Case::movement(current);

        match change.get("base").filter(|base| **base != Json::Null) {
            Some(base) => StagedMovement::Edited(MovementEdit::new(
                Case::movement(base),
                movement.name().as_str(),
                movement.loading(),
            )),
            None => StagedMovement::New(
                NewMovement::new(
                    movement.id().clone(),
                    movement.name().as_str(),
                    movement.pattern(),
                    movement.loading(),
                    Some(movement.step()),
                )
                .unwrap(),
            ),
        }
    }

    #[test]
    fn routines_are_shown_and_changed_as_the_shared_cases_say() {
        let file = CaseFile::new(include_str!(
            "../../../../api-contract/gym/domain/routines-actions.json"
        ));
        let refused = |refused: Refused| Case::refusal("routine", &refused);

        let mut answered = 0;
        for case in file.cases() {
            let name = case.name();
            let asked = case.asked();
            let routines = case.routines("drawn");
            let id = |name: &str| RoutineId::new(Case::text(asked, name).unwrap()).unwrap();

            match case.verb() {
                "SaveRoutinePlan" => {
                    let opened = Case::routine(asked.get("base").unwrap());
                    let is_new = asked.get("isNew").unwrap().as_bool().unwrap();
                    let movements = asked.get("movements").unwrap().as_array().unwrap();
                    let save = RoutineSave::new(
                        (!is_new).then_some(opened),
                        Case::routine(asked.get("current").unwrap()),
                        movements.iter().map(staged).collect(),
                    );

                    let decided = save.draft(&case.held_routines(), &case.held_movements());
                    let case = case.with_unsaid_row(GymScope::FORMER_NAMES);
                    case.assert_decided(decided.map_err(refused));
                }
                "SaveRoutine" | "CreateRoutine" => {
                    let edited = Case::routine(asked.get("routine").unwrap());
                    let is_new = case.verb() == "CreateRoutine";
                    let opened = routines.find(edited.id()).filter(|_| !is_new).cloned();
                    let save = RoutineSave::new(opened, edited, vec![]);

                    let decided = save.draft(&case.held_routines(), &case.held_movements());
                    case.assert_decided(decided.map_err(refused));
                }
                "ReorderRoutines" => {
                    let order = asked.get("order").unwrap().as_array().unwrap().iter();
                    let order = order.map(|id| RoutineId::new(id.as_str().unwrap()).unwrap());
                    let order: Vec<RoutineId> = order.collect();
                    case.assert_decided(routines.reorder(&order).map_err(refused));
                }
                "DeleteRoutine" => case.assert_decided(Ok(routines.deletion(&id("id")))),
                "Routines" => {
                    let expected = case.result().unwrap().as_array().unwrap().iter();
                    let expected: Vec<Routine> = expected.map(Case::routine).collect();
                    assert_eq!(routines.all(), expected, "{name}");
                }
                // A routine's history and a workout's frozen plan come with the log and the workout.
                "RoutineMetadata" | "SessionPlan" => continue,
                other => panic!("{name}: nothing here answers {other}"),
            }
            answered += 1;
        }

        assert_eq!(answered, 38);
    }

    // The routines and movements of an account that has one own movement, on a machine.
    fn held(routine: &Routine) -> (HeldRoutines, HeldMovements) {
        let machine = Equipment::Machine;
        let own = OwnMovement::new(
            MovementId::new("bigpress").unwrap(),
            Name::new("Big press"),
            Pattern::Press,
            machine,
            machine.step(),
            Aliases::default(),
        );
        let former_names = FormerNames::new(None);
        let catalogue = Catalogue::new(&SeedList::seeds(), vec![own], vec![], &former_names);
        let routines = Routines::new(vec![routine.clone()]);

        (
            HeldRoutines::new(routines.clone(), routines),
            HeldMovements::new(catalogue.clone(), catalogue, former_names),
        )
    }

    fn line(movement: &str, set_count: usize, kg: f64) -> PlanEntry {
        let target = SetTarget::new(None, Some(HeldLoad::new(kg).unwrap()));
        let targets = Targets::new(Some(vec![target; set_count]), None);
        PlanEntry::new(MovementId::new(movement).unwrap(), targets)
    }

    fn routine(name: &str, lines: Vec<PlanEntry>) -> Routine {
        Routine::new(RoutineId::new("routine1").unwrap(), Name::new(name), lines)
    }

    fn own_press(movements: &HeldMovements) -> Movement {
        movements.stored().find(&MovementId::new("bigpress").unwrap()).unwrap().clone()
    }

    #[test]
    fn a_routine_is_held_to_its_rules_only_where_the_editor_changed_it() {
        let long_name = "Big day".repeat(10);
        let opened = routine(&long_name, vec![line("bigpress", 21, 50.0)]);
        let (routines, movements) = held(&opened);
        let refused = |edited: Routine| {
            let save = RoutineSave::new(Some(opened.clone()), edited, vec![]);
            save.draft(&routines, &movements).err()
        };

        let lines = opened.entries().to_vec();
        assert_eq!(refused(routine("Small day", lines.clone())), None);
        assert_eq!(
            refused(routine(&long_name, vec![line("bigpress", 1, 50.0)])),
            None
        );

        let name = ValueError::TextLength {
            text: "a name",
            unit: "characters",
            length: 80,
            range: 1..=60,
        };
        assert_eq!(
            refused(routine(&"Long day".repeat(10), lines)),
            Some(Refused::Name(name))
        );
        assert_eq!(
            refused(routine("Big day", vec![])),
            Some(Refused::LineCount)
        );
        assert_eq!(
            refused(routine(
                "Big day",
                vec![line("bigpress", 1, 50.0), line("bigpress", 22, 50.0)]
            )),
            Some(Refused::SetCount { line: 1 })
        );
    }

    #[test]
    fn a_line_left_alone_is_judged_by_what_its_movement_is_loaded_with_now() {
        let opened = routine("Big day", vec![line("bigpress", 1, -20.0)]);
        let (routines, movements) = held(&opened);
        let refused = |staged: StagedMovement| {
            let edited = opened.clone().with_name(Name::new("Small day"));
            let save = RoutineSave::new(Some(opened.clone()), edited, vec![staged]);
            save.draft(&routines, &movements).err()
        };
        let press = own_press(&movements);

        let still = MovementEdit::new(press.clone(), "Small press", press.loading());
        assert_eq!(refused(StagedMovement::Edited(still)), None);

        let bar = Loading::new(Equipment::Barbell, 1).unwrap();
        let on_a_bar = MovementEdit::new(press.clone(), "Big press", bar);
        let place = TargetPlace { line: 0, set: 0 };
        assert_eq!(
            refused(StagedMovement::Edited(on_a_bar)),
            Some(Refused::LoadFloor(place))
        );

        let id = press.id().clone();
        let taken = Refused::Taken(RecordRef::Movement(id.clone()));
        let again =
            NewMovement::new(id, "Big press", Pattern::Press, press.loading(), None).unwrap();
        assert_eq!(refused(StagedMovement::New(again)), Some(taken));
    }

    #[test]
    fn loads_set_on_an_own_movement_are_guarded_by_all_that_says_how_it_is_loaded() {
        let registry = include_str!("../../../../api-contract/gym/sync/gym.registry.json");
        let registry = Registry::load(&Json::parse(registry.as_bytes()).unwrap()).unwrap();
        let gym = GymScope::new().unwrap();
        let opened = routine("Big day", vec![line("bigpress", 1, 50.0)]);
        let edited = routine("Big day", vec![line("bigpress", 1, 60.0)]);
        let (routines, movements) = held(&opened);

        let press = own_press(&movements);
        let press = MovementEdit::new(press.clone(), "Big press", press.loading());
        let staged = vec![StagedMovement::Edited(press)];
        let save = RoutineSave::new(Some(opened), edited.clone(), staged);
        let draft = save.draft(&routines, &movements).unwrap().unwrap();

        let press = RecordId::named("bigpress");
        let id = RecordId::named("routine1");
        let entries = PlanLines::written(edited.entries());
        let expected = Draft::new()
            .with(RecordWrite::update("routine", id.clone()).with_value("entries", entries))
            .guarding("exercise", &press, &["equipment"])
            .guarding("exerciseName", &press, &["equipment", "loadCount"])
            .guarding("routine", &id, &["entries"]);
        assert_eq!(
            draft.gesture(&registry, gym.scope()),
            expected.gesture(&registry, gym.scope())
        );
    }
}
