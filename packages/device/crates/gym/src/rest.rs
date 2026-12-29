use device_kit::draft::{Draft, RecordWrite};
use product_gym::values::RestSeconds;
use sync_core::json::Json;
use sync_core::number::Number;
use sync_replica::views::view::ViewKind;
use sync_replica_sqlite::function::LentStore;

use crate::errors::{ReadError, Unreadable};
use crate::records::{GymScope, GymView, StoredRecord};

// How a person rests between sets: how long, where a movement has no rest of its own, and whether a sound says it is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RestPreference {
    rest: Option<RestSeconds>,
    has_sound: bool,
}

impl RestPreference {
    pub fn new(rest: Option<RestSeconds>, has_sound: bool) -> RestPreference {
        RestPreference { rest, has_sound }
    }

    // As a reading that holds more than it showed it.
    pub fn shown(view: &GymView) -> Result<RestPreference, Unreadable> {
        let kept = view.records(GymScope::PREFERENCES, StoredRecord::rest)?;

        Ok(kept.first().copied().unwrap_or_default())
    }

    pub fn read(store: &mut LentStore<'_, '_>) -> Result<RestPreference, ReadError> {
        let gym = GymScope::new()?;
        let kept = gym.read_all(
            store,
            ViewKind::Drawn,
            GymScope::PREFERENCES,
            StoredRecord::rest,
        )?;

        Ok(kept.first().copied().unwrap_or_default())
    }

    pub fn rest(&self) -> Option<RestSeconds> {
        self.rest
    }

    pub fn has_sound(&self) -> bool {
        self.has_sound
    }

    // What of it differs from the one that stands, or none where nothing does.
    pub fn draft(&self, held: &RestPreference) -> Option<Draft> {
        let mut write = RecordWrite::new(GymScope::PREFERENCES, GymScope::PREFERENCES);
        if self.rest != held.rest {
            let seconds = |rest: RestSeconds| Json::Number(Number::count(u64::from(rest.count())));
            write = write.with_value("restSeconds", self.rest.map_or(Json::Null, seconds));
        }
        if self.has_sound != held.has_sound {
            write = write.with_value("restSound", Json::Bool(self.has_sound));
        }

        (!write.is_empty()).then(|| Draft::new().with(write))
    }
}

impl Default for RestPreference {
    fn default() -> Self {
        RestPreference::new(None, true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cases::CaseFile;

    #[test]
    fn a_rest_is_kept_as_the_shared_cases_say() {
        let file = CaseFile::new(include_str!(
            "../../../../api-contract/gym/domain/rest-settings-actions.json"
        ));

        let mut answered = 0;
        for case in file.cases() {
            answered += 1;
            let asked = case.asked();
            let held = case.rest();

            // What is asked over what stands, for the one that names both is what a person leaves.
            let rest = match asked.get("restSeconds") {
                Some(Json::Null) => Ok(None),
                Some(rest) => {
                    let seconds = rest.as_number().unwrap().safe_integer();
                    seconds.and_then(|seconds| RestSeconds::new(seconds).ok()).map(Some).ok_or(())
                }
                None => Ok(held.rest()),
            };
            let Ok(rest) = rest else {
                assert_eq!(case.invalid_path(), Some("restSeconds"), "{}", case.name());
                continue;
            };
            let sound = asked.get("restSound").and_then(Json::as_bool);
            let left = RestPreference::new(rest, sound.unwrap_or(held.has_sound()));

            case.assert_decided(Ok(left.draft(&held)));
        }

        assert_eq!(answered, 11);
    }
}
