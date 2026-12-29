use std::mem;

use device_kit::day::EpochMillis;
use device_kit::errors::StoreError;
use sync_core::id::AccountId;
use sync_core::jcs::Canonical;
use sync_core::json::Json;

use crate::ai_answers::{AiAnswers, AiFeature, AiWrite};
use crate::phone_file::PhoneFile;

// One request to the account's door for its answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiRequest {
    account: AccountId,
    asked: Asked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    Read,
    Write(AiWrite),
}

impl AiRequest {
    // Whose credential it carries.
    pub fn account(&self) -> &AccountId {
        &self.account
    }

    pub fn path(&self) -> String {
        match self.asked {
            Asked::Read => "/v1/me/ai-services".to_owned(),
            Asked::Write(write) => format!("/v1/me/ai-services/{}", write.feature().name()),
        }
    }

    // What it puts there, or none where it only reads.
    pub fn body(&self) -> Option<String> {
        match self.asked {
            Asked::Read => None,
            Asked::Write(write) => Some(Canonical::new(&write.answer().to_json()).into_string()),
        }
    }
}

// What came of a request that there is to report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiDoorFault {
    NoAnswer,
    Refused,
    Unreadable,
}

// Carries the phone's answers to the account and the account's to the phone, a request at a time: the account's are read first, and then what waits is written.
#[derive(Debug, Default)]
pub struct AiExchange {
    is_read_owed: bool,
    // The door did not do what was asked, so it is left alone until there is a reason to try again.
    is_resting: bool,
    // What the door will not take, however often it is asked. It is not sent again in this process.
    refused: Vec<AiWrite>,
    dropped: Vec<AiFeature>,
}

impl AiExchange {
    pub fn new() -> AiExchange {
        AiExchange::default()
    }

    // The account or the network is there, perhaps again.
    pub fn read_again(&mut self) {
        self.is_read_owed = true;
        self.is_resting = false;
    }

    // Whose the answers are from now on. The phone keeps them through every change.
    pub fn seat(
        &mut self,
        phone: &PhoneFile,
        signed_in: Option<&AccountId>,
    ) -> Result<(), StoreError> {
        if phone.ai_account()?.as_ref() == signed_in {
            return Ok(());
        }

        let kept = phone.ai_copy()?;
        let Some(account) = signed_in else {
            return phone.keep_ai_seat(None, &kept);
        };
        let change = kept.signed_in(account);
        phone.keep_ai_seat(Some(account), change.copy())?;

        self.refused.clear();
        self.dropped.extend(change.dropped());
        Ok(())
    }

    // A person's answer. One that says what stands already changes nothing.
    pub fn answer(
        &mut self,
        phone: &PhoneFile,
        feature: AiFeature,
        is_on: bool,
        now: EpochMillis,
    ) -> Result<bool, StoreError> {
        let kept = phone.ai_copy()?;
        if kept.answers().answer(feature).is_some_and(|stands| stands.is_on() == is_on) {
            return Ok(false);
        }

        let account = phone.ai_account()?;
        let change = kept.answered(feature, is_on, now, account.as_ref());
        phone.keep_ai_copy(change.copy())?;

        self.is_resting = false;
        self.dropped.extend(change.dropped());
        Ok(true)
    }

    // What to ask now, or none.
    pub fn next(&self, phone: &PhoneFile) -> Result<Option<AiRequest>, StoreError> {
        if self.is_resting {
            return Ok(None);
        }
        let Some(account) = phone.ai_account()? else {
            return Ok(None);
        };
        if self.is_read_owed {
            return Ok(Some(AiRequest {
                account,
                asked: Asked::Read,
            }));
        }

        let waiting = phone.ai_copy()?.writes(&account);
        let write = waiting.into_iter().find(|write| !self.refused.contains(write));
        Ok(write.map(|write| AiRequest {
            account,
            asked: Asked::Write(write),
        }))
    }

    // What the door answered, or none where no answer came. One for somebody who has left meanwhile says nothing.
    pub fn hear(
        &mut self,
        phone: &PhoneFile,
        request: &AiRequest,
        answer: Option<(u16, &[u8])>,
    ) -> Result<Option<AiDoorFault>, StoreError> {
        if phone.ai_account()?.as_ref() != Some(&request.account) {
            return Ok(None);
        }

        // It goes on once the answer is read and kept.
        self.is_resting = true;
        let Some((status, body)) = answer else {
            return Ok(Some(AiDoorFault::NoAnswer));
        };
        if !(200..300).contains(&status) {
            if let Asked::Write(write) = request.asked
                && AiExchange::is_final(status, body)
            {
                self.refused.push(write);
                self.is_resting = false;
            }
            return Ok(Some(AiDoorFault::Refused));
        }
        let Some(held) = Json::parse(body).ok().and_then(|held| AiAnswers::parse(&held)) else {
            return Ok(Some(AiDoorFault::Unreadable));
        };

        let kept = phone.ai_copy()?;
        match request.asked {
            Asked::Read => {
                let change = kept.merged(&held, &request.account);
                phone.keep_ai_copy(change.copy())?;
                self.dropped.extend(change.dropped());
                self.is_read_owed = false;
            }
            Asked::Write(write) => {
                phone.keep_ai_copy(&kept.told(&held, write, &request.account))?;
            }
        }
        self.is_resting = false;
        Ok(None)
    }

    // The features whose answer the phone holds and the door will not take.
    pub fn refused_features(&self, phone: &PhoneFile) -> Result<Vec<AiFeature>, StoreError> {
        let Some(account) = phone.ai_account()? else {
            return Ok(Vec::new());
        };

        let waiting = phone.ai_copy()?.writes(&account);
        let refused = waiting.into_iter().filter(|write| self.refused.contains(write));
        Ok(refused.map(AiWrite::feature).collect())
    }

    // The features whose answer waited for somebody else and was let go, each told once.
    pub fn take_dropped(&mut self) -> Vec<AiFeature> {
        mem::take(&mut self.dropped)
    }

    // Whether the write itself is at fault. A door that is not there, that ended the session or that has no time says nothing of it.
    fn is_final(status: u16, body: &[u8]) -> bool {
        match status {
            401 | 408 | 429 => false,
            404 => {
                let refusal = Json::parse(body).ok();
                refusal.is_some_and(|refusal| {
                    refusal.get("code").and_then(Json::as_str) == Some("unknown-feature")
                })
            }
            _ => (400..500).contains(&status),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::path::PathBuf;
    use std::{env, fs, process};

    use sync_core::json::ObjectBuilder;
    use sync_replica_sqlite::keyed_table::{Entry, EntryWrite, KeyedTable};

    use super::*;

    // The account's door: the last answer given wins, and one that is no later than what it holds changes nothing.
    #[derive(Default)]
    struct Door {
        held: RefCell<BTreeMap<String, (String, u64)>>,
        asked: RefCell<Vec<String>>,
    }

    impl Door {
        fn hears(&self, request: &AiRequest) -> Vec<u8> {
            let account = request.account().as_str().to_owned();
            let body = request.body();
            let said = body.as_deref().map_or(String::new(), |body| format!(" {body}"));
            self.asked.borrow_mut().push(format!("{account} {}{said}", request.path()));

            if let Some(body) = body {
                let given = Json::parse(body.as_bytes()).unwrap();
                let answer = given.get("answer").unwrap().as_str().unwrap().to_owned();
                let at =
                    given.get("answeredAt").unwrap().as_number().unwrap().safe_count().unwrap();
                let place = format!("{account} {}", request.path());
                let mut held = self.held.borrow_mut();
                if held.get(&place).is_none_or(|(_, before)| *before < at) {
                    held.insert(place, (answer, at));
                }
            }

            let held = self.held.borrow();
            let answers =
                AiFeature::all().into_iter().fold(ObjectBuilder::new(), |answers, feature| {
                    let answer = match held
                        .get(&format!("{account} /v1/me/ai-services/{}", feature.name()))
                    {
                        Some((answer, at)) => {
                            ObjectBuilder::new().str("answer", answer).count("answeredAt", *at)
                        }
                        None => ObjectBuilder::new()
                            .str("answer", "unasked")
                            .json("answeredAt", Json::Null),
                    };
                    answers.json(feature.name(), answer.object())
                });
            Canonical::new(&answers.object()).into_string().into_bytes()
        }

        fn take_asked(&self) -> Vec<String> {
            self.asked.take()
        }
    }

    struct Phone {
        folder: PathBuf,
        file: PhoneFile,
        exchange: AiExchange,
    }

    impl Phone {
        fn new(test: &str) -> Phone {
            let folder =
                env::temp_dir().join(format!("device_ai_answers_{test}_{}", process::id()));
            fs::create_dir_all(&folder).unwrap();

            Phone {
                file: PhoneFile::new(&folder.join("phone.db")).unwrap(),
                folder,
                exchange: AiExchange::new(),
            }
        }

        // As a process does that starts anew.
        fn starts_again(&mut self) {
            self.file = PhoneFile::new(&self.folder.join("phone.db")).unwrap();
            self.exchange = AiExchange::new();
        }

        fn seats(&mut self, account: Option<&str>) {
            let account = account.map(|account| AccountId::new(account).unwrap());
            self.exchange.seat(&self.file, account.as_ref()).unwrap();
            self.exchange.read_again();
        }

        fn answers(&mut self, feature: AiFeature, is_on: bool, at: i64) -> bool {
            self.exchange.answer(&self.file, feature, is_on, EpochMillis::new(at)).unwrap()
        }

        fn next(&self) -> Option<AiRequest> {
            self.exchange.next(&self.file).unwrap()
        }

        fn hears(
            &mut self,
            request: &AiRequest,
            answer: Option<(u16, &[u8])>,
        ) -> Option<AiDoorFault> {
            self.exchange.hear(&self.file, request, answer).unwrap()
        }

        fn exchanges(&mut self, door: &Door) {
            while let Some(request) = self.next() {
                let answer = door.hears(&request);
                assert_eq!(self.hears(&request, Some((200, &answer))), None);
            }
        }

        fn refused_features(&self) -> Vec<AiFeature> {
            self.exchange.refused_features(&self.file).unwrap()
        }

        // Of Coach, Talk and Echoes: on, off, or never asked.
        fn stands(&self) -> [Option<bool>; 3] {
            let answers = self.file.ai_copy().unwrap().answers();
            AiFeature::all().map(|feature| Some(answers.answer(feature)?.is_on()))
        }
    }

    impl Drop for Phone {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.folder);
        }
    }

    #[test]
    fn an_answer_given_signed_out_is_sent_nowhere_until_somebody_signs_in_and_reads_theirs_first() {
        let door = Door::default();
        let mut phone = Phone::new("signed_out");
        assert!(phone.answers(AiFeature::Coach, true, 10));
        phone.exchange.read_again();
        phone.exchanges(&door);
        assert_eq!(door.take_asked(), Vec::<String>::new());

        phone.starts_again();
        assert_eq!(phone.stands(), [Some(true), None, None]);

        phone.seats(Some("John Doe"));
        phone.exchanges(&door);
        let expected = [
            "John Doe /v1/me/ai-services",
            r#"John Doe /v1/me/ai-services/coach {"answer":"on","answeredAt":10}"#,
        ];
        assert_eq!(door.take_asked(), expected);
        assert_eq!(phone.stands(), [Some(true), None, None]);
    }

    #[test]
    fn two_phones_of_one_account_that_answer_at_once_come_to_the_later_answer() {
        let door = Door::default();
        let mut first = Phone::new("first");
        let mut second = Phone::new("second");
        for phone in [&mut first, &mut second] {
            phone.seats(Some("John Doe"));
            phone.exchanges(&door);
        }

        first.answers(AiFeature::Coach, true, 20);
        second.answers(AiFeature::Coach, false, 30);
        second.answers(AiFeature::Talk, true, 30);
        second.exchanges(&door);
        first.exchanges(&door);
        assert_eq!(first.stands(), [Some(false), Some(true), None]);

        first.answers(AiFeature::Coach, true, 25);
        first.exchanges(&door);
        second.exchange.read_again();
        second.exchanges(&door);
        assert_eq!(first.stands(), [Some(true), Some(true), None]);
        assert_eq!(second.stands(), first.stands());
    }

    #[test]
    fn whoever_signs_in_next_is_asked_for_themselves_and_nothing_of_the_one_before_reaches_them() {
        let door = Door::default();
        let mut phone = Phone::new("next");
        phone.seats(Some("John Doe"));
        phone.exchanges(&door);
        phone.answers(AiFeature::Coach, true, 10);
        phone.exchanges(&door);
        phone.answers(AiFeature::Talk, true, 20);

        phone.seats(None);
        assert_eq!(phone.next(), None);
        assert_eq!(phone.stands(), [Some(true), Some(true), None]);

        phone.seats(Some("Jane Doe"));
        assert_eq!(phone.stands(), [None, None, None]);
        assert_eq!(phone.exchange.take_dropped(), [AiFeature::Talk]);
        assert_eq!(phone.exchange.take_dropped(), []);
        door.take_asked();
        phone.exchanges(&door);
        assert_eq!(door.take_asked(), ["Jane Doe /v1/me/ai-services"]);
        assert_eq!(phone.stands(), [None, None, None]);
    }

    #[test]
    fn the_same_account_at_the_next_start_keeps_its_answers_while_they_are_read() {
        let door = Door::default();
        let mut phone = Phone::new("same");
        phone.seats(Some("John Doe"));
        phone.exchanges(&door);
        phone.answers(AiFeature::Echoes, false, 10);
        phone.exchanges(&door);

        phone.starts_again();
        phone.seats(Some("John Doe"));
        assert_eq!(phone.stands(), [None, None, Some(false)]);
    }

    #[test]
    fn an_answer_that_changes_nothing_is_not_given_again() {
        let mut phone = Phone::new("again");
        phone.seats(Some("John Doe"));

        assert!(phone.answers(AiFeature::Coach, false, 10));
        assert!(!phone.answers(AiFeature::Coach, false, 20));
        assert!(phone.answers(AiFeature::Coach, true, 30));
    }

    #[test]
    fn a_door_that_fails_is_left_alone_until_there_is_a_reason_and_what_waits_is_sent_then() {
        let door = Door::default();
        let mut phone = Phone::new("fails");
        phone.seats(Some("John Doe"));
        let unasked = r#"{"answer":"unasked","answeredAt":null}"#;
        let part = format!(r#"{{"coach":{unasked},"talk":{unasked}}}"#);
        let failures = [
            (None, AiDoorFault::NoAnswer),
            (Some((401, &b""[..])), AiDoorFault::Refused),
            (Some((404, &b"<html>"[..])), AiDoorFault::Refused),
            (
                Some((404, &br#"{"code":"not-found"}"#[..])),
                AiDoorFault::Refused,
            ),
            (Some((503, &b"{}"[..])), AiDoorFault::Refused),
            (Some((200, &b"<html>"[..])), AiDoorFault::Unreadable),
            (Some((200, part.as_bytes())), AiDoorFault::Unreadable),
        ];

        for (answer, fault) in failures {
            let read = phone.next().unwrap();
            assert_eq!(phone.hears(&read, answer), Some(fault));
            assert_eq!(phone.next(), None);
            phone.exchange.read_again();
        }

        phone.exchanges(&door);
        phone.answers(AiFeature::Coach, true, 10);
        for (answer, fault) in failures {
            let write = phone.next().unwrap();
            assert_eq!(phone.hears(&write, answer), Some(fault));
            assert_eq!(phone.next(), None);
            phone.exchange.read_again();
            let read = phone.next().unwrap();
            let held = door.hears(&read);
            phone.hears(&read, Some((200, &held)));
        }
        let write = phone.next().unwrap();
        phone.hears(&write, None);
        phone.answers(AiFeature::Talk, true, 20);
        assert_eq!(phone.next(), Some(write));

        phone.exchanges(&door);
        let expected = r#"John Doe /v1/me/ai-services/talk {"answer":"on","answeredAt":20}"#;
        assert_eq!(door.take_asked().last().map(String::as_str), Some(expected));
    }

    #[test]
    fn an_answer_the_door_will_not_take_holds_up_no_other_and_goes_again_with_the_next_process() {
        let door = Door::default();
        let mut phone = Phone::new("refused");
        phone.seats(Some("John Doe"));
        phone.exchanges(&door);
        phone.answers(AiFeature::Coach, true, 10);
        phone.answers(AiFeature::Talk, true, 10);

        let coach = phone.next().unwrap();
        let unknown = br#"{"error":"no such feature","code":"unknown-feature"}"#;
        assert_eq!(
            phone.hears(&coach, Some((404, unknown))),
            Some(AiDoorFault::Refused)
        );
        let talk = phone.next().unwrap();
        assert_eq!(talk.path(), "/v1/me/ai-services/talk");
        assert_eq!(
            phone.hears(&talk, Some((400, b"{}"))),
            Some(AiDoorFault::Refused)
        );
        assert_eq!(phone.next(), None);
        assert_eq!(phone.stands(), [Some(true), Some(true), None]);
        assert_eq!(
            phone.refused_features(),
            [AiFeature::Coach, AiFeature::Talk]
        );

        phone.starts_again();
        assert_eq!(phone.next(), Some(coach));
    }

    #[test]
    fn a_feature_turned_off_that_the_door_refuses_stays_off_and_is_named_until_it_is_answered_again()
     {
        let door = Door::default();
        let mut phone = Phone::new("turned_off");
        phone.seats(Some("John Doe"));
        phone.exchanges(&door);
        phone.answers(AiFeature::Coach, true, 10);
        phone.exchanges(&door);

        phone.answers(AiFeature::Coach, false, 20);
        assert_eq!(phone.refused_features(), []);
        let off = phone.next().unwrap();
        phone.hears(&off, Some((400, b"{}")));
        phone.exchange.read_again();
        phone.exchanges(&door);
        assert_eq!(phone.stands(), [Some(false), None, None]);
        assert_eq!(phone.refused_features(), [AiFeature::Coach]);

        phone.answers(AiFeature::Coach, true, 30);
        phone.answers(AiFeature::Coach, false, 40);
        phone.exchanges(&door);
        assert_eq!(phone.refused_features(), []);

        phone.answers(AiFeature::Coach, true, 50);
        let on = phone.next().unwrap();
        phone.hears(&on, Some((400, b"{}")));
        phone.seats(None);
        assert_eq!(phone.refused_features(), []);
    }

    #[test]
    fn an_answer_that_comes_after_its_person_has_left_changes_nothing() {
        let door = Door::default();
        let mut elsewhere = Phone::new("elsewhere");
        elsewhere.seats(Some("John Doe"));
        elsewhere.answers(AiFeature::Coach, true, 10);
        elsewhere.exchanges(&door);

        let mut phone = Phone::new("left");
        phone.seats(Some("John Doe"));
        let read = phone.next().unwrap();
        let answer = door.hears(&read);
        phone.seats(Some("Jane Doe"));

        assert_eq!(phone.hears(&read, Some((200, &answer))), None);
        assert_eq!(phone.stands(), [None, None, None]);
        assert_eq!(phone.next().unwrap().account().as_str(), "Jane Doe");
    }

    #[test]
    fn a_feature_answered_again_while_its_write_is_on_its_way_is_sent_again() {
        let door = Door::default();
        let mut phone = Phone::new("meanwhile");
        phone.seats(Some("John Doe"));
        phone.exchanges(&door);
        phone.answers(AiFeature::Coach, true, 10);

        let first = phone.next().unwrap();
        let reply = door.hears(&first);
        phone.answers(AiFeature::Coach, false, 20);
        phone.hears(&first, Some((200, &reply)));
        phone.exchanges(&door);

        assert_eq!(phone.stands(), [Some(false), None, None]);
        let expected = r#"John Doe /v1/me/ai-services/coach {"answer":"off","answeredAt":20}"#;
        assert_eq!(door.take_asked().last().map(String::as_str), Some(expected));
    }

    // Nothing decides for a person in the place of an answer that cannot be read.
    #[test]
    fn answers_that_cannot_be_read_are_none() {
        let mut phone = Phone::new("unreadable");
        phone.answers(AiFeature::Coach, true, 10);

        let table = KeyedTable::new(&phone.folder.join("phone.db")).unwrap();
        for unread in ["", "{}", "on"] {
            let kept = Entry::new(b"ai/answers", unread.as_bytes());
            table.write(&[EntryWrite::Put(kept)]).unwrap();
            assert_eq!(phone.stands(), [None, None, None], "{unread}");
        }
    }
}
