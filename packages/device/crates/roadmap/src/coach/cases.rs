use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use product_roadmap::account::Account;
use product_roadmap::folders::{Folder, FolderName, Folders};
use product_roadmap::ids::{AccountId, FolderId, FracKey, KindId, StepId, TreeId};
use product_roadmap::records::{
    Branch, Edge, Hue, Kind, Link, Mark, MarkStatus, Meta, Parent, Pointer, Step, Tree,
};
use product_roadmap::roadmap::Roadmap;
use product_roadmap::time::{EpochMillis, RecordStamp, Stamp};
use product_roadmap::values::{
    KindDescription, KindLabel, Links, StepDescription, StepLabel, SubtaskLabel,
};
use serde_json::{Value, json};
use sync_core::jcs::Canonical;
use sync_core::json::Json;

use crate::acts::mark_step::StepMark;
use crate::cases::CaseRecord;
use crate::coach::ability::{ReadAbility, WriteAbility};
use crate::coach::coach_write::{CoachWrite, StepWrite};
use crate::coach::input::CallInput;
use crate::coach::pages::ReadPages;
use crate::coach::profile::RoadmapCoach;
use crate::coach::proposals::fold::ProposalFold;
use crate::coach::proposals::propose::{ProposeRoadmapChange, ProposedChange};
use crate::coach::proposals::review::ProposalReview;
use crate::coach::proposals::review_row::{NamedStep, ReviewRow};
use crate::coach::proposals::review_rows::ReviewRows;
use crate::coach::proposals::sent_change::ChangeOp;
use crate::coach::refusal::CoachRefusal;
use crate::coach::setting::Setting;
use crate::coach::stamps::RecordStamps;
use crate::coach::standing::{RoadmapCopy, StandingRoadmaps};
use crate::coach::standing_roadmap::StandingRoadmap;
use crate::coach::step_form::{DraftStep, StepForm};
use crate::coach::turn_reads::{ReadWords, TurnReads};
use crate::drawn::RoadmapScope;
use crate::held::RoadmapDates;
use crate::step::workspace::Workspaces;

fn parsed(value: &Value) -> Json {
    Json::parse(value.to_string().as_bytes()).unwrap()
}

fn written(value: &Json) -> Value {
    serde_json::from_str(Canonical::new(value).as_str()).unwrap()
}

fn text(value: &Value) -> String {
    value.as_str().unwrap().to_owned()
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn step(value: &Value) -> StepId {
    StepId::new(value.as_str().unwrap()).unwrap()
}

fn tree(value: &Value) -> Option<TreeId> {
    value.as_str().map(|tree| TreeId::new(tree).unwrap())
}

fn hue(value: &Value) -> Hue {
    let mut palette = Hue::palette().into_iter();
    palette.find(|hue| hue.name() == value.as_str().unwrap()).unwrap()
}

fn time(value: &Value) -> Option<EpochMillis> {
    value.as_u64().map(EpochMillis::new)
}

fn stamp(value: &Value) -> RecordStamp {
    let Some(stamp) = value.as_str() else {
        return RecordStamp::Unstamped;
    };

    let mut parts = stamp.splitn(3, ':');
    let ms = parts.next().unwrap().parse().unwrap();
    let counter = parts.next().unwrap().parse().unwrap();
    RecordStamp::Minted(Stamp::new(ms, counter, parts.next().unwrap()))
}

fn links(value: &Value) -> Vec<Link> {
    let links = list(value).iter().map(|link| Link::new(text(&link["url"]), text(&link["label"])));
    links.collect()
}

fn roadmap(given: &Value) -> Roadmap {
    let steps = list(&given["nodes"]).iter().map(|node| {
        let branch = tree(&node["branch"]);
        Step::new(step(&node["id"]), stamp(&node["born"]))
            .with_present(node["present"].as_bool().unwrap())
            .with_label(text(&node["label"]))
            .with_icon(text(&node["icon"]))
            .with_color(hue(&node["color"]))
            .with_description(text(&node["description"]))
            .with_ord(FracKey::new(node["ord"].as_str().unwrap()))
            .with_links(links(&node["links"]))
            .with_branch(branch.map(|tree| Branch::new(tree, stamp(&node["branchStamp"]))))
    });
    let edges = list(&given["edges"]).iter().map(|edge| {
        Edge::new(step(&edge["from"]), step(&edge["to"]))
            .with_present(edge["present"].as_bool().unwrap())
    });
    let kinds = list(&given["kinds"]).iter().map(|kind| {
        Kind::new(
            KindId::new(kind["id"].as_str().unwrap()).unwrap(),
            stamp(&kind["born"]),
        )
        .with_present(kind["present"].as_bool().unwrap())
        .with_ord(FracKey::new(kind["ord"].as_str().unwrap()))
        .with_hue(hue(&kind["hue"]))
        .with_label(text(&kind["label"]))
        .with_description(text(&kind["description"]))
    });

    let marks = list(&given["marks"]).iter().map(|mark| {
        let status = match mark["status"].as_str().unwrap() {
            "complete" => MarkStatus::Complete,
            _ => MarkStatus::Unmarked,
        };
        let made = Mark::new(step(&mark["node"]), status, stamp(&mark["stamp"]));
        let made = time(&mark["recordedAt"]).into_iter().fold(made, Mark::with_recorded_at);
        time(&mark["deviceAt"]).into_iter().fold(made, Mark::with_device_at)
    });
    let pointers = list(&given["pointers"]).iter().map(|pointer| {
        let opens = tree(&pointer["opens"]).unwrap();
        Pointer::new(step(&pointer["node"]), opens, stamp(&pointer["setAt"]))
            .with_present(pointer["present"].as_bool().unwrap())
    });
    let meta = &given["meta"];
    let meta = meta.is_object().then(|| {
        Meta::new(text(&meta["title"]))
            .with_guide(text(&meta["guide"]))
            .with_guide_inherited(meta["guideInherited"].as_bool().unwrap())
    });

    Roadmap::new(
        tree(&given["id"]).unwrap(),
        meta,
        steps.collect(),
        edges.collect(),
        kinds.collect(),
        marks.collect(),
        pointers.collect(),
    )
    .unwrap()
}

fn stamps(given: &Value) -> Vec<RecordStamps> {
    let written = |at: &str| sync_core::stamp::Stamp::parse(at).unwrap();

    let stamped = list(given).iter().map(|row| {
        let scope = row["scope"].as_str().unwrap();
        let of = TreeId::new(scope.rsplit('/').next().unwrap()).unwrap();
        let scope = match scope.starts_with("tree/") {
            true => RoadmapScope::Tree(of),
            false => RoadmapScope::Overlay(of),
        };
        let made = RecordStamps::new(scope, row["t"].as_str().unwrap(), parsed(&row["id"]));
        let made = made.with_life(row["life"].as_str().map(written));
        let fields = row["f"].as_object().unwrap().iter();
        fields.fold(made, |made, (field, at)| {
            made.with_field(field, written(at.as_str().unwrap()))
        })
    });
    stamped.collect()
}

fn workspaces(given: &Value, of: &Value) -> Workspaces {
    let subtasks = list(&given["subtasks"]).iter().filter(|subtask| subtask["tree"] == *of);
    let registry = CaseRecord::registry();
    let records = subtasks.enumerate().map(|(at, subtask)| {
        let at_first = "1000:0:r_aaaaaaaaaaaa";
        let row = json!({
            "t": "subtask", "id": format!("sub{at:05}"), "seq": 1, "born": at_first, "life": ["alive", at_first],
            "f": {
                "step": [subtask["step"], at_first], "label": [subtask["label"], at_first],
                "done": [subtask["done"], at_first], "ord": [format!("a{at}"), at_first],
            },
        });
        CaseRecord::new(&registry, &row, &[])
    });
    let records: Vec<CaseRecord> = records.collect();

    let drawn: Vec<_> = records.iter().map(CaseRecord::drawn).collect();
    Workspaces::new(&drawn).unwrap()
}

fn standing(given: &Value) -> StandingRoadmaps {
    let mut trees = Vec::new();
    let mut roadmaps = Vec::new();
    let mut copies = BTreeMap::new();
    let stamps = stamps(&given["stamps"]);
    for held in list(&given["trees"]) {
        let id = tree(&held["id"]).unwrap();
        let parent = &held["parent"];
        let parent = tree(&parent["tree"]).map(|above| Parent::new(above, step(&parent["step"])));
        let folder = held["folder"].as_str().map(|folder| FolderId::new(folder).unwrap());
        let listed = Tree::new(id, parent).with_folder(folder);
        trees.push(listed.with_present(held["present"].as_bool().unwrap()));
        if held["read"] == "loaded" {
            roadmaps.push(roadmap(held));
        }

        let leaving = list(&given["held"]).iter().filter(|leaving| leaving["tree"] == held["id"]);
        let leaving: BTreeSet<StepId> = leaving.map(|leaving| step(&leaving["step"])).collect();
        let title = held["meta"]["title"].as_str().map(str::to_owned);
        let copy = RoadmapCopy::new(title, RoadmapDates::default())
            .with_leaving(leaving)
            .with_workspaces(workspaces(given, &held["id"]))
            .with_stamps(stamps.clone());
        let is_own = held["own"].as_bool().unwrap();
        copies.insert(id, if is_own { copy } else { copy.read_only() });
    }

    let folders = list(&given["folders"]).iter().map(|held| {
        let id = FolderId::new(held["id"].as_str().unwrap()).unwrap();
        Folder::new(
            id,
            stamp(&held["born"]),
            FolderName::new(&text(&held["name"])),
        )
        .with_present(held["present"].as_bool().unwrap())
        .with_guide(text(&held["guide"]))
    });
    let folders = Folders::new(folders.collect()).unwrap();
    let account = Account::new(AccountId::new("John Doe"), trees, roadmaps).unwrap();
    StandingRoadmaps::new(account.with_folders(folders), copies, true)
}

fn reads(given: &Value) -> TurnReads {
    let reads = TurnReads::default().with_seen(stamps(&given["seen"]));
    list(&given["words"]).iter().fold(reads, |reads, read| {
        let links = read["links"].as_array().map(|links| links.iter().map(parsed).collect());
        let words = ReadWords::new(read["description"].as_str().map(str::to_owned), links);
        reads.with_words(tree(&read["tree"]).unwrap(), step(&read["step"]), words)
    })
}

fn form(case: &Value) -> Option<StepForm> {
    let given = &case["given"]["draft"];
    let steps = |side: &Value| list(side).iter().map(step).collect();

    given.is_object().then(|| {
        let about = tree(&case["about"]).unwrap();
        StepForm::new(about, step(&given["step"]), hue(&given["color"]))
            .with_label(text(&given["label"]))
            .with_description(text(&given["description"]))
            .with_requires(steps(&given["requires"]))
            .with_opens(steps(&given["opens"]))
            .with_links(links(&given["links"]))
    })
}

fn refused(refusal: &CoachRefusal) -> Value {
    let mut told = json!({"code": refusal.code().name()});
    if let Some(about) = refusal.about() {
        told["id"] = json!(about);
    }
    if let Some(at) = refusal.at() {
        told["at"] = json!(at);
    }

    json!({"refused": told})
}

// A write as the corpus names what a person does by hand, with the id a new step would take.
fn acts(write: &CoachWrite, minted: Option<&StepId>) -> Value {
    let tree = write.tree().text();
    let said = |words: &crate::words::StepWords| {
        let changes = words.changes(None).into_iter();
        let changes = changes.map(|(field, value)| (field.to_owned(), written(&value)));
        Value::Object(changes.collect())
    };

    let acts = match write.write() {
        StepWrite::Mark(step, StepMark::Reset) => {
            vec![json!({"action": "Reset", "input": {"tree": tree, "step": step.as_str()}})]
        }
        StepWrite::Mark(step, StepMark::Complete { out_of_order }) => {
            assert!(!out_of_order);
            vec![json!({"action": "Complete", "input": {"tree": tree, "step": step.as_str()}})]
        }
        StepWrite::Change {
            step,
            words,
            subtasks,
        } => {
            let step = step.as_str();
            let changes = said(words);
            let change = json!({"action": "ChangeStep", "input": {"tree": tree, "step": step, "changes": changes}});
            let change = (changes != json!({})).then_some(change);
            let added = subtasks.iter().map(|label| {
                json!({"action": "AddSubtask", "input": {"tree": tree, "step": step, "label": label.as_str()}})
            });
            change.into_iter().chain(added).collect()
        }
        StepWrite::Create {
            words,
            prerequisites,
        } => {
            let prerequisites: Vec<&str> = prerequisites.iter().map(StepId::as_str).collect();
            let id = minted.unwrap().as_str();
            vec![json!({"action": "CreateStep", "input": {
                "tree": tree, "step": said(words), "prerequisites": prerequisites, "id": id,
            }})]
        }
        StepWrite::Link(link) => {
            let step = link.to().as_str();
            vec![json!({"action": "ChangePrerequisites", "input": {
                "tree": tree, "step": step, "add": [link.from().as_str()], "remove": [],
            }})]
        }
    };
    Value::Array(acts)
}

fn noted(reads: &TurnReads) -> Value {
    let seen: Vec<Value> = reads.seen().iter().map(|seen| written(&seen.json())).collect();
    let words = reads.words().into_iter();
    let words: Vec<Value> =
        words.map(|(tree, step, words)| written(&words.json(tree, step))).collect();

    json!({"seen": seen, "words": words})
}

// The present kinds and steps of a roadmap in the order it shows them, each step with what it follows and how it stands.
fn folded(roadmaps: &StandingRoadmaps, tree: TreeId) -> Value {
    let standing = roadmaps.open(&tree.text(), Some(tree)).unwrap();
    let kinds = standing.roadmap().present_kinds().into_iter().map(|kind| {
        json!({"id": kind.id().as_str(), "label": kind.label(), "hue": kind.hue().name(), "description": kind.description()})
    });
    let steps = standing.graph().steps().iter().map(|step| {
        let followed = standing.graph().followed(step.id()).into_iter();
        let followed: Vec<&str> = followed.map(|followed| followed.step().id().as_str()).collect();
        json!({
            "id": step.id().as_str(), "label": step.label(), "color": step.color().name(),
            "description": step.description(), "links": written(&StandingRoadmap::links(step)),
            "prerequisites": followed, "state": standing.state(step.id()).unwrap().name(),
        })
    });

    json!({"kinds": kinds.collect::<Vec<Value>>(), "steps": steps.collect::<Vec<Value>>()})
}

fn proposed(case: &Value) -> Result<Value, CoachRefusal> {
    let given = &case["given"];
    let input = parsed(&case["call"]["input"]);
    let coach = RoadmapCoach::new().unwrap();
    if let Some(refusal) = coach.refusal(ProposeRoadmapChange::NAME, &input) {
        return Err(refusal);
    }

    let roadmaps = standing(given);
    let reads = reads(given);
    let already = list(&given["proposed"]).iter().filter_map(tree).collect();
    let call = ProposeRoadmapChange::new(&input)?;
    let change = call.answer(&roadmaps, tree(&case["about"]), &reads, &already)?;
    let mut drawn = list(&given["ids"]).iter().map(text);
    let id = drawn.next().unwrap();
    let refs = change.refs().into_iter().map(|(name, _)| name.to_owned());
    let ids: BTreeMap<String, String> = refs.zip(drawn).collect();
    let minted = change.minted(&id, &ids)?;

    let of = tree(&case["call"]["input"]["treeId"]).unwrap();
    let changes = minted.changes().as_array().unwrap();
    let again = ProposalFold::of_record(&roadmaps, of, changes).unwrap();
    Ok(json!({
        "result": written(minted.result()),
        "proposal": {"changes": written(minted.changes()), "base": written(minted.base())},
        "folded": folded(again.after(), of),
    }))
}

fn answered(file: &str, case: &Value) -> Value {
    if file == ProposeRoadmapChange::NAME {
        return proposed(case).unwrap_or_else(|refusal| refused(&refusal));
    }

    let given = &case["given"];
    let roadmaps = standing(given);
    let about = tree(&case["about"]);
    if file == "setting" {
        let step = case["step"].as_str().map(|step| StepId::new(step).unwrap());
        let setting = Setting::new(about, step).json(&roadmaps);
        return json!({"setting": setting.as_ref().map(written)});
    }

    let input = parsed(&case["call"]["input"]);
    let called = case["call"]["name"].as_str().unwrap();
    if called == "draft_step" {
        let filled = DraftStep::new(CallInput::new(&input))
            .and_then(|call| call.answer(&roadmaps, form(case).as_ref()));
        return match filled {
            Ok(filled) => {
                json!({"draft": written(&filled.form().json()), "result": written(&filled.result())})
            }
            Err(refusal) => refused(&refusal),
        };
    }

    let mut reads = reads(given);
    if let Some(ability) = WriteAbility::all().into_iter().find(|write| write.name() == called) {
        let minted = list(&given["ids"]).first().map(step);
        return match ability.answer(&input, &roadmaps, about, &reads) {
            Ok(write) => {
                let step = minted.clone().unwrap_or(StepId::new("none").unwrap());
                let result = written(&ability.result(&step));
                json!({"writes": acts(&write, minted.as_ref()), "result": result})
            }
            Err(refusal) => refused(&refusal),
        };
    }

    let read = ReadAbility::all().into_iter().find(|read| read.name() == called).unwrap();
    let answer = read.answer(&input, &roadmaps, about);
    if file == "seen" {
        let named = tree(&case["call"]["input"]["treeId"]);
        if let (Ok(answer), Some(named)) = (&answer, named) {
            reads.note_answer(&roadmaps, named, answer);
        }
        return noted(&reads);
    }
    match answer {
        Ok(answer) => json!({"result": written(&answer)}),
        Err(refusal) => refused(&refusal),
    }
}

#[test]
fn coach_reads_and_writes_as_every_shared_case_says() {
    let corpus = "../../../api-contract/roadmap/abilities";
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join(corpus);
    let files = fs::read_dir(&corpus).unwrap().map(|file| file.unwrap().path());
    let mut files: Vec<_> =
        files.filter(|file| file.extension().is_some_and(|end| end == "json")).collect();
    files.sort();

    let mut claimed = Vec::new();
    let mut failures = Vec::new();
    for path in files {
        let file = path.file_stem().unwrap().to_str().unwrap().to_owned();
        let cases: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        for case in list(&cases) {
            let answer = answered(&file, case);
            if answer != case["expect"] {
                let expected = &case["expect"];
                failures.push(format!(
                    "{file}: {}\n  {answer}\n  {expected}",
                    case["case"]
                ));
            }
        }
        claimed.push((file, list(&cases).len()));
    }

    assert_eq!(failures.join("\n"), "");
    let named = |files: &[(String, usize)]| -> Vec<String> {
        files.iter().map(|(file, cases)| format!("{file} {cases}")).collect()
    };
    assert_eq!(
        named(&claimed),
        [
            "connect 2",
            "create_node 5",
            "draft_step 33",
            "find_nodes 9",
            "get_diagnostics 3",
            "get_nodes 7",
            "get_progress 6",
            "get_tree 15",
            "list_trees 3",
            "propose_roadmap_change 62",
            "seen 7",
            "set_progress 12",
            "setting 6",
            "update_node 19",
        ]
    );
}

fn named(step: &NamedStep) -> Value {
    json!({ "id": step.id().as_str(), "label": step.label(), "added": step.is_added() })
}

fn every_named(steps: &[NamedStep]) -> Value {
    steps.iter().map(named).collect()
}

fn row(row: &ReviewRow) -> Value {
    let subject = match row.touched().step() {
        Some(step) => ("step", step.as_str()),
        None => ("kind", row.touched().kind().unwrap().as_str()),
    };
    let kind = row
        .kind()
        .map(|(kind, label)| json!({ "id": kind.as_str(), "label": label, "added": false }));
    let cost = row.cost().map(|cost| {
        let followers = cost.followers().iter().map(|follower| {
            let step = follower.step();
            json!({
                "id": step.id().as_str(), "label": step.label(),
                "follows": every_named(follower.follows()),
            })
        });
        json!({ "done": cost.is_done(), "followers": followers.collect::<Value>() })
    });

    json!({
        "subject": subject.0, "id": subject.1, "label": row.label(),
        "ops": row.ops().iter().map(|op| op.name()).collect::<Value>(),
        "added": row.is_added(), "removed": row.is_removed(), "renamed": row.renamed(),
        "described": row.described().map(|(from, to)| json!({ "from": from, "to": to })),
        "linksChanged": row.has_new_links(), "kind": kind,
        "requires": every_named(row.requires()), "drops": every_named(row.drops()),
        "status": row.status().map(MarkStatus::name),
        "merged": every_named(row.merged()), "parts": every_named(row.parts()),
        "hue": row.hue().map(|(from, to)| json!({ "from": from.map(Hue::name), "to": to.name() })),
        "cost": cost, "unlocks": row.unlocks(),
    })
}

fn reviewed(review: &ProposalReview) -> Value {
    let steps = review.steps().iter().map(|step| {
        let follows = step.follows().iter();
        let follows =
            follows.map(|(step, mark)| json!({ "id": step.as_str(), "mark": mark.name() }));
        json!({
            "id": step.id().as_str(), "label": step.label(), "color": step.color().name(),
            "ord": step.ord().map(FracKey::as_str), "mark": step.mark().name(),
            "fields": step.fields(), "done": step.is_done(), "follows": follows.collect::<Value>(),
        })
    });
    let kinds = review.kinds().iter().map(|kind| {
        json!({
            "id": kind.id().as_str(), "label": kind.label(), "hue": kind.hue().name(),
            "mark": kind.mark().name(), "fields": kind.fields(),
        })
    });

    json!({
        "steps": steps.collect::<Value>(), "kinds": kinds.collect::<Value>(),
        "rows": review.rows().iter().map(row).collect::<Value>(),
        "after": { "done": review.done(), "total": review.total() },
    })
}

#[test]
fn a_proposal_is_reviewed_as_every_shared_case_says() {
    let cases = include_str!("../../../../../api-contract/roadmap/domain/proposal-review.json");
    let cases: Vec<Value> = serde_json::from_str(cases).unwrap();

    for case in &cases {
        let input = &case["input"];
        let roadmaps = standing(&input["given"]);
        let about = tree(&input["treeId"]).unwrap();
        let changes: Vec<Json> = list(&input["changes"]).iter().map(parsed).collect();

        let mut read = match ProposalReview::new(&roadmaps, about, &changes) {
            Ok(review) => json!({ "review": reviewed(&review) }),
            Err(refusal) => refused(&refusal),
        };
        let rows = ReviewRows::new(&changes);
        // One that has not come whole is named by what has.
        let held = list(&input["given"]["trees"]).iter().find(|held| held["id"] == about.text());
        let recorded = rows.recorded(held.map(roadmap).as_ref());
        read["recorded"] = recorded.iter().map(row).collect();
        let opened = roadmaps.open(&about.text(), Some(about));
        read["deleted"] = opened.map_or(json!([]), |opened| every_named(&rows.deleted(&opened)));

        assert_eq!(read, case["expect"], "{}", case["name"]);
    }
    assert_eq!(cases.len(), 16);
}

#[test]
fn a_write_is_held_to_every_cap_the_contract_names() {
    let limits = include_str!("../../../../../api-contract/roadmap/limits.json");
    let limits: Value = serde_json::from_str(limits).unwrap();
    let named = limits["limits"].as_object().unwrap().iter();
    let named: BTreeMap<&str, usize> =
        named.map(|(name, cap)| (name.as_str(), cap["max"].as_u64().unwrap() as usize)).collect();

    let held = BTreeMap::from([
        ("id", StepId::MAX_CHARS),
        ("label", StepLabel::MAX_CHARS),
        ("description", StepDescription::MAX_CHARS),
        ("steps", Roadmap::MAX_STEPS),
        ("links", Roadmap::MAX_EDGES),
        ("webLinks", Links::MAX_LINKS),
        ("webLinkLabel", Links::LABEL_MAX_CHARS),
        ("webLinkAddress", Links::URL_MAX_CHARS),
        ("subtaskLabel", SubtaskLabel::MAX_CHARS),
        ("subtasks", Workspaces::MAX_SUBTASKS),
        ("kinds", Roadmap::MAX_KINDS),
        ("kindLabel", KindLabel::MAX_CHARS),
        ("kindDescription", KindDescription::MAX_CHARS),
        ("proposalChanges", ProposeRoadmapChange::MAX_CHANGES),
        ("proposalChangesBytes", ProposedChange::MAX_CHANGES_BYTES),
        ("proposalBaseBytes", ProposedChange::MAX_BASE_BYTES),
    ]);
    assert_eq!(named, held);
}

#[test]
fn a_page_holds_as_much_as_the_catalog_lets_an_answer() {
    let catalog = include_str!("../../../../../api-contract/roadmap/catalog.json");
    let catalog: Value = serde_json::from_str(catalog).unwrap();
    let abilities = list(&catalog["abilities"]).iter();
    let most: BTreeSet<u64> =
        abilities.filter_map(|ability| ability["result"]["maxBytes"].as_u64()).collect();

    assert_eq!(most, BTreeSet::from([ReadPages::MAX_BYTES as u64]));
}

#[test]
fn a_change_is_one_of_those_the_catalog_names() {
    let catalog = include_str!("../../../../../api-contract/roadmap/catalog.json");
    let catalog: Value = serde_json::from_str(catalog).unwrap();
    let mut abilities = list(&catalog["abilities"]).iter();
    let propose = abilities.find(|ability| ability["name"] == ProposeRoadmapChange::NAME).unwrap();

    let ops = &propose["input"]["properties"]["changes"]["items"]["properties"]["op"]["enum"];
    assert_eq!(*ops, json!(ChangeOp::all().map(ChangeOp::name)));
}
