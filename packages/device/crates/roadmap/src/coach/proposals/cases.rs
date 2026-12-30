use std::collections::{BTreeMap, BTreeSet};

use product_roadmap::account::Account;
use product_roadmap::coach::ProposalState;
use product_roadmap::ids::{AccountId, KindId, ProposalId, StepId, TreeId};
use product_roadmap::records::{Life, MarkStatus};
use serde_json::{Map, Value, json};
use sync_core::declarations::registry::Registry;
use sync_core::jcs::Canonical;

use crate::acts::act::Decision;
use crate::cases::{CaseRecord, Segment};
use crate::coach::proposals::apply_proposal::ApplyProposal;
use crate::coach::proposals::held_proposal::{ApplyingRow, HeldProposal, HeldProposals};
use crate::coach::proposals::reject_proposal::RejectProposal;
use crate::coach::proposals::replaced_words::ReplacedWords;
use crate::coach::proposals::review_proposal::ReviewProposal;
use crate::coach::proposals::review_row::{NamedStep, ReviewRow, RowEffect, RowHeadline, Touched};
use crate::coach::proposals::review_rows::ReviewRows;
use crate::coach::proposals::settle_applying::SettleApplying;
use crate::coach::records::coach_record::CoachRecord;
use crate::coach::records::record_refusal::RecordRefusal;
use crate::coach::stamps::RecordStamps;
use crate::coach::standing::{RoadmapCopy, StandingRoadmaps};
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::held::{Arrival, HeldRecords, RoadmapDates};
use crate::landing::LandingNote;
use crate::made_note::MadeNote;
use crate::step::workspace::Workspaces;

// What the phone of a case holds of a proposal and of the roadmaps around it.
struct Scene {
    proposals: HeldProposals,
    roadmaps: StandingRoadmaps,
    device: Map<String, Value>,
}

impl Scene {
    fn new(registry: &Registry, input: &Value) -> Scene {
        let records = |scope: &str, view: &str| -> Vec<CaseRecord> {
            let rows = input["scopes"][scope][view].as_array().into_iter().flatten();
            rows.map(|row| CaseRecord::new(registry, row, &[])).collect()
        };
        let device = input["device"].as_object().cloned().unwrap_or_default();

        let account = records("self/roadmap", "drawn");
        let account: Vec<DrawnRecord<'_>> = account.iter().map(CaseRecord::drawn).collect();
        let of_type =
            |name: &'static str| account.iter().filter(move |drawn| drawn.type_name() == name);
        let held = of_type(DrawnRecord::PROPOSAL).filter(|drawn| drawn.record().is_alive());
        let held: Vec<HeldProposal> =
            held.map(|drawn| CoachRecord::new(drawn).proposal().unwrap()).collect();
        let applying = device.keys().filter_map(|key| ApplyingRow::proposal(key)).collect();
        let trees: Vec<_> = of_type(DrawnRecord::TREE).map(|drawn| drawn.tree().unwrap()).collect();

        let is_whole = input["firstPullComplete"] != false;
        let mut roadmaps = Vec::new();
        let mut copies = BTreeMap::new();
        for tree in trees.iter().filter(|tree| tree.present()).map(|tree| tree.id()) {
            let steps = records(&format!("tree/{}", tree.text()), "drawn");
            let overlay = records(&format!("self/overlay/{}", tree.text()), "drawn");
            let held = HeldRecords {
                listed: None,
                steps: steps.iter().map(CaseRecord::drawn).collect(),
                overlay: overlay.iter().map(CaseRecord::drawn).collect(),
                arrival: if is_whole {
                    Arrival::Whole
                } else {
                    Arrival::Partial
                },
            };
            let roadmap = held.is_read().then(|| held.roadmap(tree).unwrap());

            let stored = records(&format!("tree/{}", tree.text()), "stored");
            let stored = stored.iter().map(CaseRecord::drawn);
            let stored = stored.filter(|drawn| drawn.type_name() == DrawnRecord::STEP);
            let stored = stored.filter(|drawn| drawn.record().is_alive());
            let stored = stored.map(|drawn| drawn.step().unwrap().id().clone());
            let is_shown =
                |step: &StepId| roadmap.as_ref().is_some_and(|roadmap| roadmap.has_step(step));
            let leaving: BTreeSet<_> = stored.filter(|step| !is_shown(step)).collect();

            let stamped = |scope, records: &[DrawnRecord<'_>]| -> Vec<RecordStamps> {
                records.iter().map(|drawn| RecordStamps::from_drawn(scope, drawn)).collect()
            };
            let mut stamps = stamped(RoadmapScope::Tree(tree), &held.steps);
            stamps.extend(stamped(RoadmapScope::Overlay(tree), &held.overlay));
            let copy = RoadmapCopy::new(None, RoadmapDates::default())
                .with_leaving(leaving)
                .with_workspaces(Workspaces::new(&held.overlay).unwrap())
                .with_stamps(stamps);
            copies.insert(tree, copy);
            roadmaps.extend(roadmap);
        }

        let account = Account::new(AccountId::new("John Doe"), trees, roadmaps).unwrap();
        Scene {
            proposals: HeldProposals::new(held, applying),
            roadmaps: StandingRoadmaps::new(account, copies, is_whole),
            device,
        }
    }

    // The words the proposal of a case takes the place of, which no other surface keeps in a row.
    fn replaced(&self, proposal: &ProposalId, tree: TreeId) -> Option<(String, Value)> {
        let held = self.proposals.find(proposal)?;
        let roadmap = self.roadmaps.account().roadmap(tree)?;
        let rows = ReviewRows::new(&held.changes()).recorded(Some(roadmap));
        let replaced = ReplacedWords::new(&rows, roadmap, self.roadmaps.copy(tree)?.workspaces());

        let row = replaced.row();
        let row = serde_json::from_str(Canonical::new(&row).as_str()).unwrap();
        (!replaced.is_empty()).then(|| (ReplacedWords::key(proposal), row))
    }
}

// A decision of a case as this phone writes it: a recolour in plain writes, which it cannot call by name yet, and the phone's rows with the first part of the roadmap's and not after the last.
fn as_written_here(decision: &Value, replaced: Option<(String, Value)>) -> Value {
    let mut decision = decision.clone();
    if decision.get("write").is_none() {
        return decision;
    }
    let segments = decision["write"]["segments"].as_array_mut().unwrap();

    for segment in segments.iter_mut() {
        let gesture = &mut segment["gesture"];
        if gesture["cmd"].is_object() {
            gesture["changes"] = gesture["predict"].take();
            gesture["atomic"] = json!(gesture["changes"].as_array().unwrap().len() > 1);
            gesture["cmd"] = Value::Null;
            gesture["predict"] = json!([]);
        }
    }

    let is_applying = |segment: &Value| {
        let mut rows = segment["gesture"]["local"].as_array().unwrap().iter();
        rows.any(|row| row["key"].as_str().unwrap().starts_with("applying:"))
    };
    let is_applied = segments.last().is_some_and(|last| {
        is_applying(last) && last["gesture"]["changes"].as_array().unwrap().is_empty()
    });
    if is_applied && segments.len() > 1 {
        let rows = segments.pop().unwrap()["gesture"]["local"].take();
        segments[0]["gesture"]["local"] = rows;
        if let Some((key, value)) = replaced {
            let rows = segments[0]["gesture"]["local"].as_array_mut().unwrap();
            rows.push(json!({ "key": key, "value": value }));
        }
    }
    decision
}

fn refused(refusal: &RecordRefusal) -> Value {
    let subject = |type_name: &str, id: &str| json!({ "t": type_name, "id": id });
    let gone = |subject: Value| json!({ "gone": { "subject": subject, "path": "predicted" } });

    match refusal {
        RecordRefusal::GoneProposal(id) => gone(subject("coachProposal", id.as_str())),
        RecordRefusal::GoneRoadmap(tree) => gone(subject("tree", &tree.text())),
        RecordRefusal::RoadmapUnavailable(tree) => json!({ "other": {
            "code": refusal.name(), "subject": subject("tree", &tree.text()),
            "detail": null, "path": "predicted",
        } }),
        RecordRefusal::GoneThread(_)
        | RecordRefusal::GoneMessage(_)
        | RecordRefusal::Final(_)
        | RecordRefusal::QuestionTooLong { .. }
        | RecordRefusal::BlankQuestion
        | RecordRefusal::TooManyPictures
        | RecordRefusal::Title(_)
        | RecordRefusal::AnswerTooLong { .. }
        | RecordRefusal::NotACode
        | RecordRefusal::RoadmapNotReady(_)
        | RecordRefusal::FullRoadmap(_) => panic!("no case refuses a proposal as {refusal:?}"),
    }
}

// The gestures of a decision in the order they are written, the first with what is left for later taken out of its note.
fn written<M>(registry: &Registry, decision: Decision<M>) -> (M, Vec<Segment>) {
    let (made, first, note) = decision.into_parts();
    let mut parts: Vec<_> = first.into_iter().collect();
    if let Some(mut note) = note {
        while let Some(part) = note.next_part() {
            parts.push(part);
        }
    }

    let parts = parts.into_iter();
    let segments = parts.map(|(scope, draft)| Segment::new(registry, scope, draft));
    (made, segments.collect())
}

fn judged(
    registry: &Registry,
    decision: Decision<Result<ProposalState, RecordRefusal>>,
) -> Result<(Value, Vec<Segment>), Value> {
    let (made, segments) = written(registry, decision);

    let state = made.map_err(|refusal| refused(&refusal))?;
    Ok((json!(state.name()), segments))
}

fn acted(
    registry: &Registry,
    scene: &Scene,
    input: &Value,
) -> Option<Result<(Value, Vec<Segment>), Value>> {
    let proposal = input["input"]["proposal"].as_str();
    let proposal = || ProposalId::new(proposal.unwrap()).unwrap();

    let decision = match input["action"].as_str().unwrap() {
        "ApplyProposal" => {
            let tree = scene.proposals.named(&proposal()).map(|(_, tree)| tree);
            let tree = tree.unwrap_or(TreeId::derived(1));
            let landing = scene.device.get(&LandingNote::key(tree)).map(CaseRecord::parsed);
            let landing = landing.as_ref().map(LandingNote::new).unwrap_or_default();
            let act = ApplyProposal::new(proposal());
            let made = MadeNote::new(tree);
            act.decision(&scene.proposals, &scene.roadmaps, landing, made).unwrap()
        }
        "ReviewProposal" => {
            ReviewProposal::new(proposal()).decision(&scene.proposals, &scene.roadmaps)
        }
        "RejectProposal" => RejectProposal::new(proposal()).decision(&scene.proposals),
        "SettleApplying" => {
            let mut rows: Vec<String> = scene.device.keys().cloned().collect();
            rows.sort();
            let settled = SettleApplying.decision(&rows, &scene.proposals, &BTreeSet::new());
            let (settled, segments) = written(registry, settled);
            let settled = settled.iter().map(ProposalId::as_str).collect::<Value>();
            return Some(Ok((settled, segments)));
        }
        "ProposalUndone" => return None,
        other => panic!("no act is called {other}"),
    };
    Some(judged(registry, decision))
}

#[test]
fn a_proposal_is_decided_as_every_shared_case_says() {
    let cases = include_str!("../../../../../../api-contract/roadmap/domain/apply-actions.json");
    let cases: Vec<Value> = serde_json::from_str(cases).unwrap();
    let registry = CaseRecord::registry();

    let mut answered = 0;
    let mut left_out = Vec::new();
    for case in &cases {
        let name = case["name"].as_str().unwrap();
        let input = &case["input"];
        let scene = Scene::new(&registry, input);
        let Some(came) = acted(&registry, &scene, input) else {
            left_out.push(input["action"].as_str().unwrap());
            continue;
        };

        let named =
            input["input"]["proposal"].as_str().filter(|_| input["action"] == "ApplyProposal");
        let named = named.map(|named| ProposalId::new(named).unwrap());
        let replaced = named.and_then(|named| {
            let (_, tree) = scene.proposals.named(&named).ok()?;
            scene.replaced(&named, tree)
        });
        let decision = as_written_here(&case["expect"]["decision"], replaced);
        let expected = decision.get("write").or(decision.get("unchanged"));
        let result = expected.map(|expected| expected["result"].clone());
        let expected = Segment::decided(&registry, &decision);
        let expected = expected.map(|segments| (result.unwrap(), segments));
        assert_eq!(came, expected, "{name}");
        answered += 1;
    }

    // No Undo is offered on a phone, so none is ever told of.
    assert_eq!(left_out, ["ProposalUndone"; 9]);
    assert_eq!(answered, 43);
}

// A row as a shared case writes it.
fn review_row(row: &Value) -> ReviewRow {
    let text = |value: &Value| value.as_str().unwrap().to_owned();
    let named = |step: &Value| {
        let id = StepId::new(step["id"].as_str().unwrap()).unwrap();
        NamedStep::new(id, text(&step["label"])).added(step["added"] == true)
    };
    let every = |steps: &Value| steps.as_array().unwrap().iter().map(named).collect::<Vec<_>>();
    let id = row["id"].as_str().unwrap();
    let touched = match row["subject"].as_str() {
        Some("kind") => Touched::Kind(KindId::new(id).unwrap()),
        _ => Touched::Step(StepId::new(id).unwrap()),
    };

    let mut effects = vec![RowEffect::Requires(every(&row["requires"]))];
    effects.extend(every(&row["drops"]).into_iter().map(RowEffect::Drops));
    effects.extend(every(&row["merged"]).into_iter().map(RowEffect::TakesIn));
    effects.push(RowEffect::SplitsInto(every(&row["parts"])));
    effects.extend((row["added"] == true).then_some(RowEffect::Adds));
    effects.extend((row["removed"] == true).then_some(RowEffect::Removes));
    effects.extend((row["linksChanged"] == true).then_some(RowEffect::ChangesLinks));
    let renamed = row["renamed"].as_str().map(str::to_owned);
    effects.push(RowEffect::Renames { from: renamed });
    if let Some(described) = row["described"].as_object() {
        effects.push(RowEffect::Describes {
            from: text(&described["from"]),
            to: text(&described["to"]),
        });
    }
    if let Some(kind) = row["kind"].as_object() {
        effects.push(RowEffect::Wears {
            kind: KindId::new(kind["id"].as_str().unwrap()).unwrap(),
            label: text(&kind["label"]),
        });
    }
    let marked = MarkStatus::Complete;
    effects.extend((row["status"] == marked.name()).then_some(RowEffect::Marks(marked)));

    let row = ReviewRow::new(touched, text(&row["label"]));
    effects.into_iter().fold(row, ReviewRow::with)
}

#[test]
fn a_change_is_told_first_by_what_every_shared_case_names() {
    let cases = include_str!("../../../../../../api-contract/roadmap/coach/changes.json");
    let cases: Vec<Value> = serde_json::from_str(cases).unwrap();

    let mut told = 0;
    for case in cases.iter().filter(|case| case["input"].get("row").is_some()) {
        let row = review_row(&case["input"]["row"]);
        let step = row.label();
        let line = match row.headline() {
            RowHeadline::AddsKind => format!("Add the kind {step}"),
            RowHeadline::RenamesKind { from: Some(from) } => {
                format!("Rename the kind {from} to {step}")
            }
            RowHeadline::Adds => format!("Add {step}"),
            RowHeadline::Splits { parts } => format!("Split {step} into {parts} steps"),
            RowHeadline::Removes => format!("Remove {step}"),
            RowHeadline::TakesIn { step: merged } => format!("Merge {merged} into {step}"),
            RowHeadline::Follows { step: new } if new.is_added() => {
                format!("{step} follows the new step")
            }
            RowHeadline::Follows { step: followed } => {
                format!("{step} follows {}", followed.label())
            }
            RowHeadline::FollowsSeveral { steps: 2 } => format!("{step} follows both"),
            RowHeadline::Leaves { step: left } => format!("{step} no longer follows {left}"),
            RowHeadline::Renames { from: Some(from) } => format!("Rename {from} to {step}"),
            RowHeadline::Describes => format!("Rewrite {step}’s description"),
            RowHeadline::ChangesLinks => format!("Change {step}’s links"),
            RowHeadline::MarksDone => format!("Mark {step} done"),
            RowHeadline::RenamesKind { from: None }
            | RowHeadline::RecolorsKind
            | RowHeadline::FollowsSeveral { .. }
            | RowHeadline::LeavesSeveral { .. }
            | RowHeadline::Renames { from: None }
            | RowHeadline::Moves { .. }
            | RowHeadline::MarksNotDone => unreachable!("no shared case is told by it"),
        };

        assert_eq!(case["expect"]["line"], line, "{}", case["name"]);
        told += 1;
    }
    assert_eq!(told, 22);

    // What no shared case is about.
    let touched = || Touched::Step(StepId::new("first").unwrap());
    let step = |label: &str| NamedStep::new(StepId::new(label).unwrap(), label.to_owned());
    let row = |effects: Vec<RowEffect>| {
        let row = ReviewRow::new(touched(), "Big task".to_owned());
        effects.into_iter().fold(row, ReviewRow::with)
    };
    let left = row(vec![
        RowEffect::Drops(step("a")),
        RowEffect::Drops(step("b")),
    ]);
    assert!(left.headline() == RowHeadline::LeavesSeveral { steps: 2 });
    let moved = row(vec![
        RowEffect::Wears {
            kind: KindId::new("build").unwrap(),
            label: "Build".to_owned(),
        },
        RowEffect::Marks(MarkStatus::Complete),
    ]);
    assert!(moved.headline() == RowHeadline::Moves { kind: "Build" });
    let reset = row(vec![RowEffect::Marks(MarkStatus::Unmarked)]);
    assert!(reset.headline() == RowHeadline::MarksNotDone);
}
