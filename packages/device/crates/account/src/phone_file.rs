use std::path::Path;

use device_kit::day::EpochMillis;
use device_kit::errors::StoreError;
use sync_core::id::AccountId;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_replica::account_change::answered_sign_out::AnsweredSignOut;
use sync_replica_sqlite::keyed_table::{Entry, EntryWrite, KeyedTable};

use crate::ai_answers::AiPhoneCopy;
use crate::closing::KeptClosing;
use crate::event_queue::EventQueue;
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
}

impl PhoneFile {
    // Every key of the shell begins so, and one reading takes them all.
    const SHELL: &'static [u8] = b"shell/";
    const INTRODUCTION: &'static [u8] = b"shell/introduction";
    const APPEARANCE: &'static [u8] = b"shell/appearance";
    const LAST_ROOM: &'static [u8] = b"shell/last_room";

    const LAST_ROADMAP: &'static [u8] = b"roadmap/last_open";

    const NOTICE_ASKED_IN: &'static [u8] = b"workout/notice_asked_in";
    const NOTICE_ANSWERED: &'static [u8] = b"workout/notice_answered";
    const NOTICE_OFF_IN: &'static [u8] = b"workout/notice_off_in";

    const AI_ANSWERS: &'static [u8] = b"ai/answers";
    const AI_ACCOUNT: &'static [u8] = b"ai/account";
    const SHUT_DOOR: &'static [u8] = b"ai/shut_door";

    const FIRST_ECHOES: &'static [u8] = b"journal/first_echoes";

    // One row for each seat: the handle of its replica follows.
    const COACH_SETUP: &'static str = "gym/coach_setup/";
    const KEEP_DECLINED: &'static str = "journal/keep_declined/";

    const ANSWERED_SIGN_OUT: &'static [u8] = b"account/answered_sign_out";
    const CLOSING: &'static [u8] = b"account/closing";
    const CLOSED_UNTIL: &'static [u8] = b"account/closed_until";

    const SEEN: &'static [u8] = b"seen";

    pub fn new(path: &Path) -> Result<PhoneFile, StoreError> {
        let table = KeyedTable::new(path)?;

        Ok(PhoneFile { table })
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

    // What names a person's own things goes as they leave, the room they were in, and the events of theirs that were not sent. How the phone looks stays, and so does what was answered under a seat's handle, which is there again when they return.
    pub fn forget_person(&self) -> Result<(), StoreError> {
        let theirs = [
            PhoneFile::LAST_ROOM,
            PhoneFile::LAST_ROADMAP,
            PhoneFile::NOTICE_ASKED_IN,
            PhoneFile::NOTICE_OFF_IN,
            PhoneFile::AI_ACCOUNT,
        ];
        let mut forgotten = self.events().forgotten_person()?;
        forgotten.extend(theirs.map(|key| EntryWrite::Delete { key: key.to_vec() }));

        self.table.write(&forgotten)?;
        Ok(self.table.empty_log()?)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::{env, fs, process};

    use device_kit::day::EpochMillis;
    use sync_replica_sqlite::errors::{FileFault, OpenError};

    use super::*;
    use crate::shell::Opening;

    // A folder of the test's own, which goes with it.
    struct Folder(PathBuf);

    impl Folder {
        fn new(test: &str) -> Folder {
            let folder = env::temp_dir().join(format!("device_account_{test}_{}", process::id()));
            fs::create_dir_all(&folder).unwrap();
            Folder(folder)
        }

        fn file(&self) -> PathBuf {
            self.0.join("phone.db")
        }

        fn shell(&self) -> Shell {
            PhoneFile::new(&self.file()).unwrap().shell().unwrap()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_app_opens_as_it_was_left_each_time_it_is_opened_anew() {
        let folder = Folder::new("left");
        assert_eq!(folder.shell().opening(), Opening::Introduction);
        assert_eq!(folder.shell().appearance(), Appearance::System);

        PhoneFile::new(&folder.file()).unwrap().keep_introduction_seen().unwrap();
        assert_eq!(folder.shell().opening(), Opening::WhereToStart);

        for room in Room::all() {
            PhoneFile::new(&folder.file()).unwrap().keep_last_room(room).unwrap();
            assert_eq!(folder.shell().opening(), Opening::InRoom(room));
        }

        for appearance in Appearance::all() {
            PhoneFile::new(&folder.file()).unwrap().keep_appearance(appearance).unwrap();
            assert_eq!(folder.shell().appearance(), appearance);
        }
        assert_eq!(folder.shell().opening(), Opening::InRoom(Room::Roadmap));

        let last_roadmap = || PhoneFile::new(&folder.file()).unwrap().last_roadmap();
        assert_eq!(last_roadmap(), Ok(None));
        for id in ["Original roadmap", "Second roadmap"] {
            PhoneFile::new(&folder.file()).unwrap().keep_last_roadmap(id).unwrap();
            assert_eq!(last_roadmap(), Ok(Some(id.to_owned())));
        }
    }

    #[test]
    fn what_a_person_said_of_the_notification_of_a_workout_is_there_when_the_file_is_opened_anew() {
        let folder = Folder::new("notice");
        let kept = || PhoneFile::new(&folder.file()).unwrap().workout_notice().unwrap();
        assert_eq!(kept(), WorkoutNotice::default());

        let asked = WorkoutNotice::default().asking_in("first-workout");
        let answered = asked.clone().answered();
        let off = answered.clone().switched_off_in("first-workout");
        let on = off.clone().switched_on();
        for notice in [asked, answered, off, on] {
            PhoneFile::new(&folder.file()).unwrap().keep_workout_notice(&notice).unwrap();
            assert_eq!(kept(), notice);
        }
    }

    #[test]
    fn what_a_newer_build_wrote_is_read_as_none_and_stays_until_it_is_chosen_again() {
        let folder = Folder::new("newer");
        let table = KeyedTable::new(&folder.file()).unwrap();
        let newer = [
            Entry::new(b"shell/introduction", b"seen"),
            Entry::new(b"shell/appearance", b"sepia"),
            Entry::new(b"shell/last_room", &[0xff]),
            Entry::new(b"shell/corner", b"left"),
        ];
        table.write(&newer.map(EntryWrite::Put)).unwrap();

        let phone_file = PhoneFile::new(&folder.file()).unwrap();
        assert_eq!(
            phone_file.shell(),
            Ok(Shell::new(true, Appearance::System, None))
        );

        phone_file.keep_appearance(Appearance::Dark).unwrap();
        assert_eq!(
            phone_file.shell(),
            Ok(Shell::new(true, Appearance::Dark, None))
        );
        assert_eq!(table.value(b"shell/appearance"), Ok(Some(b"dark".to_vec())));
        assert_eq!(table.value(b"shell/last_room"), Ok(Some(vec![0xff])));
        assert_eq!(table.value(b"shell/corner"), Ok(Some(b"left".to_vec())));
    }

    #[test]
    fn a_shut_door_outlives_the_process_and_only_the_last_answer_stands() {
        let folder = Folder::new("shut");
        let door = || PhoneFile::new(&folder.file()).unwrap().shut_door();
        assert_eq!(door(), Ok(None));

        for answered_at in [0, 86_400_000] {
            let shut = ShutDoor::new(EpochMillis::new(answered_at), "1.0.0");
            PhoneFile::new(&folder.file()).unwrap().keep_shut_door(&shut).unwrap();
            assert_eq!(door(), Ok(Some(shut)));
        }

        let table = KeyedTable::new(&folder.file()).unwrap();
        for unread in ["", "1", "/1.0.0", "tomorrow/1.0.0"] {
            let written = Entry::new(b"ai/shut_door", unread.as_bytes());
            table.write(&[EntryWrite::Put(written)]).unwrap();
            assert_eq!(door(), Ok(None), "{unread}");
        }
    }

    #[test]
    fn echoes_are_the_first_ones_once_on_a_phone_and_not_again_for_the_next_person() {
        let folder = Folder::new("echoes");
        let introduced = || PhoneFile::new(&folder.file()).unwrap().introduce_echoes();
        assert_eq!(introduced(), Ok(true));
        assert_eq!(introduced(), Ok(false));

        PhoneFile::new(&folder.file()).unwrap().forget_person().unwrap();
        assert_eq!(introduced(), Ok(false));
    }

    #[test]
    fn the_setup_is_answered_for_one_seat_and_stays_so() {
        let folder = Folder::new("setup");
        let answered = |seat: &str| {
            PhoneFile::new(&folder.file()).unwrap().is_coach_setup_answered(seat).unwrap()
        };
        assert!(!answered("john"));

        PhoneFile::new(&folder.file()).unwrap().keep_coach_setup_answered("john").unwrap();

        let seats = ["john", "joh", "jane"];
        assert_eq!(seats.map(answered), [true, false, false]);
    }

    #[test]
    fn a_damaged_file_is_told_and_left_as_it_was() {
        let folder = Folder::new("damaged");
        let damaged = "Original entity ".repeat(100);
        fs::write(folder.file(), &damaged).unwrap();

        let told = PhoneFile::new(&folder.file()).err();
        let damaged_file = OpenError::File(FileFault::Damaged { code: 26 });
        assert_eq!(told, Some(StoreError::from(damaged_file)));
        assert_eq!(fs::read_to_string(folder.file()).unwrap(), damaged);
    }
}
