use std::fs;
use std::path::Path;

use product_roadmap::ids::StepId;
use product_roadmap::reads::effects::Effects;
use product_roadmap::reads::graph::{FollowGraph, StepState};
use product_roadmap::records::{EdgeKey, Hue};
use product_roadmap::written_plan::imported::Graft;
use product_roadmap::written_plan::plan::PlanStep;
use product_vectors::roadmap::records::{Names, RoadmapRecord};
use serde_json::{Value, json};

fn id(said: &Value) -> StepId {
    StepId::new(said.as_str().unwrap()).unwrap()
}

fn ids(said: &Value) -> Vec<StepId> {
    said.as_array().into_iter().flatten().map(id).collect()
}

fn graft(said: &Value) -> Graft {
    let done = ids(&said["done"]);
    let steps = said["imported"]["steps"].as_array().unwrap().iter().map(|step| {
        let key = id(&step["key"]);
        let is_done = done.contains(&key);
        PlanStep::new(
            key,
            step["label"].as_str().unwrap().to_owned(),
            Hue::UNNAMED,
        )
        .with_done(is_done)
    });
    let links = said["imported"]["links"].as_array().unwrap().iter();
    let links = links.map(|link| EdgeKey::new(id(&link[0]), id(&link[1])));

    let under = Some(&said["under"]).filter(|under| under.is_string()).map(id);
    Graft::new(steps.collect(), links.collect(), under)
}

fn state(state: StepState) -> &'static str {
    match state {
        StepState::Complete => "complete",
        StepState::Available => "available",
        StepState::Locked => "locked",
    }
}

// What an act costs is answered as far as the Board asks it. A roadmap attached is a step's own page's, as is the draft of a step that is there or that opens a roadmap.
#[test]
fn what_an_act_does_to_the_other_steps_is_told_as_the_shared_cases_say() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../api-contract");
    let text = fs::read_to_string(corpus.join("roadmap/domain/effects.json")).unwrap();
    let cases: Vec<Value> = serde_json::from_str(&text).unwrap();

    let mut new_steps = 0;
    for case in &cases {
        let input = &case["input"];
        let expected = &case["expect"];
        let mut trees = input["trees"].as_array().cloned().unwrap_or_default();
        let named = match input["tree"].as_str() {
            Some(named) => named.to_owned(),
            None => {
                trees = vec![input["tree"].clone()];
                input["tree"]["id"].as_str().unwrap().to_owned()
            }
        };
        let records: Vec<RoadmapRecord> = serde_json::from_value(json!(trees)).unwrap();
        let names = Names::new(&records, None).unwrap();
        let account = RoadmapRecord::account(&records, &names).unwrap();
        let tree = names.id(&named).unwrap();
        let roadmap = account.roadmap(tree).unwrap();
        let completed = account.completed_steps(tree);
        let graph = FollowGraph::new(roadmap, &completed);

        let chosen = ids(&input["ids"]);
        let effects = Effects::new(&graph, &chosen);
        let mut distinct = chosen.clone();
        distinct.sort();
        distinct.dedup();
        let only = Some(&distinct[..]).filter(|distinct| distinct.len() == 1);
        let only = only.map(|only| &only[0]).filter(|&only| graph.is_present(only));
        let told = json!({
            "kept": effects.kept().map(StepId::as_str),
            "under": effects.starting().first().map(|step| step.as_str()),
            "takesEveryStart": effects.takes_every_start(),
            "deletable": effects.is_deletable(),
            "follow": effects.followers().into_iter().map(StepId::as_str).collect::<Vec<&str>>(),
            "marks": only.map(|only| roadmap.takes_mark(only)),
            "relocks": effects.relocks().into_iter().map(StepId::as_str).collect::<Vec<&str>>(),
            "pasted": input.get("graft").map(|said| {
                let graft = graft(said);
                let landing = effects.landing(&graft).unwrap();
                let landed = graft.steps().iter().zip(landing).map(|(step, landed)| {
                    json!({ "key": step.key().as_str(), "state": state(landed) })
                });
                landed.collect::<Vec<Value>>()
            }),
        });
        for (fact, told) in told.as_object().unwrap() {
            assert_eq!(told, &expected[fact], "{}: {fact}", case["name"]);
        }

        if let Some(only) = only.filter(|_| input["links"].is_null()) {
            let after: Vec<&str> =
                graph.after(only).iter().map(|step| step.id().as_str()).collect();
            let before = graph.before(only);
            let before: Vec<&str> = before.iter().map(|step| step.id().as_str()).collect();
            let loops = json!({ "requires": after, "opens": before });
            assert_eq!(loops, expected["loops"], "{}", case["name"]);
        }

        let links = &input["links"];
        let is_new = !chosen.iter().any(|step| roadmap.step(step).is_some());
        if links.is_object() && is_new && links.get("roadmap").is_none() {
            new_steps += 1;
            let requires = ids(&links["requires"]);
            let waits = Effects::new(&graph, &requires).waits();
            let column = if waits.is_empty() { "upNext" } else { "locked" };
            let waits: Vec<&str> = waits.into_iter().map(StepId::as_str).collect();
            let lands = json!({ "column": column, "unmet": waits });
            assert_eq!(lands, expected["lands"], "{}", case["name"]);
        }
    }
    assert_eq!((cases.len(), new_steps), (46, 3));
}
