use std::sync::Arc;
use std::thread;
use std::time::Duration;

use device_ai::passes::PassSeat;
use device_ai::wire::request::Method;
use device_app::coach_turn::{CoachTurn, TurnNext};
use device_app::turn::{Answer, End, Lane, Turn};
use device_coach::asked::ChatField;
use device_coach::end::TurnOver;
use device_kit::acts::Held;
use device_kit::watch::{Observed, Watch};
use device_roadmap::board::BoardQuery;
use device_roadmap::coach::proposals::held_proposal::ProposalRefusal;
use device_roadmap::coach::proposals::review::ReviewMark;
use device_roadmap::coach::proposals::review_graph::ReviewGraph;
use device_roadmap::coach::records::chat_drafts::Chat;
use device_roadmap::coach::room::conversation::{RoomConversation, RoomMessage};
use device_roadmap::list::RoadmapList;
use device_roadmap::open::{Asked, OpenRoadmap};
use device_roadmap::read_plan::ReadPlan;
use product_roadmap::coach::ProposalState;
use product_roadmap::ids::{ThreadId, TreeId};
use product_roadmap::reads::graph::StepState;

use crate::desk::go_on;
use crate::kills::{Folder, hear_reply};
use crate::process::{Process, answer, call, sent};
use crate::wire::{self, Reply};

// A process of the app, and the roadmap its person asks about.
struct Planner {
    process: Process,
    tree: TreeId,
}

impl Planner {
    // The next process over the same files finds the roadmap that the first one made.
    fn new(folder: &Folder) -> Planner {
        let process = Process::new(folder);
        let list = process.0.roadmaps().0.unwrap().into_parts().0;
        if let (Some(tree), _) = process.0.first_roadmap(&list) {
            return Planner { process, tree };
        }

        let plan = ReadPlan::new("# Original roadmap\n\n- Big task\n- Next task\n");
        let made = made(process.0.mint_roadmap_id(&list));
        let made = process.0.create_roadmap(&list, made, &plan, "", None);
        let End::Done(tree) = made.end() else {
            panic!("the roadmap is made")
        };
        let tree = *tree;
        Planner { process, tree }
    }

    fn list(&self) -> Observed<Held<RoadmapList>> {
        self.process.0.roadmaps().0.unwrap()
    }

    fn open(&self) -> Box<Held<OpenRoadmap>> {
        match self.process.0.open_roadmap(self.tree).0.unwrap().into_parts().0 {
            Asked::Open(open) => open,
            Asked::Missing | Asked::OnItsWay(_) => panic!("it is on this phone"),
        }
    }

    // The steps by their names, each with what it has come to.
    fn steps(&self) -> Vec<(String, StepState)> {
        let open = self.open();
        let board = open.shown().board(&BoardQuery::default());
        let states = [StepState::Available, StepState::Locked, StepState::Complete];

        let steps = states.into_iter().flat_map(|state| {
            let rows = board.column(state).window(0, 9).iter();
            rows.map(move |row| (row.label().to_owned(), state)).collect::<Vec<_>>()
        });
        steps.collect()
    }

    fn field(&self) -> Held<ChatField<Chat>> {
        let chat = Chat::new(Some(self.tree), None);
        let (field, turn) = self.process.0.roadmap_question(chat);

        assert_eq!(turn, Turn::default());
        field.unwrap()
    }

    fn types(&self, words: &str) {
        let kept = self.process.0.keep_roadmap_question(&self.field(), words.to_owned(), None);

        assert_eq!(kept.end(), &End::Done(()));
    }

    fn ask(&self, thread: Option<ThreadId>) -> Option<Arc<CoachTurn>> {
        let asked = self.process.0.ask_roadmap_coach(&self.field(), thread, PassSeat::Installation);

        assert_eq!(asked.1, Turn::default());
        asked.0
    }

    fn take_up(&self) -> Option<Arc<CoachTurn>> {
        let (coach, turn) = self.process.0.take_up_roadmap_coach(PassSeat::Installation);

        assert_eq!(turn, Turn::default());
        coach
    }

    fn conversation(&self, thread: &str) -> Held<RoomConversation> {
        let thread = ThreadId::new(thread).unwrap();
        let (conversation, turn) = self.process.0.roadmap_conversation(thread);

        assert_eq!(turn, Turn::default());
        conversation.unwrap()
    }

    // What is said in it, and how each answer stands.
    fn said(&self, thread: &str) -> Vec<String> {
        let read = self.conversation(thread);
        let messages = read.shown().window(0, 9).into_iter().map(|message| match message {
            RoomMessage::Question(question) => question.message().text().unwrap().to_owned(),
            RoomMessage::Answer(answer) => {
                let text = answer.message().text().unwrap_or_default();
                format!("{:?}: {text}", answer.standing())
            }
        });

        messages.collect()
    }

    fn is_outdated(&self, watch: &Watch) -> bool {
        let (is_outdated, turn) = self.process.0.is_roadmap_outdated(watch);

        assert_eq!(turn, Turn::default());
        is_outdated
    }
}

fn made<R, M: Clone>(answer: Answer<R, M>) -> M {
    match answer.end() {
        End::Done(made) => made.clone(),
        End::Refused(_) | End::NotWritten | End::NotKnown => panic!("nothing was made"),
    }
}

#[test]
fn a_question_about_a_roadmap_is_answered_over_its_store_and_found_again_after_a_kill() {
    let folder = Folder::new("roadmap_turn");
    let planner = Planner::new(&folder);
    planner.types("Big task?");
    assert!(planner.ask(None).is_none());
    let nothing_left = planner.take_up().unwrap();
    assert!(matches!(
        go_on(&nothing_left),
        TurnNext::Over(TurnOver::Gone)
    ));

    let turn = planner.ask(None).unwrap();
    assert_eq!(turn.conversation(), None);
    assert_eq!(turn.step().changed(), [Lane::Roadmap]);
    let thread = turn.conversation().unwrap();
    assert_eq!(planner.said(&thread), ["Big task?", "Working(None): "]);

    let first = sent(&turn);
    let asked = String::from_utf8_lossy(first.body()).into_owned();
    assert!(asked.contains("Big task?") && asked.contains(r#""name":"set_progress""#));
    let step = planner.open();
    let step = step.shown().board(&BoardQuery::default());
    let step = step.column(StepState::Available).window(0, 1)[0].step().as_str().to_owned();
    let tree = planner.tree.text();
    let calls = format!(
        r#"{{"toolCall":{{"id":"one","name":"read_minds","input":{{}}}}}},{{"toolCall":{{"id":"two","name":"set_progress","input":{{"treeId":"{tree}","nodeId":"{step}","status":"complete"}}}}}},{{"toolCall":{{"id":"three","name":"set_progress","input":{{"treeId":"{tree}","nodeId":"gone","status":"complete"}}}}}}"#
    );
    let calls = answer(&first, &["One "], "tool_calls", &calls);
    hear_reply(&turn, Reply::Events(calls), || {});
    let second = sent(&turn);
    let end = answer(&second, &["two"], "completed", r#"{"text":"two"}"#);
    hear_reply(&turn, Reply::Events(end), || {});

    let over = go_on(&turn);
    assert!(matches!(over, TurnNext::Over(TurnOver::Recorded(_))));
    assert_eq!(planner.said(&thread), ["Big task?", "Whole: One two"]);
    assert_eq!(
        planner.steps(),
        [
            ("Big task".to_owned(), StepState::Available),
            ("Next task".to_owned(), StepState::Available),
            ("Original roadmap".to_owned(), StepState::Complete),
        ]
    );
    assert_eq!(
        planner.process.figures(&turn),
        [
            r#"roadmap_coach_ability: name "unoffered", outcome "not-offered""#,
            r#"roadmap_coach_ability: name "set_progress", outcome "ok""#,
            r#"roadmap_coach_ability: name "set_progress", outcome "unknown-step""#,
            r#"roadmap_coach_turn: ability_calls 2, answer_bytes 7, refusals 1, rounds 2, seat "anon", state "completed", truncated "false""#,
        ]
    );

    // The process ends with the first words of an answer, which the service still has.
    planner.types("Small task?");
    let turn = planner.ask(ThreadId::new(&thread).ok()).unwrap();
    let left = sent(&turn);
    let mut events = answer(&left, &["Three"], "truncated", r#"{"text":"Three"}"#);
    let unheard = events.split_off(1);
    turn.begin_answer(200, "text/event-stream");
    wire::hear(&turn, &events[0]);
    drop((turn, planner));

    let planner = Planner::new(&folder);
    planner.types("Next task?");
    assert!(planner.ask(None).is_none());
    let taken_up = planner.take_up().unwrap();
    let asked = sent(&taken_up);
    assert_eq!(asked.method(), Method::Get);
    assert_eq!(call(&asked), call(&left));
    let whole = events.into_iter().chain(unheard).collect();
    hear_reply(&taken_up, Reply::Events(whole), || {});
    let over = go_on(&taken_up);
    assert!(matches!(over, TurnNext::Over(TurnOver::Recorded(_))));
    assert_eq!(
        planner.said(&thread),
        [
            "Big task?",
            "Whole: One two",
            "Small task?",
            "CutShort: Three"
        ]
    );
    let figure = r#"roadmap_coach_turn: ability_calls 0, answer_bytes 5, refusals 0, rounds 0, seat "anon", state "completed", truncated "true""#;
    assert_eq!(planner.process.figures(&taken_up).last().unwrap(), figure);
    assert!(planner.take_up().is_none());
}

// A roadmap that a person only looks at does not stand in their list.
#[test]
fn coach_reads_a_roadmap_that_is_not_the_persons_own_and_is_offered_no_change_to_it() {
    let folder = Folder::new("roadmap_of_somebody");
    let planner = Planner::new(&folder);
    go_on(&planner.take_up().unwrap());
    let somebodys = Planner {
        tree: TreeId::new("t_000000000000000b").unwrap(),
        ..planner
    };
    somebodys.types("Big task?");

    let asked = sent(&somebodys.ask(None).unwrap());

    let asked = String::from_utf8_lossy(asked.body()).into_owned();
    let offered = ["get_tree", "set_progress", "propose_roadmap_change"];
    let offered = offered.map(|name| asked.contains(&format!(r#""name":"{name}""#)));
    assert_eq!(offered, [true, false, false]);
}

#[test]
fn a_growing_answer_leaves_the_roadmaps_as_they_were_read_and_a_mark_of_coachs_does_not() {
    let folder = Folder::new("roadmap_growing");
    let planner = Planner::new(&folder);
    go_on(&planner.take_up().unwrap());
    planner.types("Big task?");
    let turn = planner.ask(None).unwrap();
    let first = sent(&turn);
    let step = planner.open();
    let step = step.shown().board(&BoardQuery::default());
    let step = step.column(StepState::Available).window(0, 1)[0].step().as_str().to_owned();
    let (_, listed) = planner.list().into_parts();
    let writes_before = turn.text_writes();

    let mark = format!(
        r#"{{"text":"One two three"}},{{"toolCall":{{"id":"one","name":"set_progress","input":{{"treeId":"{}","nodeId":"{step}","status":"complete"}}}}}}"#,
        planner.tree.text()
    );
    let events = answer(&first, &["One ", "two ", "three"], "tool_calls", &mark);
    let [started, one, two, three, ended] = <[Vec<u8>; 5]>::try_from(events).unwrap();
    turn.begin_answer(200, "text/event-stream");
    wire::hear(&turn, &started);

    // Words are written once a second.
    let grown = [one, two].map(|piece| {
        thread::sleep(Duration::from_millis(1100));
        let (_, heard) = wire::hear(&turn, &piece);
        let changed = heard.iter().flat_map(|turn| turn.changed().to_vec());
        let changed = changed.collect::<Vec<Lane>>();
        (
            turn.text_writes() - writes_before,
            changed,
            planner.is_outdated(&listed),
        )
    });
    assert_eq!(grown, [(1, vec![], false), (2, vec![], false)]);

    // The last of them come within that second, and nothing has to follow them.
    wire::hear(&turn, &three);
    thread::sleep(Duration::from_millis(turn.shows_in().unwrap_or(0)));
    assert_eq!(turn.show_text().changed(), []);
    assert_eq!(
        (turn.text_writes() - writes_before, turn.shows_in()),
        (3, None)
    );
    assert_eq!(
        planner.said(&turn.conversation().unwrap())[1],
        "Working(None): One two three"
    );

    wire::hear(&turn, &ended);
    let mut changed = Vec::new();
    while let TurnNext::Steps = turn.next().0 {
        changed.extend_from_slice(turn.step().changed());
    }
    assert!(changed.contains(&Lane::Roadmap));
    assert!(planner.is_outdated(&listed));
}

// The steps that a review does something to, by their names: they stand in the order of their ids, which are drawn at random.
fn marked(graph: &ReviewGraph) -> Vec<(&str, ReviewMark)> {
    let steps = graph.picture().roadmap().steps().iter().zip(graph.steps());
    let marked = steps.filter(|(_, mark)| **mark != ReviewMark::Kept);

    marked.map(|(step, mark)| (step.label(), *mark)).collect()
}

#[test]
fn what_coach_proposes_is_applied_from_the_review_the_person_opened() {
    let folder = Folder::new("roadmap_proposal");
    let planner = Planner::new(&folder);
    go_on(&planner.take_up().unwrap());
    planner.types("Big task?");
    let turn = planner.ask(None).unwrap();
    let first = sent(&turn);
    let step = planner.open();
    let step = step.shown().board(&BoardQuery::default());
    let step = step.column(StepState::Available).window(0, 1)[0].step().as_str().to_owned();
    let proposed = format!(
        r#"{{"toolCall":{{"id":"one","name":"propose_roadmap_change","input":{{"treeId":"{}","changes":[{{"op":"rename","nodeId":"{step}","label":"Bigger task"}},{{"op":"set_progress","nodeId":"{step}","status":"complete"}}]}}}}}}"#,
        planner.tree.text()
    );
    let proposed = answer(&first, &["One "], "tool_calls", &proposed);
    hear_reply(&turn, Reply::Events(proposed), || {});
    let end = answer(&sent(&turn), &["two"], "completed", r#"{"text":"two"}"#);
    hear_reply(&turn, Reply::Events(end), || {});
    go_on(&turn);

    let conversation = planner.conversation(&turn.conversation().unwrap());
    let window = conversation.shown().window(1, 1);
    let [RoomMessage::Answer(answer)] = &window[..] else {
        panic!("the answer stands there")
    };
    let [card] = answer.proposals() else {
        panic!("it proposed one thing")
    };
    let id = card.id().clone();
    let device = &planner.process.0;
    let (open, turn) = device.open_proposal(&conversation, id.clone());
    assert_eq!((turn.changed(), turn.reports()), (&[][..], &[][..]));
    let open = open.unwrap().unwrap();
    assert_eq!(open.shown().state(), ProposalState::Pending);
    assert_eq!(planner.steps()[0].0, "Original roadmap");

    let (graph, turn) = device.roadmap_review_graph(&open);
    let graph = graph.unwrap();
    assert_eq!(turn, Turn::default());
    assert_eq!(marked(&graph), [("Bigger task", ReviewMark::Changed)]);

    assert_eq!(
        device.apply_proposal(&open),
        Answer::new(
            End::Done(ProposalState::Applied),
            Turn::written(Lane::Roadmap)
        )
    );
    let applied = [
        ("Big task".to_owned(), StepState::Available),
        ("Next task".to_owned(), StepState::Available),
        ("Bigger task".to_owned(), StepState::Complete),
    ];
    assert_eq!(planner.steps(), applied);
    let still = Answer::new(End::Done(ProposalState::Applied), Turn::default());
    assert_eq!(device.reject_proposal(&conversation, id.clone()), still);
    let applied = device.open_proposal(&conversation, id.clone()).0.unwrap().unwrap();
    assert_eq!(applied.shown().state(), ProposalState::Applied);
    let record = device.roadmap_review_graph(&applied).0.unwrap();
    assert_eq!(marked(&record), [("Bigger task", ReviewMark::Changed)]);

    let list = device.roadmap_conversations(Some(planner.tree), None).0.unwrap();
    let thread = list.shown().window(0, 1)[0].row().thread().id().clone();
    let delete = || device.delete_roadmap_conversation(&list, thread.clone());
    let deleted = |turn| Answer::new(End::Done(()), turn);
    assert_eq!(delete(), deleted(Turn::written(Lane::Roadmap)));
    assert_eq!(delete(), deleted(Turn::default()));
    assert!(device.open_proposal(&conversation, id.clone()).0.unwrap().is_none());
    let gone = End::Refused(ProposalRefusal::Gone(id));
    assert_eq!(device.apply_proposal(&open).end(), &gone);
}

// Nobody is signed in, so no other device ever ends the turn that came with the copy. The phone it was copied from goes on with it.
#[test]
fn a_turn_that_ran_as_the_phone_was_copied_is_interrupted_on_the_copy_alone() {
    let folder = Folder::new("roadmap_copied");
    let planner = Planner::new(&folder);
    go_on(&planner.take_up().unwrap());
    planner.types("Big task?");
    let turn = planner.ask(None).unwrap();
    let left = sent(&turn);
    let thread = turn.conversation().unwrap();
    let mut events = answer(&left, &["Three"], "completed", r#"{"text":"Three"}"#);
    let unheard = events.split_off(1);
    turn.begin_answer(200, "text/event-stream");
    wire::hear(&turn, &events[0]);

    let new_folder = folder.copied("roadmap_copied_new");
    let new = Planner::new(&new_folder);
    assert!(matches!(
        go_on(&new.take_up().unwrap()),
        TurnNext::Over(TurnOver::Gone)
    ));
    assert_eq!(new.said(&thread), ["Big task?", "Interrupted: "]);
    new.types("Small task?");
    let asked = new.ask(None).unwrap();
    assert_ne!(call(&sent(&asked)), call(&left));
    drop((asked, new));

    wire::hear(&turn, &unheard.concat());
    go_on(&turn);
    assert_eq!(planner.said(&thread), ["Big task?", "Whole: Three"]);

    // The next process has nothing left to find.
    let new = Planner::new(&new_folder);
    go_on(&new.take_up().unwrap());
    assert_eq!(new.said(&thread), ["Big task?", "Interrupted: "]);
}
