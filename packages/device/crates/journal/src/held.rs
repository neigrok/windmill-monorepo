use std::collections::BTreeSet;

use device_kit::draft::{Draft, RecordWrite};
use product_journal::day::Day;
use product_journal::errors::{Field, Violation};
use product_journal::first_run::{FirstRun, Invitation};
use product_journal::page::Page;
use sync_core::id::GestureId;
use sync_core::json::Json;
use sync_replica::model::replica_meta::Binding;
use sync_replica::queries::arguments::{ScopeNames, ScopePart};
use sync_replica::queries::binding::BindingQuery;
use sync_replica::queries::records::RecordsQuery;
use sync_replica::queries::unsent_writes::UnsentWritesQuery;
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::LentStore;

use crate::drawn::{DrawnRecord, JournalScope};
use crate::edit::PageEdit;

// Who joins two edits of one page. Signed out there is no server, so the phone does, and it holds the saves of the day that wait for a sign-in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Keeper {
    Account,
    Phone { waiting_saves: Vec<GestureId> },
}

impl Keeper {
    pub fn is_phone(binding: Option<&Binding>) -> bool {
        binding.is_some_and(|binding| *binding == Binding::new(binding.handle().clone(), None))
    }
}

// A day as the phone holds it in the write's own turn.
#[derive(Debug)]
pub struct HeldDay {
    page: Page,
    first_run: FirstRun,
    keeper: Keeper,
}

impl HeldDay {
    pub fn new(page: Page, first_run: FirstRun, keeper: Keeper) -> HeldDay {
        HeldDay {
            page,
            first_run,
            keeper,
        }
    }

    pub fn read(
        store: &mut LentStore<'_, '_>,
        day: Day,
    ) -> Result<Result<HeldDay, Violation>, TurnError> {
        let journal = JournalScope::new()?;
        let page_name = journal.page(day);
        let first_run_name = journal.first_run();
        let named = BTreeSet::from([page_name.clone(), first_run_name.clone()]);
        let records = store.read(&RecordsQuery::new(ScopePart::Named(ScopeNames::new(
            journal.scope().clone(),
            named,
        ))))?;

        let binding = store.read(&BindingQuery)?;
        let written = ScopeNames::new(journal.scope().clone(), BTreeSet::from([page_name.clone()]));
        let unsent = store.read(&UnsentWritesQuery::new(written))?;
        let keeper = if Keeper::is_phone(binding.as_ref()) {
            Keeper::Phone {
                waiting_saves: unsent.gestures().to_vec(),
            }
        } else {
            Keeper::Account
        };

        let page = records.drawn(&page_name).map_or(Ok(Page::empty(day)), |record| {
            DrawnRecord::new(record).page(day)
        });
        let first_run = records.drawn(&first_run_name).map_or(Ok(FirstRun::default()), |record| {
            DrawnRecord::new(record).first_run()
        });

        Ok(page.and_then(|page| Ok(HeldDay::new(page, first_run?, keeper))))
    }

    // What an edit writes, or none where it changes nothing. With an account, its words go with the text they were typed over. On the phone alone, the day is written whole in the place of its earlier saves, so one write a day waits for a sign-in.
    pub fn draft(&self, edit: &PageEdit) -> Result<Option<Draft>, Violation> {
        let write = edit.record_write();
        if write.is_empty() {
            return Ok(None);
        }

        let Keeper::Phone { waiting_saves } = &self.keeper else {
            let first_run = HeldDay::first_run_write(edit.first_run());
            return Ok(Some(Draft::new().with(write).with(first_run)));
        };

        let joined = edit.joined_to(&self.page)?;
        if joined == self.page {
            return Ok(None);
        }

        let first_run = HeldDay::first_run_write(self.first_run.joined(edit.first_run()));
        let draft = Draft::new()
            .with(PageEdit::whole(joined).record_write())
            .with(first_run)
            .superseding(waiting_saves);
        Ok(Some(draft))
    }

    // The empty page over the one that is drawn. A day without writing is deleted already.
    pub fn deletion(&self) -> Result<Option<Draft>, Violation> {
        if !self.page.document().has_writing() {
            return Ok(None);
        }

        let emptied = Page::empty(self.page.day());
        self.draft(&PageEdit::new(emptied, self.page.clone()))
    }

    fn first_run_write(first_run: FirstRun) -> RecordWrite {
        let invitations = [
            (Field::Placeholder, first_run.placeholder()),
            (Field::PrivacyLine, first_run.privacy_line()),
            (Field::FirstPage, first_run.first_page()),
            (Field::Scales, first_run.scales()),
        ];
        let write = RecordWrite::new(JournalScope::FIRST_RUN, JournalScope::FIRST_RUN);

        invitations.into_iter().fold(write, |write, (field, invitation)| match invitation {
            Invitation::Pending => write,
            Invitation::Retired => {
                write.with_value(field.name(), Json::String(invitation.name().into()))
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use product_journal::errors::Breach;
    use product_journal::page::WrittenPage;
    use sync_core::declarations::registry::Registry;
    use sync_core::json::ObjectBuilder;
    use sync_core::record::Record;
    use sync_replica::gestures::gesture::Gesture;

    use super::*;

    fn text(json: &Json, name: &str) -> Option<String> {
        json.get(name).and_then(Json::as_str).map(str::to_owned)
    }

    fn number(json: &Json, name: &str) -> Option<i64> {
        json.get(name).and_then(Json::as_number).and_then(|number| number.safe_integer())
    }

    fn document(day: Day, json: &Json) -> Result<Page, Violation> {
        let written = WrittenPage {
            body: text(json, "body"),
            mood: number(json, "mood"),
            energy: number(json, "energy"),
            source: text(json, "source"),
        };
        Page::new(day, written)
    }

    fn drawn(registry: &Registry, input: &Json, type_name: &str, id: &str) -> Option<Record> {
        let records = input.get("records").and_then(|records| records.get("drawn")).unwrap();
        let row = records.as_array().unwrap().iter().find(|row| {
            text(row, "t").as_deref() == Some(type_name) && text(row, "id").as_deref() == Some(id)
        })?;

        let mut record = ObjectBuilder::new();
        for part in ["f", "x"] {
            if let Some(values) = row.get(part) {
                record = record.json(part, values.clone());
            }
        }
        let declared = registry.type_decl(type_name).unwrap();
        Some(Record::decode(declared, &record.object()).unwrap())
    }

    fn held(registry: &Registry, input: &Json, day: Day) -> HeldDay {
        let page = drawn(registry, input, "page", &day.text());
        let page = page.map_or(Page::empty(day), |page| {
            DrawnRecord::new(&page).page(day).unwrap()
        });
        let first_run = drawn(registry, input, "journalState", "journalState");
        let first_run = first_run.map_or(FirstRun::default(), |first_run| {
            DrawnRecord::new(&first_run).first_run().unwrap()
        });

        if input.get("anonymous").is_none() {
            return HeldDay::new(page, first_run, Keeper::Account);
        }

        let saves = input.get("saves").and_then(Json::as_array).unwrap_or_default().iter();
        let of_day = saves.filter(|save| text(save, "day") == Some(day.text()));
        let waiting_saves =
            of_day.map(|save| GestureId::new(&text(save, "gestureId").unwrap())).collect();
        HeldDay::new(page, first_run, Keeper::Phone { waiting_saves })
    }

    #[test]
    fn a_page_is_saved_and_deleted_as_the_shared_cases_say() {
        let registry = include_str!("../../../../api-contract/journal/sync/journal.registry.json");
        let registry = Registry::load(&Json::parse(registry.as_bytes()).unwrap()).unwrap();
        let cases = include_str!("../../../../api-contract/journal/domain/page-actions.json");
        let cases = Json::parse(cases.as_bytes()).unwrap();
        let journal = JournalScope::new().unwrap();

        let mut answered = 0;
        for case in cases.as_array().unwrap() {
            let name = text(case, "name").unwrap();
            let input = case.get("input").unwrap();
            let asked = input.get("input").unwrap();
            let expected = case.get("expect").and_then(|expect| expect.get("decision")).unwrap();

            let drafted = match text(input, "action").unwrap().as_str() {
                "SavePage" => {
                    let day = Day::new(&text(asked, "day").unwrap()).unwrap();
                    let typed_over = document(day, asked.get("typedOver").unwrap()).unwrap();
                    document(day, asked.get("document").unwrap()).and_then(|typed| {
                        held(&registry, input, day).draft(&PageEdit::new(typed, typed_over))
                    })
                }
                "DeletePage" => {
                    let day = Day::new(&text(asked, "day").unwrap()).unwrap();
                    held(&registry, input, day).deletion()
                }
                // Every edit retires what it should by itself, and no screen here retires one alone.
                "RetireJournalInvitation" => continue,
                other => panic!("{name}: no act is called {other}"),
            };
            answered += 1;

            if let Some(refusal) = expected.get("refuse").and_then(|refuse| refuse.get("invalid")) {
                let breach = match text(refusal, "reason").unwrap().as_str() {
                    "nul" => Breach::Nul,
                    "tooLong" => Breach::TooLong {
                        max: number(refusal, "max").unwrap() as usize,
                        measured: number(refusal, "measured").unwrap() as usize,
                    },
                    other => panic!("{name}: no page is refused as {other}"),
                };
                let violation = Violation::new(Field::Body, breach);
                assert_eq!(drafted.err(), Some(violation), "{name}");
                continue;
            }

            let gesture = drafted.unwrap().map(|draft| draft.gesture(&registry, journal.scope()));
            let expected = expected.get("write").and_then(|write| write.get("gesture"));
            let expected = expected.map(|gesture| {
                let none = Json::Array(Box::new([]));
                let opts = ObjectBuilder::new()
                    .json("atomic", gesture.get("atomic").unwrap().clone())
                    .json(
                        "supersede",
                        gesture.get("supersede").unwrap_or(&none).clone(),
                    );
                let scope = Json::String("self/journal".into());
                Gesture::decode(
                    &registry,
                    Some(&scope),
                    gesture.get("changes"),
                    Some(&opts.object()),
                )
            });
            assert_eq!(gesture, expected, "{name}");
        }

        assert_eq!(answered, 40);
    }
}
