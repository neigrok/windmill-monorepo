use std::path::Path;
use std::sync::{Arc, Mutex};

use sync_conformance::probe::load_probe_registry;
use sync_conformance::scratch_folder::ScratchFolder;
use sync_core::id::{RecordId, ScopeRef, TreeId};
use sync_core::json::Json;
use sync_replica::clock::ClockReading;
use sync_replica::errors::{Malformed, MalformedReason, Refusal};
use sync_replica::gestures::gesture::{Gesture, SaidChange};
use sync_replica::instance::presence::Presence;
use sync_replica::outcome::{Answer, DecidedAnswer, LocalRefusal};
use sync_replica::queries::arguments::{ScopePart, ScopeType};
use sync_replica::queries::room::RoomQuery;
use sync_replica::queries::view::ViewQuery;
use sync_replica::replica::Replica;
use sync_replica::views::view::ViewKind;

use crate::asked::AskedQuery;
use crate::engine::Engine;
use crate::entropy::{Entropy, SystemEntropy};
use crate::errors::{CallError, TurnError};
use crate::file::StoreFile;
use crate::function::{Acted, ActingDesk, ActingFunction, WritePlan};

// What a product's function on a phone writes in several gestures, each of them decided from what the ones before it leave.

fn started(path: &Path) -> Engine {
    let replica = Replica::new(load_probe_registry().unwrap());
    let entropy = Box::new(SystemEntropy);
    Engine::new(
        StoreFile::new(path),
        replica,
        entropy,
        Presence::new(true),
        None,
    )
    .unwrap()
    .0
}

fn plan(engine: &Engine) -> WritePlan {
    let binding = engine.read(AskedQuery::Binding).unwrap();
    let Answer::Binding(binding) = binding.into_parts().0 else {
        unreachable!("the query for the binding is answered it");
    };
    WritePlan::new(binding, ClockReading::new(5000, 1000, "first boot"))
}

fn gesture(scope: &ScopeRef, change: &str) -> Gesture<SaidChange> {
    let registry = load_probe_registry().unwrap();
    let scope = Json::String(scope.to_string().into());
    let changes = Json::parse(format!("[{change}]").as_bytes()).unwrap();
    let opts = Json::parse(b"{}").unwrap();
    Gesture::decode(&registry, Some(&scope), Some(&changes), Some(&opts)).unwrap()
}

fn drawn(scope: &ScopeRef) -> ViewQuery {
    ViewQuery::new(ScopePart::Whole(scope.clone()), ViewKind::Drawn)
}

// A roadmap of John Doe's with two tags in it: the second is made after the first is seen there.
struct NewRoadmap {
    // Whether the board that governs the tree is created before its tags.
    with_its_board: bool,
}

impl ActingFunction for NewRoadmap {
    type Answer = (TreeId, Vec<String>);

    fn run(self, desk: &mut ActingDesk<'_, '_>) -> Result<Self::Answer, TurnError> {
        let own = ScopeRef::new("self/probe").unwrap();
        let board = ScopeType::new(desk.store().registry(), own.clone(), "board")?;
        let board = desk.mint_record_id(board)?.text().unwrap();
        let tree = TreeId::new(&board).unwrap();
        let scope = ScopeRef::Tree(tree.clone());
        if self.with_its_board {
            let create = format!(r#"{{"op":"create","t":"board","id":"{board}"}}"#);
            desk.stage(gesture(&own, &create))?;
        }

        let tag = ScopeType::new(desk.store().registry(), scope.clone(), "tag")?;
        let mut seen = Vec::new();
        for label in ["Oak", "Pine"] {
            let id = desk.mint_record_id(tag.clone())?.text().unwrap();
            let create =
                format!(r#"{{"op":"create","t":"tag","id":"{id}","f":{{"label":"{label}"}}}}"#);
            desk.stage(gesture(&scope, &create))?;

            // A tag that leaves its id to its label takes the same one in this reading and in the commit.
            desk.stage(gesture(
                &scope,
                r#"{"op":"create","t":"tag","label":"Birch"}"#,
            ))?;
            let view = desk.store().drawn(ScopePart::Whole(scope.clone()))?;
            seen.push(view.canonical().into_string());
        }
        Ok((tree, seen))
    }
}

#[test]
fn an_acting_function_reads_each_gesture_it_staged_and_its_act_is_committed_as_it_was_read() {
    let folder = ScratchFolder::new("acts").unwrap();
    let engine = started(&folder.new_store());

    let made = NewRoadmap {
        with_its_board: true,
    };
    let acted = engine.act_through(plan(&engine), false, made).unwrap();
    let Acted::Written(written) = acted else {
        panic!("no rule of the device refuses it");
    };
    let (tree, seen) = written.answer();
    let answer = written.settled().unwrap().decided().answer().map(DecidedAnswer::canonical);
    let answer = Json::parse(answer.unwrap().as_str().as_bytes()).unwrap();
    let stored = engine.read(AskedQuery::View(drawn(&ScopeRef::Tree(tree.clone())))).unwrap();
    let count = |view: &str| view.matches(r#""t":"tag""#).count();

    assert_eq!(stored.answer().canonical().as_str(), seen[1]);
    assert_eq!([count(&seen[0]), count(&seen[1])], [2, 4]);
    assert_eq!(
        answer.get("segments").and_then(Json::as_array).unwrap().len(),
        5
    );
}

// An id given in a tree nobody has yet is an id of a tree that is to be made, and nothing but its board makes it.
#[test]
fn an_act_given_an_id_in_a_tree_it_does_not_create_is_refused_and_leaves_nothing() {
    let folder = ScratchFolder::new("unborn").unwrap();
    let engine = started(&folder.new_store());

    let unmade = NewRoadmap {
        with_its_board: false,
    };
    let refused = engine.act_through(plan(&engine), false, unmade).unwrap_err();

    let unborn = Malformed::new(MalformedReason::Unborn).in_segment(0);
    let unborn = TurnError::Refused(Refusal::Malformed(unborn));
    assert_eq!(refused, CallError::Failed(unborn));
}

// It adds cards until the store has more than there is room for, looking at the room after each where it is told to look.
struct TooManyCards {
    looks: bool,
}

impl ActingFunction for TooManyCards {
    type Answer = Vec<u64>;

    fn run(self, desk: &mut ActingDesk<'_, '_>) -> Result<Vec<u64>, TurnError> {
        let own = ScopeRef::new("self/probe").unwrap();
        let card = ScopeType::new(desk.store().registry(), own.clone(), "card")?;

        let mut rooms = Vec::new();
        for number in 1..=4 {
            let id = RecordId::named(&format!("card000{number}")).text().unwrap();
            let create = format!(r#"{{"op":"create","t":"card","id":"{id}"}}"#);
            desk.stage(gesture(&own, &create))?;
            if self.looks {
                rooms.push(desk.store().read(&RoomQuery::new(card.clone())?)?.used());
            }
        }
        Ok(rooms)
    }
}

#[test]
fn a_gesture_a_cap_refuses_ends_the_act_at_its_next_question_or_at_its_commit_with_nothing_written()
{
    let folder = ScratchFolder::new("refused_acts").unwrap();
    let engine = started(&folder.new_store());
    let own = ScopeRef::new("self/probe").unwrap();

    let ended = [true, false].map(|looks| {
        let acted = engine.act_through(plan(&engine), false, TooManyCards { looks }).unwrap();
        match acted {
            Acted::Refused(refusal) => (refusal.segment(), refusal.refusal().code()),
            Acted::Written(_) => panic!("there is room for three cards"),
        }
    });
    let stored = engine.read(AskedQuery::View(drawn(&own))).unwrap();

    let cap = LocalRefusal::Cap {
        type_name: "card".into(),
        cap: 3,
    };
    assert_eq!(ended, [(3, cap.code()); 2]);
    assert_eq!(
        stored.answer().canonical().as_str(),
        r#"{"records":[],"visible":[]}"#
    );
}

// It asks for an id and makes nothing of it.
struct Nothing;

impl ActingFunction for Nothing {
    type Answer = ();

    fn run(self, desk: &mut ActingDesk<'_, '_>) -> Result<(), TurnError> {
        let own = ScopeRef::new("self/probe").unwrap();
        let board = ScopeType::new(desk.store().registry(), own, "board")?;
        desk.mint_record_id(board).map(|_| ())
    }
}

#[test]
fn a_function_that_stages_no_gesture_takes_no_turn_of_the_store() {
    let folder = ScratchFolder::new("no_act").unwrap();
    let engine = started(&folder.new_store());

    let acted = engine.act_through(plan(&engine), true, Nothing).unwrap();

    let Acted::Written(written) = acted else {
        panic!("there is nothing to refuse");
    };
    assert!(written.settled().is_none());
}

// The bytes of a record's id twice over, so every second one is taken, and how many were asked for each time. Of a gesture's id it says nothing.
struct EachIdTwice(Arc<Mutex<Vec<usize>>>);

impl Entropy for EachIdTwice {
    fn draw(&self, count: usize) -> Option<Vec<u8>> {
        if count == 64 {
            return Some(vec![9; count]);
        }
        let mut asked = self.0.lock().unwrap();
        asked.push(count);
        Some(vec![(asked.len() as u8).div_ceil(2); count])
    }
}

// Three boards: the first and the last leave their ids to their type, and the one between is given the id minted for it.
struct ThreeBoards;

impl ActingFunction for ThreeBoards {
    type Answer = String;

    fn run(self, desk: &mut ActingDesk<'_, '_>) -> Result<String, TurnError> {
        let own = ScopeRef::new("self/probe").unwrap();
        let unnamed = r#"{"op":"create","t":"board"}"#;
        desk.stage(gesture(&own, unnamed))?;

        let board = ScopeType::new(desk.store().registry(), own.clone(), "board")?;
        let id = desk.mint_record_id(board)?.text().unwrap();
        desk.stage(gesture(
            &own,
            &format!(r#"{{"op":"create","t":"board","id":"{id}"}}"#),
        ))?;
        desk.stage(gesture(&own, unnamed))?;

        let seen = desk.store().drawn(ScopePart::Whole(own))?;
        Ok(seen.canonical().into_string())
    }
}

#[test]
fn an_act_takes_no_id_twice_and_is_committed_by_the_bytes_it_was_read_by() {
    let folder = ScratchFolder::new("three_boards").unwrap();
    let replica = Replica::new(load_probe_registry().unwrap());
    let asked = Arc::new(Mutex::new(Vec::new()));
    let file = StoreFile::new(&folder.new_store());
    let entropy = Box::new(EachIdTwice(asked.clone()));
    let (engine, _) = Engine::new(file, replica, entropy, Presence::new(true), None).unwrap();
    asked.lock().unwrap().clear();

    let acted = engine.act_through(plan(&engine), false, ThreeBoards).unwrap();
    let Acted::Written(written) = acted else {
        panic!("no rule of the device refuses it");
    };
    let own = ScopeRef::new("self/probe").unwrap();
    let stored = engine.read(AskedQuery::View(drawn(&own))).unwrap();

    let seen = written.answer();
    let ids = ["b_11111111", "b_22222222", "b_33333333"];
    assert_eq!(ids.map(|id| seen.contains(id)), [true; 3]);
    assert_eq!(stored.answer().canonical().as_str(), seen);
    assert_eq!(*asked.lock().unwrap(), [8; 5]);
}
