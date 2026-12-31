use std::io;

use device_kit::day::EpochMillis;
use device_kit::errors::StoreError;
use device_kit::store::{DataPlace, GuardFile};
use sync_core::id::AccountId;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_replica::account_change::answered_sign_out::AnsweredSignOut;
use sync_replica::identity::{IdKind, Minted};
use sync_replica_sqlite::entropy::{Entropy, SystemEntropy};
use sync_replica_sqlite::keyed_table::{Entry, EntryWrite, KeyedTable};

use crate::ai_answers::AiPhoneCopy;
use crate::closing::KeptClosing;
use crate::event_queue::EventQueue;
use crate::person::Person;
use crate::restore_key::KeyNote;
use crate::shell::{Appearance, Room, Shell};
use crate::shut_door::ShutDoor;
use crate::workout_notice::{NoticeQuestion, WorkoutNotice};

// What the file holds of a sign-out that was answered and has not ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeptSignOut {
    Nothing,
    Answered(AnsweredSignOut),
    // It says nothing this build can read, so nothing goes by it.
    Unreadable,
}

// What belongs to the phone and to no product, in a file of its own beside the stores.
pub struct PhoneFile {
    table: KeyedTable,
    // This opening of the file found it copied from another phone.
    is_copied: bool,
}

impl PhoneFile {
    // The name it lies under among the stores.
    pub const FILES: &'static str = "phone";

    const GUARD: &'static [u8] = b"guard";

    // Every key of the shell begins so, and one reading takes them all.
    const SHELL: &'static [u8] = b"shell/";
    const INTRODUCTION: &'static [u8] = b"shell/introduction";
    const APPEARANCE: &'static [u8] = b"shell/appearance";
    const LAST_ROOM: &'static [u8] = b"shell/last_room";

    const LAST_ROADMAP: &'static [u8] = b"roadmap/last_open";
    const ROADMAPS_ON_GRAPH: &'static [u8] = b"roadmap/on_graph";

    const NOTICE_ASKED_IN: &'static [u8] = b"workout/notice_asked_in";
    const NOTICE_ANSWERED: &'static [u8] = b"workout/notice_answered";
    const NOTICE_OFF_IN: &'static [u8] = b"workout/notice_off_in";

    const AI_ANSWERS: &'static [u8] = b"ai/answers";
    const AI_ACCOUNT: &'static [u8] = b"ai/account";
    const SHUT_DOOR: &'static [u8] = b"ai/shut_door";

    const FIRST_ECHOES: &'static [u8] = b"journal/first_echoes";
    const INK_SHOWN: &'static [u8] = b"journal/ink_shown";
    const TALK_LET_IN: &'static [u8] = b"journal/talk_let_in";

    // One row for each seat: the handle of its replica follows.
    const COACH_SETUP: &'static str = "gym/coach_setup/";
    const KEEP_DECLINED: &'static str = "journal/keep_declined/";

    const ANSWERED_SIGN_OUT: &'static [u8] = b"account/answered_sign_out";
    const CLOSING: &'static [u8] = b"account/closing";
    const CLOSED_UNTIL: &'static [u8] = b"account/closed_until";
    const PERSON: &'static [u8] = b"account/person";
    const RESTORE_KEY: &'static [u8] = b"account/restore_key";

    const SEEN: &'static [u8] = b"seen";

    pub fn new(place: &DataPlace) -> Result<PhoneFile, StoreError> {
        let table = KeyedTable::new(&place.made_store(PhoneFile::FILES)?)?;
        let guard = GuardFile::new(place.guard(PhoneFile::FILES));
        let is_copied = PhoneFile::keep_guard(&table, &guard)?;

        Ok(PhoneFile { table, is_copied })
    }

    // A file whose guard is not the one that lies outside every backup was copied here from another phone, which goes on with what is of that phone alone: the ids its events go under, those it has not sent, what was said of its notifications, and whom Talk let in there. Of its key the copy notes whether it may open this one. The guard outside is written first, so a process that dies between the two finds a copy again. It answers whether the file was copied.
    fn keep_guard(table: &KeyedTable, outside: &GuardFile) -> Result<bool, StoreError> {
        let kept = table.value(PhoneFile::GUARD)?;
        let here = outside.read()?;
        let is_at_home = here.is_some_and(|here| kept.as_deref() == Some(here.as_str().as_bytes()));
        if is_at_home {
            return Ok(false);
        }

        let is_copied = kept.is_some();
        let mut writes = Vec::new();
        if is_copied {
            let of_that_phone = [
                PhoneFile::NOTICE_ASKED_IN,
                PhoneFile::NOTICE_ANSWERED,
                PhoneFile::NOTICE_OFF_IN,
                PhoneFile::SHUT_DOOR,
                PhoneFile::TALK_LET_IN,
            ];
            writes = EventQueue::new(table).forgotten_phone()?;
            writes.push(PhoneFile::key_write(
                &PhoneFile::key_note_in(table)?.copied(),
            ));
            writes.extend(of_that_phone.map(|key| EntryWrite::Delete { key: key.to_vec() }));
        }

        let Some(Minted::ForkGuard(guard)) = SystemEntropy.mint(IdKind::ForkGuard) else {
            return Err(StoreError::Guard(io::ErrorKind::Other));
        };
        outside.write(&guard)?;
        let guard = Entry::new(PhoneFile::GUARD, guard.as_str().as_bytes());
        writes.push(EntryWrite::Put(guard));
        table.write(&writes)?;
        Ok(is_copied)
    }

    // A value of a newer build's is read as none, and stays in the file until a person chooses again.
    pub fn shell(&self) -> Result<Shell, StoreError> {
        let entries = self.table.entries(PhoneFile::SHELL, usize::MAX)?;
        let value = |key: &[u8]| entries.iter().find(|entry| entry.key() == key).map(Entry::value);

        let introduction_seen = value(PhoneFile::INTRODUCTION) == Some(PhoneFile::SEEN);
        let appearance = Appearance::all()
            .into_iter()
            .find(|appearance| value(PhoneFile::APPEARANCE) == Some(appearance.name().as_bytes()));
        let last_room = Room::all()
            .into_iter()
            .find(|room| value(PhoneFile::LAST_ROOM) == Some(room.name().as_bytes()));

        Ok(Shell::new(
            introduction_seen,
            appearance.unwrap_or_default(),
            last_room,
            self.is_copied,
        ))
    }

    pub fn keep_introduction_seen(&self) -> Result<(), StoreError> {
        let seen = Entry::new(PhoneFile::INTRODUCTION, PhoneFile::SEEN);

        Ok(self.table.write(&[EntryWrite::Put(seen)])?)
    }

    pub fn keep_appearance(&self, appearance: Appearance) -> Result<(), StoreError> {
        let chosen = Entry::new(PhoneFile::APPEARANCE, appearance.name().as_bytes());

        Ok(self.table.write(&[EntryWrite::Put(chosen)])?)
    }

    pub fn keep_last_room(&self, room: Room) -> Result<(), StoreError> {
        let entered = Entry::new(PhoneFile::LAST_ROOM, room.name().as_bytes());

        Ok(self.table.write(&[EntryWrite::Put(entered)])?)
    }

    // The roadmap that was open last, by the id it was kept under.
    pub fn last_roadmap(&self) -> Result<Option<String>, StoreError> {
        let kept = self.table.value(PhoneFile::LAST_ROADMAP)?;

        Ok(kept.and_then(|id| String::from_utf8(id).ok()))
    }

    pub fn keep_last_roadmap(&self, id: &str) -> Result<(), StoreError> {
        let opened = Entry::new(PhoneFile::LAST_ROADMAP, id.as_bytes());

        Ok(self.table.write(&[EntryWrite::Put(opened)])?)
    }

    // The roadmaps that were left on their Graph, by their ids. Where that cannot be read there are none, so each opens on its Board.
    pub fn roadmaps_on_graph(&self) -> Result<Vec<String>, StoreError> {
        let kept = self.table.value(PhoneFile::ROADMAPS_ON_GRAPH)?;
        let kept = kept.and_then(|text| Json::parse(&text).ok());
        let ids = kept.as_ref().and_then(Json::as_array).unwrap_or_default();

        Ok(ids.iter().filter_map(Json::as_str).map(str::to_owned).collect())
    }

    pub fn keep_roadmap_on_graph(&self, id: &str, is_on_graph: bool) -> Result<(), StoreError> {
        let mut ids = self.roadmaps_on_graph()?;
        ids.retain(|kept| kept != id);
        if is_on_graph {
            ids.push(id.to_owned());
        }

        let listed = Json::Array(ids.into_iter().map(|id| Json::String(id.into())).collect());
        let text = Canonical::new(&listed).into_string();
        let left = Entry::new(PhoneFile::ROADMAPS_ON_GRAPH, text.as_bytes());

        Ok(self.table.write(&[EntryWrite::Put(left)])?)
    }

    pub fn workout_notice(&self) -> Result<WorkoutNotice, StoreError> {
        let workout = |key: &[u8]| -> Result<Option<String>, StoreError> {
            let kept = self.table.value(key)?;
            Ok(kept.and_then(|id| String::from_utf8(id).ok()))
        };

        let is_answered = self.table.value(PhoneFile::NOTICE_ANSWERED)?.is_some();
        let question = match workout(PhoneFile::NOTICE_ASKED_IN)? {
            _ if is_answered => NoticeQuestion::Answered,
            Some(asked) => NoticeQuestion::AskedIn(asked),
            None => NoticeQuestion::Unasked,
        };

        Ok(WorkoutNotice::new(
            question,
            workout(PhoneFile::NOTICE_OFF_IN)?,
        ))
    }

    pub fn keep_workout_notice(&self, notice: &WorkoutNotice) -> Result<(), StoreError> {
        let kept = |key: &[u8], value: Option<&[u8]>| match value {
            Some(value) => EntryWrite::Put(Entry::new(key, value)),
            None => EntryWrite::Delete { key: key.to_vec() },
        };
        let (asked_in, answered) = match notice.question() {
            NoticeQuestion::Unasked => (None, None),
            NoticeQuestion::AskedIn(workout) => (Some(workout.as_bytes()), None),
            NoticeQuestion::Answered => (None, Some(PhoneFile::SEEN)),
        };

        Ok(self.table.write(&[
            kept(PhoneFile::NOTICE_ASKED_IN, asked_in),
            kept(PhoneFile::NOTICE_ANSWERED, answered),
            kept(PhoneFile::NOTICE_OFF_IN, notice.off_in().map(str::as_bytes)),
        ])?)
    }

    // Whether a person of this seat answered Coach's first words in an empty gym, or sent them away.
    pub fn is_coach_setup_answered(&self, seat: &str) -> Result<bool, StoreError> {
        let kept = self.table.value(format!("{}{seat}", PhoneFile::COACH_SETUP).as_bytes())?;

        Ok(kept.is_some())
    }

    pub fn keep_coach_setup_answered(&self, seat: &str) -> Result<(), StoreError> {
        let key = format!("{}{seat}", PhoneFile::COACH_SETUP);
        let answered = Entry::new(key.as_bytes(), PhoneFile::SEEN);

        Ok(self.table.write(&[EntryWrite::Put(answered)])?)
    }

    // Whether AI services may be used. Answers that cannot be read are none, so each feature is off and its person is asked.
    pub fn ai_copy(&self) -> Result<AiPhoneCopy, StoreError> {
        let kept = self.table.value(PhoneFile::AI_ANSWERS)?;
        let kept = kept.and_then(|text| AiPhoneCopy::parse(&Json::parse(&text).ok()?));

        Ok(kept.unwrap_or_default())
    }

    pub fn keep_ai_copy(&self, copy: &AiPhoneCopy) -> Result<(), StoreError> {
        let text = Canonical::new(&copy.to_json()).into_string();
        let answers = Entry::new(PhoneFile::AI_ANSWERS, text.as_bytes());

        Ok(self.table.write(&[EntryWrite::Put(answers)])?)
    }

    // Whose the answers are, or none while nobody is signed in.
    pub fn ai_account(&self) -> Result<Option<AccountId>, StoreError> {
        let kept = self.table.value(PhoneFile::AI_ACCOUNT)?;

        Ok(kept.and_then(|account| AccountId::new(str::from_utf8(&account).ok()?).ok()))
    }

    // Both in one write, so nobody ever meets the answers of another.
    pub fn keep_ai_seat(
        &self,
        account: Option<&AccountId>,
        copy: &AiPhoneCopy,
    ) -> Result<(), StoreError> {
        let text = Canonical::new(&copy.to_json()).into_string();
        let answers = Entry::new(PhoneFile::AI_ANSWERS, text.as_bytes());
        let key = PhoneFile::AI_ACCOUNT;
        let account = match account {
            Some(account) => EntryWrite::Put(Entry::new(key, account.as_str().as_bytes())),
            None => EntryWrite::Delete { key: key.to_vec() },
        };

        Ok(self.table.write(&[EntryWrite::Put(answers), account])?)
    }

    // Whether a person of this seat sent away the offer to keep their pages in an account.
    pub fn is_keep_declined(&self, seat: &str) -> Result<bool, StoreError> {
        let kept = self.table.value(format!("{}{seat}", PhoneFile::KEEP_DECLINED).as_bytes())?;

        Ok(kept.is_some())
    }

    pub fn decline_keep(&self, seat: &str) -> Result<(), StoreError> {
        let key = format!("{}{seat}", PhoneFile::KEEP_DECLINED);
        let declined = Entry::new(key.as_bytes(), PhoneFile::SEEN);

        Ok(self.table.write(&[EntryWrite::Put(declined)])?)
    }

    // Whether the phone shows its first echoes now, which is so once, whoever is signed in.
    pub fn introduce_echoes(&self) -> Result<bool, StoreError> {
        if self.table.value(PhoneFile::FIRST_ECHOES)?.is_some() {
            return Ok(false);
        }

        let introduced = Entry::new(PhoneFile::FIRST_ECHOES, PhoneFile::SEEN);
        self.table.write(&[EntryWrite::Put(introduced)])?;
        Ok(true)
    }

    // Whether the phone has shown how to begin a journal, whoever was signed in.
    pub fn is_ink_shown(&self) -> Result<bool, StoreError> {
        Ok(self.table.value(PhoneFile::INK_SHOWN)?.is_some())
    }

    pub fn keep_ink_shown(&self) -> Result<(), StoreError> {
        let shown = Entry::new(PhoneFile::INK_SHOWN, PhoneFile::SEEN);

        Ok(self.table.write(&[EntryWrite::Put(shown)])?)
    }

    // Whether Talk's last check on this phone was this person's and let them in.
    pub fn is_let_in_to_talk(&self, account: &AccountId) -> Result<bool, StoreError> {
        let kept = self.table.value(PhoneFile::TALK_LET_IN)?;

        Ok(kept.as_deref() == Some(account.as_str().as_bytes()))
    }

    // None where it let in nobody.
    pub fn keep_let_in_to_talk(&self, account: Option<&AccountId>) -> Result<(), StoreError> {
        let key = PhoneFile::TALK_LET_IN;
        let let_in = match account {
            Some(account) => EntryWrite::Put(Entry::new(key, account.as_str().as_bytes())),
            None => EntryWrite::Delete { key: key.to_vec() },
        };

        Ok(self.table.write(&[let_in])?)
    }

    // The last answer that signed-out AI is switched off. One that cannot be read is none, so the door is asked.
    pub fn shut_door(&self) -> Result<Option<ShutDoor>, StoreError> {
        let kept = self.table.value(PhoneFile::SHUT_DOOR)?;

        Ok(kept.and_then(|text| ShutDoor::parse(&String::from_utf8(text).ok()?)))
    }

    pub fn keep_shut_door(&self, door: &ShutDoor) -> Result<(), StoreError> {
        let shut = Entry::new(PhoneFile::SHUT_DOOR, door.text().as_bytes());

        Ok(self.table.write(&[EntryWrite::Put(shut)])?)
    }

    pub fn answered_sign_out(&self) -> Result<KeptSignOut, StoreError> {
        let Some(kept) = self.table.value(PhoneFile::ANSWERED_SIGN_OUT)? else {
            return Ok(KeptSignOut::Nothing);
        };

        let answered = Json::parse(&kept).ok().and_then(|kept| AnsweredSignOut::decode(&kept));
        Ok(answered.map_or(KeptSignOut::Unreadable, KeptSignOut::Answered))
    }

    pub fn keep_answered_sign_out(&self, answered: &AnsweredSignOut) -> Result<(), StoreError> {
        let text = Canonical::new(&answered.to_json()).into_string();
        let answered = Entry::new(PhoneFile::ANSWERED_SIGN_OUT, text.as_bytes());

        Ok(self.table.write(&[EntryWrite::Put(answered)])?)
    }

    pub fn forget_answered_sign_out(&self) -> Result<(), StoreError> {
        let key = PhoneFile::ANSWERED_SIGN_OUT.to_vec();

        Ok(self.table.write(&[EntryWrite::Delete { key }])?)
    }

    // The deletion of an account, as far as it came.
    pub fn closing(&self) -> Result<KeptClosing, StoreError> {
        let kept = self.table.value(PhoneFile::CLOSING)?;

        Ok(kept.map_or(KeptClosing::Nothing, |kept| KeptClosing::parse(&kept)))
    }

    // Its service is about to be asked.
    pub fn keep_asked_closing(&self, account: &AccountId) -> Result<(), StoreError> {
        let asked = PhoneFile::closing_write(&KeptClosing::Asked(account.clone()));

        Ok(self.table.write(&[asked])?)
    }

    // Its service closed it, and brings it back until then. Both in one write, so a phone that keeps nothing of the account can still say so.
    pub fn keep_closed(&self, account: &AccountId, until: EpochMillis) -> Result<(), StoreError> {
        let closed = PhoneFile::closing_write(&KeptClosing::Closed(account.clone()));
        let until = until.millis().to_string();
        let until = Entry::new(PhoneFile::CLOSED_UNTIL, until.as_bytes());

        Ok(self.table.write(&[closed, EntryWrite::Put(until)])?)
    }

    // The file's log says nothing of it any more either.
    pub fn forget_closing(&self) -> Result<(), StoreError> {
        self.table.write(&[PhoneFile::closing_write(&KeptClosing::Nothing)])?;

        Ok(self.table.empty_log()?)
    }

    fn closing_write(closing: &KeptClosing) -> EntryWrite {
        let key = PhoneFile::CLOSING;

        match closing.to_json() {
            Some(kept) => {
                let text = Canonical::new(&kept).into_string();
                EntryWrite::Put(Entry::new(key, text.as_bytes()))
            }
            None => EntryWrite::Delete { key: key.to_vec() },
        }
    }

    // Until when a sign-in brings back the account that was deleted here last, for as long as nobody signed in since or said that they have read it. It does not say whose it was.
    pub fn closed_until(&self) -> Result<Option<EpochMillis>, StoreError> {
        let kept = self.table.value(PhoneFile::CLOSED_UNTIL)?;
        let until = kept.and_then(|until| str::from_utf8(&until).ok()?.parse().ok());

        Ok(until.map(EpochMillis::new))
    }

    pub fn forget_closed_until(&self) -> Result<(), StoreError> {
        let key = PhoneFile::CLOSED_UNTIL.to_vec();

        Ok(self.table.write(&[EntryWrite::Delete { key }])?)
    }

    // By what name and address the account that signed in last is shown. None where another build wrote it in a form of its own.
    pub fn person(&self) -> Result<Option<Person>, StoreError> {
        let kept = self.table.value(PhoneFile::PERSON)?;

        Ok(kept.and_then(|text| Person::parse(&Json::parse(&text).ok()?)))
    }

    pub fn keep_person(&self, person: &Person) -> Result<(), StoreError> {
        let text = Canonical::new(&person.to_json()).into_string();
        let person = Entry::new(PhoneFile::PERSON, text.as_bytes());

        Ok(self.table.write(&[EntryWrite::Put(person)])?)
    }

    // A sign-in that came to nothing leaves no name behind, and whoever is signed in keeps theirs.
    pub fn show_only(&self, signed_in: Option<&AccountId>) -> Result<(), StoreError> {
        if self.person()?.is_none_or(|person| Some(person.account()) == signed_in) {
            return Ok(());
        }

        let key = PhoneFile::PERSON.to_vec();
        self.table.write(&[EntryWrite::Delete { key }])?;
        Ok(self.table.empty_log()?)
    }

    pub(crate) fn key_note(&self) -> Result<KeyNote, StoreError> {
        PhoneFile::key_note_in(&self.table)
    }

    pub(crate) fn keep_key_note(&self, note: &KeyNote) -> Result<(), StoreError> {
        Ok(self.table.write(&[PhoneFile::key_write(note)])?)
    }

    fn key_note_in(table: &KeyedTable) -> Result<KeyNote, StoreError> {
        let kept = table.value(PhoneFile::RESTORE_KEY)?;

        Ok(kept.map_or(KeyNote::Nothing, |note| KeyNote::parse(&note)))
    }

    fn key_write(note: &KeyNote) -> EntryWrite {
        let key = PhoneFile::RESTORE_KEY;

        match note.to_json() {
            Some(kept) => {
                let text = Canonical::new(&kept).into_string();
                EntryWrite::Put(Entry::new(key, text.as_bytes()))
            }
            None => EntryWrite::Delete { key: key.to_vec() },
        }
    }

    pub fn events(&self) -> EventQueue<'_> {
        EventQueue::new(&self.table)
    }

    // What was answered under the handle of a seat that goes from the phone whole.
    pub fn forget_seat(&self, seat: &str) -> Result<(), StoreError> {
        let kinds = [PhoneFile::COACH_SETUP, PhoneFile::KEEP_DECLINED];
        let answered = kinds.map(|kind| EntryWrite::Delete {
            key: format!("{kind}{seat}").into_bytes(),
        });

        Ok(self.table.write(&answered)?)
    }

    // What names a person and their own things goes as they leave, the room they were in, and the events of theirs that were not sent. How the phone looks stays, and so does what was answered under a seat's handle, which is there again when they return. A key of theirs may be here until the phone let go of it.
    pub fn forget_person(&self) -> Result<(), StoreError> {
        let theirs = [
            PhoneFile::PERSON,
            PhoneFile::LAST_ROOM,
            PhoneFile::LAST_ROADMAP,
            PhoneFile::ROADMAPS_ON_GRAPH,
            PhoneFile::NOTICE_ASKED_IN,
            PhoneFile::NOTICE_OFF_IN,
            PhoneFile::AI_ACCOUNT,
            PhoneFile::TALK_LET_IN,
        ];
        let mut forgotten = self.events().forgotten_person()?;
        forgotten.extend(theirs.map(|key| EntryWrite::Delete { key: key.to_vec() }));
        forgotten.push(PhoneFile::key_write(&KeyNote::Loose));

        self.table.write(&forgotten)?;
        Ok(self.table.empty_log()?)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::{env, fs, process};

    use device_kit::day::EpochMillis;
    use sync_replica::account_change::change::SignOutAnswer;
    use sync_replica::account_change::stores::StoreName;
    use sync_replica::clock::ClockReading;
    use sync_replica::model::counted::Counted;
    use sync_replica_sqlite::errors::{FileFault, OpenError};

    use super::*;
    use crate::ai_answers::{AiAnswer, AiFeature};
    use crate::event_queue::{Event, EventSeat, EventSource};
    use crate::restore_key::KeyChallenge;
    use crate::shell::Opening;

    // A folder of the test's own, which goes with it.
    struct Folder(PathBuf);

    impl Folder {
        fn new(test: &str) -> Folder {
            let folder = env::temp_dir().join(format!("device_account_{test}_{}", process::id()));
            fs::create_dir_all(&folder).unwrap();
            Folder(folder)
        }

        fn opened(&self) -> PhoneFile {
            PhoneFile::new(&DataPlace::new(&self.0, &self.0)).unwrap()
        }

        fn table(&self) -> KeyedTable {
            let place = DataPlace::new(&self.0, &self.0);
            KeyedTable::new(&place.made_store("phone").unwrap()).unwrap()
        }

        fn shell(&self) -> Shell {
            self.opened().shell().unwrap()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    // What a person chose comes with the copy, and what the old phone alone goes on with does not.
    #[test]
    fn a_file_copied_from_another_phone_keeps_what_its_person_chose_and_drops_what_was_that_phones()
    {
        let folder = Folder::new("copied");
        let source = EventSource::new("1.0.0", "7", "android-1.0.0", "test");
        let now = ClockReading::new(1_800_000_000_000, 0, "first boot");
        let opened = |phone: &PhoneFile| {
            let event = Event::new("app_opened", vec![]);
            phone.events().add(&event, &source, &now, &SystemEntropy).unwrap()
        };
        let keys = |phone: &PhoneFile| {
            let entries = phone.table.entries(b"", usize::MAX).unwrap().into_iter();
            let keys = entries.map(|entry| String::from_utf8(entry.key().to_vec()).unwrap());
            let mut beginnings: Vec<String> =
                keys.map(|key| key.split('/').take(2).collect::<Vec<&str>>().join("/")).collect();
            beginnings.dedup();
            beginnings
        };

        let old = folder.opened();
        assert_eq!(keys(&old), ["guard"]);
        let person = AccountId::new("first-account").unwrap();
        old.keep_let_in_to_talk(Some(&person)).unwrap();
        old.keep_key_note(&KeyNote::Kept(person.clone())).unwrap();
        old.keep_person(&Person::new(person, "John Doe", "john.doe@example.com")).unwrap();
        old.keep_appearance(Appearance::Dark).unwrap();
        let notice = WorkoutNotice::default().asking_in("first-workout").answered();
        old.keep_workout_notice(&notice.switched_off_in("first-workout")).unwrap();
        old.keep_shut_door(&ShutDoor::new(EpochMillis::new(1_000), "1.0.0")).unwrap();
        assert!(opened(&old));
        let before = keys(&old);
        assert_eq!(keys(&folder.opened()), before);
        drop(old);

        // The process that opens the copy first dies before the file is written, and the next one finds a copy again.
        let guard = DataPlace::new(&folder.0, &folder.0).guard("phone");
        fs::write(&guard, "the guard that the first process wrote").unwrap();
        let new = folder.opened();
        let copied = [
            "account/person",
            "account/restore_key",
            "guard",
            "shell/appearance",
        ];
        assert_eq!(keys(&new), copied);
        assert_eq!(new.key_note(), Ok(KeyNote::CameAlong));
        let kept = new.table.value(b"guard").unwrap().unwrap();
        assert_eq!(fs::read(&guard).unwrap(), kept);
        assert_eq!(new.workout_notice(), Ok(WorkoutNotice::default()));
        assert!(new.shell().unwrap().is_copied());
        assert!(!folder.shell().is_copied());

        fs::remove_file(&guard).unwrap();
        assert!(opened(&new));
        let newer = folder.opened();
        assert_eq!(keys(&newer), copied);
        assert_eq!(newer.key_note(), Ok(KeyNote::CameAlong));
        assert_ne!(newer.table.value(b"guard").unwrap().unwrap(), kept);
    }

    // It was asked on the old phone's lock screen, and nobody has answered it for this one.
    #[test]
    fn a_question_that_only_the_old_phone_asked_is_asked_anew_on_a_copy() {
        let folder = Folder::new("asked");
        let asked = WorkoutNotice::default().asking_in("first-workout");
        folder.opened().keep_workout_notice(&asked).unwrap();
        assert_eq!(folder.opened().workout_notice(), Ok(asked));

        fs::remove_file(DataPlace::new(&folder.0, &folder.0).guard("phone")).unwrap();
        assert_eq!(
            folder.opened().workout_notice(),
            Ok(WorkoutNotice::default())
        );
    }

    // A process may die before anything else looks whose name is kept, and the app may never be opened again.
    #[test]
    fn whoever_leaves_takes_their_name_and_address_out_of_the_file_at_once() {
        let folder = Folder::new("nameless");
        let john = AccountId::new("first-account").unwrap();
        let john = Person::new(john, "John Doe", "john.doe@example.com");
        folder.opened().keep_person(&john).unwrap();
        assert_eq!(folder.opened().person(), Ok(Some(john)));

        folder.opened().forget_person().unwrap();
        assert_eq!(folder.opened().person(), Ok(None));
        let place = DataPlace::new(&folder.0, &folder.0);
        let file = fs::read(place.made_store("phone").unwrap()).unwrap();
        assert!(!String::from_utf8_lossy(&file).contains("John Doe"));
    }

    #[test]
    fn the_app_opens_as_it_was_left_each_time_it_is_opened_anew() {
        let folder = Folder::new("left");
        assert_eq!(folder.shell().opening(), Opening::Introduction);
        assert_eq!(folder.shell().appearance(), Appearance::System);

        folder.opened().keep_introduction_seen().unwrap();
        assert_eq!(folder.shell().opening(), Opening::WhereToStart);

        for room in Room::all() {
            folder.opened().keep_last_room(room).unwrap();
            assert_eq!(folder.shell().opening(), Opening::InRoom(room));
        }

        for appearance in Appearance::all() {
            folder.opened().keep_appearance(appearance).unwrap();
            assert_eq!(folder.shell().appearance(), appearance);
        }
        assert_eq!(folder.shell().opening(), Opening::InRoom(Room::Roadmap));

        let last_roadmap = || folder.opened().last_roadmap();
        assert_eq!(last_roadmap(), Ok(None));
        for id in ["Original roadmap", "Second roadmap"] {
            folder.opened().keep_last_roadmap(id).unwrap();
            assert_eq!(last_roadmap(), Ok(Some(id.to_owned())));
        }
    }

    #[test]
    fn each_roadmap_left_on_its_graph_stays_there_until_it_is_turned_or_its_person_leaves() {
        let folder = Folder::new("on_graph");
        let on_graph = || folder.opened().roadmaps_on_graph().unwrap();
        let keep = |id: &str, is_on_graph: bool| {
            folder.opened().keep_roadmap_on_graph(id, is_on_graph).unwrap();
        };
        assert_eq!(on_graph(), [""; 0]);

        for id in ["Original roadmap", "Second roadmap", "Original roadmap"] {
            keep(id, true);
        }
        assert_eq!(on_graph(), ["Second roadmap", "Original roadmap"]);

        keep("Original roadmap", false);
        keep("Third roadmap", false);
        assert_eq!(on_graph(), ["Second roadmap"]);

        folder.opened().forget_person().unwrap();
        assert_eq!(on_graph(), [""; 0]);

        for unread in ["", "Second roadmap", r#"{"Second roadmap":true}"#] {
            let written = Entry::new(b"roadmap/on_graph", unread.as_bytes());
            folder.table().write(&[EntryWrite::Put(written)]).unwrap();
            assert_eq!(on_graph(), [""; 0], "{unread}");
        }
        keep("Second roadmap", true);
        assert_eq!(on_graph(), ["Second roadmap"]);
    }

    #[test]
    fn what_a_person_said_of_the_notification_of_a_workout_is_there_when_the_file_is_opened_anew() {
        let folder = Folder::new("notice");
        let kept = || folder.opened().workout_notice().unwrap();
        assert_eq!(kept(), WorkoutNotice::default());

        let asked = WorkoutNotice::default().asking_in("first-workout");
        let answered = asked.clone().answered();
        let off = answered.clone().switched_off_in("first-workout");
        let on = off.clone().switched_on();
        for notice in [asked, answered, off, on] {
            folder.opened().keep_workout_notice(&notice).unwrap();
            assert_eq!(kept(), notice);
        }
    }

    #[test]
    fn what_a_newer_build_wrote_is_read_as_none_and_stays_until_it_is_chosen_again() {
        let folder = Folder::new("newer");
        let table = folder.table();
        let newer = [
            Entry::new(b"shell/introduction", b"seen"),
            Entry::new(b"shell/appearance", b"sepia"),
            Entry::new(b"shell/last_room", &[0xff]),
            Entry::new(b"shell/corner", b"left"),
        ];
        table.write(&newer.map(EntryWrite::Put)).unwrap();

        let phone_file = folder.opened();
        assert_eq!(
            phone_file.shell(),
            Ok(Shell::new(true, Appearance::System, None, false))
        );

        phone_file.keep_appearance(Appearance::Dark).unwrap();
        assert_eq!(
            phone_file.shell(),
            Ok(Shell::new(true, Appearance::Dark, None, false))
        );
        assert_eq!(table.value(b"shell/appearance"), Ok(Some(b"dark".to_vec())));
        assert_eq!(table.value(b"shell/last_room"), Ok(Some(vec![0xff])));
        assert_eq!(table.value(b"shell/corner"), Ok(Some(b"left".to_vec())));
    }

    // These rows lie on phones from the first upload on, at this place and beside this guard. A version that names one anew, or writes it in another form, reads the old one too.
    #[test]
    fn a_file_of_the_first_version_in_a_shop_is_read_whole() {
        let folder = Folder::new("first_version");
        fs::create_dir_all(folder.0.join("stores/phone")).unwrap();
        fs::write(folder.0.join("phone.guard"), "first-guard").unwrap();
        let table = KeyedTable::new(&folder.0.join("stores/phone/phone.db")).unwrap();
        let written = [
            ("guard", "first-guard"),
            ("shell/introduction", "seen"),
            ("shell/appearance", "dark"),
            ("shell/last_room", "journal"),
            ("roadmap/last_open", "t_000000000000000a"),
            (
                "roadmap/on_graph",
                r#"["t_000000000000000a","t_000000000000000b"]"#,
            ),
            ("workout/notice_answered", "seen"),
            ("workout/notice_off_in", "first-workout"),
            (
                "ai/answers",
                r#"{"answers":{"coach":{"answer":"on","answeredAt":1000},"echoes":{"answer":"unasked","answeredAt":null},"talk":{"answer":"off","answeredAt":2000}},"givenSignedOut":["coach"],"pending":{"account":"John Doe","features":["talk"]}}"#,
            ),
            ("ai/account", "John Doe"),
            ("journal/first_echoes", "seen"),
            ("journal/ink_shown", "seen"),
            ("journal/talk_let_in", "John Doe"),
            ("journal/keep_declined/first-seat", "seen"),
            ("gym/coach_setup/first-seat", "seen"),
            (
                "account/answered_sign_out",
                r#"{"account":"John Doe","answer":"discard","counted":[{"store":"gym","work":["set:first"]}]}"#,
            ),
            (
                "account/closing",
                r#"{"account":"John Doe","stage":"asked"}"#,
            ),
            ("account/closed_until", "2000"),
            (
                "account/person",
                r#"{"account":"John Doe","email":"john.doe@example.com","name":"John"}"#,
            ),
            (
                "account/restore_key",
                r#"{"account":"John Doe","stage":"kept"}"#,
            ),
            ("events/person/account", "John Doe"),
            ("events/person/id", "first-id"),
            (
                "events/person/waiting/0000000000/first-event",
                r#"{"id":"first-event"}"#,
            ),
        ];
        let written = written.map(|(key, value)| Entry::new(key.as_bytes(), value.as_bytes()));
        table.write(&written.map(EntryWrite::Put)).unwrap();

        let phone = folder.opened();
        let john = AccountId::new("John Doe").unwrap();
        assert_eq!(
            phone.shell(),
            Ok(Shell::new(
                true,
                Appearance::Dark,
                Some(Room::Journal),
                false
            ))
        );
        assert_eq!(
            phone.last_roadmap(),
            Ok(Some("t_000000000000000a".to_owned()))
        );
        let on_graph = ["t_000000000000000a", "t_000000000000000b"].map(str::to_owned);
        assert_eq!(phone.roadmaps_on_graph(), Ok(on_graph.to_vec()));
        let notice = WorkoutNotice::default().answered().switched_off_in("first-workout");
        assert_eq!(phone.workout_notice(), Ok(notice));

        let copy = phone.ai_copy().unwrap();
        let answer = |is_on: bool, given_at: i64| AiAnswer::new(is_on, EpochMillis::new(given_at));
        assert_eq!(
            AiFeature::all().map(|feature| copy.answers().answer(feature)),
            [Some(answer(true, 1000)), Some(answer(false, 2000)), None]
        );
        let waiting = copy.writes(&john).into_iter().map(|write| (write.feature(), write.answer()));
        assert_eq!(
            waiting.collect::<Vec<(AiFeature, AiAnswer)>>(),
            [(AiFeature::Talk, answer(false, 2000))]
        );
        assert_eq!(phone.ai_account(), Ok(Some(john.clone())));

        assert_eq!(phone.introduce_echoes(), Ok(false));
        assert_eq!(phone.is_ink_shown(), Ok(true));
        assert_eq!(phone.is_let_in_to_talk(&john), Ok(true));
        assert_eq!(phone.is_keep_declined("first-seat"), Ok(true));
        assert_eq!(phone.is_coach_setup_answered("first-seat"), Ok(true));

        let counted = Counted::new(vec!["set:first".into()]);
        let counted = vec![(StoreName::new("gym"), counted)];
        let answered = AnsweredSignOut::new(john.clone(), SignOutAnswer::Discard, counted);
        assert_eq!(
            phone.answered_sign_out(),
            Ok(KeptSignOut::Answered(answered))
        );
        assert_eq!(phone.closing(), Ok(KeptClosing::Asked(john.clone())));
        assert_eq!(phone.closed_until(), Ok(Some(EpochMillis::new(2000))));
        assert_eq!(phone.key_note(), Ok(KeyNote::Kept(john.clone())));
        let batch = phone.events().batch(true, &SystemEntropy).unwrap().unwrap();
        assert_eq!(batch.seat(), &EventSeat::Person(john.clone()));
        assert_eq!(
            batch.body(),
            r#"{"events":[{"id":"first-event"}],"platform":"android","sessionKey":"first-id"}"#
        );
        let person = Person::new(john, "John", "john.doe@example.com");
        assert_eq!(phone.person(), Ok(Some(person)));
    }

    #[test]
    fn a_shut_door_outlives_the_process_and_only_the_last_answer_stands() {
        let folder = Folder::new("shut");
        let door = || folder.opened().shut_door();
        assert_eq!(door(), Ok(None));

        for answered_at in [0, 86_400_000] {
            let shut = ShutDoor::new(EpochMillis::new(answered_at), "1.0.0");
            folder.opened().keep_shut_door(&shut).unwrap();
            assert_eq!(door(), Ok(Some(shut)));
        }

        let table = folder.table();
        for unread in ["", "1", "/1.0.0", "tomorrow/1.0.0"] {
            let written = Entry::new(b"ai/shut_door", unread.as_bytes());
            table.write(&[EntryWrite::Put(written)]).unwrap();
            assert_eq!(door(), Ok(None), "{unread}");
        }
    }

    #[test]
    fn echoes_are_the_first_ones_once_on_a_phone_and_not_again_for_the_next_person() {
        let folder = Folder::new("echoes");
        let introduced = || folder.opened().introduce_echoes();
        assert_eq!(introduced(), Ok(true));
        assert_eq!(introduced(), Ok(false));

        folder.opened().forget_person().unwrap();
        assert_eq!(introduced(), Ok(false));
    }

    #[test]
    fn how_to_begin_a_journal_is_shown_once_on_a_phone_and_on_none_that_was_set_up_from_it() {
        let folder = Folder::new("ink");
        assert_eq!(folder.opened().is_ink_shown(), Ok(false));

        folder.opened().keep_ink_shown().unwrap();
        folder.opened().forget_person().unwrap();
        assert_eq!(folder.opened().is_ink_shown(), Ok(true));

        fs::remove_file(folder.0.join("phone.guard")).unwrap();
        assert_eq!(folder.opened().is_ink_shown(), Ok(true));
    }

    #[test]
    fn talk_let_in_whoever_it_let_in_last_until_it_refuses_or_they_leave() {
        let folder = Folder::new("let_in");
        let [john, jane] = ["john", "jane"].map(|account| AccountId::new(account).unwrap());
        let let_in = || {
            let phone = folder.opened();
            [&john, &jane].map(|account| phone.is_let_in_to_talk(account).unwrap())
        };
        assert_eq!(let_in(), [false, false]);

        folder.opened().keep_let_in_to_talk(Some(&john)).unwrap();
        assert_eq!(let_in(), [true, false]);
        folder.opened().keep_let_in_to_talk(Some(&jane)).unwrap();
        assert_eq!(let_in(), [false, true]);
        folder.opened().keep_let_in_to_talk(None).unwrap();
        assert_eq!(let_in(), [false, false]);

        folder.opened().keep_let_in_to_talk(Some(&john)).unwrap();
        folder.opened().forget_person().unwrap();
        assert_eq!(let_in(), [false, false]);
    }

    #[test]
    fn what_is_noted_of_a_key_outlives_the_process_and_names_nobody_who_left() {
        let folder = Folder::new("key");
        let noted = || folder.opened().key_note();
        assert_eq!(noted(), Ok(KeyNote::Nothing));

        let begun = KeyNote::Begun(KeyChallenge::new("own-words"));
        let kept = KeyNote::Kept(AccountId::new("John Doe").unwrap());
        for note in [KeyNote::CameAlong, KeyNote::Loose, begun, kept] {
            folder.opened().keep_key_note(&note).unwrap();
            assert_eq!(noted(), Ok(note));
        }

        folder.opened().forget_person().unwrap();
        let left = folder.table().value(b"account/restore_key").unwrap().unwrap();
        assert_eq!(String::from_utf8(left).unwrap(), r#"{"stage":"loose"}"#);
        folder.opened().keep_key_note(&KeyNote::Nothing).unwrap();
        assert_eq!(folder.table().value(b"account/restore_key"), Ok(None));

        // What another build wrote may be of any key, and opens nothing.
        for unread in ["", "{}", r#"{"stage":"kept"}"#, r#"{"stage":"lent"}"#] {
            let written = Entry::new(b"account/restore_key", unread.as_bytes());
            folder.table().write(&[EntryWrite::Put(written)]).unwrap();
            assert_eq!(noted(), Ok(KeyNote::Loose), "{unread}");
        }
    }

    #[test]
    fn the_setup_is_answered_for_one_seat_and_stays_so() {
        let folder = Folder::new("setup");
        let answered = |seat: &str| folder.opened().is_coach_setup_answered(seat).unwrap();
        assert!(!answered("john"));

        folder.opened().keep_coach_setup_answered("john").unwrap();

        let seats = ["john", "joh", "jane"];
        assert_eq!(seats.map(answered), [true, false, false]);
    }

    #[test]
    fn a_damaged_file_is_told_and_left_as_it_was() {
        let folder = Folder::new("damaged");
        let place = DataPlace::new(&folder.0, &folder.0);
        let file = place.made_store("phone").unwrap();
        let damaged = "Original entity ".repeat(100);
        fs::write(&file, &damaged).unwrap();

        let told = PhoneFile::new(&place).err();
        let damaged_file = OpenError::File(FileFault::Damaged { code: 26 });
        assert_eq!(told, Some(StoreError::from(damaged_file)));
        assert_eq!(fs::read_to_string(file).unwrap(), damaged);
    }
}
