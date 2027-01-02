use std::collections::BTreeSet;

use device_kit::draft::{Draft, RecordWrite};
use device_kit::refusals::Refusals;
use product_journal::day::Day;
use product_journal::errors::{Field, Violation};
use product_journal::first_run::{FirstRun, Invitation};
use product_journal::page::Page;
use sync_core::id::GestureId;
use sync_core::json::Json;
use sync_replica::model::notice::ReadNotice;
use sync_replica::model::replica_meta::Binding;
use sync_replica::queries::arguments::{ScopeNames, ScopePart};
use sync_replica::queries::binding::BindingQuery;
use sync_replica::queries::records::RecordsQuery;
use sync_replica::queries::unsent_writes::UnsentWritesQuery;
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::LentStore;

use crate::drawn::{DrawnRecord, JournalScope};
use crate::edit::PageEdit;
use crate::refused::RefusedSave;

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
    // As the phone's records draw it.
    page: Page,
    // The saves of the day that stand in no record.
    refused: Vec<RefusedSave>,
    // Whether what is drawn holds saves that the account has not answered yet.
    is_unsent: bool,
    first_run: FirstRun,
    keeper: Keeper,
}

impl HeldDay {
    pub fn new(page: Page, first_run: FirstRun, keeper: Keeper) -> HeldDay {
        HeldDay {
            page,
            refused: vec![],
            is_unsent: false,
            first_run,
            keeper,
        }
    }

    // Of what was refused, the saves of this day.
    pub fn with_refused(self, mut refused: Vec<RefusedSave>, is_unsent: bool) -> HeldDay {
        refused.retain(|save| save.day() == self.page.day());

        HeldDay {
            refused,
            is_unsent,
            ..self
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

        let refusals = Refusals::read(store, JournalScope::PRODUCT)?;
        let refused = RefusedSave::all(&refusals);

        Ok(page.and_then(|page| {
            Ok(HeldDay::new(page, first_run?, keeper)
                .with_refused(refused, !unsent.gestures().is_empty()))
        }))
    }

    // What an edit writes, or none where it changes nothing. With an account, its words go with the text they were typed over. On the phone alone, the day is written whole in the place of its earlier saves, so one write a day waits for a sign-in.
    pub fn draft(&self, edit: &PageEdit) -> Result<Option<Draft>, Violation> {
        let write = edit.record_write();
        if write.is_empty() {
            return Ok(None);
        }
        if !self.refused.is_empty() {
            return self.carrying_on(edit);
        }

        let Keeper::Phone { waiting_saves } = &self.keeper else {
            let first_run = HeldDay::first_run_write(edit.first_run());
            return Ok(Some(Draft::new().with(write).with(first_run)));
        };

        let joined = edit.joined_to(&self.page);
        if joined == self.page {
            return Ok(None);
        }
        joined.check()?;

        let first_run = HeldDay::first_run_write(self.first_run.joined(edit.first_run()));
        let draft = Draft::new()
            .with(PageEdit::whole(joined).record_write())
            .with(first_run)
            .superseding(waiting_saves);
        Ok(Some(draft))
    }

    // The day whole, with what the account did not take of it and this edit over both, written over the page as the account has it.
    fn carrying_on(&self, edit: &PageEdit) -> Result<Option<Draft>, Violation> {
        let page = edit.joined_to(&self.shown());
        page.check()?;

        // The store writes nothing that its records draw already. Where an unsent save that was typed over refused words draws them, their refusal stays, or the answer to that save could take the last of them.
        if page == self.page {
            let gone = self.refused.iter().filter(|save| self.without(save, &page) == page);
            let gone: Vec<ReadNotice> = gone.map(|save| save.as_read().clone()).collect();
            let draft = Draft::new().letting_go(&gone);
            return Ok(Some(draft).filter(|draft| !draft.is_empty()));
        }

        let had =
            self.refused.iter().fold(self.page.clone(), |page, save| self.without(save, &page));
        let written_over = match had == page {
            // All that was written now is that the refused words go, and the records draw them still.
            true => self.page.clone(),
            false => had,
        };
        let let_go: Vec<ReadNotice> =
            self.refused.iter().map(|save| save.as_read().clone()).collect();
        let carried = PageEdit::new(page, written_over);
        let first_run = HeldDay::first_run_write(carried.first_run());
        Ok(Some(
            Draft::new().with(carried.record_write()).with(first_run).letting_go(&let_go),
        ))
    }

    // A page without the words of a refused save, which the account never took. Only an unsent save that was typed over them can hold them: any other words drawn here are the account's own.
    fn without(&self, save: &RefusedSave, page: &Page) -> Page {
        match self.is_unsent {
            true => save.removed_from(page),
            false => page.clone(),
        }
    }

    // Whether a save is joined here to what the day holds. Otherwise its words are drawn as they were typed until the account has joined them.
    pub fn joins_here(&self) -> bool {
        let is_kept_by_phone = match &self.keeper {
            Keeper::Account => false,
            Keeper::Phone { .. } => true,
        };

        is_kept_by_phone || !self.refused.is_empty()
    }

    // The day as the room shows it.
    pub fn shown(&self) -> Page {
        self.refused.iter().fold(self.page.clone(), |page, save| save.joined_to(&page))
    }

    // The empty page over the one that is shown. A day without writing is deleted already.
    pub fn deletion(&self) -> Result<Option<Draft>, Violation> {
        let shown = self.shown();
        if !shown.document().has_writing() {
            return Ok(None);
        }

        let emptied = Page::empty(self.page.day());
        self.draft(&PageEdit::new(emptied, shown))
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
    use product_journal::document::Source;
    use product_journal::errors::Breach;
    use product_journal::page::WrittenPage;
    use serde_json::json;
    use sync_core::declarations::registry::Registry;
    use sync_core::id::ReplicaId;
    use sync_core::json::ObjectBuilder;
    use sync_core::record::Record;
    use sync_replica::gestures::gesture::{Gesture, SaidChange};
    use sync_replica::model::notice::Notice;
    use sync_replica::store::key::Handle;

    use super::*;
    use crate::talk::mark::{PageDigest, TakeMark};
    use crate::talk::spoken_save::{HeldPage, SpokenSave};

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

    // A page with a take's words on it, over the one they were spoken on, or a take's mark alone.
    fn spoken(day: Day, asked: &Json) -> Result<SpokenSave, Violation> {
        let mark = TakeMark::from_row(asked.get("mark").unwrap());
        let Some(body) = text(asked, "body") else {
            return Ok(SpokenSave::mark_alone(day, mark));
        };

        let over = document(day, asked.get("typedOver").unwrap())?;
        let source = Source::all()
            .into_iter()
            .find(|source| text(asked, "source").as_deref() == Some(source.name()));
        let typed = over.with_body(body)?.with_source(source.unwrap());
        let save = SpokenSave::new(typed, over, mark);

        Ok(match text(asked, "whilePage") {
            Some(digest) => save.only_over(PageDigest::from_text(&digest).unwrap()),
            None => save,
        })
    }

    #[test]
    fn a_page_is_saved_spoken_on_and_deleted_as_the_shared_cases_say() {
        let registry = registry();
        let journal = JournalScope::new().unwrap();
        let typed = include_str!("../../../../api-contract/journal/domain/page-actions.json");
        let typed = Json::parse(typed.as_bytes()).unwrap();
        let spoken_on = include_str!("../../../../api-contract/journal/talk/saves.json");
        let spoken_on = Json::parse(spoken_on.as_bytes()).unwrap();
        let cases = typed.as_array().unwrap().iter().chain(spoken_on.as_array().unwrap());

        let mut answered = 0;
        for case in cases {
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
                "SaveSpoken" => {
                    let day = Day::new(&text(asked, "day").unwrap()).unwrap();
                    spoken(day, asked).and_then(|save| save.draft(&held(&registry, input, day)))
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
                let rows = gesture.get("local").and_then(Json::as_array).unwrap_or_default();
                let rows = rows.iter().fold(ObjectBuilder::new(), |rows, row| {
                    rows.json(
                        &text(row, "key").unwrap(),
                        row.get("value").unwrap().clone(),
                    )
                });
                let opts = ObjectBuilder::new()
                    .json("atomic", gesture.get("atomic").unwrap().clone())
                    .json(
                        "supersede",
                        gesture.get("supersede").unwrap_or(&none).clone(),
                    )
                    .json("local", rows.object());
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

        assert_eq!(answered, 40 + 22);
    }

    fn page(body: &str) -> Page {
        let written = WrittenPage {
            body: Some(body.to_owned()),
            mood: None,
            energy: None,
            source: None,
        };
        Page::new(Day::new("2026-10-04").unwrap(), written).unwrap()
    }

    fn registry() -> Registry {
        let registry = include_str!("../../../../api-contract/journal/sync/journal.registry.json");
        Registry::load(&Json::parse(registry.as_bytes()).unwrap()).unwrap()
    }

    // Saves the account did not take, each of its day and with its words and those they were typed over.
    fn refused(saves: &[(&str, &str, &str)]) -> Vec<RefusedSave> {
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
        let notices = saves.iter().enumerate().map(|(place, (day, typed, over))| {
            let notice = json!({
                "id": format!("notice:g{place}/0"),
                "scope": "self/journal",
                "code": "invalid",
                "content": { "d": [{ "t": "page", "id": day, "x": { "body": { "base": { "text": over }, "text": typed } } }] },
                "at": 1000,
            });
            let notice = Json::parse(notice.to_string().as_bytes()).unwrap();
            Notice::new(handle.clone(), place as u64, &registry(), &notice).unwrap()
        });

        RefusedSave::all(&Refusals::new(&notices.collect::<Vec<Notice>>()))
    }

    fn held_page(drawn: &str, refused: &[RefusedSave], is_unsent: bool) -> HeldDay {
        HeldDay::new(page(drawn), FirstRun::default(), Keeper::Account)
            .with_refused(refused.to_vec(), is_unsent)
    }

    fn gesture(draft: Draft) -> Gesture<SaidChange> {
        draft.gesture(&registry(), JournalScope::new().unwrap().scope()).unwrap()
    }

    // A save that is on its way was typed over refused words, so the records draw them and the account has never had them.
    #[test]
    fn words_are_carried_on_over_the_page_as_the_account_has_it() {
        let refused = refused(&[
            ("2026-10-04", "One\nTwo", "One"),
            ("2026-10-05", "Another day", ""),
        ]);
        let day = held_page("One\nTwo\nThree", &refused, true);

        let more = PageEdit::new(page("One\nTwo\nThree\nFour"), page("One\nTwo\nThree"));
        let carried = day.draft(&more).unwrap().unwrap();
        let write = RecordWrite::new("page", "2026-10-04");
        let expected = write.clone().with_text("body", "One\nTwo\nThree\nFour", "One\nThree");
        let first_run = HeldDay::first_run_write(FirstRun::default().with_words());
        let let_go = [refused[0].as_read().clone()];
        let expected = Draft::new().with(expected).with(first_run).letting_go(&let_go);
        assert_eq!(gesture(carried), gesture(expected));

        let taken_out = PageEdit::new(page("One\nThree"), page("One\nTwo\nThree"));
        let carried = day.draft(&taken_out).unwrap().unwrap();
        let expected = write.with_text("body", "One\nThree", "One\nTwo\nThree");
        let first_run = HeldDay::first_run_write(FirstRun::default().with_words());
        let expected = Draft::new().with(expected).with(first_run).letting_go(&let_go);
        assert_eq!(gesture(carried), gesture(expected));
    }

    #[test]
    fn where_nothing_is_left_to_write_only_the_words_that_nothing_draws_are_let_go_of() {
        let refused = refused(&[
            ("2026-10-04", "One\nTwo", "One"),
            ("2026-10-04", "One\nTwo\nThree", "One\nTwo"),
        ]);
        let day = held_page("One\nTwo", &refused, true);

        let taken_out = PageEdit::new(page("One\nTwo"), page("One\nTwo\nThree"));
        let draft = day.draft(&taken_out).unwrap().unwrap();

        let expected = Draft::new().letting_go(&[refused[1].as_read().clone()]);
        assert_eq!(gesture(draft), gesture(expected));
    }

    // A take goes on from the page as it expects its save to leave it, so what it expects is what is written.
    #[test]
    fn a_take_expects_its_words_beside_the_refused_ones_they_are_joined_to() {
        let refused = refused(&[("2026-10-04", "Up early.\nTea.", "Up early.")]);
        let day = held_page("Up early.", &refused, false);

        let spoken = page("Up early.\n\nWalked.").with_source(Source::Spoken);
        let save = SpokenSave::new(spoken, page("Up early."), None);
        let expected = HeldPage::new(day.shown(), None, day.joins_here()).after(&save);
        assert_eq!(expected.text(), "Up early.\nTea.\n\nWalked.");

        let draft = save.draft(&day).unwrap().unwrap();
        let write = RecordWrite::new("page", "2026-10-04")
            .with_value("source", Json::String("spoken".into()))
            .with_text("body", expected.text(), "Up early.");
        let first_run = HeldDay::first_run_write(FirstRun::default().with_words());
        let written = Draft::new()
            .with(write)
            .with(first_run)
            .letting_go(&[refused[0].as_read().clone()])
            .with_device_row(TakeMark::KEY, None);
        assert_eq!(gesture(draft), gesture(written));
    }

    // The page was on the screen before the account's answer came, so what is typed on it fits and what it is joined to does not.
    #[test]
    fn a_page_that_refused_words_make_too_long_is_not_written() {
        let drawn = "x".repeat(131_000);
        let refused = refused(&[(
            "2026-10-04",
            &format!("{drawn}\n{}", "y".repeat(49)),
            &drawn,
        )]);
        let day = held_page(&drawn, &refused, false);

        let more = PageEdit::new(page(&format!("{}\n{drawn}", "z".repeat(49))), page(&drawn));
        let too_long = Breach::TooLong {
            max: 131_072,
            measured: 131_100,
        };

        let refusal = day.draft(&more).unwrap_err();
        assert_eq!(refusal, Violation::new(Field::Body, too_long));
    }
}
