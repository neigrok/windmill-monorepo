use device_kit::errors::StoreError;
use sync_core::json::Json;
use sync_replica::clock::ClockReading;
use sync_replica_sqlite::entropy::Entropy;

use crate::event_queue::{EventBatch, EventQueue, EventSeat};

// What came of a batch that there is to report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PostFault {
    // The service failed, told once until it takes a batch again.
    NotDelivered,
    // It took the batch without some of its events, which are malformed.
    Rejected,
}

// Where the batch stands that was handed out last.
#[derive(Debug, Default)]
enum LastBatch {
    #[default]
    Never,
    // Nobody knows yet what comes of it, however long that takes, and no other goes meanwhile.
    UnderWay,
    // It was answered or given up. Where it was taken, another of the same kind may follow at once.
    Ended {
        is_of_person: bool,
        at: ClockReading,
        was_taken: bool,
    },
}

// Says when the phone sends which events. Those of a person and those made signed out keep a distance in time, since two that came side by side would say that they are of one phone.
#[derive(Debug, Default)]
pub struct EventPost {
    last: LastBatch,
    is_failure_told: bool,
}

impl EventPost {
    const DISTANCE_MS: u64 = 30_000;

    pub fn new() -> EventPost {
        EventPost::default()
    }

    // What to send now, or none: nothing waits, or what waits has to wait longer.
    pub fn next(
        &mut self,
        queue: &EventQueue<'_>,
        now: &ClockReading,
        entropy: &dyn Entropy,
    ) -> Result<Option<EventBatch>, StoreError> {
        let kinds = match &self.last {
            LastBatch::Never => vec![false, true],
            LastBatch::UnderWay => vec![],
            LastBatch::Ended {
                is_of_person, at, ..
            } if EventPost::is_long_after(at, now) => vec![!is_of_person, *is_of_person],
            LastBatch::Ended {
                is_of_person,
                was_taken: true,
                ..
            } => vec![*is_of_person],
            LastBatch::Ended { .. } => vec![],
        };

        for is_of_person in kinds {
            if let Some(batch) = queue.batch(is_of_person, entropy)? {
                self.last = LastBatch::UnderWay;
                return Ok(Some(batch));
            }
        }
        Ok(None)
    }

    // What the service answered, or none where nothing came of it. A batch it did not take waits, and is sent again.
    pub fn heard(
        &mut self,
        queue: &EventQueue<'_>,
        batch: &EventBatch,
        answer: Option<(u16, &[u8])>,
        now: &ClockReading,
    ) -> Result<Option<PostFault>, StoreError> {
        let is_of_person = *batch.seat() != EventSeat::SignedOut;
        self.last = LastBatch::Ended {
            is_of_person,
            at: now.clone(),
            was_taken: false,
        };

        let Some((status, body)) = answer else {
            return Ok(None);
        };
        if status != 202 {
            let is_told = self.is_failure_told || status < 500;
            self.is_failure_told |= status >= 500;
            return Ok((!is_told).then_some(PostFault::NotDelivered));
        }

        queue.let_go(batch)?;
        self.is_failure_told = false;
        self.last = LastBatch::Ended {
            is_of_person,
            at: now.clone(),
            was_taken: true,
        };

        let taken = Json::parse(body).ok();
        let taken = taken.and_then(|taken| taken.get("accepted")?.as_number()?.safe_count());
        let is_whole = taken == u64::try_from(batch.len()).ok();
        Ok((!is_whole).then_some(PostFault::Rejected))
    }

    // By the clock that nobody sets, which goes on while the phone sleeps. One that went back after all holds nothing up.
    fn is_long_after(before: &ClockReading, now: &ClockReading) -> bool {
        let passed = now.mono().checked_sub(before.mono());
        passed.is_none_or(|passed| passed >= EventPost::DISTANCE_MS)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU8, Ordering};
    use std::{env, fs, process};

    use device_kit::store::DataPlace;
    use sync_core::id::AccountId;

    use super::*;
    use crate::event_queue::{Event, EventSource, EventValue};
    use crate::phone_file::PhoneFile;

    // Draws the same byte over and over, and the next one the next time.
    struct Counting(AtomicU8);

    impl Entropy for Counting {
        fn draw(&self, count: usize) -> Option<Vec<u8>> {
            Some(vec![self.0.fetch_add(1, Ordering::Relaxed); count])
        }
    }

    // The app of one phone, whose clock the test moves on.
    struct App {
        folder: PathBuf,
        phone: PhoneFile,
        post: EventPost,
        entropy: Counting,
        now: u64,
    }

    impl App {
        fn new(test: &str) -> App {
            let folder = env::temp_dir().join(format!("device_events_{test}_{}", process::id()));
            fs::create_dir_all(&folder).unwrap();

            App {
                phone: PhoneFile::new(&DataPlace::new(&folder, &folder)).unwrap(),
                folder,
                post: EventPost::new(),
                entropy: Counting(AtomicU8::new(1)),
                now: 1_000,
            }
        }

        fn clock(&self) -> ClockReading {
            ClockReading::new(1_800_000_000_000 + self.now, self.now, "first boot")
        }

        fn does(&self, name: &'static str) -> bool {
            let event = Event::new(name, vec![("status", EventValue::Number(426))]);
            let source = EventSource::new("1.0.0", "7", "android-1.0.0", "test");
            self.phone.events().add(&event, &source, &self.clock(), &self.entropy).unwrap()
        }

        fn signs_in(&self, account: &str) {
            let account = AccountId::new(account).unwrap();
            self.phone.events().seat(Some(&account), &self.entropy).unwrap();
        }

        fn signs_out(&self) {
            self.phone.forget_person().unwrap();
            self.phone.events().seat(None, &self.entropy).unwrap();
        }

        fn next(&mut self) -> Option<EventBatch> {
            let now = self.clock();
            self.post.next(&self.phone.events(), &now, &self.entropy).unwrap()
        }

        fn hears(&mut self, batch: &EventBatch, status: u16) -> Option<PostFault> {
            let body = format!(r#"{{"accepted":{}}}"#, batch.len());
            let answer = Some((status, body.as_bytes()));
            self.post.heard(&self.phone.events(), batch, answer, &self.clock()).unwrap()
        }

        fn gives_up(&mut self, batch: &EventBatch) {
            let now = self.clock();
            self.post.heard(&self.phone.events(), batch, None, &now).unwrap();
        }

        // Every batch that goes in ten minutes, each taken: whose it is, the first letters of its id, and what happened.
        fn sent(&mut self) -> Vec<String> {
            let mut sent = vec![];
            for _ in 0..60 {
                self.now += 10_000;
                for batch in 0.. {
                    let Some(next) = self.next() else {
                        break;
                    };
                    assert!(batch < 20, "the same events go again and again");
                    sent.push(told(&next));
                    assert_eq!(self.hears(&next, 202), None);
                }
            }
            sent
        }
    }

    impl Drop for App {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.folder);
        }
    }

    fn told(batch: &EventBatch) -> String {
        let body = Json::parse(batch.body().as_bytes()).unwrap();
        let whose = match batch.seat() {
            EventSeat::SignedOut => "nobody",
            EventSeat::Person(account) => account.as_str(),
        };
        let id = body.get("sessionKey").unwrap().as_str().unwrap();
        let events = body.get("events").unwrap().as_array().unwrap().iter();
        let names: Vec<&str> =
            events.map(|event| event.get("name").unwrap().as_str().unwrap()).collect();

        format!("{whose} by {}: {}", &id[..2], names.join(", "))
    }

    #[test]
    fn a_batch_says_what_happened_in_which_build_and_under_which_id() {
        let mut app = App::new("body");
        app.does("first_event");

        let batch = app.next().unwrap();

        let expected = concat!(
            r#"{"events":[{"clientMs":1800000001000,"id":"01010101010101010101010101010101","#,
            r#""name":"first_event","props":{"build":"7","environment":"test","#,
            r#""release":"android-1.0.0","status":426,"version":"1.0.0"}}],"#,
            r#""platform":"android","sessionKey":"02020202020202020202020202020202"}"#,
        );
        assert_eq!(batch.body(), expected);
        assert_eq!(batch.seat(), &EventSeat::SignedOut);
    }

    #[test]
    fn no_batch_joins_what_was_done_signed_out_to_an_account_or_two_people_to_each_other() {
        let mut app = App::new("people");
        app.does("before");
        app.signs_in("John Doe");
        app.does("as_john");
        app.does("as_john_too");
        let first = app.sent();

        app.does("unsent_as_john");
        app.signs_out();
        app.does("between");
        app.signs_in("Jane Doe");
        app.does("as_jane");
        let second = app.sent();

        app.signs_out();
        app.signs_in("John Doe");
        app.does("as_john_again");
        let third = app.sent();

        assert_eq!(
            first,
            [
                "nobody by 05: before",
                "John Doe by 02: as_john, as_john_too"
            ]
        );
        assert_eq!(second, ["nobody by 05: between", "Jane Doe by 08: as_jane"]);
        assert_eq!(third, ["John Doe by 0a: as_john_again"]);
    }

    #[test]
    fn whoever_is_seated_again_keeps_what_waits_and_another_finds_nothing_of_theirs() {
        let mut app = App::new("seats");
        app.signs_in("John Doe");
        app.does("as_john");
        app.signs_in("John Doe");
        let johns = app.next().unwrap();

        app.does("unsent_as_john");
        app.signs_in("Jane Doe");
        app.does("as_jane");
        app.gives_up(&johns);
        app.now += 30_000;
        let janes = app.next().unwrap();

        assert_eq!(told(&johns), "John Doe by 01: as_john");
        assert_eq!(told(&janes), "Jane Doe by 04: as_jane");
    }

    #[test]
    fn the_two_kinds_never_go_side_by_side_and_one_kind_goes_at_once() {
        let mut app = App::new("distance");
        for _ in 0..60 {
            app.does("before");
        }
        app.signs_in("John Doe");
        app.does("as_john");

        let first = app.next().unwrap();
        app.hears(&first, 202);
        let second = app.next().unwrap();
        app.hears(&second, 202);
        assert_eq!([first.len(), second.len()], [50, 10]);

        app.now += 29_999;
        assert_eq!(app.next(), None);
        app.now += 1;
        assert_eq!(
            app.next().map(|batch| told(&batch)).unwrap()[..8],
            *"John Doe"
        );
    }

    #[test]
    fn what_was_not_taken_is_sent_again_later_and_each_failure_of_the_service_is_told_once() {
        let mut app = App::new("again");
        app.does("first_event");

        let mut faults = vec![];
        for status in [429, 503, 503, 202] {
            let batch = app.next().unwrap();
            faults.push(app.hears(&batch, status));
            assert_eq!(app.next(), None);
            app.now += 30_000;
        }
        assert_eq!(faults, [None, Some(PostFault::NotDelivered), None, None]);
        assert_eq!(app.next(), None);

        app.does("second_event");
        app.does("third_event");
        let batch = app.next().unwrap();
        assert_eq!(app.hears(&batch, 503), Some(PostFault::NotDelivered));

        app.now += 30_000;
        let batch = app.next().unwrap();
        let answer = Some((202, br#"{"accepted":1}"#.as_slice()));
        let now = app.clock();
        let fault = app.post.heard(&app.phone.events(), &batch, answer, &now).unwrap();
        assert_eq!(fault, Some(PostFault::Rejected));
        assert_eq!(app.next(), None);
    }

    #[test]
    fn nothing_goes_while_a_batch_is_under_way_and_one_given_up_waits_from_then_on() {
        let mut app = App::new("under_way");
        app.does("first_event");
        let batch = app.next().unwrap();

        app.does("second_event");
        app.now += 600_000;
        assert_eq!(app.next(), None);

        app.gives_up(&batch);
        app.now += 29_999;
        assert_eq!(app.next(), None);
        app.now += 1;
        assert_eq!(
            app.next().map(|batch| told(&batch)).unwrap(),
            "nobody by 02: first_event, second_event"
        );
    }

    #[test]
    fn a_clock_that_goes_back_holds_nothing_up() {
        let mut app = App::new("clock");
        app.does("first_event");
        let batch = app.next().unwrap();
        app.gives_up(&batch);

        app.now -= 500;
        assert_eq!(app.next().map(|again| told(&again)), Some(told(&batch)));
    }

    #[test]
    fn an_answer_that_comes_after_the_person_left_takes_nothing_of_the_next_one() {
        let mut app = App::new("late");
        app.signs_in("John Doe");
        app.does("as_john");
        let late = app.next().unwrap();

        app.signs_out();
        app.signs_in("Jane Doe");
        app.does("as_jane");
        app.hears(&late, 202);

        app.now += 60_000;
        assert_eq!(
            app.next().map(|batch| told(&batch)).unwrap(),
            "Jane Doe by 03: as_jane"
        );
    }

    #[test]
    fn as_many_wait_as_the_phone_keeps_and_no_more_and_what_else_it_keeps_has_its_place() {
        let app = App::new("full");
        for _ in 0..500 {
            assert!(app.does("first_event"));
        }
        app.signs_in("John Doe");
        assert!(!app.does("one_more"));

        app.phone.keep_introduction_seen().unwrap();
        app.phone.keep_last_roadmap("Original roadmap").unwrap();
        let last_roadmap = app.phone.last_roadmap().unwrap();
        assert_eq!(last_roadmap.as_deref(), Some("Original roadmap"));
    }
}
