use std::path::Path;
use std::process::Command;
use std::time::Instant;
use std::{env, process};

use device_coach::asked::ChatDraft;
use device_coach::end::{EndState, TurnEnd};
use device_coach::product::{Abilities as _, ProductFailure, TurnRecords as _};
use device_kit::acts::Unwritten;
use device_roadmap::acts::change_beside::{BesideChange, ChangeBeside};
use device_roadmap::acts::change_step::ChangeStep;
use device_roadmap::acts::delete_roadmap::DeleteRoadmap;
use device_roadmap::acts::delete_steps::DeleteSteps;
use device_roadmap::acts::write_left::WriteLeft;
use device_roadmap::coach::proposals::apply_proposal::ApplyProposal;
use device_roadmap::coach::proposals::forget_replaced_words::ForgetReplacedWords;
use device_roadmap::coach::proposals::held_proposal::ProposalRefusal;
use device_roadmap::coach::proposals::reject_proposal::RejectProposal;
use device_roadmap::coach::proposals::review_proposal::ReviewProposal;
use device_roadmap::coach::proposals::settle_applying::SettleApplying;
use device_roadmap::coach::records::chat_drafts::Chat;
use device_roadmap::coach::records::keep_chat_draft::KeepChatDraft;
use device_roadmap::words::StepWords;
use product_roadmap::coach::ProposalState;
use product_roadmap::ids::{ProposalId, StepId};
use product_roadmap::values::{StepNoteText, SubtaskLabel};

use crate::phone::{Asked, Folder, Phone, call, call_id, parsed, words};

// What changes everything a proposal can change at once, which is written in four commits: the hue, the steps, what goes, and what is done.
fn every_part() -> &'static str {
    r#"{"treeId":"TREE","changes":[
    {"op":"recolor_kind","kind":"build","hue":"sky"},
    {"op":"rename_kind","kind":"build","label":"Making"},
    {"op":"rename","nodeId":"first","label":"Bigger task"},
    {"op":"describe","nodeId":"first","description":"What Coach wrote"},
    {"op":"remove_step","nodeId":"next"},
    {"op":"add_step","ref":"new:small","label":"Small task","prerequisites":["first"]},
    {"op":"set_progress","nodeId":"first","status":"complete"}]}"#
}

fn rename() -> &'static str {
    r#"{"treeId":"TREE","changes":[{"op":"rename","nodeId":"first","label":"Bigger task"}]}"#
}

// A phone whose Coach has proposed something in the one turn it had, over a roadmap with a person's own things in it.
fn proposed(name: &str, changes: &str) -> (Asked, ProposalId) {
    let mut asked = Asked::new(name);
    let kind = r#"[{"op":"create","t":"kind","id":"build","f":{"hue":"terracotta","label":"Build","ord":"a0"}}]"#;
    asked.phone.write(10_000, &format!("tree/{}", Phone::TREE), kind);
    let beside = vec![
        BesideChange::WriteNote(StepNoteText::new("My own note").unwrap()),
        BesideChange::AddSubtask(SubtaskLabel::new("My own subtask").unwrap()),
    ];
    let next = StepId::new("next").unwrap();
    asked.phone.act(10_000, ChangeBeside::new(Phone::tree(), next, beside));

    let read = r#"{"treeId":"TREE","nodeIds":["first"],"fields":["description"]}"#;
    assert!(asked.run("get_nodes", read).contains("first"));
    let answer = parsed(&asked.run("propose_roadmap_change", changes));
    let id = answer.get("proposalId").unwrap().as_str().unwrap();
    let id = ProposalId::new(id).unwrap();
    (asked, id)
}

// How an Apply leaves the proposal, once all of it is written.
fn applied(phone: &Phone, at: u64, id: &ProposalId) -> Result<ProposalState, ProposalRefusal> {
    assert_eq!(phone.finish(at), []);
    let applied = phone.act(at, ApplyProposal::new(id.clone()));

    assert_eq!(phone.finish(at), []);
    applied
}

#[test]
fn what_coach_proposes_changes_nothing_until_the_person_applies_it() {
    let (mut asked, id) = proposed("only_the_person", every_part());
    let before = asked.phone.drawn();
    let again = asked.run("propose_roadmap_change", every_part());
    let other = call("propose_roadmap_change", rename());
    let other = asked.turn.run(&other, &call_id("B"));
    let by_itself = asked.turn.run(&call("apply_proposal", "{}"), &call_id("B"));
    let end = TurnEnd::new(EndState::Completed, words("Done"), false, None);
    asked.turn.end(&end).unwrap();

    assert!(again.contains(id.as_str()));
    assert!(format!("{other:?}").contains("one-proposal"));
    assert_eq!(by_itself.err(), Some(ProductFailure::Fault));
    assert_eq!(asked.phone.drawn(), before);
    assert_eq!(asked.phone.held().proposals, 1);
    assert_eq!(asked.phone.pending(), Some(id.clone()));
    assert_eq!(asked.phone.held().receipts(), "[]");

    let open = asked.phone.proposal(&id);
    let review = open.review().unwrap().ok().unwrap();
    assert_eq!((review.done(), review.total()), (1, 2));
    assert_eq!(
        applied(&asked.phone, 20_000, &id),
        Ok(ProposalState::Applied)
    );

    let after = asked.phone.held();
    assert_eq!(after.step("first").unwrap().label(), "Bigger task");
    assert!(after.step("next").is_none() && after.is_done);
    assert_eq!(after.labelled("Small task"), 1);
    assert_eq!(asked.phone.pending(), None);
    assert_eq!(asked.phone.row(&format!("applying:{}", id.as_str())), None);
    assert_eq!(
        applied(&asked.phone, 21_000, &id),
        Ok(ProposalState::Applied)
    );
    assert_eq!(asked.phone.held().labelled("Small task"), 1);
}

#[test]
fn an_apply_over_a_roadmap_that_changed_since_says_so_and_writes_nothing() {
    let (asked, id) = proposed("changed_since", every_part());
    let phone = &asked.phone;
    let first = StepId::new("first").unwrap();
    let theirs = StepWords::default().with_label("My own words").unwrap();
    phone.act(20_000, ChangeStep::new(Phone::tree(), first, theirs));
    let before = phone.drawn();

    // It still says what it would do, for only an Apply asks whether the roadmap was written since.
    let reviewed = phone.act(21_000, ReviewProposal::new(id.clone()));
    assert_eq!(reviewed, Ok(ProposalState::Pending));
    assert_eq!(applied(phone, 22_000, &id), Ok(ProposalState::Stale));

    assert_eq!(phone.drawn(), before);
    assert_eq!(phone.proposal(&id).state(), ProposalState::Stale);
    assert_eq!(phone.pending(), None);
    assert_eq!(
        phone.act(23_000, RejectProposal::new(id)),
        Ok(ProposalState::Stale)
    );
}

#[test]
fn a_newer_proposal_overtakes_the_one_before_it_and_a_rejected_one_stays_so() {
    let (mut asked, older) = proposed("overtaken", every_part());
    let end = TurnEnd::new(EndState::Completed, words("Done"), false, None);
    asked.turn.end(&end).unwrap();
    let before = asked.phone.drawn();

    let mut later = Asked::later(asked.phone.clone());
    later.run("propose_roadmap_change", rename());
    let newer = asked.phone.pending().unwrap();

    assert_ne!(newer, older);
    assert_eq!(
        applied(&asked.phone, 20_000, &older),
        Ok(ProposalState::Replaced)
    );
    let rejected = asked.phone.act(21_000, RejectProposal::new(newer.clone()));
    assert_eq!(rejected, Ok(ProposalState::Rejected));
    assert_eq!(
        applied(&asked.phone, 22_000, &newer),
        Ok(ProposalState::Rejected)
    );
    assert_eq!(asked.phone.drawn(), before);
}

#[test]
fn the_words_an_apply_takes_the_place_of_are_kept_while_its_proposal_is_shown() {
    let (asked, id) = proposed("replaced_words", every_part());
    let phone = &asked.phone;
    applied(phone, 20_000, &id).unwrap();
    phone.act(21_000, ForgetReplacedWords);

    let open = phone.proposal(&id);
    let replaced = open.replaced().unwrap();
    let step = |id: &str| replaced.step(&StepId::new(id).unwrap()).unwrap();
    assert_eq!(step("first").label(), "Big task");
    assert_eq!(step("next").label(), "Next task");
    assert_eq!(step("next").note(), "My own note");
    assert_eq!(step("next").subtasks(), ["My own subtask"]);
    let row = phone.row(&format!("replaced:{}", id.as_str())).unwrap();
    assert!(row.contains(r#""kinds":[{"description":"","id":"build","label":"Build""#));

    let deleted = format!(
        r#"[{{"op":"delete","t":"coachProposal","id":"{}"}}]"#,
        id.as_str()
    );
    phone.write(22_000, "self/roadmap", &deleted);
    phone.act(23_000, ForgetReplacedWords);
    assert_eq!(phone.row(&format!("replaced:{}", id.as_str())), None);
}

#[test]
#[ignore = "it is killed: the test below runs it, in a process of its own"]
fn an_apply_that_is_killed() {
    let said = |name: &str| env::var(name).unwrap();
    let phone = Phone::new(Path::new(&said("ROADMAP_COACH_FOLDER")));
    let id = ProposalId::new(&said("ROADMAP_COACH_PROPOSAL")).unwrap();
    let commits: u64 = said("ROADMAP_COACH_KILLED_AT").parse().unwrap();

    for commit in 0..commits {
        let at = 20_000 + commit;
        match commit {
            0 => assert_eq!(
                phone.act(at, ApplyProposal::new(id.clone())),
                Ok(ProposalState::Applied)
            ),
            _ => assert!(phone.act(at, WriteLeft::new(Phone::tree()))),
        }
    }
    process::abort();
}

#[test]
fn an_apply_killed_between_its_commits_is_whole_after_the_next_start() {
    let (asked, id) = proposed("killed_apply", every_part());
    let folder = asked.folder.as_ref().unwrap();
    let before = asked.phone.drawn();
    let whole = folder.copy("killed_apply_whole");
    let whole_phone = Phone::new(whole.path());
    applied(&whole_phone, 20_000, &id).unwrap();
    let after = whole_phone.drawn();

    for commits in 0..=4 {
        let copy = folder.copy(&format!("killed_apply_{commits}"));
        let started = Command::new(env::current_exe().unwrap())
            .args(["--exact", "proposals::an_apply_that_is_killed", "--ignored"])
            .env("ROADMAP_COACH_FOLDER", copy.path())
            .env("ROADMAP_COACH_PROPOSAL", id.as_str())
            .env("ROADMAP_COACH_KILLED_AT", commits.to_string())
            .output()
            .unwrap();
        assert!(!started.status.success());

        let phone = Phone::new(copy.path());
        let open = phone.proposal(&id);
        let is_applied = commits > 0;
        assert_eq!(
            open.state() == ProposalState::Applied,
            is_applied,
            "{commits}"
        );
        assert_eq!(open.is_unfinished(), (1..4).contains(&commits), "{commits}");
        assert_eq!(phone.drawn() == before, !is_applied, "{commits}");
        assert_eq!(phone.drawn() == after, commits == 4, "{commits}");

        let unwritten = phone.roadmaps.finish(phone.plan(30_000).moment()).unwrap();
        assert_eq!(unwritten, []);
        assert_eq!(
            phone.drawn(),
            if is_applied {
                after.clone()
            } else {
                before.clone()
            }
        );
        let applying = phone.row(&format!("applying:{}", id.as_str()));
        assert_eq!(applying, None, "{commits}");
        let replaced = phone.row(&format!("replaced:{}", id.as_str()));
        assert_eq!(replaced.is_some(), is_applied, "{commits}");
    }
}

#[test]
fn an_apply_that_cannot_be_finished_says_so_and_the_next_one_waits_for_it() {
    let (mut asked, id) = proposed("unfinished", every_part());
    let phone = asked.phone.clone();
    let absent = r#"{"made":false,"left":[{"scope":"steps","changes":[{"op":"update","t":"node","id":"absent","f":{"label":""}}],"retire":[]}]}"#;
    phone.write_row(20_000, &format!("made:{}", Phone::TREE), absent);
    let before = phone.drawn();

    let unwritten = phone.finish(21_000);
    let came = phone.act(21_000, ApplyProposal::new(id.clone()));

    assert!(matches!(&unwritten[..], [Unwritten::Failed(_)]));
    assert_eq!(came, Err(ProposalRefusal::RoadmapNotReady(Phone::tree())));
    assert_eq!(phone.drawn(), before);
    assert_eq!(phone.pending(), Some(id));

    let end = TurnEnd::new(EndState::Completed, words("Done"), false, None);
    asked.turn.end(&end).unwrap();
    let mut next = Asked::later(phone);
    let answer = next.run("propose_roadmap_change", rename());
    assert_eq!(answer, "refused: roadmap-not-ready");
}

#[test]
fn an_apply_whose_new_step_waits_for_a_held_place_is_refused_and_writes_nothing() {
    let folder = Folder::new("full");
    let phone = Phone::new(folder.path());
    phone.make();
    phone.fill();

    let changes = r#"{"treeId":"TREE","changes":[
        {"op":"remove_step","nodeId":"next"},{"op":"add_step","ref":"new:small","label":"Small task"}]}"#;
    let mut asked = Asked::later(phone.clone());
    asked.run("propose_roadmap_change", changes);
    let id = phone.pending().unwrap();

    let refused = Err(ProposalRefusal::FullRoadmap(Phone::tree()));
    assert_eq!(applied(&phone, 20_000, &id), refused);
    assert_eq!(phone.held().labelled("Next task"), 1);
    assert_eq!(phone.pending(), Some(id));

    let steps = format!("tree/{}", Phone::TREE);
    phone.write(
        21_000,
        &steps,
        r#"[{"op":"delete","t":"node","id":"step3"}]"#,
    );
    let changes =
        r#"{"treeId":"TREE","changes":[{"op":"add_step","ref":"new:small","label":"Small task"}]}"#;
    let mut later = Asked::later(phone.clone());
    later.run("propose_roadmap_change", changes);
    let id = phone.pending().unwrap();

    // The person's own new step takes the last place, and a delete that can still be undone keeps its own.
    let own = r#"[{"op":"create","t":"node","id":"own","f":{"label":"My own step"}}]"#;
    phone.write(22_000, &steps, own);
    phone.act(
        23_000,
        DeleteSteps::new(Phone::tree(), vec![StepId::new("step4").unwrap()]),
    );

    let waits = Err(ProposalRefusal::RoadmapNotReady(Phone::tree()));
    assert_eq!(phone.act(24_000, ReviewProposal::new(id.clone())), waits);
    assert_eq!(applied(&phone, 25_000, &id), waits);
    assert_eq!(phone.pending(), Some(id));
}

#[test]
fn a_roadmap_whose_delete_can_be_undone_is_gone_for_coach_and_for_what_it_proposed() {
    let (mut asked, id) = proposed("deleted_whole", rename());
    let end = TurnEnd::new(EndState::Completed, words("Done"), false, None);
    asked.turn.end(&end).unwrap();
    let phone = asked.phone.clone();
    let mut later = Asked::later(phone.clone());

    phone.act(20_000, DeleteRoadmap::new(Phone::tree()));

    let renamed = r#"{"treeId":"TREE","nodeId":"first","label":"Bigger task"}"#;
    assert_eq!(
        later.run("update_node", renamed),
        "refused: unknown-roadmap"
    );
    assert_eq!(
        later.run("propose_roadmap_change", rename()),
        "refused: unknown-roadmap"
    );

    let gone = Err(ProposalRefusal::Gone(id.clone()));
    assert_eq!(phone.act(21_000, ReviewProposal::new(id.clone())), gone);
    assert_eq!(applied(&phone, 22_000, &id), gone);
}

// As it stands where another device deleted the roadmap before it knew of the proposal.
#[test]
fn a_proposal_that_outlives_its_roadmap_keeps_its_words_and_has_no_steps_to_draw() {
    let (asked, id) = proposed("outlives", rename());
    let phone = &asked.phone;
    assert_eq!(phone.proposal(&id).steps().len(), 2);

    let deleted = format!(r#"[{{"op":"delete","t":"tree","id":"{}"}}]"#, Phone::TREE);
    phone.write(20_000, "self/roadmap", &deleted);

    let open = phone.proposal(&id);
    let gone = ProposalRefusal::GoneRoadmap(Phone::tree());
    assert_eq!(open.review().and_then(Result::err), Some(&gone));
    assert_eq!(open.recorded().len(), 1);
    assert_eq!(open.steps().len(), 0);
}

#[test]
fn a_deleted_roadmap_takes_along_what_coach_and_the_phone_keep_about_it_and_nothing_else() {
    let (mut asked, id) = proposed("taken_along", every_part());
    let end = TurnEnd::new(EndState::Completed, words("Done"), false, None);
    asked.turn.end(&end).unwrap();
    let phone = &asked.phone;
    applied(phone, 20_000, &id).unwrap();
    phone.types("Small task?", "picture-of-the-small-task");

    let everywhere = Chat::new(None, None);
    let typed = ChatDraft::new("Every task?".to_owned(), None);
    phone.act(21_000, KeepChatDraft::new(everywhere.clone(), typed, None));

    let rows = [
        Phone::chat().row_key(),
        format!("picture:{}", Phone::PICTURE),
        "picture:picture-of-the-small-task".to_owned(),
        format!("replaced:{}", id.as_str()),
        everywhere.row_key(),
    ];
    let there = || rows.each_ref().map(|row| phone.row(row).is_some());
    let kept = || (phone.held().conversations, phone.held().proposals);
    assert_eq!((kept(), there()), ((1, 1), [true; 5]));

    let phones_own = [false, false, false, false, true];
    phone.act(22_000, DeleteRoadmap::new(Phone::tree()));
    assert_eq!((kept(), there()), ((0, 0), phones_own));

    // The records come back with the roadmap while that can be, and the phone's own rows went at once.
    phone.take_back(23_000);
    assert_eq!((kept(), there()), ((1, 1), phones_own));
}

#[test]
fn an_apply_first_writes_what_an_earlier_act_left() {
    let (asked, id) = proposed("left_before", every_part());
    let phone = &asked.phone;
    let left = r#"{"made":false,"left":[{"scope":"steps","changes":[{"op":"create","t":"node","id":"left","f":{"label":"Original task"}}],"retire":[]}]}"#;
    phone.write_row(20_000, &format!("made:{}", Phone::TREE), left);

    assert_eq!(applied(phone, 21_000, &id), Ok(ProposalState::Applied));

    assert_eq!(phone.held().labelled("Original task"), 1);
    assert_eq!(phone.held().labelled("Bigger task"), 1);
}

#[test]
fn a_proposal_whose_apply_has_parts_to_come_is_not_settled_before_they_are_written() {
    let (asked, id) = proposed("not_settled", every_part());
    let phone = &asked.phone;
    let applying = format!("applying:{}", id.as_str());
    phone.act(20_000, ApplyProposal::new(id.clone())).unwrap();

    assert_eq!(phone.act(21_000, SettleApplying), []);
    assert_eq!(phone.pending(), None);
    assert!(phone.row(&applying).is_some());
    assert!(phone.proposal(&id).is_unfinished());
    let other = phone.act(22_000, RejectProposal::new(id.clone()));
    assert_eq!(other, Ok(ProposalState::Applied));

    assert_eq!(
        phone.roadmaps.finish(phone.plan(23_000).moment()).unwrap(),
        []
    );
    assert_eq!(phone.row(&applying), None);
    assert_eq!(phone.act(24_000, SettleApplying), []);
}

#[test]
#[ignore = "it measures, in a release build"]
fn what_a_proposal_of_a_hundred_changes_costs_over_five_thousand_steps() {
    let folder = Folder::new("proposal_costs");
    let phone = Phone::new(folder.path());
    phone.grow(Phone::TREE, "Original roadmap", 5000);
    let mut asked = Asked::later(phone.clone());

    let changes = (0..100).map(|step| {
        format!(r#"{{"op":"rename","nodeId":"step{step:04}","label":"Bigger task {step}"}}"#)
    });
    let changes = changes.collect::<Vec<_>>().join(",");
    let changes = format!(r#"{{"treeId":"TREE","changes":[{changes}]}}"#);
    let started = Instant::now();
    asked.run("propose_roadmap_change", &changes);
    println!("proposed in {} us", started.elapsed().as_micros());

    let id = phone.pending().unwrap();
    let started = Instant::now();
    phone.proposal(&id);
    println!("read for review in {} us", started.elapsed().as_micros());
    let started = Instant::now();
    applied(&phone, 20_000, &id).unwrap();
    println!("applied in {} us", started.elapsed().as_micros());
    assert_eq!(phone.held().labelled("Bigger task 99"), 1);
}
