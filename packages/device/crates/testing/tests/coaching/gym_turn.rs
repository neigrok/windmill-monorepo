use std::sync::Arc;
use std::thread;
use std::time::Duration;

use device_ai::passes::PassSeat;
use device_ai::refusals::CallRefusal;
use device_ai::wire::request::Method;
use device_app::coach_turn::{CoachTurn, TurnNext};
use device_app::turn::{End, Lane, Turn};
use device_coach::end::{AnswerStanding, TurnOver};
use device_gym::coach::records::chat::Chat;
use device_gym::coach::room::conversation::RoomMessage;

use crate::desk::go_on;
use crate::kills::{Folder, hear_reply};
use crate::process::{Process, answer, call, sent};
use crate::wire::{self, Reply};

impl Process {
    fn types(&self, words: &str) {
        let field = self.0.gym_question(Chat::New).0.unwrap();
        let kept = self.0.keep_gym_question(&field, words.to_owned(), None);

        assert_eq!(kept.end(), &End::Done(()));
    }

    fn ask(&self) -> Option<Arc<CoachTurn>> {
        let field = self.0.gym_question(Chat::New).0.unwrap();
        let (coach, turn) = self.0.ask_gym_coach(&field, PassSeat::Installation);

        assert_eq!(turn, Turn::default());
        coach
    }

    fn take_up(&self) -> Option<Arc<CoachTurn>> {
        let (coach, turn) = self.0.take_up_gym_coach(PassSeat::Installation);

        assert_eq!(turn, Turn::default());
        coach
    }

    // Every conversation, the newest first, as it is read: what is said in each, and how each answer stands.
    fn conversations(&self) -> Vec<Vec<String>> {
        let list = self.0.gym_conversations().0.unwrap();
        let rows = list.shown().window(0, 5).unwrap().into_iter();

        rows.map(|row| {
            let read = self.0.gym_conversation(row.thread().id().clone()).0.unwrap();
            let messages = read.shown().window(0, 9).unwrap().into_iter();
            let told = messages.map(|message| match message {
                RoomMessage::Question(question) => question.message().text().to_owned(),
                RoomMessage::Answer(answer) => {
                    let text = answer.message().message().text().to_owned();
                    let standing = match answer.standing() {
                        AnswerStanding::Whole => "whole",
                        AnswerStanding::Interrupted => "interrupted",
                        AnswerStanding::Working(_) => "working",
                        AnswerStanding::CutShort
                        | AnswerStanding::WorkingElsewhere
                        | AnswerStanding::Declined
                        | AnswerStanding::Failed
                        | AnswerStanding::Stopped => unreachable!("no turn here ends so"),
                    };
                    format!("{standing}: {text}")
                }
            });
            told.collect()
        })
        .collect()
    }

    fn newest_conversation(&self) -> String {
        let list = self.0.gym_conversations().0.unwrap();
        let [row] = &list.shown().window(0, 1).unwrap()[..] else {
            panic!("a question was asked");
        };

        row.thread().id().as_str().to_owned()
    }

    fn notes(&self) -> Vec<String> {
        let notes = self.0.notes().0.unwrap();

        notes.shown().all().iter().map(|note| note.title().as_str().to_owned()).collect()
    }
}

#[test]
fn our_figures_of_a_turn_hold_no_word_that_the_model_made_up() {
    let folder = Folder::new("gym_figures");
    let process = Process::new(&folder);
    go_on(&process.take_up().unwrap());
    process.types("Big task?");
    let turn = process.ask().unwrap();

    let calls = r#"{"toolCall":{"id":"one","name":"read_minds","input":{}}},{"toolCall":{"id":"two","name":"save_note","input":{"id":"note_1","title":"","body":"Big words"}}}"#;
    let calls = answer(&sent(&turn), &["One "], "tool_calls", calls);
    hear_reply(&turn, Reply::Events(calls), || {});
    sent(&turn);
    hear_reply(&turn, Reply::Refused(CallRefusal::SubjectExhausted), || {});
    go_on(&turn);

    assert_eq!(
        process.figures(&turn),
        [
            r#"coach_ability: name "unoffered", outcome "not-offered""#,
            r#"coach_ability: name "save_note", outcome "invalid-arguments""#,
            r#"coach_turn: ability_calls 1, answer_bytes 4, code "subject_exhausted", refusals 1, rounds 2, seat "anon", state "failed", truncated "false""#,
        ]
    );
}

#[test]
fn a_question_to_the_gyms_coach_is_answered_over_its_real_store_and_found_again_after_a_kill() {
    let folder = Folder::new("gym_turn");
    let process = Process::new(&folder);
    assert!(process.ask().is_none());
    let nothing_left = process.take_up().unwrap();
    assert!(matches!(
        go_on(&nothing_left),
        TurnNext::Over(TurnOver::Gone)
    ));

    // What a turn writes is on its way by itself, though the gym had nothing left to do.
    process.types("Big task?");
    while process.0.step(Lane::Gym).more() == [Lane::Gym] {}
    let turn = process.ask().unwrap();
    assert_eq!(turn.conversation(), None);
    let opened = turn.step();
    assert_eq!(
        (opened.changed(), opened.more()),
        (&[Lane::Gym][..], &[Lane::Gym][..])
    );
    assert_eq!(turn.conversation(), Some(process.newest_conversation()));
    let first = sent(&turn);
    assert!(String::from_utf8_lossy(first.body()).contains("Big task?"));
    let note = r#"{"toolCall":{"id":"one","name":"save_note","input":{"id":"note_1","title":"Big note","body":"Big words"}}}"#;
    let calls = answer(&first, &["One "], "tool_calls", note);
    hear_reply(&turn, Reply::Events(calls), || {});
    let second = sent(&turn);
    assert_ne!(first.path(), second.path());
    let end = answer(&second, &["two"], "completed", r#"{"text":"two"}"#);
    hear_reply(&turn, Reply::Events(end), || {});

    let over = go_on(&turn);
    assert!(matches!(over, TurnNext::Over(TurnOver::Recorded(_))));
    assert_eq!(process.conversations(), [["Big task?", "whole: One two"]]);
    assert_eq!(process.notes(), ["Big note"]);
    assert_eq!(
        process.figures(&turn),
        [
            r#"coach_ability: name "save_note", outcome "ok""#,
            r#"coach_turn: ability_calls 1, answer_bytes 7, refusals 0, rounds 2, seat "anon", state "completed", truncated "false""#,
        ]
    );
    assert_eq!(turn.take_events(), []);

    // The process ends with the first words of an answer, which the service still has.
    process.types("Small task?");
    let turn = process.ask().unwrap();
    let left = sent(&turn);
    let mut events = answer(&left, &["Three"], "completed", r#"{"text":"Three"}"#);
    let unheard = events.split_off(1);
    turn.begin_answer(200, "text/event-stream");
    let (_, heard) = wire::hear(&turn, &events[0]);
    assert!(heard.iter().all(|turn| turn.changed().is_empty()));
    drop((turn, process));

    let process = Process::new(&folder);
    process.types("Next task?");
    assert!(process.ask().is_none());
    let taken_up = process.take_up().unwrap();
    let asked = sent(&taken_up);
    assert_eq!(asked.method(), Method::Get);
    assert_eq!(call(&asked), call(&left));
    let whole = events.into_iter().chain(unheard).collect();
    hear_reply(&taken_up, Reply::Events(whole), || {});
    let over = go_on(&taken_up);
    assert!(matches!(over, TurnNext::Over(TurnOver::Recorded(_))));
    assert_eq!(
        process.conversations(),
        [
            ["Small task?", "whole: Three"],
            ["Big task?", "whole: One two"],
        ]
    );
    assert!(process.take_up().is_none());
}

#[test]
fn a_growing_answer_changes_its_words_alone_and_the_gym_once_it_ends() {
    let folder = Folder::new("growing");
    let process = Process::new(&folder);
    let nothing_left = process.take_up().unwrap();
    go_on(&nothing_left);
    process.types("Big task?");
    let turn = process.ask().unwrap();
    let first = sent(&turn);
    let writes_before = turn.text_writes();

    let whole = r#"{"text":"One two three"}"#;
    let events = answer(&first, &["One ", "two ", "three"], "completed", whole);
    let [started, one, two, three, ended] = <[Vec<u8>; 5]>::try_from(events).unwrap();
    turn.begin_answer(200, "text/event-stream");
    wire::hear(&turn, &started);

    // Words are written once a second.
    let grown = [one, two].map(|piece| {
        thread::sleep(Duration::from_millis(1100));
        let (_, heard) = wire::hear(&turn, &piece);
        let changed = heard.iter().flat_map(|turn| turn.changed().to_vec());
        (
            turn.text_writes() - writes_before,
            changed.collect::<Vec<Lane>>(),
        )
    });
    assert_eq!(grown, [(1, vec![]), (2, vec![])]);

    // The last of them come within that second, and nothing has to follow them.
    wire::hear(&turn, &three);
    let waits = turn.shows_in().unwrap();
    assert!(waits > 100, "they are written after {waits} ms");
    thread::sleep(Duration::from_millis(waits));
    assert_eq!(turn.show_text().changed(), []);
    assert_eq!(
        (turn.text_writes() - writes_before, turn.shows_in()),
        (3, None)
    );
    assert_eq!(
        process.conversations(),
        [["Big task?", "working: One two three"]]
    );

    wire::hear(&turn, &ended);
    let mut changed = Vec::new();
    while let TurnNext::Steps = turn.next().0 {
        changed.extend_from_slice(turn.step().changed());
    }
    assert!(changed.contains(&Lane::Gym));
    assert_eq!(
        process.conversations(),
        [["Big task?", "whole: One two three"]]
    );
}

// Nobody is signed in, so no other device ever ends the turn that came with the copy. The phone it was copied from goes on with it.
#[test]
fn a_turn_that_ran_as_the_phone_was_copied_is_interrupted_on_the_copy_alone() {
    let folder = Folder::new("gym_copied");
    let process = Process::new(&folder);
    go_on(&process.take_up().unwrap());
    process.types("Big task?");
    let turn = process.ask().unwrap();
    let left = sent(&turn);
    let mut events = answer(&left, &["Three"], "completed", r#"{"text":"Three"}"#);
    let unheard = events.split_off(1);
    turn.begin_answer(200, "text/event-stream");
    wire::hear(&turn, &events[0]);

    let new_folder = folder.copied("gym_copied_new");
    let new = Process::new(&new_folder);
    assert!(matches!(
        go_on(&new.take_up().unwrap()),
        TurnNext::Over(TurnOver::Gone)
    ));
    assert_eq!(new.conversations(), [["Big task?", "interrupted: "]]);
    new.types("Small task?");
    let asked = new.ask().unwrap();
    assert_ne!(call(&sent(&asked)), call(&left));
    drop((asked, new));

    wire::hear(&turn, &unheard.concat());
    go_on(&turn);
    assert_eq!(process.conversations(), [["Big task?", "whole: Three"]]);

    // The next process has nothing left to find.
    let new = Process::new(&new_folder);
    go_on(&new.take_up().unwrap());
    assert_eq!(new.conversations()[1], ["Big task?", "interrupted: "]);
}
