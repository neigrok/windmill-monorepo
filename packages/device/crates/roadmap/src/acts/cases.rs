use std::collections::BTreeSet;

use product_roadmap::errors::{LinksError, TextError};
use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::records::{Hue, Link, Step};
use product_roadmap::roadmap::Roadmap;
use serde_json::{Value, json};
use sync_core::declarations::registry::Registry;
use sync_core::json::Json;
use sync_replica::gestures::gesture::{Gesture, SaidChange};

use crate::acts::act::Decision;
use crate::acts::change_step::ChangeStep;
use crate::acts::create_step::CreateStep;
use crate::acts::delete_step::DeleteStep;
use crate::acts::mark_step::{MarkStep, StepMark};
use crate::acts::move_step::MoveStep;
use crate::cases::CaseRecord;
use crate::drawn::DrawnRecord;
use crate::errors::{ActError, Refusal, WordsError};
use crate::held::{Arrival, HeldRecords};
use crate::held_step::HeldStep;
use crate::landing::LandingNote;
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
            spent: spent.map(|spent| id(&spent["id"])).collect(),
            note: note.map(|note| LandingNote::new(&parsed(note))).unwrap_or_default(),
        }
    }

    fn step(&self, step: &StepId) -> HeldStep {
        let drawn = self.roadmap.step(step).cloned();
        let is_spent = self.spent.contains(step);
        HeldStep::new(self.tree, step.clone(), drawn, is_spent, self.note.clone())
    }

    // The gesture a decision writes, and none where it writes nothing.
    fn written<M>(
        &self,
        registry: &Registry,
        decision: Decision<M>,
    ) -> Option<(String, Gesture<SaidChange>)> {
        let (scope, draft) = decision.into_parts().1?;
        let scope = scope.reference().unwrap();
        Some((scope.to_string(), draft.gesture(registry, &scope).unwrap()))
    }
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

fn words_refused(error: &WordsError) -> Value {
    let invalid = match error {
        WordsError::Label(TextError::TooLong { chars, max_chars }) => json!({
            "rule": "node.label", "path": "label", "reason": "tooLong",
            "max": max_chars, "unit": "chars", "measured": chars,
        }),
        WordsError::Links(LinksError::Url {
            index,
            error: TextError::Blank,
        }) => json!({
            "rule": "node.links.url", "path": format!("links.{index}.url"), "reason": "blank",
        }),
        WordsError::Links(LinksError::TooMany { max_links, .. }) => json!({
            "rule": "node.links", "path": "links", "reason": "tooMany", "max": max_links,
        }),
        WordsError::Label(_)
        | WordsError::Icon(_)
        | WordsError::Description(_)
        | WordsError::Links(_) => panic!("no case refuses {error}"),
    };
    json!({ "invalid": invalid })
}

fn refused(refusal: &Refusal) -> Value {
    let named = |step: &StepId| json!({ "subject": { "t": "node", "id": step.as_str() }, "path": "predicted" });
    match refusal {
        Refusal::Gone(step) => json!({ "gone": named(step) }),
        Refusal::Taken(step) => json!({ "taken": named(step) }),
        Refusal::OpensRoadmap(_) => json!({ "invalid": {
            "rule": "progress.opening", "path": "step", "reason": "custom", "custom": "opens",
        } }),
    }
}

fn expected(
    registry: &Registry,
    decision: &Value,
) -> Result<Option<(String, Gesture<SaidChange>)>, Value> {
    if let Some(refusal) = decision.get("refuse") {
        return Err(refusal.clone());
    }
    let Some(segments) = decision["write"]["segments"].as_array() else {
        assert!(decision.get("unchanged").is_some());
        return Ok(None);
    };
    let [segment] = &segments[..] else {
        panic!("an act here writes one scope");
    };

    let gesture = &segment["gesture"];
    let rows = gesture["local"].as_array().unwrap().iter();
    let rows = rows.map(|row| {
        (
            row["key"].as_str().unwrap().to_owned(),
            row["value"].clone(),
        )
    });
    let opts = json!({
        "atomic": gesture["atomic"], "hold": gesture["hold"], "guard": gesture["guards"],
        "retire": gesture["retire"], "local": rows.collect::<serde_json::Map<String, Value>>(),
        "supersede": [],
    });
    let decoded = Gesture::decode(
        registry,
        Some(&parsed(&segment["scope"])),
        Some(&parsed(&gesture["changes"])),
        Some(&parsed(&opts)),
    );
    Ok(Some((
        segment["scope"].as_str().unwrap().to_owned(),
        decoded.unwrap(),
    )))
}

#[test]
fn a_step_is_marked_as_the_shared_cases_say() {
    let registry = CaseRecord::registry();
    let cases = include_str!("../../../../../api-contract/roadmap/domain/progress-actions.json");
    let cases: Vec<Value> = serde_json::from_str(cases).unwrap();

    let mut answered = 0;
    for case in &cases {
        let input = &case["input"];
        let asked = &input["input"];
        let mark = match input["action"].as_str().unwrap() {
            "Complete" => StepMark::Complete {
                out_of_order: asked["outOfOrder"] == true,
            },
            "Reset" => StepMark::Reset,
            // Which roadmap a step opens is set on the step's own page.
            "SetPointer" | "ClearPointer" => continue,
            other => panic!("no act is called {other}"),
        };
        answered += 1;

        let scene = Scene::new(&registry, input);
        let step = id(&asked["step"]);
        let act = MarkStep::new(scene.tree, step.clone(), mark);
        let decision = act.decision(
            &scene.step(&step),
            scene.roadmap.mark(&step),
            scene.roadmap.pointer(&step),
        );

        let answer = decision.map(|decision| scene.written(&registry, decision));
        let answer = answer.map_err(|refusal| refused(&refusal));
        assert_eq!(
            answer,
            expected(&registry, &case["expect"]["decision"]),
            "{}",
            case["name"]
        );
    }
    assert_eq!(answered, 12);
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
                    match act.decision(made.clone(), &scene.roadmap, &spent, scene.note.clone()) {
                        Ok(decision) => Ok(scene.written(&registry, decision)),
                        Err(ActError::Refused(refusal)) => Err(refused(&refusal)),
                        Err(error) => panic!("{name}: {error:?}"),
                    }
                })
            }
            "ChangeStep" => {
                let step = id(&asked["step"]);
                let act = ChangeStep::new(tree, step.clone(), words(&asked["changes"]).unwrap());
                let decision = act.decision(scene.step(&step)).map_err(|refusal| refused(&refusal));
                decision.map(|decision| scene.written(&registry, decision))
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
                decision.map(|decision| scene.written(&registry, decision))
            }
            "DeleteStep" => {
                let step = id(&asked["step"]);
                let decision = DeleteStep::new(tree, step.clone()).decision(&scene.step(&step));
                Ok(scene.written(&registry, decision))
            }
            // What a step follows is changed on its own page, and a pasted plan comes later.
            "ChangePrerequisites" | "ImportSteps" => continue,
            other => panic!("no act is called {other}"),
        };
        answered += 1;

        assert_eq!(
            answer,
            expected(&registry, &case["expect"]["decision"]),
            "{name}"
        );
    }
    assert_eq!(answered, 21);
}
