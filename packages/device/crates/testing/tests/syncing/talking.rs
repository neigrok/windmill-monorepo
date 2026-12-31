use std::time::Instant;

use device_account::account_desk::Standstill;
use device_account::ai_answers::AiFeature;
use device_account::event_queue::EventSource;
use device_ai::passes::PassNumber;
use device_app::account::Progress;
use device_app::talk::answers::PlanAnswer;
use device_app::talk::orders::{RequestNumber, TalkHeard, TalkOrder, TalkShown};
use product_journal::day::Day;
use product_journal::page::Page;
use sync_core::id::AccountId;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_replica::account_change::change::SignOutAnswer;

use crate::pages::Folder;
use crate::whole_phone::{Services, WholePhone};

// Talk on a whole phone, whose AI service answers what a test says.
struct Talking<'s> {
    phone: WholePhone<'s>,
    // The request that went out last, by its number and its path.
    asked: (RequestNumber, String),
    shown: TalkShown,
}

impl<'s> Talking<'s> {
    const ZONE: &'static str = "Etc/UTC";

    fn new(phone: WholePhone<'s>) -> Talking<'s> {
        Talking {
            phone,
            asked: (RequestNumber::new(0), String::new()),
            shown: TalkShown::default(),
        }
    }

    // What there is to do now, as it is printed.
    fn hear(&mut self, heard: TalkHeard<'_>) -> Vec<String> {
        let (told, turn) = self.phone.device.hear_talk(heard, Talking::ZONE);
        self.phone.follow(turn);
        self.shown = told.shown;

        for order in &told.orders {
            if let TalkOrder::Read(request) | TalkOrder::OpenDoor(request) = order {
                self.asked = (request.number(), request.path().to_owned());
            }
        }
        told.orders.iter().map(|order| format!("{order:?}")).collect()
    }

    fn press(&mut self) -> Vec<String> {
        self.hear(TalkHeard::Pressed {
            is_microphone_allowed: true,
        })
    }

    // The person has Windmill One, and all of what it pays for is left.
    fn lets_in(&mut self) -> Vec<String> {
        let allowance = self.asked.0;
        self.hear(TalkHeard::PlanRead {
            number: RequestNumber::new(allowance.value() - 1),
            answer: PlanAnswer::WindmillOne,
        });

        self.reads(&["allowances", "one_owner"])
    }

    // The last request is answered by an example of the wire.
    fn reads(&mut self, example: &[&str]) -> Vec<String> {
        let wire = include_str!("../../../../../api-contract/ai/wire/fixtures.json");
        let wire = Json::parse(wire.as_bytes()).unwrap();
        let body = example.iter().fold(&wire, |held, name| held.get(name).unwrap());
        let body = Canonical::new(body).into_string();

        self.hear(TalkHeard::Read {
            number: self.asked.0,
            pass: PassNumber::new(1),
            answer: Some((200, body.as_bytes())),
        })
    }

    fn says(&mut self, message: &str) -> Vec<String> {
        self.hear(TalkHeard::Said {
            number: self.asked.0,
            text: message,
        })
    }

    fn starts(&mut self) -> Vec<String> {
        let call = self.asked.1.split('/').nth(3).unwrap().to_owned();
        self.says(&format!(
            r#"{{"type":"started","callId":"{call}","remainingSeconds":600}}"#
        ))
    }

    // Tonight's words, as the journal shows them.
    fn tonight(&self) -> String {
        let today = self.phone.device.today(Talking::ZONE).0.unwrap().text();
        let journal = self.phone.device.journal_room().0.unwrap();

        journal.shown().page(Day::new(&today).unwrap()).document().body().to_owned()
    }

    // All that is waiting to be sent of what happened.
    fn events(&mut self) -> String {
        let source = EventSource::new("1.0.0", "1", "android-1.0.0-1", "development");
        let recorded = self.phone.device.record_talk(&source);
        self.phone.follow(recorded);

        let (batch, turn) = self.phone.device.next_events();
        self.phone.follow(turn);
        batch.map(|batch| batch.body().to_owned()).unwrap_or_default()
    }
}

#[test]
fn a_take_whose_process_is_killed_gets_its_last_words_in_the_next_one() {
    let folder = Folder::new("talk_killed");
    let services = Services::new();
    let mut talking = Talking::new(WholePhone::new(&folder, &services));
    talking.phone.signs_in("John Doe");
    talking.phone.comes_to_the_front();
    talking.phone.device.answer_ai(AiFeature::Talk, true);

    assert_eq!(talking.hear(TalkHeard::Woke), ["LetGoOfAll"]);
    assert_eq!(talking.press(), ["ReadPlan(1)", "Read(2)"]);
    assert_eq!(talking.lets_in(), ["OpenDoor(3)"]);
    assert_eq!(talking.starts(), ["OpenMicrophone"]);
    let sound = 1_000_i16.to_le_bytes().repeat(2_400);
    let heard = talking.hear(TalkHeard::Frame(sound));
    assert_eq!(heard, ["SendSound(3, 4800 bytes)"]);
    talking.says(r#"{"type":"text","turn":1,"delta":"Hel"}"#);
    assert_eq!(talking.tonight(), "");
    let taken = talking.asked.1.replace("/transcription?label=talk", "/result");
    drop(talking);

    let mut next = Talking::new(WholePhone::new(&folder, &services));
    next.phone.credentials = vec![AccountId::new("John Doe").unwrap()];
    next.phone.resumes();
    next.phone.comes_to_the_front();
    assert_eq!(next.hear(TalkHeard::RoomOpened), ["Read(1)"]);
    assert_eq!(next.asked.1, taken);
    next.reads(&["liveTerminals", "completed"]);

    assert_eq!(next.tonight(), "Hello");
    assert_eq!(next.hear(TalkHeard::RoomOpened), Vec::<String>::new());
    let events = next.events();
    assert!(events.contains("journal_talk_recovered"), "{events}");
    assert!(!events.contains("Hello"), "{events}");
}

#[test]
fn whoever_was_let_in_is_heard_from_the_touch_on_in_the_next_process_too_until_they_leave() {
    let folder = Folder::new("talk_let_in");
    let services = Services::new();
    let mut talking = Talking::new(WholePhone::new(&folder, &services));
    talking.phone.signs_in("John Doe");
    talking.phone.comes_to_the_front();
    talking.phone.device.answer_ai(AiFeature::Talk, true);
    talking.hear(TalkHeard::Woke);
    talking.press();
    talking.lets_in();
    let credentials = talking.phone.credentials.clone();
    drop(talking);

    let mut next = Talking::new(WholePhone::new(&folder, &services));
    next.phone.credentials = credentials;
    next.phone.resumes();
    next.phone.comes_to_the_front();
    let quick = ["OpenMicrophone", "ReadPlan(1)", "Read(2)"];
    assert_eq!(next.press(), quick);

    // It went as John left, though it is John who comes back.
    next.phone.leaves("John Doe");
    let left = next.phone.answers_to_leave(SignOutAnswer::Keep);
    assert_eq!(left, Progress::Stands(Standstill::Rests));
    next.phone.signs_in("John Doe");
    next.phone.comes_to_the_front();
    next.phone.device.answer_ai(AiFeature::Talk, true);
    assert_eq!(next.hear(TalkHeard::Woke), ["LetGoOfAll"]);
    assert_eq!(next.press(), ["ReadPlan(3)", "Read(4)"]);
}

#[test]
#[ignore = "it measures, and only a release build tells anything"]
fn the_time_a_tenth_of_a_second_of_sound_takes_over_the_longest_page_is_told() {
    for longest in [2_000, Page::MAX_BODY_BYTES - 2_000] {
        let folder = Folder::new(&format!("talk_measured_{longest}"));
        let services = Services::new();
        let mut talking = Talking::new(WholePhone::new(&folder, &services));
        talking.phone.signs_in("John Doe");
        talking.phone.comes_to_the_front();
        talking.phone.device.answer_ai(AiFeature::Talk, true);
        let today = talking.phone.device.today(Talking::ZONE).0.unwrap().text();
        let written = "Original entity, and a small task.\n".repeat(longest / 35);
        talking.phone.writes_over(&today, "", &written);

        talking.hear(TalkHeard::Woke);
        talking.press();
        talking.lets_in();
        talking.starts();
        talking.says(r#"{"type":"turn","turn":1,"text":"Big task"}"#);
        talking.says(r#"{"type":"text","turn":2,"delta":"Hello"}"#);
        let sound = 1_000_i16.to_le_bytes().repeat(2_400);
        let number = talking.asked.0;

        let mut frames = Vec::new();
        let mut sent = Vec::new();
        for _ in 0..300 {
            let started = Instant::now();
            let (heard, _) =
                talking.phone.device.hear_talk(TalkHeard::Frame(sound.clone()), Talking::ZONE);
            frames.push(started.elapsed());

            let started = Instant::now();
            let (left, _) = talking.phone.device.hear_talk(TalkHeard::Sent(number), Talking::ZONE);
            sent.push(started.elapsed());

            assert!(!heard.orders.is_empty() || !left.orders.is_empty());
        }

        frames.sort();
        sent.sort();
        println!(
            "over {} bytes a sound takes {:?}, the slowest of 300 {:?}, and hearing that it left {:?}",
            written.len(),
            frames[150],
            frames[299],
            sent[150]
        );
    }
}
