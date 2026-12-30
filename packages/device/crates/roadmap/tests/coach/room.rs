use device_coach::answer_report::AnswerReport;
use device_coach::end::{AnswerStanding, EndState, TurnEnd};
use device_coach::product::{Abilities as _, RoundMark, TurnRecords as _};
use device_roadmap::acts::change_step::ChangeStep;
use device_roadmap::acts::delete_steps::DeleteSteps;
use device_roadmap::coach::ability::{ReadAbility, RoadmapAbility};
use device_roadmap::coach::proposals::apply_proposal::ApplyProposal;
use device_roadmap::coach::proposals::review_row::{ReviewRow, RowHeadline};
use device_roadmap::coach::room::answer_reading::{ReadAnswerRows, ReadLine, ReadRow};
use device_roadmap::coach::room::conversation::{
    ReadConversation, RoomAnswer, RoomConversation, RoomMessage,
};
use device_roadmap::coach::room::conversation_list::{ConversationList, ReadConversations};
use device_roadmap::coach::room::names::Subject;
use device_roadmap::coach::room::proposal_card::ProposalCard;
use device_roadmap::words::StepWords;
use product_roadmap::coach::ProposalState;
use product_roadmap::ids::{MessageId, StepId, ThreadId, TreeId};

use crate::phone::{Asked, Folder, Phone, call, call_id, told, words};

impl Phone {
    // Records of Coach's as any device of the account leaves them.
    fn thread(&self, id: &str, fields: &str) {
        self.write(
            1000,
            "self/roadmap",
            &format!(r#"[{{"op":"create","t":"coachThread","id":"{id}","f":{{{fields}}}}}]"#),
        );
    }

    fn said(&self, thread: &str, id: &str, at: u64, fields: &str) {
        let changes = format!(
            r#"[{{"op":"create","t":"coachMessage","id":"{id}","f":{{"threadId":"{thread}","at":{at},{fields}}}}}]"#
        );

        self.write(1000, "self/roadmap", &changes);
    }

    fn conversation(&self, thread: &str) -> RoomConversation {
        let read = ReadConversation::new(ThreadId::new(thread).unwrap());
        let read = self.roadmaps.store().read(read).unwrap();

        read.into_parts().0.unwrap().into_shown()
    }

    fn conversations(&self, only: Option<TreeId>) -> ConversationList {
        let read = ReadConversations::new(Some(Phone::tree())).with_only(only);
        let read = self.roadmaps.store().read(read).unwrap();

        read.into_parts().0.unwrap().into_shown()
    }

    fn answer_rows(&self, answer: &str) -> Option<Vec<ReadRow>> {
        let read = ReadAnswerRows::new(MessageId::new(answer).unwrap());

        self.roadmaps.store().read(read).unwrap().into_parts().0.unwrap()
    }

    fn own_thread(&self) -> String {
        self.held().messages[0].thread().unwrap().as_str().to_owned()
    }
}

fn answer(conversation: &RoomConversation, place: usize) -> RoomAnswer<'_> {
    match conversation.window(place, 1).remove(0) {
        RoomMessage::Answer(answer) => answer,
        RoomMessage::Question(_) => panic!("a question stands there"),
    }
}

fn receipts(answer: &RoomAnswer<'_>) -> Vec<String> {
    let told = answer.receipts().iter().map(|held| {
        let receipt = held.receipt();
        let end = match (held.is_undone(), held.is_shown()) {
            (true, _) => ", undone",
            (false, true) => "",
            (false, false) => ", gone",
        };
        format!("{}: {:?}{end}", receipt.label(), receipt.change())
    });
    told.collect()
}

fn headline(row: &ReviewRow) -> String {
    let told = match row.headline() {
        RowHeadline::Adds => "adds".to_owned(),
        RowHeadline::Removes => "removes".to_owned(),
        RowHeadline::Renames { from } => format!("renames {from:?}"),
        RowHeadline::Describes => format!("describes {:?}", row.described().unwrap()),
        RowHeadline::Follows { step } => {
            format!("follows {}, new: {}", step.label(), step.is_added())
        }
        RowHeadline::MarksDone => "marks done".to_owned(),
        RowHeadline::RenamesKind { from } => format!("renames the kind {from:?}"),
        RowHeadline::AddsKind
        | RowHeadline::RecolorsKind
        | RowHeadline::Splits { .. }
        | RowHeadline::TakesIn { .. }
        | RowHeadline::FollowsSeveral { .. }
        | RowHeadline::Leaves { .. }
        | RowHeadline::LeavesSeveral { .. }
        | RowHeadline::ChangesLinks
        | RowHeadline::Moves { .. }
        | RowHeadline::MarksNotDone => unreachable!("no proposal here asks for it"),
    };

    format!("{}: {told}", row.label())
}

fn card(card: &ProposalCard) -> (ProposalState, usize, Vec<String>) {
    (
        card.state(),
        card.count(),
        card.first().iter().map(headline).collect(),
    )
}

#[test]
fn a_turn_shows_what_it_does_and_what_it_wrote_before_it_is_over() {
    let mut asked = Asked::new("room_running");
    let thread = asked.phone.own_thread();
    let standing = |asked: &Asked| {
        let conversation = asked.phone.conversation(&thread);
        let answer = answer(&conversation, 1);
        (answer.standing(), answer.read(), receipts(&answer))
    };
    assert_eq!(
        standing(&asked),
        (AnswerStanding::Working(None), None, vec![])
    );

    asked.run("get_tree", r#"{"treeId":"TREE"}"#);
    asked.turn.keep_round(&RoundMark::new(call_id("B"), 5), &words("Going")).unwrap();
    let working = AnswerStanding::Working(Some(RoadmapAbility::Read(ReadAbility::GetTree)));
    assert_eq!(standing(&asked), (working, None, vec![]));

    let change =
        r#"{"treeId":"TREE","nodeId":"next","description":"New words","subtasks":["Buy it"]}"#;
    let create = r#"{"treeId":"TREE","label":"Small task","prerequisites":["first","next"]}"#;
    let writes = [
        (
            "set_progress",
            r#"{"treeId":"TREE","nodeId":"first","status":"complete"}"#,
        ),
        ("update_node", change),
        ("create_node", create),
    ];
    for (name, input) in writes {
        let ran = told(asked.turn.run(&call(name, input), &call_id("B")));
        assert!(!ran.starts_with("refused"), "{ran}");
    }
    let mut wrote = vec![
        "Big task: Completed".to_owned(),
        "Next task: Changed".to_owned(),
        r#"Small task: Created(["Big task", "Next task"])"#.to_owned(),
    ];
    assert_eq!(standing(&asked), (working, None, wrote.clone()));

    let end = TurnEnd::new(EndState::Completed, words("Done."), false, None);
    asked.turn.end(&end).unwrap();
    let read = Some(ReadLine::Roadmap {
        steps: 2,
        has_photo: true,
    });
    assert_eq!(
        standing(&asked),
        (AnswerStanding::Whole, read, wrote.clone())
    );

    let id = asked.phone.held().answer().unwrap().id().as_str().to_owned();
    let fate = format!(
        r#"[{{"op":"create","t":"coachWriteFate","id":"big-fate","f":{{"messageId":"{id}","receipt":0,"fate":"undone"}}}}]"#
    );
    asked.phone.write(20_000, "self/roadmap", &fate);
    let next = StepId::new("next").unwrap();
    asked.phone.act(20_000, DeleteSteps::new(Phone::tree(), vec![next]));
    wrote[0].push_str(", undone");
    wrote[1].push_str(", gone");
    assert_eq!(standing(&asked).2, wrote);
}

#[test]
fn a_proposal_stands_under_its_answer_by_the_names_a_person_knows() {
    let mut asked = Asked::new("room_proposal");
    let thread = asked.phone.own_thread();
    let cards = |phone: &Phone| {
        let conversation = phone.conversation(&thread);
        let answer = answer(&conversation, 1);
        answer.proposals().iter().map(|held| card(held)).collect::<Vec<_>>()
    };
    let kind = r#"[{"op":"create","t":"kind","id":"build","f":{"hue":"terracotta","label":"Build","ord":"a0"}}]"#;
    asked.phone.write(9000, &format!("tree/{}", Phone::TREE), kind);
    let changes = r#"{"treeId":"TREE","changes":[
        {"op":"rename","nodeId":"first","label":"Bigger task"},
        {"op":"describe","nodeId":"next","description":"New words"},
        {"op":"rename_kind","kind":"build","label":"Making"},
        {"op":"set_progress","nodeId":"first","status":"complete"},
        {"op":"add_step","ref":"new:small","label":"Small task","prerequisites":["first"]}]}"#;

    let proposed = asked.run("propose_roadmap_change", changes);

    assert!(!proposed.starts_with("refused"), "{proposed}");
    let suggested = [
        r#"Bigger task: renames Some("Big task")"#,
        r#"Next task: describes ("", "New words")"#,
        r#"Making: renames the kind Some("Build")"#,
    ];
    let suggested: Vec<String> = suggested.map(str::to_owned).into();
    let pending = (ProposalState::Pending, 4, suggested.clone());
    assert_eq!(cards(&asked.phone), [pending]);

    let proposal = asked.phone.pending().unwrap();
    let applied = asked.phone.act(20_000, ApplyProposal::new(proposal.clone()));
    assert_eq!(applied, Ok(ProposalState::Applied));
    let next = StepId::new("next").unwrap();
    let since = StepWords::default().with_description("Words since").unwrap();
    asked.phone.act(21_000, ChangeStep::new(Phone::tree(), next, since));
    let mut recorded = suggested;
    recorded[1] = r#"Next task: describes ("", "Words since")"#.to_owned();
    let decided = (ProposalState::Applied, 4, recorded.clone());
    assert_eq!(cards(&asked.phone), [decided]);

    // A phone that did not apply it never had the words before.
    let kept = format!("replaced:{}", proposal.as_str());
    asked.phone.write_row(22_000, &kept, "{}");
    recorded[0] = "Bigger task: renames None".to_owned();
    recorded[2] = "Making: renames the kind None".to_owned();
    assert_eq!(cards(&asked.phone), [(ProposalState::Applied, 4, recorded)]);
}

#[test]
fn what_an_answer_made_stands_under_it_alone_and_leads_nowhere_once_its_roadmap_is_deleted() {
    let folder = Folder::new("room_made");
    let phone = Phone::new(folder.path());
    phone.make();
    phone.thread("big-talk", r#""title":"Big talk""#);
    let written = r#"[
        {"treeId":"TREE","nodeId":"first","label":"Big task","change":"a_change_of_a_newer_app"},
        {"treeId":"TREE","nodeId":"first","label":"Big task","change":"completed"},
        {"treeId":"TREE","nodeId":"next","label":"Next task","change":"changed"}]"#;
    let written = written.replace("TREE", Phone::TREE);
    let wrote = format!(r#""role":"coach","state":"completed","text":"So.","receipts":{written}"#);
    phone.said("big-talk", "big-answer", 1000, &wrote);
    let said = r#""role":"coach","state":"completed","text":"So.""#;
    phone.said("big-talk", "next-answer", 2000, said);

    let undone = r#"[{"op":"create","t":"coachWriteFate","id":"big-fate","f":{"messageId":"big-answer","receipt":1,"fate":"undone"}}]"#;
    phone.write(3000, "self/roadmap", undone);
    let proposal = r#"[{"op":"create","t":"coachProposal","id":"big-proposal","f":{"treeId":"TREE","threadId":"big-talk","messageId":"big-answer","base":[],"changes":[{"op":"rename","nodeId":"first","label":"Bigger task"}],"state":"pending"}}]"#;
    phone.write(3000, "self/roadmap", &proposal.replace("TREE", Phone::TREE));

    let made = || {
        let conversation = phone.conversation("big-talk");
        let answers = [answer(&conversation, 0), answer(&conversation, 1)];
        answers.map(|answer| (receipts(&answer), answer.proposals().len()))
    };
    let mut told = vec![
        "Big task: Completed, undone".to_owned(),
        "Next task: Changed".to_owned(),
    ];
    assert_eq!(made(), [(told.clone(), 1), (vec![], 0)]);

    let deleted = format!(r#"[{{"op":"delete","t":"tree","id":"{}"}}]"#, Phone::TREE);
    phone.write(4000, "self/roadmap", &deleted);
    told[1].push_str(", gone");
    assert_eq!(made(), [(told, 1), (vec![], 0)]);
}

#[test]
fn a_conversation_is_read_in_windows_in_the_order_it_was_said() {
    let folder = Folder::new("room_order");
    let phone = Phone::new(folder.path());
    phone.make();
    phone.thread(
        "big-talk",
        &format!(r#""treeId":"{}","title":"Big talk""#, Phone::TREE),
    );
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
        let fields = r#""role":"person","state":"completed""#;
        phone.said("big-talk", &format!("question-{id}"), at, fields);
    }
    let row = r#"{"callId":null,"bytesBefore":0,"latest":"an_ability_of_a_newer_app"}"#;
    phone.write_row(9000, "runningTurn:answer-ours", row);

    let stands = |conversation: &RoomConversation| {
        let messages = conversation.window(0, conversation.count());
        let told = messages.iter().map(|message| match message {
            RoomMessage::Question(question) => question.message().id().as_str().to_owned(),
            RoomMessage::Answer(answer) => {
                format!(
                    "{}: {:?}",
                    answer.message().id().as_str(),
                    answer.standing()
                )
            }
        });
        told.collect::<Vec<String>>()
    };
    let conversation = phone.conversation("big-talk");
    assert_eq!(
        stands(&conversation),
        [
            "question-done",
            "answer-done: Whole",
            "question-cut",
            "answer-cut: CutShort",
            "question-declined",
            "answer-declined: Declined",
            "question-failed",
            "answer-failed: Failed",
            "question-stopped",
            "answer-stopped: Stopped",
            "question-broken",
            "answer-broken: Interrupted",
            "question-running",
            "answer-running: WorkingElsewhere",
            "question-ours",
            "answer-ours: Working(None)",
        ]
    );
    let place = |id: &str| conversation.place(&MessageId::new(id).unwrap());
    assert_eq!(
        [place("question-cut"), place("answer-gone")],
        [Some(2), None]
    );
    let window = |first, count| conversation.window(first, count).len();
    assert_eq!([window(0, 3), window(14, 9), window(16, 1)], [3, 2, 0]);

    // Another device calls a turn interrupted that this phone runs all the same.
    phone.write_row(
        9000,
        "runningTurn:answer-broken",
        r#"{"callId":null,"bytesBefore":0}"#,
    );
    let still_ours = phone.conversation("big-talk");
    assert_eq!(stands(&still_ours)[11], "answer-broken: Working(None)");

    let gone = phone.conversation("gone-talk");
    assert!(gone.conversation().is_none() && gone.subject().is_none());
    assert_eq!((gone.count(), gone.is_whole()), (0, true));
}

#[test]
fn an_answer_is_reported_with_the_question_right_before_it_and_a_question_is_not_reported() {
    let folder = Folder::new("room_report");
    let phone = Phone::new(folder.path());
    phone.thread("big-talk", r#""title":"Big talk""#);
    let photo =
        r#""pictures":[{"id":"photo-of-the-big-task","mediaType":"image/jpeg","localOnly":true}]"#;
    let asked = |text: &str| format!(r#""role":"person","state":"completed","text":"{text}""#);
    let said = [
        ("question-1", asked("First question")),
        ("question-2", format!("{},{photo}", asked("Next question"))),
        (
            "answer-1",
            r#""role":"coach","state":"completed","text":"First answer""#.to_owned(),
        ),
        ("question-3", asked("Last question")),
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
fn what_an_answer_read_is_each_thing_once_by_the_names_of_now() {
    let folder = Folder::new("room_read");
    let phone = Phone::new(folder.path());
    phone.make();
    phone.thread("big-talk", r#""title":"Big talk""#);
    let says = |id: &str, calls: &str| {
        let calls = calls.replace("TREE", Phone::TREE);
        let fields = format!(r#""role":"coach","state":"completed","text":"So.","calls":{calls}"#);
        phone.said("big-talk", id, 1000, &fields);
        let conversation = phone.conversation("big-talk");
        let place = conversation.place(&MessageId::new(id).unwrap()).unwrap();
        answer(&conversation, place).read()
    };
    let roadmap = |steps, done| ReadRow::Roadmap {
        title: Some("Original roadmap".to_owned()),
        steps,
        done,
    };
    let read = |steps| {
        Some(ReadLine::Roadmap {
            steps,
            has_photo: false,
        })
    };

    let paged = r#"[
        {"ability":"get_tree","treeId":"TREE","outcome":"ok","steps":0,"fresh":0,"done":0},
        {"ability":"get_tree","treeId":"TREE","outcome":"ok","steps":60,"fresh":60,"done":20},
        {"ability":"get_nodes","treeId":"TREE","outcome":"ok","nodeIds":["first","gone"],"fields":["description","links"],"steps":1,"fresh":0},
        {"ability":"get_nodes","treeId":"TREE","outcome":"ok","nodeIds":["next","first"],"steps":2,"fresh":0},
        {"ability":"get_nodes","treeId":"TREE","outcome":"unknown-step","nodeIds":["next"]},
        {"ability":"get_tree","treeId":"TREE","outcome":"ok","steps":40,"fresh":40,"done":10},
        {"ability":"get_progress","treeId":"TREE","outcome":"ok","steps":30},
        {"ability":"find_nodes","treeId":"TREE","outcome":"ok","steps":5,"fresh":0},
        {"ability":"get_diagnostics","treeId":"TREE","outcome":"ok"},
        {"ability":"an_ability_of_a_newer_app","treeId":"TREE","outcome":"ok","steps":7},
        {"ability":"set_progress","treeId":"TREE","outcome":"ok"}]"#;
    assert_eq!(says("answer-paged", paged), read(100));
    let rows = phone.answer_rows("answer-paged").unwrap();
    let told: Vec<String> = rows.iter().map(|row| format!("{row:?}")).collect();
    assert_eq!(
        told,
        [
            r#"Roadmap { title: Some("Original roadmap"), steps: 100, done: Some(30) }"#,
            r#"Step { label: "Big task", fields: [Description, Links] }"#,
            r#"Step { label: "Next task", fields: [] }"#,
            "Progress(30)",
            "Found(5)",
            "Problems",
        ]
    );

    let again = r#"[
        {"ability":"get_tree","treeId":"TREE","outcome":"ok","steps":50,"fresh":50,"done":10},
        {"ability":"get_tree","treeId":"TREE","outcome":"ok","steps":60,"fresh":10}]"#;
    assert_eq!(says("answer-again", again), read(60));
    assert_eq!(
        phone.answer_rows("answer-again"),
        Some(vec![roadmap(60, None)])
    );

    let all = r#"[
        {"ability":"list_trees","treeId":null,"outcome":"ok","steps":3},
        {"ability":"get_progress","treeId":"TREE","outcome":"ok","steps":30}]"#;
    assert_eq!(says("answer-all", all), Some(ReadLine::Roadmaps(3)));
    let two = r#"[
        {"ability":"get_progress","treeId":"TREE","outcome":"ok","steps":30},
        {"ability":"get_progress","treeId":"t_000000000000000b","outcome":"ok","steps":30}]"#;
    assert_eq!(says("answer-two", two), Some(ReadLine::Roadmaps(2)));

    // From before Coach read for itself: what its turn was told, and nothing of what it read beside that.
    let context = r#"[
        {"ability":"context","treeId":"TREE","outcome":"ok","steps":80,"done":40},
        {"ability":"get_nodes","treeId":"TREE","outcome":"ok","nodeIds":["first"],"steps":1,"fresh":1}]"#;
    assert_eq!(says("answer-context", context), read(80));
    assert_eq!(
        phone.answer_rows("answer-context").unwrap()[0],
        roadmap(80, Some(40))
    );

    let wrote = r#"[{"ability":"set_progress","treeId":"TREE","outcome":"ok"}]"#;
    assert_eq!(says("answer-wrote", wrote), None);
    let refused =
        r#"[{"ability":"get_nodes","treeId":"TREE","outcome":"unknown-step","nodeIds":["next"]}]"#;
    assert_eq!(says("answer-refused", refused), None);
    assert_eq!(phone.answer_rows("answer-refused"), Some(vec![]));
    assert_eq!(phone.answer_rows("nobody-said-it"), None);
}

#[test]
fn conversations_are_listed_by_what_they_are_about_those_of_the_open_roadmap_first() {
    let asked = Asked::new("room_list");
    let phone = &asked.phone;
    let own = phone.own_thread();
    let other = "t_000000000000000b";
    let listed = format!(r#"[{{"op":"create","t":"tree","id":"{other}"}}]"#);
    phone.write(1000, "self/roadmap", &listed);
    let named = r#"[{"op":"write","t":"meta","id":"meta","f":{"title":"Other roadmap"}}]"#;
    phone.write(1000, &format!("tree/{other}"), named);

    let about = |tree: &str, step: &str| format!(r#""treeId":"{tree}"{step},"title":"Big talk""#);
    let draft = r#","calls":[{"ability":"draft","treeId":"t_000000000000000a","outcome":"ok"}]"#;
    let threads = [
        ("of-a-step", about(Phone::TREE, r#","stepId":"next""#), ""),
        ("of-no-step", about(Phone::TREE, r#","stepId":"gone""#), ""),
        ("of-a-new-step", about(Phone::TREE, ""), draft),
        ("of-the-other", about(other, ""), ""),
        ("of-every-one", r#""title":"Big talk""#.to_owned(), ""),
        ("of-a-gone-one", about("t_000000000000000c", ""), ""),
    ];
    for (place, (id, fields, calls)) in threads.iter().enumerate() {
        phone.thread(id, fields);
        let fields = format!(r#""role":"coach","state":"completed"{calls}"#);
        phone.said(id, &format!("said-{id}"), 9000 - place as u64, &fields);
    }

    let rows = |list: &ConversationList| {
        let rows = list.window(0, list.count()).into_iter().map(|held| {
            let subject = match held.subject() {
                Subject::EveryRoadmap => "every roadmap".to_owned(),
                Subject::Roadmap { title, .. } => format!("{title:?}"),
                Subject::Step { title, label, .. } => format!("{label} of {title:?}"),
                Subject::NewStep { title, .. } => format!("a new step of {title:?}"),
            };
            let id = held.row().thread().id().as_str();
            let id = if id == own { "own" } else { id };
            let end = if held.is_answering() {
                ", answering"
            } else {
                ""
            };
            format!("{id}: {subject}{end}")
        });
        rows.collect::<Vec<String>>()
    };
    let list = phone.conversations(None);
    assert_eq!(
        rows(&list),
        [
            r#"own: Some("Original roadmap"), answering"#,
            r#"of-a-step: Next task of Some("Original roadmap")"#,
            r#"of-no-step: Some("Original roadmap")"#,
            r#"of-a-new-step: a new step of Some("Original roadmap")"#,
            r#"of-the-other: Some("Other roadmap")"#,
            "of-every-one: every roadmap",
            "of-a-gone-one: None",
        ]
    );
    assert_eq!((list.current(), list.is_whole()), (4, true));
    let place = |id: &str| list.place(&ThreadId::new(id).unwrap());
    assert_eq!([place("of-every-one"), place("gone-talk")], [Some(5), None]);
    let window = |first, count| list.window(first, count).len();
    assert_eq!([window(5, 9), window(9, 1)], [2, 0]);

    let only = phone.conversations(TreeId::new(other).ok());
    assert_eq!(rows(&only), [r#"of-the-other: Some("Other roadmap")"#]);
    assert_eq!(only.current(), 0);
}
