use std::collections::{BTreeMap, BTreeSet};

use sync_core::id::RecordId;

use crate::errors::{Malformed, MalformedReason, Unidentified};
use crate::gestures::gesture::{ChangeKind, Gesture, SaidChange, SaidId};
use crate::model::references::RecordName;

// The record each change of a gesture names, in the order of its changes, and how many of its host's random bytes the ids minted for them read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChosenNames {
    names: Vec<RecordName>,
    drawn: usize,
}

impl ChosenNames {
    pub fn names(&self) -> &[RecordName] {
        &self.names
    }

    pub fn drawn(&self) -> usize {
        self.drawn
    }

    pub fn into_names(self) -> Vec<RecordName> {
        self.names
    }
}

// The ids of a scope's records that a gesture's creates may not take, as far as its commit read them: under each type's name, the ids of its records that are drawn, dead ones too, and its spent ids.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TakenIds {
    by_type: BTreeMap<Box<str>, BTreeSet<Box<str>>>,
}

impl TakenIds {
    pub fn new() -> Self {
        Self::default()
    }

    // The same with the id of one more record. An id that is no string is none a type derives or mints, so it takes none from them.
    pub fn with(mut self, name: &RecordName) -> Self {
        if let Some(id) = name.id().text() {
            self.by_type.entry(name.type_name().into()).or_default().insert(id);
        }

        self
    }

    // The record each change of a gesture names, in the order of its changes: under the id it gives, or for a create that gives none under the first id its label derives that is not taken, or under one minted from the random bytes, minted again while it is taken. An id a create of the gesture takes, given or chosen, is taken for every create after it, of whatever type.
    pub fn names(
        &self,
        gesture: &Gesture<SaidChange>,
        draws: &[u8],
    ) -> Result<ChosenNames, Unidentified> {
        // Each type that is to choose an id has its set from the start, so that it grows with the ids taken before its first create.
        let mut taken = self.by_type.clone();
        for change in gesture.changes() {
            match change.id() {
                SaidId::Given(_) => {}
                SaidId::Derived(_) | SaidId::Minted(_) => {
                    taken.entry(change.type_decl().name().into()).or_default();
                }
            }
        }

        let mut bytes = draws.iter();
        let mut names = Vec::new();
        for (place, change) in gesture.changes().iter().enumerate() {
            let type_name = change.type_decl().name();
            let id = match change.id() {
                SaidId::Given(id) => id.clone(),
                SaidId::Derived(stem) => {
                    let taken_of_type = taken.entry(type_name.into()).or_default();
                    let derived = stem.first_free(taken_of_type);
                    let no_id = Malformed::at(MalformedReason::Id, place);
                    RecordId::named(&derived.map_err(|_| Unidentified::Malformed(no_id))?)
                }
                SaidId::Minted(recipe) => {
                    let taken_of_type = taken.entry(type_name.into()).or_default();
                    loop {
                        // Bytes that ran out are asked for again: those given, and what this create and each after it that mints asks of its recipe.
                        let Some(minted) = recipe.mint(&mut bytes) else {
                            let to_mint = gesture.changes()[place..].iter();
                            let asked = to_mint.filter_map(|change| match change.id() {
                                SaidId::Minted(recipe) => Some(recipe.draws()),
                                SaidId::Given(_) | SaidId::Derived(_) => None,
                            });
                            let draws = asked.fold(draws.len(), usize::saturating_add);
                            return Err(Unidentified::ShortOfDraws(draws));
                        };
                        if !taken_of_type.contains(minted.as_str()) {
                            break RecordId::named(&minted);
                        }
                    }
                }
            };

            if let (ChangeKind::Create, Some(id)) = (change.kind(), id.text()) {
                for taken_of_type in taken.values_mut() {
                    taken_of_type.insert(id.clone());
                }
            }
            names.push(RecordName::new(type_name, id));
        }

        let drawn = draws.len() - bytes.len();
        Ok(ChosenNames { names, drawn })
    }
}

#[cfg(test)]
mod tests {
    use sync_core::declarations::registry::Registry;
    use sync_core::id::RecordId;
    use sync_core::json::Json;

    use super::TakenIds;
    use crate::errors::{Malformed, MalformedReason, Unidentified};
    use crate::gestures::gesture::Gesture;
    use crate::model::references::RecordName;

    // The corpus holds an id that a view or a spent id takes. What it does not: an id a create of the gesture gave is taken for a create of another type after it, while one that an update names is not, and the bytes that run out are asked for with what every id still to mint asks of its recipe.
    #[test]
    fn an_id_an_earlier_create_gave_is_minted_again_and_bytes_that_run_out_are_asked_for_in_all() {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let scope = Json::String("self/probe".into());
        let changes = concat!(
            r#"[{"op":"create","t":"card","id":"aaaaaaaaaaaaaaaa"},"#,
            r#"{"op":"create","t":"run"},{"op":"create","t":"board"}]"#,
        );
        let changes = Json::parse(changes.as_bytes()).unwrap();
        let opts = Json::parse(b"{}").unwrap();
        let gesture =
            Gesture::decode(&registry, Some(&scope), Some(&changes), Some(&opts)).unwrap();

        // A run's id is 16 of 62 symbols, of which the 37th is `a`, and a board's is `b_` and 8 of 16.
        let first_run = [36; 16];
        let second_run = [37; 16];
        let board = [3, 15, 10, 9, 12, 1, 14, 0];
        let enough = [&first_run[..], &second_run[..], &board[..]].concat();
        let short = [&first_run[..], &second_run[..4]].concat();

        let updated =
            r#"[{"op":"update","t":"card","id":"aaaaaaaaaaaaaaaa"},{"op":"create","t":"run"}]"#;
        let updated = Json::parse(updated.as_bytes()).unwrap();
        let updating =
            Gesture::decode(&registry, Some(&scope), Some(&updated), Some(&opts)).unwrap();

        let named = TakenIds::new().names(&gesture, &enough).unwrap().into_names();
        let ran_out = TakenIds::new().names(&gesture, &short);
        let beside_an_update = TakenIds::new().names(&updating, &first_run).unwrap().into_names();

        let name = |type_name: &str, id: &str| RecordName::new(type_name, RecordId::named(id));
        assert_eq!(
            named,
            [
                name("card", "aaaaaaaaaaaaaaaa"),
                name("run", "bbbbbbbbbbbbbbbb"),
                name("board", "b_3fa9c1e0"),
            ]
        );
        // The 20 it was given, 66 for the run, of whose symbols 8 bytes in 256 choose none, and 8 for the board, of whose symbols every byte chooses one.
        assert_eq!(ran_out, Err(Unidentified::ShortOfDraws(94)));
        assert_eq!(
            beside_an_update,
            [
                name("card", "aaaaaaaaaaaaaaaa"),
                name("run", "aaaaaaaaaaaaaaaa"),
            ]
        );
    }

    // The probe's ids are of any length, so every label derives one. Here a tag's id is of three characters at most: nine tags of one label are numbered to 9 beside its first character, and a tenth has no room for its number, which is the fault of its change.
    #[test]
    fn a_label_of_which_no_free_id_fits_its_type_is_the_fault_of_its_change() {
        let probe = include_str!("../../../../../api-contract/sync/probe.registry.json");
        let any_length = r#""idPattern": "^[a-z0-9_-]{1,64}$""#;
        let three_at_most =
            r#""idDomain": { "type": "string", "unit": "chars", "min": 1, "max": 3 }"#;
        let bounded = probe.replacen(any_length, three_at_most, 1);
        let bounded = bounded.replacen(r#""length": 12 }"#, r#""length": 3 }"#, 1);
        let registry = Registry::load(&Json::parse(bounded.as_bytes()).unwrap()).unwrap();

        let scope = Json::String("tree/b_00000001".into());
        let opts = Json::parse(b"{}").unwrap();
        let oaks = |tags: usize| {
            let creates = vec![r#"{"op":"create","t":"tag","label":"Oak"}"#; tags].join(",");
            let changes = Json::parse(format!("[{creates}]").as_bytes()).unwrap();
            Gesture::decode(&registry, Some(&scope), Some(&changes), Some(&opts)).unwrap()
        };

        let nine_named = TakenIds::new().names(&oaks(9), &[]).unwrap();
        let named = TakenIds::new().names(&oaks(10), &[]);

        let ids: Vec<Box<str>> =
            nine_named.names().iter().filter_map(|name| name.id().text()).collect();
        let ids: Vec<&str> = ids.iter().map(|id| &**id).collect();
        assert_eq!(
            ids,
            [
                "oak", "o-2", "o-3", "o-4", "o-5", "o-6", "o-7", "o-8", "o-9"
            ]
        );
        let no_id = Malformed::at(MalformedReason::Id, 9);
        assert_eq!(named, Err(Unidentified::Malformed(no_id)));
    }
}
