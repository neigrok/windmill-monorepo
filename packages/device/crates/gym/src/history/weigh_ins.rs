use device_kit::day::LocalDay;
use device_kit::draft::{Draft, RecordWrite};
use product_gym::body::{BodyWeight, WeighIn};
use product_gym::time::EpochMillis;
use sync_core::id::RecordId;
use sync_replica::views::view::ViewKind;
use sync_replica_sqlite::function::LentStore;

use crate::errors::{ReadError, Refused, Unreadable};
use crate::records::{GymScope, GymView, Instant, Kilograms, StoredRecord};

// Every weigh-in that one view shows, one to a day.
#[derive(Clone, Debug, PartialEq)]
pub struct WeighIns(Vec<WeighIn>);

impl WeighIns {
    pub fn new(weigh_ins: Vec<WeighIn>) -> WeighIns {
        WeighIns(weigh_ins)
    }

    // One whose key is no day of the calendar stands on none of them.
    pub fn shown(view: &GymView) -> Result<WeighIns, Unreadable> {
        let kept = view.records(GymScope::WEIGH_IN, StoredRecord::weigh_in)?;

        Ok(WeighIns(kept.into_iter().flatten().collect()))
    }

    pub fn read(store: &mut LentStore<'_, '_>) -> Result<WeighIns, ReadError> {
        let gym = GymScope::new()?;
        let kept = gym.read_all(
            store,
            ViewKind::Drawn,
            GymScope::WEIGH_IN,
            StoredRecord::weigh_in,
        )?;

        Ok(WeighIns(kept.into_iter().flatten().collect()))
    }

    pub fn into_all(self) -> Vec<WeighIn> {
        self.0
    }

    // None where that day has none, so deleting it again changes nothing.
    pub fn deletion(&self, day: LocalDay) -> Option<Draft> {
        let text = day.text();
        self.0.iter().find(|weigh_in| weigh_in.day().text() == text)?;

        let deletion = RecordWrite::put(GymScope::WEIGH_IN, RecordId::named(&text), false);
        Some(Draft::new().with(deletion))
    }
}

// What a person weighed on a day, as they typed it. The newest of a day takes the place of the one before it, whole.
#[derive(Clone, Debug, PartialEq)]
pub struct WeighInSave {
    day: LocalDay,
    weight: BodyWeight,
}

impl WeighInSave {
    pub fn new(day: LocalDay, kg: f64, today: LocalDay) -> Result<WeighInSave, Refused> {
        if day > today {
            return Err(Refused::WeighInAhead);
        }

        let weight = BodyWeight::new(kg).map_err(|_| Refused::BodyWeight)?;
        Ok(WeighInSave { day, weight })
    }

    // A deletion of the day that has not landed is taken back with it.
    pub fn draft(&self, now: EpochMillis) -> Draft {
        let id = RecordId::named(&self.day.text());
        let write = RecordWrite::put(GymScope::WEIGH_IN, id.clone(), true)
            .with_value("kg", Kilograms::written(self.weight.kg()))
            .with_value("recordedAt", Instant::written(now));

        Draft::new().with(write).retiring(GymScope::WEIGH_IN, &id)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use sync_core::json::Json;

    use super::*;
    use crate::cases::{Case, CaseFile};

    #[test]
    fn a_weigh_in_is_kept_and_deleted_as_the_shared_cases_say() {
        let file = CaseFile::new(include_str!(
            "../../../../../api-contract/gym/domain/bodyweight-actions.json"
        ));

        let mut answered: BTreeMap<&str, usize> = BTreeMap::new();
        for case in file.cases() {
            let asked = case.asked();
            let day = LocalDay::new(Case::text(asked, "day").unwrap()).unwrap();

            match case.verb() {
                "SaveWeighIn" => match asked.get("kg").unwrap().as_number() {
                    Some(kg) => {
                        let save =
                            WeighInSave::new(day, kg.get(), case.history(case.now()).today());
                        let decided = save.map(|save| Some(save.draft(case.now())));
                        case.assert_decided(decided.map_err(|refused| {
                            assert_eq!(refused, Refused::WeighInAhead);
                            let ahead = r#"{"invalid":{"rule":"weighin.day","path":"id","reason":"custom","custom":"future"}}"#;
                            Json::parse(ahead.as_bytes()).unwrap()
                        }));
                    }
                    // A field that holds no number has nothing to hand over.
                    None => assert_eq!(case.invalid_path(), Some("kg"), "{}", case.name()),
                },
                "DeleteWeighIn" => {
                    let deletion = case.weigh_ins().deletion(day);
                    case.assert_decided(Ok(deletion));
                }
                other => panic!("{}: nothing here answers {other}", case.name()),
            }
            *answered.entry(case.verb()).or_default() += 1;
        }

        let expected = [("DeleteWeighIn", 3), ("SaveWeighIn", 7)];
        assert_eq!(answered, BTreeMap::from(expected));
    }

    #[test]
    fn a_weight_is_one_a_person_can_have() {
        let day = LocalDay::new("2027-01-15").unwrap();
        let taken = |kg: f64| WeighInSave::new(day, kg, day).map(|save| save.weight.kg());

        assert_eq!(taken(20.0), Ok(20.0));
        assert_eq!(taken(400.0), Ok(400.0));
        assert_eq!(taken(19.99), Err(Refused::BodyWeight));
        assert_eq!(taken(400.01), Err(Refused::BodyWeight));
    }
}
