use std::time::Instant;

use device_coach::answer_report::AnswerReport;
use device_coach::asked::ChatDraft;
use device_coach::end::{EndState, TurnEnd};
use device_coach::product::{Abilities, RoundMark, TurnRecords};
use device_gym::acts::GymAct;
use device_gym::coach::ability::GymAbility;
use device_gym::coach::gym_turn::TurnSubject;
use device_gym::coach::records::chat::Chat;
use device_gym::coach::records::keep_chat_draft::KeepChatDraft;
use device_gym::coach::room::answer_reading::{ReadLine, ReadStep, StepDetail};
use device_gym::coach::room::conversation::{AnswerStanding, RoomConversation, RoomMessage};
use device_gym::coach::room::conversation_list::{ComesTo, ConversationList};
use device_gym::coach::room::room_records::Made;
use device_gym::workout::acts::WorkoutAct;
use device_gym::workout::rack_set::RackSet;
use device_gym::workout::sets::NewSet;
use device_kit::picture_row::PictureBytes;
use product_gym::ids::{MessageId, MovementId, NoteId, ThreadId};
use product_gym::time::EpochMillis;
use product_gym::values::HeldLoad;

use crate::phone::{Folder, Phone, WoundClock, call, call_id, words};

impl Phone {
    fn thread(&self, id: &str) {
        self.write(
            1000,
            &format!(r#"[{{"op":"create","t":"thread","id":"{id}","f":{{"title":"{id}"}}}}]"#),
        );
    }

    // A message as any device of the account leaves one.
    fn said(&self, thread: &str, id: &str, at: u64, fields: &str) {
        self.write(
            1000,
            &format!(
                r#"[{{"op":"create","t":"message","id":"{id}","f":{{"threadId":"{thread}","at":{at},{fields}}}}}]"#
            ),
        );
    }

    fn conversation(&self, thread: &str) -> RoomConversation {
        let id = ThreadId::new(thread).unwrap();
        let read = self.gym.conversation(&id, EpochMillis::new(90_000)).unwrap();

        read.into_parts().0.unwrap().shown().clone()
    }

    fn conversations(&self) -> ConversationList {
        let read = self.gym.conversations(EpochMillis::new(90_000)).unwrap();

        read.into_parts().0.unwrap().shown().clone()
    }

    fn offers_setup(&self) -> bool {
        let read = self.gym.setup().unwrap().into_parts().0.unwrap();

        read.shown().offers_setup(false)
    }
}

// Each message by its id, and an answer by how it stands and what it rests on.
fn told(conversation: &RoomConversation) -> Vec<String> {
    let messages = conversation.window(0, conversation.count()).unwrap();

    let told = messages.iter().map(|message| match message {
        RoomMessage::Question(question) => question.message().id().as_str().to_owned(),
        RoomMessage::Answer(answer) => {
            let id = answer.message().message().id().as_str();
            format!("{id}: {:?}, {:?}", answer.standing(), answer.read())
        }
    });
    told.collect()
}

fn made(made: &[Made]) -> Vec<String> {
    let told = made.iter().map(|made| match made {
        Made::Routine(routine) => format!("routine {}", routine.name().as_str()),
        Made::Movement(movement) => format!("movement {}", movement.name().as_str()),
        Made::Note(note) => format!("note {}", note.title().as_str()),
        Made::Proposal(card) => format!("proposal {:?}", card.standing()),
        Made::GoneProposal => "gone proposal".to_owned(),
    });
    told.collect()
}

fn steps(steps: &[ReadStep]) -> Vec<String> {
    let told = steps.iter().map(|step| {
        let detail = match step.detail() {
            StepDetail::Workouts {
                count,
                weeks,
                began,
            } => format!(
                "{count} in {weeks}, {:?}",
                began.map(|(first, last)| (first.millis(), last.millis()))
            ),
            StepDetail::Notes(count) => format!("{count} notes"),
            StepDetail::Routines(names) => {
                let names: Vec<&str> = names.iter().map(|name| name.as_str()).collect();
                format!("routines {names:?}")
            }
            StepDetail::Made(records) => format!("made {:?}", made(records)),
            StepDetail::Nothing => "nothing".to_owned(),
        };
        format!("{}: {detail}", step.ability().name())
    });
    told.collect()
}

#[test]
fn an_answer_shows_what_it_does_and_then_what_it_made_that_still_stands() {
    let folder = Folder::new("room_made");
    let phone = Phone::new(folder.path());
    phone.make();
    phone.ask("Big task?");
    let clock = Box::new(WoundClock::new(10_000));
    let mut turn = phone.turn(clock, TurnSubject::Draft(Chat::New));
    turn.open().unwrap();
    turn.keep_round(&RoundMark::new(call_id("A"), 0), &words("")).unwrap();
    let thread = phone.held().threads[0].id().as_str().to_owned();

    let standing = |phone: &Phone| {
        let conversation = phone.conversation(&thread);
        let RoomMessage::Answer(answer) = conversation.window(1, 1).unwrap().remove(0) else {
            panic!("the question was said first");
        };
        (answer.standing(), answer.read(), made(answer.made()))
    };
    assert_eq!(
        standing(&phone),
        (AnswerStanding::Working(None), None, vec![])
    );

    let note = |id: &str| format!(r#"{{"id":"{id}","title":"Big note {id}","body":"Big words"}}"#);
    let entries = r#"[{"exerciseId":"back-squat","sets":[{"reps":5}]}]"#;
    let routine =
        format!(r#"{{"id":"rt_1","name":"New routine","position":2,"entries":{entries}}}"#);
    let removal = r#"{"id":"prop_1","routineId":"original-routine","summary":"Fewer days"}"#;
    let calls = [
        ("one", "save_note", note("note_one")),
        ("two", "save_note", note("note_two")),
        ("three", "create_routine", routine),
        ("four", "propose_routine_removal", removal.to_owned()),
    ];
    for (id, name, input) in &calls {
        let ran = crate::phone::told(turn.run(&call(id, name, input), &call_id("A")));
        assert!(!ran.starts_with("refused"), "{ran}");
    }
    let all = vec![
        "proposal Waiting".to_owned(),
        "routine New routine".to_owned(),
        "note Big note note_one".to_owned(),
        "note Big note note_two".to_owned(),
    ];
    let working = AnswerStanding::Working(Some(GymAbility::ProposeRoutineRemoval));
    assert_eq!(standing(&phone), (working, None, all.clone()));

    let end = TurnEnd::new(EndState::Completed, words("Done."), false, None);
    turn.end(&end).unwrap();
    let held = phone.held();
    let first_note = held.notes.iter().find(|note| note.title().as_str().ends_with("one"));
    let first_note = NoteId::new(first_note.unwrap().id().as_str()).unwrap();

    phone.person(50_000, GymAct::DeleteNote(first_note));

    let left = vec![all[0].clone(), all[1].clone(), all[3].clone()];
    let nothing_read = Some(ReadLine::Nothing);
    assert_eq!(
        standing(&phone),
        (AnswerStanding::Whole, nothing_read, left)
    );
    let conversation = phone.conversation(&thread);
    let answer = phone.held().answer().unwrap().message().id().clone();
    assert_eq!(
        steps(&conversation.steps(&answer).unwrap().unwrap()),
        [
            "save_note: nothing",
            r#"save_note: made ["note Big note note_two"]"#,
            r#"create_routine: made ["routine New routine"]"#,
            r#"propose_routine_removal: made ["proposal Waiting"]"#,
        ]
    );
    let question = phone.held().messages.iter().find(|message| !message.is_answer()).cloned();
    let question = question.unwrap().message().id().clone();
    assert_eq!(conversation.steps(&question), Ok(None));
}

#[test]
fn a_conversation_is_read_in_windows_in_the_order_it_was_said() {
    let folder = Folder::new("room_order");
    let phone = Phone::new(folder.path());
    phone.thread("big-talk");
    phone.thread("small-talk");
    phone.said("small-talk", "said-elsewhere", 1, r#""role":"lifter""#);
    let answers = [
        ("done", "completed", ""),
        ("cut", "completed", r#","truncated":true"#),
        ("declined", "declined", ""),
        ("failed", "failed", ""),
        ("stopped", "stopped", ""),
        ("broken", "interrupted", ""),
        ("running", "running", ""),
        ("ours", "running", ""),
    ];
    for (place, (id, state, more)) in answers.iter().enumerate().rev() {
        let at = 1000 * (place as u64 + 1);
        let fields = format!(r#""role":"coach","state":"{state}"{more}"#);
        phone.said("big-talk", &format!("answer-{id}"), at, &fields);
        phone.said(
            "big-talk",
            &format!("question-{id}"),
            at,
            r#""role":"lifter""#,
        );
    }
    phone.write_row(9000, "runningTurn", r#""answer-ours""#);
    phone.said("gone-talk", "said-to-nobody", 1, r#""role":"lifter""#);

    let conversation = phone.conversation("big-talk");

    assert_eq!(
        told(&conversation),
        [
            "question-done",
            "answer-done: Whole, None",
            "question-cut",
            "answer-cut: CutShort, None",
            "question-declined",
            "answer-declined: Declined, None",
            "question-failed",
            "answer-failed: Failed, None",
            "question-stopped",
            "answer-stopped: Stopped, None",
            "question-broken",
            "answer-broken: Interrupted, None",
            "question-running",
            "answer-running: WorkingElsewhere, None",
            "question-ours",
            "answer-ours: Working(None), None",
        ]
    );
    let place = |id: &str| conversation.place(&MessageId::new(id).unwrap());
    assert_eq!(
        [place("question-cut"), place("said-elsewhere")],
        [Some(2), None]
    );
    let window = |first, count| conversation.window(first, count).unwrap().len();
    assert_eq!([window(0, 3), window(14, 9), window(16, 1)], [3, 2, 0]);

    // Another device calls a turn interrupted that this phone runs all the same.
    phone.write_row(9000, "runningTurn", r#""answer-broken""#);
    let still_ours = phone.conversation("big-talk");
    assert_eq!(told(&still_ours)[11], "answer-broken: Working(None), None");

    let gone = phone.conversation("gone-talk");
    assert_eq!((gone.thread(), gone.count()), (None, 0));
    assert_eq!(conversation.thread().unwrap().title(), "big-talk");
}

#[test]
fn an_answer_is_reported_with_the_question_right_before_it_and_a_question_is_not_reported() {
    let folder = Folder::new("room_report");
    let phone = Phone::new(folder.path());
    phone.thread("big-talk");
    let photo =
        r#""pictures":[{"id":"photo-of-the-rack","mediaType":"image/jpeg","localOnly":true}]"#;
    let said = [
        (
            "question-1",
            r#""role":"lifter","text":"First question""#.to_owned(),
        ),
        (
            "question-2",
            format!(r#""role":"lifter","text":"Next question",{photo}"#),
        ),
        (
            "answer-1",
            r#""role":"coach","state":"completed","text":"First answer""#.to_owned(),
        ),
        (
            "question-3",
            r#""role":"lifter","text":"Last question""#.to_owned(),
        ),
    ];
    for (at, (id, fields)) in said.iter().enumerate() {
        phone.said("big-talk", id, 1000 * (at as u64 + 1), fields);
    }

    let conversation = phone.conversation("big-talk");
    let report = |id: &str| conversation.report(&MessageId::new(id).unwrap(), "It is wrong.");

    let reported = AnswerReport::new("It is wrong.", "Next question", true, "First answer");
    assert_eq!(report("answer-1"), Some(reported));
    assert_eq!([report("question-2"), report("answer-gone")], [None, None]);
}

#[test]
fn what_an_answer_read_is_told_from_the_log_as_it_stands() {
    let folder = Folder::new("room_read");
    let phone = Phone::new(folder.path());
    phone.make();
    phone.note(1500, "own-note");
    let mut days = Vec::new();
    for began in [2000, 5000] {
        phone.person(began, GymAct::StartWorkout(None));
        let started = phone.held().workouts;
        let day = started.into_iter().find(|day| !days.contains(day)).unwrap();
        let squat = MovementId::new("back-squat").unwrap();
        let set = NewSet::new(RackSet::typed(squat, 1, HeldLoad::EMPTY_BAR, 5).unwrap());
        for act in [WorkoutAct::LogSet(set), WorkoutAct::Finish] {
            phone.person(began + 1000, GymAct::InWorkout(day.clone(), act));
        }
        days.push(day);
    }
    let [first, second] = [0, 1].map(|day: usize| days[day].as_str());
    phone.thread("big-talk");
    let empty = r#"{"sessions":[],"sets":[],"weeks":[]}"#;
    let read = |id: &str, name: &str, outcome: &str, read: &str| {
        format!(
            r#"{{"callId":"{id}","name":"{name}","outcome":"{outcome}","created":[],"read":{read}}}"#
        )
    };
    let both =
        format!(r#"{{"sessions":["{second}","{first}","gone-day"],"sets":[],"weeks":[7,8]}}"#);
    let same = format!(r#"{{"sessions":["{first}"],"sets":[],"weeks":[7]}}"#);
    let calls = [
        read("1", "get_sessions", "ok", &both),
        read("2", "get_session", "ok", &same),
        read("3", "list_notes", "ok", empty),
        read("4", "list_routines", "ok", empty),
        read("5", "read_minds", "ok", empty),
        read("6", "list_exercises", "seat-required", empty),
    ]
    .join(",");
    let proposal = format!(
        r#"[{{"op":"create","t":"workoutProposal","id":"day-proposal","f":{{"sessionId":"{first}","summary":"Fewer sets","changes":[],"door":"ask"}}}}]"#
    );
    phone.write(7000, &proposal);
    let answer = |id: &str, at: u64, calls: &str| {
        let fields = format!(r#""role":"coach","state":"completed","calls":[{calls}]"#);
        phone.said("big-talk", id, at, &fields);
    };
    answer("read-log", 5000, &calls);
    answer("read-stats", 6000, &read("1", "get_stats", "ok", empty));
    answer(
        "was-refused",
        7000,
        &read("1", "get_stats", "refused", empty),
    );
    let making = r#"{"callId":"1","name":"save_note","outcome":"ok","created":[{"t":"note","id":"own-note"},{"t":"proposal","id":"gone-proposal"},{"t":"workoutProposal","id":"day-proposal"}],"read":{"sessions":[],"sets":[],"weeks":[]}}"#;
    answer("only-made", 8000, making);
    let looked = read("2", "list_notes", "ok", empty);
    answer("made-and-looked", 9000, &format!("{making},{looked}"));

    let conversation = phone.conversation("big-talk");

    assert_eq!(
        told(&conversation),
        [
            "read-log: Whole, Some(Workouts { count: 3, weeks: 2 })",
            "read-stats: Whole, Some(MovementHistory)",
            "was-refused: Whole, None",
            "only-made: Whole, Some(Nothing)",
            "made-and-looked: Whole, None",
        ]
    );
    let log = MessageId::new("read-log").unwrap();
    assert_eq!(
        steps(&conversation.steps(&log).unwrap().unwrap()),
        [
            "get_sessions: 3 in 2, Some((2000, 5000))",
            "get_session: 1 in 1, Some((2000, 2000))",
            "list_notes: 1 notes",
            r#"list_routines: routines ["Original routine"]"#,
        ]
    );

    let RoomMessage::Answer(only_made) = conversation.window(3, 1).unwrap().remove(0) else {
        panic!("Coach alone speaks here");
    };
    assert_eq!(
        made(only_made.made()),
        [
            "proposal Outdated(WorkoutFinished)",
            "gone proposal",
            "note My own note"
        ]
    );
    let only_made = conversation.steps(only_made.message().message().id()).unwrap().unwrap();
    assert_eq!(
        steps(&only_made),
        [r#"save_note: made ["note My own note", "proposal Outdated(WorkoutFinished)"]"#]
    );

    let needs_account =
        conversation.window(0, 9).unwrap().into_iter().map(|message| match message {
            RoomMessage::Question(_) => false,
            RoomMessage::Answer(answer) => answer.needs_account(),
        });
    assert_eq!(
        needs_account.collect::<Vec<bool>>(),
        [true, false, false, false, false]
    );
}

#[test]
fn a_look_at_nothing_names_nothing() {
    let folder = Folder::new("room_nothing");
    let phone = Phone::new(folder.path());
    phone.thread("big-talk");
    let read = r#""outcome":"ok","created":[],"read":{"sessions":[],"sets":[],"weeks":[]}"#;
    let calls = ["list_notes", "list_routines"]
        .map(|name| format!(r#"{{"callId":"{name}","name":"{name}",{read}}}"#))
        .join(",");
    let fields = format!(r#""role":"coach","state":"completed","calls":[{calls}]"#);
    phone.said("big-talk", "big-answer", 1000, &fields);

    let answer = MessageId::new("big-answer").unwrap();
    let conversation = phone.conversation("big-talk");

    assert_eq!(
        steps(&conversation.steps(&answer).unwrap().unwrap()),
        ["list_notes: nothing", "list_routines: nothing"]
    );
}

#[test]
fn the_conversations_stand_newest_first_with_what_each_came_to() {
    let folder = Folder::new("room_list");
    let phone = Phone::new(folder.path());
    phone.make();
    let created = |kind: &str, id: &str| {
        format!(
            r#","calls":[{{"callId":"1","name":"create_routine","outcome":"ok","created":[{{"t":"{kind}","id":"{id}"}}],"read":{{"sessions":[],"sets":[],"weeks":[]}}}}]"#
        )
    };
    let proposal = r#"[{"op":"create","t":"proposal","id":"big-proposal","f":{"routineId":"original-routine","intent":"remove","proposedName":"Original routine","summary":"Fewer days","changes":[],"door":"ask"}}]"#;
    phone.write(1500, proposal);
    phone.person(1500, GymAct::StartWorkout(None));
    let day = phone.held().workouts.remove(0);
    let proposal = format!(
        r#"[{{"op":"create","t":"workoutProposal","id":"day-proposal","f":{{"sessionId":"{}","summary":"Fewer sets","changes":[],"door":"ask"}}}}]"#,
        day.as_str()
    );
    phone.write(1500, &proposal);

    let several = r#"{"t":"proposal","id":"gone-proposal"},{"t":"proposal","id":"big-proposal"},{"t":"workoutProposal","id":"day-proposal"}"#;
    let several = created("proposal", "gone-proposal")
        .replace(r#"{"t":"proposal","id":"gone-proposal"}"#, several);
    let threads = [
        ("words", "completed", String::new()),
        ("running", "running", String::new()),
        ("broken", "interrupted", String::new()),
        ("failed", "failed", created("routine", Phone::ROUTINE)),
        ("stopped", "stopped", String::new()),
        ("typed", "completed", created("routine", Phone::ROUTINE)),
        ("proposed", "completed", several),
        (
            "forgotten",
            "completed",
            created("proposal", "gone-proposal"),
        ),
        ("routine", "completed", created("routine", Phone::ROUTINE)),
        ("deleted", "completed", created("routine", "gone-routine")),
    ];
    phone.thread("a-silent");
    phone.thread("b-silent");
    for (place, (id, state, more)) in threads.iter().enumerate() {
        let id = &format!("{id}-talk");
        phone.thread(id);
        let at = 1000 * (place as u64 + 1);
        let answered = format!(r#""role":"coach","state":"{state}"{more}"#);
        phone.said(id, &format!("answer-{id}"), at, &answered);
        phone.said(id, &format!("question-{id}"), at, r#""role":"lifter""#);
    }
    // An earlier answer that broke is told of no more.
    phone.said(
        "words-talk",
        "answer-before",
        10,
        r#""role":"coach","state":"failed""#,
    );
    let typed = |chat: Chat, text: &str| {
        let draft = ChatDraft::new(text.to_owned(), None);
        phone.act(20_000, KeepChatDraft::new(chat, draft, None));
    };
    typed(
        Chat::In(ThreadId::new("typed-talk").unwrap()),
        "Small task?",
    );
    typed(Chat::In(ThreadId::new("a-silent").unwrap()), "Silent task?");
    typed(Chat::New, "New task?");

    let list = phone.conversations();

    let rows = list.window(0, list.count()).unwrap().into_iter().map(|row| {
        let comes_to = match row.comes_to() {
            ComesTo::Proposal(card) => card.name().text().to_owned(),
            ComesTo::Answering
            | ComesTo::Interrupted
            | ComesTo::Stopped
            | ComesTo::Draft
            | ComesTo::Routines(_)
            | ComesTo::Words => format!("{:?}", row.comes_to()),
        };
        let at = row.last_said_at().map(|at| at.millis());
        format!("{} {at:?} {comes_to}", row.thread().title())
    });
    assert_eq!(
        rows.collect::<Vec<String>>(),
        [
            "deleted-talk Some(10000) Words",
            "routine-talk Some(9000) Routines(1)",
            "forgotten-talk Some(8000) Words",
            "proposed-talk Some(7000) big-proposal",
            "typed-talk Some(6000) Draft",
            "stopped-talk Some(5000) Stopped",
            "failed-talk Some(4000) Interrupted",
            "broken-talk Some(3000) Interrupted",
            "running-talk Some(2000) Answering",
            "words-talk Some(1000) Words",
            "b-silent None Words",
            "a-silent None Draft",
        ]
    );
    let window = |first, count| list.window(first, count).unwrap().len();
    assert_eq!([window(0, 5), window(10, 5), window(12, 1)], [5, 2, 0]);
    let place = |id: &str| list.place(&ThreadId::new(id).unwrap());
    assert_eq!([place("typed-talk"), place("gone-talk")], [Some(4), None]);
    assert_eq!(list.unsent().unwrap().text(), "New task?");
}

#[test]
fn what_is_typed_in_a_chat_is_there_again_with_its_picture() {
    let folder = Folder::new("room_typed");
    let phone = Phone::new(folder.path());
    let typed = |chat: Chat| {
        let field = phone.gym.typed(chat).unwrap().into_parts().0.unwrap();
        field.shown().typed().map(|typed| {
            let picture = typed.picture().map(PictureBytes::bytes).map(<[u8]>::to_vec);
            (typed.draft().text().to_owned(), picture)
        })
    };
    assert_eq!(typed(Chat::New), None);

    phone.ask("Big task?");

    let original = vec![137, 80, 78, 71, 13, 10, 26, 10];
    let sent = |picture: &str| {
        let read = phone.gym.sent_picture(picture).unwrap().into_parts().0.unwrap();
        read.map(|picture| picture.bytes().to_vec())
    };
    assert_eq!(
        typed(Chat::New),
        Some(("Big task?".to_owned(), Some(original.clone())))
    );
    assert_eq!(typed(Chat::In(ThreadId::new("big-talk").unwrap())), None);
    assert_eq!(sent(Phone::PICTURE), Some(original));
    assert_eq!(sent("no-picture"), None);

    phone.write_row(
        3000,
        "chatDrafts:new",
        r#"{"text":"Big task?","picture":"lost-picture"}"#,
    );
    assert_eq!(typed(Chat::New), Some(("Big task?".to_owned(), None)));
}

#[test]
fn the_room_says_that_not_all_is_here_until_the_account_has_sent_it() {
    let folder = Folder::new("room_arriving");
    let phone = Phone::new(folder.path());
    let told = || {
        let proposals = phone.gym.proposals(EpochMillis::new(90_000)).unwrap();
        let proposals = proposals.into_parts().0.unwrap();
        let notes = phone.gym.notes().unwrap().into_parts().0.unwrap();

        [
            phone.conversation("big-talk").is_whole(),
            phone.conversations().is_whole(),
            proposals.shown().is_whole(),
            notes.shown().is_whole(),
            phone.offers_setup(),
        ]
    };
    assert_eq!(told(), [true; 5]);

    phone.sign_in();
    assert_eq!(told(), [false; 5]);
}

#[test]
fn coach_speaks_first_only_in_a_gym_nobody_has_used() {
    let folder = Folder::new("room_setup");
    let phone = Phone::new(folder.path());
    assert!(phone.offers_setup());
    let read = phone.gym.setup().unwrap().into_parts().0.unwrap();
    assert!(!read.shown().offers_setup(true));

    let typed = |text: &str| {
        let draft = ChatDraft::new(text.to_owned(), None);
        phone.act(2000, KeepChatDraft::new(Chat::New, draft, None));
        phone.offers_setup()
    };
    assert_eq!([typed("Big task?"), typed("")], [false, true]);

    let records = [
        r#""op":"create","t":"thread","id":"big-record","f":{"title":"Big talk"}"#,
        r#""op":"create","t":"note","id":"big-record","f":{"title":"Big note","body":"Big words"}"#,
        r#""op":"create","t":"routine","id":"big-record","f":{"name":"Big routine"}"#,
        r#""op":"create","t":"session","id":"big-record","f":{"plan":null}"#,
        r#""op":"put","t":"weighin","id":"2026-01-01","f":{"kg":80,"recordedAt":1000}"#,
        r#""op":"create","t":"exercise","id":"big-record","f":{"name":"Big movement","pattern":"squat","equipment":"barbell","stepKg":2.5}"#,
    ];
    let deleted = Folder::new("room_setup_deleted");
    let deleted = Phone::new(deleted.path());
    deleted.write(1000, &format!("[{{{}}}]", records[1]));
    deleted.write(2000, r#"[{"op":"delete","t":"note","id":"big-record"}]"#);
    assert!(deleted.offers_setup());

    for (number, record) in records.iter().enumerate() {
        let folder = Folder::new(&format!("room_setup_{number}"));
        let phone = Phone::new(folder.path());
        phone.write(1000, &format!("[{{{record}}}]"));

        assert!(!phone.offers_setup(), "{record}");
    }
}

#[test]
#[ignore = "it measures, and only a release build tells anything"]
fn the_time_a_long_conversation_and_a_long_history_take_is_told() {
    let folder = Folder::new("room_measured");
    let phone = Phone::new(folder.path());
    phone.make();
    let words = "Big words. ".repeat(100);
    for thread in 0..200 {
        let id = format!("big-talk-{thread}");
        phone.thread(&id);
        let turns = if thread == 0 { 200 } else { 5 };
        for turn in 0..turns {
            let at = 1000 + thread * 1000 + turn;
            let question = format!(r#""role":"lifter","text":"{words}""#);
            phone.said(&id, &format!("question-{thread}-{turn}"), at, &question);
            let calls = r#"[{"callId":"1","name":"list_notes","outcome":"ok","created":[],"read":{"sessions":[],"sets":[],"weeks":[]}}]"#;
            let answer = format!(
                r#""role":"coach","state":"completed","text":"{words}{words}","calls":{calls}"#
            );
            phone.said(&id, &format!("answer-{thread}-{turn}"), at, &answer);
        }
    }

    let phone = Phone::new(folder.path());
    for opened in ["first", "again", "after a write"] {
        if opened == "after a write" {
            phone.said("big-talk-0", "late-question", 999_999, r#""role":"lifter""#);
        }

        let started = Instant::now();
        let conversation = phone.conversation("big-talk-0");
        let read = started.elapsed();
        assert_eq!(conversation.window(380, 20).unwrap().len(), 20);
        let window = started.elapsed() - read;
        println!("{opened}: 400 messages {read:?}, a window {window:?}");

        let started = Instant::now();
        let list = phone.conversations();
        let read = started.elapsed();
        assert_eq!(list.window(0, 20).unwrap().len(), 20);
        let window = started.elapsed() - read;
        println!("{opened}: 200 conversations {read:?}, a window {window:?}");
    }
}
