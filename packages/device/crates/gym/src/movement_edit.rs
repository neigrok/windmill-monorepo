use device_kit::draft::{Draft, RecordWrite};
use product_gym::errors::{RecordRef, ValueError};
use product_gym::ids::MovementId;
use product_gym::movement::{
    Aliases, Equipment, LoadCount, Loading, Movement, OwnMovement, Pattern, Seeds, Step,
};
use product_gym::values::Name;
use sync_core::id::RecordId;
use sync_core::json::Json;
use sync_core::number::Number;
use sync_replica::views::view::ViewKind;
use sync_replica_sqlite::function::LentStore;

use crate::catalogue::{Catalogue, FormerNames};
use crate::errors::{ReadError, Refused};
use crate::records::{GymScope, Kilograms};

// A movement a person adds beside the seeds.
#[derive(Clone, Debug, PartialEq)]
pub struct NewMovement {
    movement: OwnMovement,
    loading: Loading,
}

impl NewMovement {
    // One made without a step takes its equipment's.
    pub fn new(
        id: MovementId,
        name: &str,
        pattern: Pattern,
        loading: Loading,
        step: Option<Step>,
    ) -> Result<NewMovement, ValueError> {
        let name = Name::typed(name)?;
        let equipment = loading.equipment();
        let step = step.unwrap_or(equipment.step());

        Ok(NewMovement {
            movement: OwnMovement::new(id, name, pattern, equipment, step, Aliases::default()),
            loading,
        })
    }

    pub fn id(&self) -> &MovementId {
        self.movement.id()
    }

    pub fn loading(&self) -> Loading {
        self.loading
    }

    // As the gym will show it.
    pub fn movement(&self) -> Movement {
        Movement::own(&self.movement, None).edited(None, None, self.loading.dumbbells())
    }

    // A pair of dumbbells is what a record without a count holds, so only a single one is said.
    pub fn drafted(&self, draft: Draft) -> Draft {
        let id = RecordId::named(self.id().as_str());
        let word = |word: &str| Json::String(word.into());
        let creation = RecordWrite::create(GymScope::OWN_MOVEMENT, id)
            .with_value("name", word(self.movement.name().as_str()))
            .with_value("pattern", word(self.movement.pattern().name()))
            .with_value("equipment", word(self.movement.equipment().name()))
            .with_value("stepKg", Kilograms::written(self.movement.step().kg()));

        let single = self.loading.dumbbells().filter(|count| *count == LoadCount::One);
        let override_write = RecordWrite::new(GymScope::MOVEMENT_OVERRIDE, self.id().as_str());
        draft.with(creation).with(MovementChange::with_count(override_write, single))
    }
}

// A movement as its form was opened, beside what the person made of it.
#[derive(Clone, Debug, PartialEq)]
pub struct MovementEdit {
    opened: Movement,
    name: Name,
    loading: Loading,
}

impl MovementEdit {
    pub fn new(opened: Movement, name: &str, loading: Loading) -> MovementEdit {
        MovementEdit {
            opened,
            name: Name::new(name),
            loading,
        }
    }

    pub fn id(&self) -> &MovementId {
        self.opened.id()
    }

    pub fn loading(&self) -> Loading {
        self.loading
    }

    pub fn is_reloaded(&self) -> bool {
        self.loading != self.opened.loading()
    }

    // What the edit still has to write over the movement as it stands. Loads set beside it mean what they say only while it is loaded as the form showed.
    pub fn change(&self, stored: &Movement, sets_loads: bool) -> Result<MovementChange, Refused> {
        let opened_name = self.opened.name();
        let name = match self.name == *opened_name {
            true => opened_name.clone(),
            false => Name::typed(self.name.as_str()).map_err(Refused::Name)?,
        };
        let is_renamed = name != *opened_name && name != *stored.name();
        let relies_on_loading = self.is_reloaded() || sets_loads;

        let is_named_since = stored.name() != opened_name;
        let is_reloaded_since =
            stored.loading() != self.opened.loading() && stored.loading() != self.loading;
        if (is_renamed && is_named_since) || (relies_on_loading && is_reloaded_since) {
            let movement = RecordRef::Movement(self.id().clone());
            return Err(Refused::Stale(movement));
        }

        let equipment = Some(self.loading.equipment())
            .filter(|equipment| self.is_reloaded() && *equipment != stored.equipment());
        let load_count = self
            .loading
            .dumbbells()
            .filter(|count| self.is_reloaded() && Some(*count) != stored.dumbbells());

        Ok(MovementChange {
            stored: stored.clone().with_former_names(self.opened.aliases()),
            name: is_renamed.then_some(name),
            equipment,
            load_count,
            relies_on_loading,
        })
    }
}

// What an edit writes: the name on an own movement, all else in what the account says over it.
#[derive(Clone, Debug, PartialEq)]
pub struct MovementChange {
    stored: Movement,
    name: Option<Name>,
    equipment: Option<Equipment>,
    load_count: Option<LoadCount>,
    relies_on_loading: bool,
}

impl MovementChange {
    pub fn is_empty(&self) -> bool {
        self.name.is_none() && self.equipment.is_none() && self.load_count.is_none()
    }

    // The movement as the edit leaves it.
    pub fn movement(&self) -> Movement {
        self.stored.clone().edited(self.name.as_ref(), self.equipment, self.load_count)
    }

    // Guarded by every field it writes, and by the loading where it relies on it.
    pub fn drafted(&self, draft: Draft) -> Draft {
        let id = RecordId::named(self.stored.id().as_str());
        let name = self.name.as_ref().map(|name| Json::String(name.as_str().into()));
        let over = GymScope::MOVEMENT_OVERRIDE;
        let mut override_write = RecordWrite::new(over, self.stored.id().as_str());
        let mut draft = draft;

        if self.relies_on_loading {
            draft = draft.guarding(over, &id, &["equipment", "loadCount"]);
        }
        if let Some(name) = name {
            let named = match self.stored.is_own() {
                true => GymScope::OWN_MOVEMENT,
                false => over,
            };
            draft = draft.guarding(named, &id, &["name"]);

            if self.stored.is_own() {
                let write = RecordWrite::update(named, id.clone());
                draft = draft.with(write.with_value("name", name));
            } else {
                override_write = override_write.with_value("name", name);
            }
        }
        if let Some(equipment) = self.equipment {
            let equipment = Json::String(equipment.name().into());
            override_write = override_write.with_value("equipment", equipment);
        }

        draft.with(MovementChange::with_count(override_write, self.load_count))
    }

    // The names it went by, a rename's among them.
    pub fn renamed_in(&self, former_names: FormerNames) -> FormerNames {
        match self.name {
            Some(_) => former_names.with_renamed(&self.movement()),
            None => former_names,
        }
    }

    fn with_count(write: RecordWrite, load_count: Option<LoadCount>) -> RecordWrite {
        match load_count {
            Some(count) => {
                let count = Number::count(u64::from(count.count()));
                write.with_value("loadCount", Json::Number(count))
            }
            None => write,
        }
    }
}

// The movements as the phone holds them in the write's own turn: as they are drawn, and as they stand without what may still be undone.
#[derive(Debug)]
pub struct HeldMovements {
    drawn: Catalogue,
    stored: Catalogue,
    former_names: FormerNames,
}

impl HeldMovements {
    pub fn new(drawn: Catalogue, stored: Catalogue, former_names: FormerNames) -> HeldMovements {
        HeldMovements {
            drawn,
            stored,
            former_names,
        }
    }

    pub fn read(store: &mut LentStore<'_, '_>, seeds: &Seeds) -> Result<HeldMovements, ReadError> {
        Ok(HeldMovements {
            drawn: Catalogue::read(store, seeds, ViewKind::Drawn)?,
            stored: Catalogue::read(store, seeds, ViewKind::Stored)?,
            former_names: FormerNames::read(store)?,
        })
    }

    pub fn stored(&self) -> &Catalogue {
        &self.stored
    }

    pub fn former_names(&self) -> &FormerNames {
        &self.former_names
    }

    pub fn change(&self, edit: &MovementEdit, sets_loads: bool) -> Result<MovementChange, Refused> {
        let is_drawn = self.drawn.find(edit.id()).is_some();
        let Some(stored) = self.stored.find(edit.id()).filter(|_| is_drawn) else {
            return Err(Refused::Gone(RecordRef::Movement(edit.id().clone())));
        };

        edit.change(stored, sets_loads)
    }

    // What an edit writes, or none where it changes nothing.
    pub fn draft(&self, edit: &MovementEdit) -> Result<Option<Draft>, Refused> {
        let change = self.change(edit, false)?;
        if change.is_empty() {
            return Ok(None);
        }

        let former_names = change.renamed_in(self.former_names.clone());
        let draft = former_names.drafted(change.drafted(Draft::new()), &self.former_names);
        Ok(Some(draft))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cases::{Case, CaseFile};
    use crate::errors::Unreadable;

    fn refused(refused: Refused) -> Json {
        Case::refusal("exercise", &refused)
    }

    // The contract's words for a value that no form lets through.
    fn invalid(error: ValueError) -> Json {
        if error != ValueError::Step {
            return refused(Refused::Name(error));
        }

        let broken = r#"{"invalid":{"rule":"exercise.stepKg","path":"stepKg","reason":"above","max":99.99}}"#;
        Json::parse(broken.as_bytes()).unwrap()
    }

    fn new_movement(asked: &Json) -> Result<NewMovement, ValueError> {
        let form = asked.get("exercise").unwrap();
        let fields = form.get("fields").unwrap();
        let count = Case::load_count(asked);
        let loading = Loading::new(Case::equipment(fields).unwrap(), count)?;
        let step = Step::new(fields.get("stepKg").unwrap().as_number().unwrap().get())?;

        NewMovement::new(
            MovementId::new(Case::text(form, "id").unwrap()).unwrap(),
            Case::text(fields, "name").unwrap(),
            Case::pattern(fields).unwrap(),
            loading,
            Some(step),
        )
    }

    fn shown(movement: &Movement) -> [String; 6] {
        let aliases = movement.aliases().names().iter().map(Name::as_str);
        [
            movement.id().as_str().to_owned(),
            movement.name().as_str().to_owned(),
            movement.pattern().name().to_owned(),
            movement.equipment().name().to_owned(),
            movement.step().kg().to_string(),
            aliases.collect::<Vec<&str>>().join(", "),
        ]
    }

    fn expected(form: &Json) -> [String; 6] {
        let fields = form.get("fields").unwrap();
        let text = |json: &Json, name: &str| Case::text(json, name).unwrap().to_owned();
        let aliases = form.get("aliases").unwrap().as_array().unwrap().iter();
        [
            text(form, "id"),
            text(fields, "name"),
            text(fields, "pattern"),
            text(fields, "equipment"),
            fields.get("stepKg").unwrap().as_number().unwrap().get().to_string(),
            aliases.map(|name| name.as_str().unwrap()).collect::<Vec<&str>>().join(", "),
        ]
    }

    fn all_expected(case: &Case<'_>) -> Vec<[String; 6]> {
        case.result().unwrap().as_array().unwrap().iter().map(expected).collect()
    }

    #[test]
    fn movements_are_shown_and_changed_as_the_shared_cases_say() {
        let file = CaseFile::new(include_str!(
            "../../../../api-contract/gym/domain/catalogue-actions.json"
        ));

        let mut answered = 0;
        for case in file.cases() {
            let name = case.name();
            let asked = case.asked();
            match case.verb() {
                "CreateExercise" => {
                    let fields = asked.get("exercise").unwrap().get("fields").unwrap();
                    // A pattern or an equipment of another name is no value here.
                    if Case::pattern(fields).is_none() || Case::equipment(fields).is_none() {
                        continue;
                    }
                    match new_movement(asked) {
                        Err(ValueError::Range { .. }) => {
                            assert_eq!(case.invalid_path(), Some("loadCount"), "{name}")
                        }
                        created => {
                            let draft = created.map(|movement| movement.drafted(Draft::new()));
                            case.assert_decided(draft.map(Some).map_err(invalid));
                        }
                    }
                }
                "EditExercise" => {
                    let opened = Case::movement(asked.get("base").unwrap());
                    let Ok(loading) = Case::loading(asked) else {
                        assert_eq!(case.invalid_path(), Some("loadCount"), "{name}");
                        answered += 1;
                        continue;
                    };
                    let edit =
                        MovementEdit::new(opened, Case::text(asked, "name").unwrap(), loading);
                    let held = case.held_movements();
                    case.assert_decided(held.draft(&edit).map_err(refused));
                }
                "Catalogue" => {
                    let catalogue = case.catalogue("drawn");
                    let unreadable =
                        case.unreadable().map(|(record, field)| format!("{record}.{field}"));
                    let met = catalogue.as_ref().err().map(Unreadable::to_string);
                    assert_eq!(met, unreadable, "{name}");

                    if let Ok(catalogue) = catalogue {
                        let found = match Case::text(asked, "id") {
                            Some(id) => {
                                catalogue.find(&MovementId::new(id).unwrap()).into_iter().collect()
                            }
                            None => catalogue.search(Case::text(asked, "query").unwrap_or("")),
                        };
                        let found: Vec<[String; 6]> = found.into_iter().map(shown).collect();
                        assert_eq!(found, all_expected(&case), "{name}");
                    }
                }
                "SeedExercises" => {
                    let catalogue = case.catalogue("drawn").unwrap();
                    let mut seeds: Vec<[String; 6]> =
                        catalogue.movements().iter().map(shown).collect();
                    let mut listed = all_expected(&case);
                    seeds.sort();
                    listed.sort();
                    assert_eq!(seeds, listed);
                }
                "RenamedAliases" => {
                    let words = |names: &Json| {
                        let names = names.as_array().unwrap().iter();
                        names.map(|name| Name::new(name.as_str().unwrap())).collect()
                    };
                    let before = Name::new(Case::text(asked, "previous").unwrap());
                    let after = Name::new(Case::text(asked, "next").unwrap());
                    let aliases = Aliases::new(words(asked.get("aliases").unwrap()));
                    let expected = Aliases::new(words(case.result().unwrap()));
                    assert_eq!(aliases.renamed(&before, &after), expected, "{name}");
                }
                "DefaultStepKg" => {
                    for equipment in Equipment::all() {
                        let step = case.result().unwrap().get(equipment.name()).unwrap();
                        assert_eq!(equipment.step().kg(), step.as_number().unwrap().get());
                    }
                }
                // No screen renames a movement but by its form, and none names a loading by one word.
                "RenameExercise" | "LoadingChoice" => continue,
                other => panic!("{name}: nothing here answers {other}"),
            }
            answered += 1;
        }

        assert_eq!(answered, 48);
    }

    #[test]
    fn a_movement_loaded_otherwise_keeps_its_name_and_every_name_it_went_by() {
        let long_name = "Big press ".repeat(7);
        let own = |aliases: &[&str]| {
            OwnMovement::new(
                MovementId::new("bigpress").unwrap(),
                Name::new(&long_name),
                Pattern::Press,
                Equipment::Barbell,
                Equipment::Barbell.step(),
                Aliases::new(aliases.iter().map(|name| Name::new(name)).collect()),
            )
        };
        let opened = Movement::own(&own(&["Old press"]), None);
        let stored = Movement::own(&own(&["Small press"]), None);

        let single = Loading::new(Equipment::Dumbbell, 1).unwrap();
        let change = MovementEdit::new(opened, &long_name, single).change(&stored, false).unwrap();
        let movement = change.movement();
        assert_eq!(movement.name().as_str(), long_name);
        assert_eq!(movement.loading(), single);
        assert_eq!(
            movement.aliases().names(),
            [Name::new("Old press"), Name::new("Small press")]
        );
    }
}
