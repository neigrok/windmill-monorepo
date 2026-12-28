use std::fs;
use std::path::Path;

use product_roadmap::ids::StepId;
use product_roadmap::reads::effects::Effects;
use product_roadmap::reads::graph::{FollowGraph, StepState};
use product_roadmap::records::{EdgeKey, Hue, Mark};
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

// The same roadmaps once a step of one of them opens another one, or none.
fn pointed(trees: &[Value], tree: &str, step: &Value, opens: Option<&str>) -> Vec<Value> {
    let mut trees = trees.to_vec();
    let held = trees.iter_mut().find(|held| held["id"] == tree).unwrap();

    let mut pointers = held["pointers"].as_array().cloned().unwrap_or_default();
    pointers.retain(|pointer| pointer["node"] != *step);
    pointers.extend(opens.map(|opens| json!({ "node": step, "opens": opens })));
    held["pointers"] = json!(pointers);
    trees
}

// The same roadmaps once a step stands in one of them with just the links of its draft.
fn linked(trees: &[Value], tree: &str, step: &Value, links: &Value) -> Vec<Value> {
    let mut trees = trees.to_vec();
    let held = trees.iter_mut().find(|held| held["id"] == tree).unwrap();

    let steps = held["nodes"].as_array_mut().unwrap();
    match steps.iter_mut().find(|held| held["id"] == *step) {
        Some(drafted) => drafted["present"] = json!(true),
        None => steps.push(json!({ "id": step, "ord": "z0" })),
    }

    let mut edges = held["edges"].as_array().cloned().unwrap_or_default();
    edges.retain(|edge| edge["from"] != *step && edge["to"] != *step);
    let requires = links["requires"].as_array().unwrap().iter();
    edges.extend(requires.map(|from| json!({ "from": from, "to": step, "present": true })));
    let opens = links["opens"].as_array().unwrap().iter();
    edges.extend(opens.map(|to| json!({ "from": step, "to": to, "present": true })));
    held["edges"] = json!(edges);
    trees
}

// The state of every step of one of the roadmaps, in authored order.
fn states(trees: Vec<Value>, tree: &str) -> Vec<(StepId, StepState)> {
    let records: Vec<RoadmapRecord> = serde_json::from_value(json!(trees)).unwrap();
    let names = Names::new(&records, None).unwrap();
    let account = RoadmapRecord::account(&records, &names).unwrap();
    let tree = names.id(tree).unwrap();
    let completed = account.completed_steps(tree);
    let graph = FollowGraph::new(account.roadmap(tree).unwrap(), &completed);

    let steps = graph.steps().iter();
    steps.map(|step| (step.id().clone(), graph.state(step.id()).unwrap())).collect()
}

#[test]
fn what_an_act_does_to_the_other_steps_is_told_as_the_shared_cases_say() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../api-contract");
    let text = fs::read_to_string(corpus.join("roadmap/domain/effects.json")).unwrap();
    let cases: Vec<Value> = serde_json::from_str(&text).unwrap();

    let mut new_steps = 0;
    let mut drafts = 0;
    let mut attached = 0;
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
            "setAside": effects.set_aside().map(|steps| {
                steps.into_iter().map(StepId::as_str).collect::<Vec<&str>>()
            }),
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

        if let Some(attach) = input.get("attach") {
            attached += 1;
            let step = &input["ids"][0];
            let mark = json!({ "node": "one", "status": "complete" });
            let marks = if attach["complete"] == true {
                json!([mark])
            } else {
                json!([])
            };
            let other = json!({ "id": "Attached", "nodes": [{ "id": "one" }], "marks": marks });
            let mut after = pointed(&trees, &named, step, Some("Attached"));
            after.push(other);

            let before = states(trees.clone(), &named);
            let relocked =
                before.iter().zip(states(after, &named)).filter(|((_, was), (_, is))| {
                    (*was, *is) == (StepState::Available, StepState::Locked)
                });
            let relocked: Vec<&str> = relocked.map(|((step, _), _)| step.as_str()).collect();
            // Of a step without a mark there is nothing to be set aside.
            let is_marked = roadmap.mark(&chosen[0]).is_some_and(Mark::is_complete);
            let relocked = is_marked.then_some(relocked);
            assert_eq!(
                json!(relocked),
                expected["attachRelocks"],
                "{}",
                case["name"]
            );
        }

        let links = &input["links"];
        if links.is_object() {
            drafts += 1;
            let step = &input["ids"][0];
            let linked = linked(&trees, &named, step, links);
            let drafted = match links.get("roadmap") {
                Some(opens) => pointed(&linked, &named, step, opens.as_str()),
                None => linked,
            };

            let states = states(drafted, &named);
            let column = states.iter().find(|(held, _)| step == held.as_str()).unwrap().1;
            let column = match column {
                StepState::Complete => "done",
                StepState::Available => "upNext",
                StepState::Locked => "locked",
            };
            let requires = ids(&links["requires"]);
            let unmet = states
                .iter()
                .filter(|(held, state)| requires.contains(held) && *state != StepState::Complete);
            let unmet: Vec<&str> = unmet.map(|(held, _)| held.as_str()).collect();
            let lands = json!({ "column": column, "unmet": unmet });
            assert_eq!(lands, expected["lands"], "{}", case["name"]);
        }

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
    assert_eq!((cases.len(), new_steps, drafts, attached), (46, 3, 13, 5));
}
