use std::sync::Arc;

use device_kit::acts::{Acted, Held};
use device_kit::errors::StoreError;
use device_kit::own_rows::NoOwnRows;
use device_kit::store::{DataPlace, ProductStore};
use device_kit::watch::Observed;
use product_journal::errors::Violation;
use sync_replica::instance::presence::Presence;
use sync_replica_sqlite::function::WritePlan;

use crate::acts::PageAct;
use crate::drawn::JournalScope;
use crate::room::{ReadRoom, Room};

// The journal of a phone: its pages, over a store of their own.
pub struct Journal {
    store: ProductStore,
}

impl Journal {
    const REGISTRY: &'static str =
        include_str!("../../../../api-contract/journal/sync/journal.registry.json");

    pub fn new(place: &DataPlace, presence: Presence) -> Result<Journal, StoreError> {
        let rows = Arc::new(NoOwnRows);
        let store = ProductStore::new(
            place,
            JournalScope::PRODUCT,
            Journal::REGISTRY,
            presence,
            rows,
        )?;

        Ok(Journal { store })
    }

    pub fn store(&self) -> &ProductStore {
        &self.store
    }

    pub fn room(&self) -> Result<Observed<Result<Held<Room>, Violation>>, StoreError> {
        self.store.read(ReadRoom)
    }

    pub fn act(
        &self,
        plan: WritePlan,
        act: PageAct,
    ) -> Result<Acted<Violation, Violation>, StoreError> {
        let written = self.store.write(plan, act)?;

        Ok(Acted::new(written))
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::{env, fs, process};

    use device_kit::acts::Outcome;
    use product_journal::day::Day;
    use product_journal::page::{Page, WrittenPage};
    use sync_replica::clock::ClockReading;

    use super::*;
    use crate::edit::PageEdit;

    struct Phone {
        root: PathBuf,
        journal: Journal,
    }

    impl Phone {
        fn new(test: &str) -> Phone {
            let root = env::temp_dir().join(format!("journal_{test}_{}", process::id()));
            fs::create_dir_all(&root).unwrap();
            let journal = Phone::open(&root);

            Phone { root, journal }
        }

        fn open(root: &Path) -> Journal {
            Journal::new(&DataPlace::new(root, root), Presence::new(true)).unwrap()
        }

        fn act(&self, act: PageAct) -> Acted<Violation, Violation> {
            let planned = self.held().binding().cloned();
            let plan = WritePlan::new(planned, ClockReading::new(5000, 1000, "first boot"));
            self.journal.act(plan, act).unwrap()
        }

        fn save(&self, day: &str, typed: &str, typed_over: &str) -> Outcome<Violation, Violation> {
            let edit = PageEdit::new(page(day, typed), page(day, typed_over));
            self.act(PageAct::Save(edit)).outcome()
        }

        fn held(&self) -> Held<Room> {
            self.journal.room().unwrap().into_parts().0.unwrap()
        }

        fn room(&self) -> Room {
            self.held().shown().clone()
        }

        fn tonight(&self, day: &str) -> String {
            let tonight = self.room().tonight(Day::new(day).unwrap());
            tonight.page().document().body().to_owned()
        }
    }

    impl Drop for Phone {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn page(day: &str, body: &str) -> Page {
        let written = WrittenPage {
            body: Some(body.to_owned()),
            ..WrittenPage::default()
        };
        Page::new(Day::new(day).unwrap(), written).unwrap()
    }

    #[test]
    fn a_page_that_was_saved_is_there_when_the_journal_is_opened_again() {
        let mut phone = Phone::new("opened_again");
        assert!(phone.room().tonight(Day::new("2026-10-04").unwrap()).is_first_open());

        assert_eq!(
            phone.save("2026-10-03", "Small task", ""),
            Outcome::Done(())
        );
        assert_eq!(phone.save("2026-10-04", "Big", ""), Outcome::Done(()));
        assert_eq!(
            phone.save("2026-10-04", "Big task", "Big"),
            Outcome::Done(())
        );

        phone.journal = Phone::open(&phone.root);
        let today = Day::new("2026-10-04").unwrap();
        let room = phone.room();
        assert_eq!(phone.tonight("2026-10-04"), "Big task");
        assert_eq!(
            room.earlier(today).window(0, 10),
            [page("2026-10-03", "Small task")]
        );
        assert!(!room.tonight(today).is_first_open());
        assert!(!room.tonight(Day::new("2026-10-05").unwrap()).offers_placeholder());
    }

    #[test]
    fn words_typed_over_a_page_that_has_changed_since_are_joined_to_it() {
        let phone = Phone::new("joined");
        phone.save("2026-10-04", "Big task", "");
        phone.save("2026-10-04", "Big task done", "Big task");

        phone.save("2026-10-04", "One Big task", "Big task");
        assert_eq!(phone.tonight("2026-10-04"), "One Big task done");
    }

    #[test]
    fn words_the_page_holds_already_are_kept_and_nothing_is_written() {
        let phone = Phone::new("held_already");
        phone.save("2026-10-04", "Big task", "");

        let edit = PageEdit::new(page("2026-10-04", "Big task"), page("2026-10-04", ""));
        let again = phone.act(PageAct::Save(edit));
        assert_eq!(again.outcome(), Outcome::Done(()));
        assert!(!again.has_written());
        assert_eq!(phone.tonight("2026-10-04"), "Big task");
    }

    #[test]
    fn a_deleted_page_is_gone_and_deleting_it_again_writes_nothing() {
        let phone = Phone::new("deleted");
        let day = Day::new("2026-10-03").unwrap();
        phone.save("2026-10-03", "Small task", "");

        let deleted = phone.act(PageAct::Delete(day));
        assert_eq!(deleted.outcome(), Outcome::Done(()));
        assert!(deleted.has_written());
        assert_eq!(
            phone.room().earlier(Day::new("2026-10-04").unwrap()).count(),
            0
        );

        let again = phone.act(PageAct::Delete(day));
        assert_eq!(again.outcome(), Outcome::Done(()));
        assert!(!again.has_written());
    }

    #[test]
    fn a_save_outdates_the_room_that_was_read_before_it_and_not_the_one_after() {
        let phone = Phone::new("outdated");
        let before = phone.journal.room().unwrap();

        let edit = PageEdit::new(page("2026-10-04", "Big task"), page("2026-10-04", ""));
        phone.act(PageAct::Save(edit));
        let after = phone.journal.room().unwrap();

        assert!(phone.journal.store().outdates(before.watch()));
        assert!(!phone.journal.store().outdates(after.watch()));
    }
}
