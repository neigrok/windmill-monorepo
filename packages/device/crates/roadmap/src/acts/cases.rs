use std::collections::BTreeSet;

use product_roadmap::branches::Branches;
use product_roadmap::coach::{CoachMessage, CoachThread};
use product_roadmap::errors::{Capacity, LinksError, TextError};
use product_roadmap::folders::{Folders, SentFolderName};
use product_roadmap::ids::{FolderId, KindId, StepId, ThreadId, TreeId};
use product_roadmap::records::{EdgeKey, Hue, Life, Link, Meta, Step, Tree, Visibility};
use product_roadmap::roadmap::Roadmap;
use product_roadmap::values::{
    GuideText, OwnLinkTitle, OwnLinkUrl, StepNoteText, SubtaskLabel, TreeTitle,
};
use product_roadmap::written_plan::imported::{Graft, Planting};
use product_roadmap::written_plan::kinds::PlanKind;
use product_roadmap::written_plan::plan::PlanStep;
use serde_json::{Value, json};
use sync_core::declarations::registry::Registry;
use sync_core::json::Json;

use crate::acts::act::Decision;
use crate::acts::change_beside::{BesideChange, ChangeBeside};
use crate::acts::change_folder::ChangeFolder;
use crate::acts::change_kind::ChangeKind;
use crate::acts::change_step::ChangeStep;
use crate::acts::clear_landing::ClearLanding;
use crate::acts::create_folder::CreateFolder;
use crate::acts::create_kind::CreateKind;
use crate::acts::create_roadmap::CreateRoadmap;
use crate::acts::create_step::CreateStep;
use crate::acts::delete_folder::DeleteFolder;
use crate::acts::delete_kind::DeleteKind;
use crate::acts::delete_roadmap::DeleteRoadmap;
use crate::acts::delete_steps::DeleteSteps;
use crate::acts::drop_notes::DropNotes;
use crate::acts::file_roadmap::FileRoadmap;
use crate::acts::import_steps::ImportSteps;
use crate::acts::link_steps::LinkSteps;
use crate::acts::mark_step::{MarkStep, StepMark};
use crate::acts::move_step::MoveStep;
use crate::acts::point_step::PointStep;
use crate::acts::recolor_kind::{RecolorKind, Wearers};
use crate::acts::rename_roadmap::RenameRoadmap;
use crate::acts::set_visibility::SetVisibility;
use crate::acts::settle_folders::SettleFolders;
use crate::acts::write_guide::WriteGuide;
use crate::cases::{CaseRecord, Segment};
use crate::coach::proposals::held_proposal::HeldProposal;
use crate::coach::records::coach_record::CoachRecord;
use crate::drawn::DrawnRecord;
use crate::errors::{ActError, Refusal, WordsError};
use crate::held::{Arrival, HeldRecords};
use crate::held_kind::{HeldKind, KindWords};
use crate::held_step::HeldStep;
use crate::landed::{Landed, Meeting};
use crate::landing::{LandingNote, LandingOrder, LinkLanding};
use crate::made_note::MadeNote;
use crate::removal::RoadmapRemoval;
use crate::step::draft::{StepDrafts, Typed};
use crate::step::workspace::{ItemId, Workspaces};
use crate::words::StepWords;

fn parsed(value: &Value) -> Json {
    Json::parse(value.to_string().as_bytes()).unwrap()
}

fn id(value: &Value) -> StepId {
    StepId::new(value.as_str().unwrap()).unwrap()
}

fn ids(value: &Value) -> Vec<StepId> {
    value.as_array().unwrap().iter().map(id).collect()
}

// What a case's phone holds of the one roadmap it is about.
struct Scene {
    tree: TreeId,
    roadmap: Roadmap,
    beside: Workspaces,
    spent: BTreeSet<StepId>,
    note: LandingNote,
}

impl Scene {
    fn new(registry: &Registry, input: &Value) -> Scene {
        let tree = TreeId::new(input["input"]["tree"].as_str().unwrap()).unwrap();
        let steps = &input["scopes"][format!("tree/{}", tree.text())];
        let overlay = &input["scopes"][format!("self/overlay/{}", tree.text())];
        let records = |scope: &Value| -> Vec<CaseRecord> {
            let rows = scope["drawn"].as_array().into_iter().flatten();
            rows.map(|row| CaseRecord::new(registry, row, &[])).collect()
        };

        let step_records = records(steps);
        let overlay_records = records(overlay);
        let held = HeldRecords {
            listed: None,
            steps: step_records.iter().map(CaseRecord::drawn).collect(),
            overlay: overlay_records.iter().map(CaseRecord::drawn).collect(),
            arrival: Arrival::Whole,
        };
        let spent = steps["spent"].as_array().into_iter().flatten();
        let spent = spent.filter(|spent| spent["t"] == DrawnRecord::STEP);
        let note = input["device"].get(LandingNote::key(tree));

        Scene {
            tree,
            roadmap: held.roadmap(tree).unwrap(),
            beside: Workspaces::new(&held.overlay).unwrap(),
            spent: spent.map(|spent| id(&spent["id"])).collect(),
            note: note.map(|note| LandingNote::new(&parsed(note))).unwrap_or_default(),
        }
    }

    fn step(&self, step: &StepId) -> HeldStep {
        let drawn = self.roadmap.step(step).cloned();
        let is_spent = self.spent.contains(step);
        HeldStep::new(self.tree, step.clone(), drawn, is_spent, self.note.clone())
    }
}

// What a case's phone holds of the person's list.
struct HeldList {
    folders: Folders,
    trees: Vec<Tree>,
    threads: Vec<CoachThread>,
    messages: Vec<CoachMessage>,
    proposals: Vec<HeldProposal>,
    device: BTreeSet<Box<str>>,
}

impl HeldList {
    fn new(registry: &Registry, input: &Value) -> HeldList {
        let drawn = input["scopes"]["self/roadmap"]["drawn"].as_array().into_iter().flatten();
        let of_type = |type_name: &str| -> Vec<CaseRecord> {
            let rows = drawn.clone().filter(|row| row["t"] == type_name);
            rows.map(|row| CaseRecord::new(registry, row, &[])).collect()
        };
        // Coach's as a reading finds them: alive, and of those only what this build can read.
        let of_coach = |type_name: &str| {
            let mut records = of_type(type_name);
            records.retain(|held| held.drawn().record().is_alive());
            records
        };
        let threads = of_coach(DrawnRecord::THREAD);
        let messages = of_coach(DrawnRecord::MESSAGE);
        let proposals = of_coach(DrawnRecord::PROPOSAL);
        let device = input["device"].as_object().into_iter().flat_map(|device| device.keys());

        let folders = of_type(DrawnRecord::FOLDER);
        let folders = folders.iter().map(|held| held.drawn().folder().unwrap());
        let trees = of_type(DrawnRecord::TREE);
        let trees = trees.iter().map(|held| held.drawn().tree().unwrap());
        HeldList {
            folders: Folders::new(folders.collect()).unwrap(),
            trees: trees.collect(),
            threads: threads
                .iter()
                .filter_map(|held| CoachRecord::new(&held.drawn()).thread().ok())
                .collect(),
            messages: messages
                .iter()
                .map(|held| CoachRecord::new(&held.drawn()).message().unwrap())
                .collect(),
            proposals: proposals
                .iter()
                .filter_map(|held| CoachRecord::new(&held.drawn()).proposal().ok())
                .collect(),
            device: device.map(|key| key.as_str().into()).collect(),
        }
    }

    fn removal(&self, roots: &[TreeId]) -> RoadmapRemoval {
        let removal = RoadmapRemoval::new(roots, &self.trees);
        let is_about =
            |tree: Option<TreeId>| tree.is_some_and(|tree| removal.trees().contains(&tree));

        let threads = self.threads.iter().filter(|thread| is_about(thread.tree()));
        let threads: Vec<ThreadId> = threads.map(|thread| thread.id().clone()).collect();
        let messages = self.messages.iter();
        let messages = messages
            .filter(|message| message.thread().is_some_and(|thread| threads.contains(thread)));
        let messages: Vec<CoachMessage> = messages.cloned().collect();
        let proposals = self.proposals.iter().filter(|held| is_about(held.proposal().tree()));
        let proposals = proposals.map(|held| held.id().clone()).collect();
        removal.with_talks(threads, &messages, proposals).holding(&self.device)
    }
}

// The gestures a decision writes, the first and those its note keeps, and none where it writes nothing.
fn written<M>(registry: &Registry, decision: Decision<M>) -> Vec<Segment> {
    let (_, first, note) = decision.into_parts();
    let Some((scope, draft)) = first else {
        return Vec::new();
    };
    let Some(mut note) = note else {
        return vec![Segment::new(registry, scope, draft)];
    };

    let made = MadeNote::new(note.tree());
    let made = if note.is_made_here() {
        made.made_here()
    } else {
        made
    };
    let draft = match made.into_row().unwrap() {
        Some(row) => draft.with_device_row(&MadeNote::key(note.tree()), Some(row)),
        None => draft,
    };
    let mut segments = vec![Segment::new(registry, scope, draft)];
    while let Some((scope, draft)) = note.next_part() {
        segments.push(Segment::new(registry, scope, draft));
    }
    segments
}

fn words(said: &Value) -> Result<StepWords, WordsError> {
    let mut words = StepWords::default();
    if let Some(label) = said["label"].as_str() {
        words = words.with_label(label)?;
    }
    if let Some(description) = said["description"].as_str() {
        words = words.with_description(description)?;
    }
    if let Some(links) = said["links"].as_array() {
        let links = links.iter().map(|link| {
            let text = |member: &str| link[member].as_str().unwrap().to_owned();
            Link::new(text("url"), text("label"))
        });
        words = words.with_links(links.collect())?;
    }
    if let Some(color) = said["color"].as_str() {
        let hue = Hue::palette().into_iter().find(|hue| hue.name() == color);
        words = words.with_color(hue.unwrap());
    }
    Ok(words)
}

fn too_long(rule: &str, path: &str, error: &TextError) -> Value {
    match error {
        TextError::TooLong { chars, max_chars } => json!({ "invalid": {
            "rule": rule, "path": path, "reason": "tooLong",
            "max": max_chars, "unit": "chars", "measured": chars,
        } }),
        TextError::Nul | TextError::Blank => panic!("no case refuses {error}"),
    }
}

// The steps a case brings, each under its key.
fn brought(said: &Value, done: &Value) -> (Vec<PlanStep>, Vec<EdgeKey>) {
    let hue = |step: &Value| {
        let named = step["color"].as_str();
        let hue = Hue::palette().into_iter().find(|hue| Some(hue.name()) == named);
        hue.unwrap_or(Hue::UNNAMED)
    };
    let done: Vec<StepId> = done.as_array().into_iter().flatten().map(id).collect();
    let steps = said["steps"].as_array().into_iter().flatten().map(|step| {
        let key = id(&step["key"]);
        let is_done = done.contains(&key);
        PlanStep::new(key, step["label"].as_str().unwrap().to_owned(), hue(step)).with_done(is_done)
    });

    let links = said["links"].as_array().into_iter().flatten();
    let links = links.map(|link| EdgeKey::new(id(&link[0]), id(&link[1])));
    (steps.collect(), links.collect())
}

fn words_refused(error: &WordsError) -> Value {
    let invalid = match error {
        WordsError::Label(error) => return too_long("node.label", "label", error),
        WordsError::Links(LinksError::Url {
            index,
            error: TextError::Blank,
        }) => json!({
            "rule": "node.links.url", "path": format!("links.{index}.url"), "reason": "blank",
        }),
        WordsError::Links(LinksError::TooMany { max_links, .. }) => json!({
            "rule": "node.links", "path": "links", "reason": "tooMany", "max": max_links,
        }),
        WordsError::Note(error) => return too_long("stepNote.text", "text", error),
        WordsError::Subtask(TextError::Blank) => json!({
            "rule": "subtask.label", "path": "label", "reason": "blank",
        }),
        WordsError::OwnLinkUrl(TextError::Blank) => json!({
            "rule": "stepLink.url", "path": "url", "reason": "blank",
        }),
        WordsError::Icon(_)
        | WordsError::Description(_)
        | WordsError::Links(_)
        | WordsError::Subtask(_)
        | WordsError::OwnLinkUrl(_)
        | WordsError::OwnLinkTitle(_)
        | WordsError::NotAnAddress => {
            panic!("no case refuses {error}")
        }
    };
    json!({ "invalid": invalid })
}

fn refused(refusal: &Refusal) -> Value {
    let named = |step: &StepId| json!({ "subject": { "t": "node", "id": step.as_str() }, "path": "predicted" });
    match refusal {
        Refusal::Gone(step) => json!({ "gone": named(step) }),
        Refusal::Taken(step) => json!({ "taken": named(step) }),
        Refusal::TakenRoadmap(_) => panic!("no case makes a roadmap under an id it gives"),
        Refusal::OpensRoadmap(_) => json!({ "invalid": {
            "rule": "progress.opening", "path": "step", "reason": "custom", "custom": "opens",
        } }),
        Refusal::OwnedByStep(tree) => json!({ "notARoot": {
            "code": "not-a-root", "subject": { "t": "tree", "id": tree.text() },
            "detail": null, "path": "predicted",
        } }),
        Refusal::Loop { link } => json!({ "invalid": {
            "rule": "edge.cycle", "path": format!("links.{link}"), "reason": "custom", "custom": "loop",
        } }),
        Refusal::HueWorn { place, .. } => json!({ "invalid": {
            "rule": "kind.hue.worn", "path": format!("kinds.{place}.hue"), "reason": "custom",
            "custom": "worn",
        } }),
        Refusal::Title(error) => too_long("meta.title", "title", error),
        Refusal::Guide(error) => too_long("meta.guide", "guide", error),
        Refusal::GoneKind(kind) => json!({ "gone": {
            "subject": { "t": "kind", "id": kind.as_str() }, "path": "predicted",
        } }),
        Refusal::Full(Capacity::Kinds) => json!({ "full": {
            "type": "kind", "cap": Roadmap::MAX_KINDS, "path": "predicted",
        } }),
        Refusal::Kind { place, error } => {
            too_long("kind.label", &format!("kinds.{place}.label"), error)
        }
        Refusal::Step { place, error } => {
            let mut refused = words_refused(error);
            let path = format!(
                "steps.{place}.{}",
                refused["invalid"]["path"].as_str().unwrap()
            );
            refused["invalid"]["path"] = json!(path);
            refused
        }
        Refusal::Words(error) => words_refused(error),
        Refusal::GoneRoadmap(tree) => json!({ "gone": {
            "subject": { "t": "tree", "id": tree.text() }, "path": "predicted",
        } }),
        Refusal::GoneFolder(folder) => json!({ "gone": {
            "subject": { "t": "folder", "id": folder.text() }, "path": "predicted",
        } }),
        Refusal::FolderName(TextError::Blank) => json!({ "invalid": {
            "rule": "folder.name", "path": "name", "reason": "blank",
        } }),
        Refusal::FolderName(error) => too_long("folder.name", "name", error),
        Refusal::TakenFolderName { .. } => json!({ "invalid": {
            "rule": "folder.name.taken", "path": "name", "reason": "custom", "custom": "taken",
        } }),
        Refusal::FullOfFolders => json!({ "full": {
            "type": "folder", "cap": Folders::MAX_FOLDERS, "path": "predicted",
        } }),
        Refusal::KeepsStart
        | Refusal::LeadsBack { .. }
        | Refusal::KindWorn(_)
        | Refusal::Full(Capacity::Steps | Capacity::Edges)
        | Refusal::Overtaken { .. }
        | Refusal::ClosesLoop(_) => panic!("no case refuses {refusal:?} so"),
    }
}

#[test]
fn a_step_is_marked_and_pointed_at_a_roadmap_as_the_shared_cases_say() {
    let registry = CaseRecord::registry();
    let cases = include_str!("../../../../../api-contract/roadmap/domain/progress-actions.json");
    let cases: Vec<Value> = serde_json::from_str(cases).unwrap();

    let mut answered = 0;
    for case in &cases {
        let input = &case["input"];
        let asked = &input["input"];
        let action = input["action"].as_str().unwrap();
        answered += 1;

        let scene = Scene::new(&registry, input);
        let step = id(&asked["step"]);
        let held = scene.step(&step);
        let pointer = scene.roadmap.pointer(&step);
        let marked = |mark: StepMark| {
            let act = MarkStep::new(scene.tree, step.clone(), mark);
            act.decision(&held, scene.roadmap.mark(&step), pointer)
        };
        let decision = match action {
            "Complete" => marked(StepMark::Complete {
                out_of_order: asked["outOfOrder"] == true,
            }),
            "Reset" => marked(StepMark::Reset),
            "SetPointer" => {
                let opens = TreeId::new(asked["opens"].as_str().unwrap()).unwrap();
                PointStep::new(scene.tree, step.clone(), Some(opens)).decision(&held, pointer)
            }
            "ClearPointer" => {
                PointStep::new(scene.tree, step.clone(), None).decision(&held, pointer)
            }
            other => panic!("no act is called {other}"),
        };

        let answer = decision.map(|decision| written(&registry, decision));
        let answer = answer.map_err(|refusal| refused(&refusal));
        assert_eq!(
            answer,
            Segment::decided(&registry, &case["expect"]["decision"]),
            "{}",
            case["name"]
        );
    }
    assert_eq!(answered, 16);
}

#[test]
fn a_step_is_made_changed_moved_and_deleted_as_the_shared_cases_say() {
    let registry = CaseRecord::registry();
    let cases = include_str!("../../../../../api-contract/roadmap/domain/steps-actions.json");
    let cases: Vec<Value> = serde_json::from_str(cases).unwrap();

    let mut answered = 0;
    for case in &cases {
        let name = case["name"].as_str().unwrap();
        let input = &case["input"];
        let asked = &input["input"];
        // A note lets go of what has landed once something pulls, and a colour is one of the hues by its type.
        if name.starts_with("a new step lets go of each entry")
            || name.starts_with("a colour no hue")
        {
            continue;
        }

        let scene = Scene::new(&registry, input);
        let tree = scene.tree;
        let answer = match input["action"].as_str().unwrap() {
            "CreateStep" => {
                words(&asked["step"]).map_err(|error| words_refused(&error)).and_then(|words| {
                    let made = match asked["id"].as_str() {
                        Some(_) => id(&asked["id"]),
                        None => id(&input["ids"][0]),
                    };
                    let act = CreateStep::new(tree, words, ids(&asked["prerequisites"]));
                    let act = match asked["id"].as_str() {
                        Some(_) => act.with_id(made.clone()),
                        None => act,
                    };
                    let named = act.named().into_iter();
                    let spent = named.filter(|step| scene.spent.contains(step)).collect();
                    match act.decision(
                        made.clone(),
                        &scene.roadmap,
                        &spent,
                        scene.note.clone(),
                        StepDrafts::default(),
                    ) {
                        Ok(decision) => Ok(written(&registry, decision)),
                        Err(ActError::Refused(refusal)) => Err(refused(&refusal)),
                        Err(error) => panic!("{name}: {error:?}"),
                    }
                })
            }
            "ChangeStep" => {
                let step = id(&asked["step"]);
                let act = ChangeStep::new(tree, step.clone(), words(&asked["changes"]).unwrap());
                let decision = act.decision(scene.step(&step)).map_err(|refusal| refused(&refusal));
                decision.map(|decision| written(&registry, decision))
            }
            "MoveStep" => {
                let step = id(&asked["step"]);
                let below = asked["below"].is_string().then(|| id(&asked["below"]));
                let siblings = ids(&asked["siblings"]);
                let held = siblings.iter().filter_map(|step| scene.roadmap.step(step).cloned());
                let held: Vec<Step> = held.collect();
                let act = MoveStep::new(tree, step.clone(), below, siblings);
                let decision = act.decision(scene.step(&step), &held);
                let decision = decision.map_err(|refusal| refused(&refusal));
                decision.map(|decision| written(&registry, decision))
            }
            // One that a roadmap starts with alone is refused before this decision, which the cases delete.
            "DeleteStep" => {
                let act = DeleteSteps::new(tree, vec![id(&asked["step"])]);
                let (drafts, removal) = (StepDrafts::default(), RoadmapRemoval::default());
                let decision = act.decision(&scene.roadmap, &drafts, &removal);
                Ok(written(&registry, decision))
            }
            "ImportSteps" => {
                let (steps, links) = brought(&asked["imported"], &asked["done"]);
                let under = Some(&asked["under"]).filter(|under| under.is_string()).map(id);
                let known = under.as_ref().map(|under| scene.step(under).refuse_unknown());
                let mut minted = ids(&input["ids"]);
                minted.extend(steps.iter().skip(minted.len()).map(|step| step.key().clone()));
                let act = ImportSteps::new(tree, Graft::new(steps, links, under));
                let (roadmap, note) = (&scene.roadmap, scene.note.clone());
                match known
                    .unwrap_or(Ok(()))
                    .map_err(ActError::from)
                    .and_then(|()| act.decision(&[], minted, roadmap, note, MadeNote::new(tree)))
                {
                    Ok(decision) => Ok(written(&registry, decision)),
                    Err(ActError::Refused(refusal)) => Err(refused(&refusal)),
                    Err(error) => panic!("{name}: {error:?}"),
                }
            }
            // A person ticks one step at a time, as each case does.
            "ChangePrerequisites" => {
                let step = id(&asked["step"]);
                let added = ids(&asked["add"]);
                let is_linked = !added.is_empty();
                let from = added.into_iter().chain(ids(&asked["remove"])).next().unwrap();
                let act = LinkSteps::new(tree, EdgeKey::new(from.clone(), step), is_linked);
                let to = scene.step(&id(&asked["step"]));
                match act.decision(&scene.roadmap, &scene.step(&from), &to, scene.note.clone()) {
                    Ok(decision) => Ok(written(&registry, decision)),
                    Err(ActError::Refused(Refusal::ClosesLoop(closing))) => {
                        let custom = if closing == *to.id() { "self" } else { "loop" };
                        Err(json!({ "invalid": {
                            "rule": "edge.cycle", "path": "add.0", "reason": "custom", "custom": custom,
                        } }))
                    }
                    Err(ActError::Refused(refusal)) => Err(refused(&refusal)),
                    Err(error) => panic!("{name}: {error:?}"),
                }
            }
            other => panic!("no act is called {other}"),
        };
        answered += 1;

        let expected = Segment::decided(&registry, &case["expect"]["decision"]);
        assert_eq!(answer, expected, "{name}");
    }
    assert_eq!(answered, 38);
}

#[test]
fn what_a_person_keeps_beside_a_step_is_changed_as_the_shared_cases_say() {
    let registry = CaseRecord::registry();
    let cases = include_str!("../../../../../api-contract/roadmap/domain/workspace-actions.json");
    let cases: Vec<Value> = serde_json::from_str(cases).unwrap();

    let mut answered = 0;
    for case in &cases {
        let name = case["name"].as_str().unwrap();
        let input = &case["input"];
        let asked = &input["input"];
        // Nothing here carries a subtask or a link over from elsewhere under an id of its own.
        if asked.get("id").is_some() {
            continue;
        }

        let scene = Scene::new(&registry, input);
        let item = |member: &str| ItemId::new(asked[member].as_str().unwrap());
        let subtask = |text: &Value| SubtaskLabel::new(text.as_str().unwrap());
        let title = |text: &Value| OwnLinkTitle::new(text.as_str().unwrap()).unwrap();
        let changes = match input["action"].as_str().unwrap() {
            "AddSubtask" => subtask(&asked["label"])
                .map(|label| vec![BesideChange::AddSubtask(label)])
                .map_err(WordsError::Subtask),
            "ChangeSubtask" => {
                let said = &asked["changes"];
                let ticked = said["done"].as_bool();
                let ticked = ticked.map(|done| BesideChange::TickSubtask(item("subtask"), done));
                let label = said.get("label").map(|label| subtask(label).unwrap());
                let renamed = label.map(|to| BesideChange::RenameSubtask(item("subtask"), to));
                Ok(ticked.into_iter().chain(renamed).collect())
            }
            "DeleteSubtask" => Ok(vec![BesideChange::DeleteSubtask(item("subtask"))]),
            "AddStepLink" => OwnLinkUrl::new(asked["link"]["url"].as_str().unwrap())
                .map(|url| vec![BesideChange::AddLink(url, title(&asked["link"]["title"]))])
                .map_err(WordsError::OwnLinkUrl),
            "ChangeStepLink" => {
                let title = title(&asked["changes"]["title"]);
                Ok(vec![BesideChange::RetitleLink(item("link"), title)])
            }
            "DeleteStepLink" => Ok(vec![BesideChange::DeleteLink(item("link"))]),
            "SaveStepNote" => StepNoteText::new(asked["text"].as_str().unwrap())
                .map(|note| vec![BesideChange::WriteNote(note)])
                .map_err(WordsError::Note),
            // No screen moves a subtask.
            "MoveSubtask" => continue,
            other => panic!("no act is called {other}"),
        };
        answered += 1;

        // A case that changes one thing need not say whose step it stands beside.
        let step = asked["step"].as_str().unwrap_or("a");
        let step = StepId::new(step).unwrap();
        let minted = input["ids"].as_array().into_iter().flatten();
        let minted = minted.map(|id| ItemId::new(id.as_str().unwrap())).collect();
        let answer = changes.map_err(Refusal::from).and_then(|changes| {
            let act = ChangeBeside::new(scene.tree, step.clone(), changes);
            act.decision(&scene.step(&step), &scene.beside, minted)
        });
        let answer = answer.map(|decision| written(&registry, decision));
        let answer = answer.map_err(|refusal| refused(&refusal));

        let decision = &case["expect"]["decision"];
        let expected = match decision["write"].get("gesture") {
            Some(gesture) => {
                let scope = format!("self/overlay/{}", scene.tree.text());
                let segment = json!({ "scope": scope, "gesture": gesture });
                Ok(vec![Segment::expected(&registry, &segment)])
            }
            None => Segment::decided(&registry, decision),
        };
        assert_eq!(answer, expected, "{name}");
    }
    assert_eq!(answered, 14);
}

#[test]
fn a_roadmap_is_made_named_shared_and_deleted_as_the_shared_cases_say() {
    let registry = CaseRecord::registry();
    let cases = include_str!("../../../../../api-contract/roadmap/domain/roadmaps-actions.json");
    let cases: Vec<Value> = serde_json::from_str(cases).unwrap();

    let mut answered = 0;
    for case in &cases {
        let name = case["name"].as_str().unwrap();
        let input = &case["input"];
        let asked = &input["input"];
        let tree = |id: &Value| TreeId::new(id.as_str().unwrap()).unwrap();
        let answer = match input["action"].as_str().unwrap() {
            "CreateRoadmap" => {
                let (steps, links) = brought(&asked["steps"], &Value::Null);
                let follows = |step: &PlanStep| {
                    let link = links.iter().find(|link| link.to() == step.key());
                    link.map(|link| link.from().clone())
                };
                let steps = steps.into_iter().map(|step| {
                    let follows = follows(&step);
                    step.with_follows(follows)
                });
                let steps: Vec<PlanStep> = steps.collect();
                let kinds = asked["kinds"].as_array().map(|kinds| legend(kinds));

                let minted = input["ids"].as_array().unwrap();
                let (own, planted) = minted[1..].split_at(kinds.as_ref().map_or(0, Vec::len));
                let own: Vec<KindId> =
                    own.iter().map(|id| KindId::new(id.as_str().unwrap()).unwrap()).collect();
                let mut planted: Vec<StepId> = planted.iter().map(id).collect();
                planted.extend(steps.iter().skip(planted.len()).map(|step| step.key().clone()));
                let title = asked["title"].as_str().unwrap().to_owned();
                let folder = asked["folder"].as_str().map(|id| FolderId::new(id).unwrap());
                let act = CreateRoadmap::new(Planting::new(title, kinds, steps)).in_folder(folder);
                let list = HeldList::new(&registry, input);
                let decided = act.refuse_gone_folder(&list.folders).map_err(ActError::from);
                match decided.and_then(|()| act.decision(tree(&minted[0]), &own, &planted)) {
                    Ok(decision) => Ok(written(&registry, decision)),
                    Err(ActError::Refused(refusal)) => Err(refused(&refusal)),
                    Err(error) => panic!("{name}: {error:?}"),
                }
            }
            "DeleteRoadmap" => {
                let list = HeldList::new(&registry, input);
                let tree = tree(&asked["tree"]);
                let removal = list.removal(&[tree]);
                let decision = DeleteRoadmap::new(tree).decision(&list.trees, &removal);
                let decision = decision.map_err(|refusal| refused(&refusal));
                decision.map(|decision| written(&registry, decision))
            }
            "WriteRoadmap" => {
                let scene = Scene::new(&registry, input);
                let meta = scene.roadmap.meta();
                let decision = match asked["guide"].as_str() {
                    Some(guide) => {
                        let over = meta.map_or("", Meta::guide).to_owned();
                        let typed = Typed::new(guide.to_owned(), over);
                        WriteGuide::new(scene.tree, typed).decision(meta)
                    }
                    None => {
                        let title = TreeTitle::new(asked["title"].as_str().unwrap()).unwrap();
                        Ok(RenameRoadmap::new(scene.tree, title).decision(meta))
                    }
                };
                let decision = decision.map_err(|refusal| refused(&refusal));
                decision.map(|decision| written(&registry, decision))
            }
            "SetVisibility" => {
                let known = [Visibility::Private, Visibility::Public].into_iter();
                let mut known = known.filter(|known| asked["visibility"] == known.name());
                // A phone has no word for another one.
                let Some(visibility) = known.next() else {
                    continue;
                };
                let list = HeldList::new(&registry, input);
                let scene = Scene::new(&registry, input);
                let decision = SetVisibility::new(scene.tree, visibility)
                    .decision(&list.trees, scene.roadmap.meta());
                let decision = decision.map_err(|refusal| refused(&refusal));
                decision.map(|decision| written(&registry, decision))
            }
            // A subtree is made on its step's page.
            "CreateSubtree" => continue,
            other => panic!("no act is called {other}"),
        };
        answered += 1;

        assert_eq!(
            answer,
            Segment::decided(&registry, &case["expect"]["decision"]),
            "{name}"
        );
    }
    assert_eq!(answered, 29);
}

// A case tells what an act answers for its Undo too, which this phone has none of.
#[test]
fn a_folder_is_made_changed_filed_in_deleted_and_settled_as_the_shared_cases_say() {
    let registry = CaseRecord::registry();
    let cases = include_str!("../../../../../api-contract/roadmap/domain/folders-actions.json");
    let cases: Vec<Value> = serde_json::from_str(cases).unwrap();

    for case in &cases {
        let name = case["name"].as_str().unwrap();
        let input = &case["input"];
        let asked = &input["input"];
        let list = HeldList::new(&registry, input);
        let folders = &list.folders;
        let trees = &list.trees;
        let folder = |id: &Value| id.as_str().map(|id| FolderId::new(id).unwrap());
        let roadmap = |id: &Value| id.as_str().map(|id| TreeId::new(id).unwrap());
        let folder_name = || {
            let named = asked["name"].as_str().map(SentFolderName::new).transpose();
            named.map_err(Refusal::FolderName)
        };
        let guide = asked["guide"].as_str().map(GuideText::new).transpose();
        let deletion = |roadmaps: &Value| {
            let roadmaps = roadmaps.as_array().into_iter().flatten().filter_map(roadmap);
            let act = DeleteFolder::new(folder(&asked["folder"]).unwrap(), roadmaps.collect());
            let removal = list.removal(&act.taken(folders, trees));
            written(&registry, act.decision(folders, trees, &removal))
        };

        let answer = match (input["action"].as_str().unwrap(), guide) {
            (_, Err(error)) => Err(too_long("folder.guide", "guide", &error)),
            ("CreateFolder", Ok(guide)) => folder_name()
                .and_then(|name| {
                    let guide = guide.unwrap_or(GuideText::new("").unwrap());
                    let act = CreateFolder::new(name.unwrap(), guide, roadmap(&asked["roadmap"]));
                    act.decision(folder(&input["ids"][0]).unwrap(), folders, trees)
                })
                .map(|decision| written(&registry, decision))
                .map_err(|refusal| refused(&refusal)),
            ("ChangeFolder", Ok(guide)) => folder_name()
                .and_then(|name| {
                    let act = ChangeFolder::new(folder(&asked["folder"]).unwrap(), name, guide);
                    act.decision(folders)
                })
                .map(|decision| written(&registry, decision))
                .map_err(|refusal| refused(&refusal)),
            ("FileRoadmap", _) => {
                let tree = roadmap(&asked["roadmap"]).unwrap();
                let decision = FileRoadmap::new(tree, folder(&asked["folder"]));
                let decision = decision.decision(folders, trees);
                decision
                    .map(|decision| written(&registry, decision))
                    .map_err(|refusal| refused(&refusal))
            }
            ("DeleteFolder", _) => Ok(deletion(&asked["roadmaps"])),
            // It ends the folder alone, as a delete that names no roadmap does.
            ("UngroupFolder", _) => Ok(deletion(&Value::Null)),
            ("SettleFolderTwins", _) => {
                let settling = folders.settling(trees);
                let after = folders.clone().with_writes(settling.folders());
                let filed = Branches::new(trees.iter().collect()).with_writes(settling.trees());
                let filed: Vec<Tree> = filed.trees().into_iter().cloned().collect();

                let mut segments = written(&registry, SettleFolders.decision(folders, trees));
                if !settling.is_empty() {
                    let ended = SettleFolders.decision(&after, &filed);
                    segments.extend(written(&registry, ended));
                }
                Ok(segments)
            }
            (other, _) => panic!("no act is called {other}"),
        };

        let expected = Segment::decided(&registry, &case["expect"]["decision"]);
        assert_eq!(answer, expected, "{name}");
    }
    assert_eq!(cases.len(), 49);
}

#[test]
fn a_kind_is_made_changed_recolored_and_deleted_as_the_shared_cases_say() {
    let registry = CaseRecord::registry();
    let cases = include_str!("../../../../../api-contract/roadmap/domain/kinds-actions.json");
    let cases: Vec<Value> = serde_json::from_str(cases).unwrap();

    let mut answered = 0;
    for case in &cases {
        let name = case["name"].as_str().unwrap();
        let input = &case["input"];
        let asked = &input["input"];
        // The first three call the account's command, which the sync library does not take yet, and a hue is one of the six by its type.
        if name.starts_with("recolouring a kind runs the command")
            || name.starts_with("recolouring a kind this device deleted")
            || name.starts_with("recolouring a kind another device deleted")
            || name.starts_with("a hue no kind may wear")
        {
            continue;
        }

        let scene = Scene::new(&registry, input);
        let hue = |said: &Value| Hue::palette().into_iter().find(|hue| *said == hue.name());
        let kind = || KindId::new(asked["kind"].as_str().unwrap()).unwrap();
        let words = |said: &Value| {
            let mut words = KindWords::default();
            if let Some(label) = said["label"].as_str() {
                words = words.with_label(label)?;
            }
            if let Some(description) = said["description"].as_str() {
                words = words.with_description(description)?;
            }
            Ok(words)
        };
        let broken = |error| ActError::from(Refusal::Kind { place: 0, error });

        let decision = match input["action"].as_str().unwrap() {
            "CreateKind" => words(&asked["kind"]).map_err(broken).and_then(|words| {
                let hue = hue(&asked["kind"]["hue"]).unwrap();
                let id = KindId::new(input["ids"][0].as_str().unwrap()).unwrap();
                let act = CreateKind::new(scene.tree, hue, words);
                Ok(act.decision(id, &scene.roadmap)?.into_parts())
            }),
            "ChangeKind" => {
                let kinds = scene.roadmap.kinds();
                let drawn = kinds.iter().find(|held| *held.id() == kind()).cloned();
                let spent = input["scopes"][format!("tree/{}", scene.tree.text())]["spent"]
                    .as_array()
                    .into_iter()
                    .flatten();
                let is_spent = spent
                    .filter(|spent| spent["t"] == DrawnRecord::KIND)
                    .any(|spent| spent["id"] == kind().as_str());
                let held = HeldKind::new(kind(), drawn, is_spent);
                let act = ChangeKind::new(scene.tree, kind(), words(&asked["changes"]).unwrap());
                act.decision(&held)
                    .map(Decision::into_parts)
                    .map_err(ActError::from)
                    .map(|((), written, note)| (kind(), written, note))
            }
            "RecolourKind" => {
                let hue = hue(&asked["hue"]).unwrap();
                let act = RecolorKind::new(scene.tree, Wearers::Kind(kind()), hue);
                act.decision(&scene.roadmap)
                    .map(Decision::into_parts)
                    .map_err(ActError::from)
                    .map(|((), written, note)| (kind(), written, note))
            }
            "DeleteKind" => {
                let act = DeleteKind::new(scene.tree, kind());
                let ((), written, note) = act.decision(&scene.roadmap).into_parts();
                Ok((kind(), written, note))
            }
            // No screen moves a kind.
            "MoveKind" => continue,
            other => panic!("no act is called {other}"),
        };
        answered += 1;

        let answer = match decision {
            Ok((_, written_parts, _)) => Ok(written(&registry, Decision::new((), written_parts))),
            Err(ActError::Refused(refusal)) => {
                let mut refused = refused(&refusal);
                if let Some(path) = refused["invalid"]["path"].as_str() {
                    refused["invalid"]["path"] = json!(path.replace("kinds.0.", ""));
                }
                Err(refused)
            }
            Err(error) => panic!("{name}: {error:?}"),
        };
        assert_eq!(
            answer,
            Segment::decided(&registry, &case["expect"]["decision"]),
            "{name}"
        );
    }
    assert_eq!(answered, 15);
}

fn legend(said: &[Value]) -> Vec<PlanKind> {
    let kinds = said.iter().enumerate().map(|(place, kind)| {
        let text = |member: &str| kind[member].as_str().unwrap_or_default();
        let hue = Hue::palette().into_iter().find(|hue| hue.name() == text("hue")).unwrap();
        let id = KindId::new(&format!("kind-{place}")).unwrap();
        PlanKind::new(id, hue, text("label"), text("description"))
    });
    kinds.collect()
}

// What of a case the server has taken: a record waits where its confirmed one is another, or none.
fn landing_order(steps: &Value) -> LandingOrder {
    let rows = |part: &str| steps[part].as_array().cloned().unwrap_or_default();
    let of_type = |rows: Vec<Value>, type_name: &str| {
        rows.into_iter().filter(|row| row["t"] == type_name).collect::<Vec<_>>()
    };
    let link = |row: &Value| EdgeKey::new(id(&row["id"][0]), id(&row["id"][1]));

    let drawn = rows("drawn");
    let confirmed = steps["confirmed"].as_array().unwrap_or(&drawn);
    let waiting = drawn.iter().filter(|row| !confirmed.contains(row)).cloned().collect::<Vec<_>>();
    let waiting_steps = of_type(waiting.clone(), DrawnRecord::STEP);
    let waiting_links = of_type(waiting, DrawnRecord::EDGE);

    let deleted = of_type(rows("spent"), DrawnRecord::STEP);
    let links = of_type(drawn, DrawnRecord::EDGE).into_iter().map(|row| {
        let deleted = deleted.iter().find(|deleted| deleted["id"] == row["id"][0]);
        let deleted = deleted.and_then(|deleted| deleted["seq"].as_u64());

        let is_waiting = waiting_links.contains(&row);
        let landing = LinkLanding::new(is_waiting, row["seq"].as_u64(), deleted);
        (link(&row), landing)
    });
    LandingOrder::new(
        waiting_steps.iter().map(|row| id(&row["id"])).collect(),
        links.collect(),
    )
}

// The lines that a case expects, but for those that name a step by none, which no words can say.
fn expected_landed(expected: &Value) -> Vec<Value> {
    let names = |named: &Value| {
        let named = named.as_array().unwrap().iter();
        named.map(|named| named["name"].clone()).collect::<Vec<Value>>()
    };
    let follows = expected["follows"].as_array().unwrap().iter().map(|line| {
        json!({
            "step": line["node"], "links": line["incoming"],
            "removed": names(&line["removed"]), "followed": names(&line["followed"]),
        })
    });
    let follows =
        follows.filter(|line| !line["removed"].as_array().unwrap().contains(&Value::Null));

    let came_back = expected["cameBack"].as_array().unwrap().iter();
    follows.chain(came_back.map(|step| json!({ "step": step }))).collect()
}

fn told_landed(landed: &Landed) -> Value {
    let step = landed.step().as_str();
    match landed.meeting() {
        Meeting::Follows {
            linked_from,
            removed,
            followed,
            ..
        } => {
            let links = linked_from.iter().map(|from| json!([from.as_str(), step]));
            json!({
                "step": step, "links": links.collect::<Vec<_>>(),
                "removed": removed, "followed": followed,
            })
        }
        Meeting::CameBack => json!({ "step": step }),
    }
}

#[test]
fn what_landed_is_told_and_leaves_the_note_as_the_shared_cases_say() {
    let registry = CaseRecord::registry();
    let cases = include_str!("../../../../../api-contract/roadmap/domain/landing-actions.json");
    let cases: Vec<Value> = serde_json::from_str(cases).unwrap();

    let mut answered = 0;
    for case in &cases {
        let input = &case["input"];
        // What could not land is listed with what was set aside.
        if input["read"] == "cannotLand" {
            continue;
        }
        answered += 1;

        let scene = Scene::new(&registry, input);
        let order = landing_order(&input["scopes"][format!("tree/{}", scene.tree.text())]);
        if input["read"] == "landing" {
            let met = order.met(scene.note.crossing(&scene.roadmap));
            let landed = Landed::all(&scene.note, &scene.roadmap, &met);
            assert_eq!(
                landed.iter().map(told_landed).collect::<Vec<_>>(),
                expected_landed(&case["expect"]["result"]),
                "{}",
                case["name"]
            );
            continue;
        }

        let listed = HeldList::new(&registry, input);
        let is_listed = listed.trees.iter().any(|tree| tree.present() && tree.id() == scene.tree);
        let decision = match is_listed {
            true => {
                let told = &input["input"]["told"];
                let told = LandingNote::new(&parsed(&json!({
                    "nodes": told["nodes"], "edges": told["edges"], "revived": told["revived"],
                })));
                let act = ClearLanding::new(scene.tree, told);
                act.decision(&scene.roadmap, scene.note, Some(&order))
            }
            false => {
                let act = DropNotes::new(scene.tree);
                act.decision(&act.rows().intersection(&listed.device).cloned().collect())
            }
        };
        assert_eq!(
            Ok(written(&registry, decision)),
            Segment::decided(&registry, &case["expect"]["decision"]),
            "{}",
            case["name"]
        );
    }
    assert_eq!(answered, 23);
}
