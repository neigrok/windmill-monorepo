use std::fs;
use std::time::Instant;

use device_app::turn::Lane;
use device_coach::asked::ChatDraft;
use device_gym::coach::records::act::CoachAct;
use device_gym::coach::records::chat::Chat;
use device_gym::coach::records::end_turn::EndTurn;
use device_gym::coach::records::keep_chat_draft::KeepChatDraft;
use device_gym::coach::records::open_turn::{OpenTurn, OpenedRecords};
use device_gym::coach::records::show_text::ShowText;
use device_gym::gym::Gym;
use device_gym::picture::Reading;
use device_kit::acts::Outcome;
use device_kit::store::DataPlace;
use product_gym::coach::MessageState;
use product_gym::ids::{MessageId, ThreadId};
use product_gym::time::EpochMillis;
use rusqlite::Connection;
use sync_replica::clock::ClockReading;
use sync_replica::instance::presence::Presence;
use sync_replica::model::replica_meta::Binding;
use sync_replica_sqlite::function::WritePlan;

use crate::pages::Folder;
use crate::whole_phone::{Services, WholePhone};

// Coach's room over the gym of a folder, by an engine of its own as another process has one, and a second later at each act.
struct Room {
    gym: Gym,
    whose: Option<Binding>,
    now: u64,
}

impl Room {
    fn new(folder: &Folder, hour: u64) -> Room {
        let gym = gym(folder);
        let whose = gym.notes().unwrap().into_parts().0.unwrap().binding().cloned();

        Room {
            gym,
            whose,
            now: 1_790_000_000_000 + hour * 3_600_000,
        }
    }

    fn acts<A: CoachAct>(&mut self, act: A) -> A::Made
    where
        A::Made: Clone,
    {
        self.now += 1000;
        let moment = ClockReading::new(self.now, 1000, "first boot");
        let plan = WritePlan::new(self.whose.clone(), moment);

        match self.gym.coach_act(plan, act).unwrap().outcome() {
            Outcome::Done(made) => made,
            Outcome::Refused(never) => match never {},
            Outcome::NotTaken(_) | Outcome::Unreadable(_) => panic!("it was not made"),
        }
    }

    fn types(&mut self, chat: &Chat, words: &str) {
        let draft = ChatDraft::new(words.to_owned(), None);
        self.acts(KeepChatDraft::new(chat.clone(), draft, None));
    }

    fn opens(&mut self, chat: &Chat) -> OpenedRecords {
        self.acts(OpenTurn::new(chat.clone())).unwrap()
    }

    fn ends(&mut self, opened: &OpenedRecords, words: &str) {
        let answer = opened.ids().answer().clone();
        let end = EndTurn::new(answer, MessageState::Completed).with_answer(words, false);
        self.acts(end).unwrap();
    }

    // A question and its whole answer.
    fn talks(&mut self, chat: &Chat, question: &str, answer: &str) -> ThreadId {
        self.types(chat, question);
        let opened = self.opens(chat);
        self.ends(&opened, answer);

        opened.ids().thread().clone()
    }

    // A conversation of so many messages, half of them Coach's.
    fn talks_long(&mut self, messages: usize) -> ThreadId {
        let answer = "Big answer. ".repeat(100);
        let thread = self.talks(&Chat::New, "Big question?", &answer);
        for _ in 1..messages / 2 {
            self.talks(&Chat::In(thread.clone()), "Big question?", &answer);
        }

        thread
    }

    fn shows(&mut self, answer: &MessageId, words: &str) {
        self.acts(ShowText::new(answer.clone(), words)).unwrap();
    }

    fn draws(&self, thread: &ThreadId) -> Option<usize> {
        drawn_count(&self.gym, thread, self.now)
    }
}

fn gym(folder: &Folder) -> Gym {
    let place = DataPlace::new(folder.path(), folder.path());

    Gym::new(&place, Presence::new(true)).unwrap()
}

// How many messages a conversation holds, with the window a screen opens on drawn. None where the store cannot be read.
fn drawn_count(gym: &Gym, thread: &ThreadId, now: u64) -> Option<usize> {
    let drawn = gym.conversation(thread, EpochMillis::new(now)).ok()?;
    let conversation = drawn.into_parts().0.ok()?;
    let count = conversation.shown().count();
    conversation.shown().window(count.saturating_sub(16), 16).ok()?;

    Some(count)
}

fn store(folder: &Folder) -> Connection {
    let place = DataPlace::new(folder.path(), folder.path());

    Connection::open(place.store("gym")).unwrap()
}

// Each record with a said answer in it is torn once, beneath a room that drew it. The same torn store beneath a new room shows that whoever reads it meets it: its conversation is not drawn, or the received copy is let go to be fetched anew.
fn assert_an_answer_grows_without_the_messages_before_it(folder: &Folder, thread: &ThreadId) {
    let store = store(folder);
    let mut room = Room::new(folder, 1);
    let chat = Chat::In(thread.clone());
    room.types(&chat, "Small question?");
    let answer = room.opens(&chat).ids().answer().clone();
    let mut words = "Bench press.".to_owned();

    let said = "SELECT place, value FROM body WHERE instr(value, CAST('Big answer.' AS BLOB)) > 0";
    let mut said = store.prepare(said).unwrap();
    let said = said.query_map([], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
    let said: Vec<(Vec<u8>, Vec<u8>)> = said.map(Result::unwrap).collect();
    assert_eq!(said.len(), 5);

    let tear = "UPDATE body SET value = CAST('Dear diary' AS BLOB) WHERE place = ?1";
    let torn = "SELECT count(*) FROM body WHERE place = ?1 AND value = CAST('Dear diary' AS BLOB)";
    for (number, (place_of, value)) in said.iter().enumerate() {
        assert_eq!(room.draws(thread), Some(12));
        assert_eq!(store.execute(tear, [place_of]).unwrap(), 1);
        let copied = Folder::new(&format!("long_conversation_copy_{number}"));
        let copy = DataPlace::new(copied.path(), copied.path()).store("gym");
        fs::create_dir_all(copy.parent().unwrap()).unwrap();
        store.execute("VACUUM INTO ?1", [copy.to_str().unwrap()]).unwrap();

        words.push_str(" Small task.");
        room.shows(&answer, &words);
        assert_eq!(room.draws(thread), Some(12));
        let is_torn: i64 = store.query_row(torn, [place_of], |row| row.get(0)).unwrap();
        assert_eq!(is_torn, 1);

        let read_anew = drawn_count(&gym(&copied), thread, room.now);
        assert_ne!(read_anew, Some(12));

        let mend = "UPDATE body SET value = ?2 WHERE place = ?1";
        assert_eq!(store.execute(mend, (place_of, value)).unwrap(), 1);
    }
}

#[test]
fn an_answer_grows_without_reading_the_messages_before_it_again() {
    let folder = Folder::new("long_conversation_here");
    let thread = Room::new(&folder, 0).talks_long(10);

    assert_an_answer_grows_without_the_messages_before_it(&folder, &thread);
}

#[test]
fn an_answer_grows_without_reading_the_messages_its_account_holds_again() {
    let services = Services::new();
    let folder = Folder::new("long_conversation_sent");
    let mut phone = WholePhone::new(&folder, &services);
    phone.comes_to_the_front();
    let thread = Room::new(&folder, 0).talks_long(10);
    phone.signs_in("John Doe");
    phone.comes_to_the_front();
    assert!(services.counts(Lane::Gym).contains(&"message 10".to_owned()));

    assert_an_answer_grows_without_the_messages_before_it(&folder, &thread);
}

#[test]
fn a_question_goes_out_with_what_was_said_since_its_conversation_was_drawn() {
    let services = Services::new();
    let here = Folder::new("long_conversation_question");
    let elsewhere = Folder::new("long_conversation_elsewhere");
    let mut phone = WholePhone::new(&here, &services);
    phone.comes_to_the_front();
    let thread = Room::new(&here, 0).talks(&Chat::New, "Big question?", "Big answer.");
    let chat = Chat::In(thread.clone());
    Room::new(&here, 0).talks(&Chat::New, "Other question?", "Other answer.");
    phone.signs_in("John Doe");
    phone.comes_to_the_front();

    let mut room = Room::new(&here, 2);
    assert_eq!(room.draws(&thread), Some(2));
    Room::new(&here, 1).talks(&chat, "Beside it?", "Beside it.");
    room.types(&chat, "Small question?");
    let opened = room.opens(&chat);
    assert_eq!(
        earlier(&opened),
        ["Big question?", "Big answer.", "Beside it?", "Beside it."]
    );

    room.ends(&opened, "Small answer.");
    phone.comes_to_the_front();
    let mut other = WholePhone::new(&elsewhere, &services);
    other.signs_in("John Doe");
    other.comes_to_the_front();
    Room::new(&elsewhere, 3).talks(&chat, "Elsewhere?", "Elsewhere.");
    other.comes_to_the_front();

    let mut room = Room::new(&here, 4);
    assert_eq!(room.draws(&thread), Some(6));
    phone.comes_to_the_front();
    room.types(&chat, "Last question?");
    let opened = room.opens(&chat);
    assert_eq!(
        earlier(&opened)[4..],
        [
            "Small question?",
            "Small answer.",
            "Elsewhere?",
            "Elsewhere."
        ]
    );
}

fn earlier(opened: &OpenedRecords) -> Vec<&str> {
    opened.earlier().iter().map(|line| line.message().text()).collect()
}

fn told<T>(what: &str, mut act: impl FnMut() -> T) -> T {
    let started = Instant::now();
    let made = act();
    println!("  {what}: {:?}", started.elapsed());
    made
}

#[test]
#[ignore = "it measures, and only a release build tells anything"]
fn the_time_a_long_conversation_takes_beside_a_year_of_the_gym_is_told() {
    for (is_signed_in, messages, others) in [
        (true, 200, 0),
        (true, 200, 9),
        (true, 2000, 0),
        (false, 200, 0),
        (false, 200, 9),
        (false, 2000, 0),
    ] {
        println!("{messages} messages beside {others} conversations, signed in: {is_signed_in}");
        let services = Services::new();
        let folder = Folder::new(&format!("long_{messages}_{others}_{is_signed_in}"));
        let mut phone = WholePhone::new(&folder, &services);
        phone.makes_routine("Big day");
        for _ in 0..300 {
            phone.starts_workout("Big day");
            for _ in 0..20 {
                phone.logs_set();
            }
            phone.finishes_workout();
        }

        let mut room = Room::new(&folder, 0);
        for _ in 0..others {
            room.talks_long(200);
        }
        let thread = room.talks_long(messages);
        if is_signed_in {
            phone.signs_in("John Doe");
            phone.comes_to_the_front();
        }

        let mut room = Room::new(&folder, 1000);
        for opened in ["opened first", "opened again"] {
            let count = told(opened, || room.draws(&thread));
            assert_eq!(count, Some(messages));
        }
        let chat = Chat::In(thread.clone());
        told("a letter typed", || room.types(&chat, "Big question?"));
        let opened = told("a question asked", || room.opens(&chat));
        let answer = opened.ids().answer().clone();
        for seconds in 1..=3 {
            let words = "Bench press. ".repeat(10 * seconds);
            told("a second of the answer kept", || {
                room.shows(&answer, &words)
            });
            told("and drawn", || room.draws(&thread));
            told("the gym beside it", || {
                room.gym.picture(EpochMillis::new(room.now), Reading::Whole).unwrap()
            });
        }
        told("the history", || {
            room.gym.conversations(EpochMillis::new(room.now)).unwrap()
        });
    }
}
