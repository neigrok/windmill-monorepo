use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use product_roadmap::ids::{KindId, StepId};
use product_roadmap::records::{EdgeKey, Hue};
use product_roadmap::written_plan::imported::{Graft, Planting};
use product_roadmap::written_plan::kinds::{PlanKind, PlanUse};
use product_roadmap::written_plan::plan::{Liberty, PlanStep, WrittenPlan};
use serde_json::{Value, json};

fn cases(file: &str) -> Vec<Value> {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../api-contract/roadmap/plan");
    let text = fs::read_to_string(corpus.join(file)).unwrap();
    serde_json::from_str(&text).unwrap()
}

fn kinds(said: &Value) -> Vec<PlanKind> {
    let said = said.as_array().unwrap().iter();
    let kinds = said.map(|kind| {
        let text = |member: &str| kind[member].as_str().unwrap();
        let hue = Hue::palette().into_iter().find(|hue| hue.name() == text("hue")).unwrap();
        let id = KindId::new(text("id")).unwrap();
        PlanKind::new(id, hue, text("label"), text("description"))
    });
    kinds.collect()
}

fn plan(input: &Value, plan_use: PlanUse) -> WrittenPlan {
    WrittenPlan::new(
        input["text"].as_str().unwrap(),
        kinds(&input["kinds"]),
        plan_use,
    )
}

fn liberty(liberty: &Liberty) -> Value {
    match liberty {
        Liberty::ClampRagged => json!({ "type": "clamp", "indent": "ragged" }),
        Liberty::ClampJump => json!({ "type": "clamp", "indent": "jump" }),
        Liberty::Note => json!({ "type": "note" }),
        Liberty::Clip => json!({ "type": "clip" }),
        Liberty::Rename(label) => json!({ "type": "rename", "label": label }),
    }
}

fn node(place: usize, step: &PlanStep) -> Value {
    let follows: Vec<&str> = step.follows().map(StepId::as_str).into_iter().collect();
    let mut node = json!({
        "id": step.key().as_str(),
        "label": step.label(),
        "color": step.hue().name(),
        "prerequisites": follows,
    });
    if place == 0 {
        node["icon"] = json!(PlanStep::FIRST_ICON);
    }
    if step.is_done() {
        node["status"] = json!("complete");
    }
    if let Some(description) = step.description() {
        node["description"] = json!(description);
    }
    if !step.addresses().is_empty() {
        node["links"] = json!(step.addresses());
    }

    node
}

fn read_back(plan: &WrittenPlan) -> Value {
    let nodes = plan.steps().iter().enumerate();
    let kinds = plan.kinds().iter().map(|kind| {
        json!({
            "id": kind.id().as_str(),
            "hue": kind.hue().name(),
            "label": kind.label(),
            "description": kind.description(),
            "source": kind.source().name(),
        })
    });
    let gutter = plan.lines().iter().map(|line| match line {
        Some(line) => json!({
            "mark": line.mark().name(),
            "nodeId": line.step().as_str(),
            "liberties": line.liberties().iter().map(liberty).collect::<Vec<Value>>(),
        }),
        None => json!({ "mark": null, "nodeId": null, "liberties": [] }),
    });

    let liberties =
        |counted: fn(&Liberty) -> bool| plan.liberties().filter(|liberty| counted(liberty)).count();
    let clamps = |liberty: &Liberty| matches!(liberty, Liberty::ClampRagged | Liberty::ClampJump);
    json!({
        "title": plan.title(),
        "missingRoot": !plan.has_name(),
        "nodes": nodes.map(|(place, step)| node(place, step)).collect::<Vec<Value>>(),
        "kinds": kinds.collect::<Vec<Value>>(),
        "gutter": gutter.collect::<Vec<Value>>(),
        "readout": {
            "steps": plan.steps().len(), "branches": plan.branches(), "done": plan.done(),
        },
        "imperfections": {
            "notes": plan.notes(),
            "clamps": liberties(clamps),
            "renames": liberties(|liberty| matches!(liberty, Liberty::Rename(_))),
            "clips": liberties(|liberty| *liberty == Liberty::Clip),
        },
    })
}

fn imported(step: &PlanStep) -> Value {
    let mut imported = json!({
        "key": step.key().as_str(),
        "label": step.label(),
        "icon": step.icon(),
        "color": step.hue().name(),
    });
    if let Some(description) = step.description().filter(|description| !description.is_empty()) {
        imported["description"] = json!(description);
    }
    let links = step.addresses().iter().map(|url| json!({ "url": url, "label": "" }));
    let links: Vec<Value> = links.collect();
    if !links.is_empty() {
        imported["links"] = json!(links);
    }

    imported
}

fn steps(steps: &[PlanStep], links: &[EdgeKey]) -> Value {
    let links = links.iter().map(|link| json!([link.from().as_str(), link.to().as_str()]));

    json!({
        "steps": steps.iter().map(imported).collect::<Vec<Value>>(),
        "links": links.collect::<Vec<Value>>(),
    })
}

fn done(steps: &[PlanStep]) -> Vec<&str> {
    steps.iter().filter(|step| step.is_done()).map(|step| step.key().as_str()).collect()
}

fn new_kinds(kinds: &[PlanKind]) -> Vec<Value> {
    let kinds = kinds.iter().map(|kind| {
        json!({
            "hue": kind.hue().name(), "label": kind.label(), "description": kind.description(),
        })
    });
    kinds.collect()
}

// What a roadmap is written as belongs with its export, which nothing here makes yet: `write.json` waits for it.
#[test]
fn a_text_is_read_as_a_plan_as_the_shared_cases_say() {
    let planted = cases("read.json");
    for case in &planted {
        let read = read_back(&plan(&case["input"], PlanUse::Planted));
        assert_eq!(read, case["expect"], "{}", case["name"]);
    }

    let pasted = cases("read-into.json");
    for case in &pasted {
        let read = read_back(&plan(&case["input"], PlanUse::Pasted));
        assert_eq!(read, case["expect"], "{}", case["name"]);
    }

    assert_eq!((planted.len(), pasted.len()), (90, 15));
}

#[test]
fn a_plan_becomes_a_roadmap_of_its_own_as_the_shared_cases_say() {
    let cases = cases("create-roadmap.json");
    for case in &cases {
        let plan = plan(&case["input"], PlanUse::Planted);
        let planting = Planting::planned(&plan, case["input"]["name"].as_str().unwrap());

        let answer = planting.map(|planting| {
            json!({
                "CreateRoadmap": {
                    "title": planting.title(),
                    "steps": steps(planting.steps(), &planting.links()),
                    "kinds": planting.kinds().map(new_kinds),
                },
                "Complete": done(planting.steps()),
            })
        });
        assert_eq!(json!(answer), case["expect"], "{}", case["name"]);
    }

    assert_eq!(cases.len(), 21);
}

#[test]
fn a_plan_is_pasted_into_a_roadmap_as_the_shared_cases_say() {
    let cases = cases("import-steps.json");
    for case in &cases {
        let input = &case["input"];
        let plan = plan(input, PlanUse::Pasted);
        let under = input["under"].as_str().map(|under| StepId::new(under).unwrap());
        let held = input["held"].as_array().unwrap().iter();
        let held: BTreeSet<StepId> =
            held.map(|held| StepId::new(held.as_str().unwrap()).unwrap()).collect();
        let graft = Graft::pasted(&plan, under, &held, &kinds(&input["kinds"]));

        let answer = graft.map(|graft| {
            let mut import = json!({
                "imported": steps(graft.steps(), graft.links()),
                "under": graft.under().map(StepId::as_str),
            });
            let done = done(graft.steps());
            if !done.is_empty() {
                import["done"] = json!(done);
            }
            json!({ "ImportSteps": import, "CreateKind": new_kinds(graft.kinds()) })
        });
        assert_eq!(json!(answer), case["expect"], "{}", case["name"]);
    }

    assert_eq!(cases.len(), 18);
}

// Every step alike, and every line an entity left open: neither may cost more than its length.
#[test]
fn a_long_text_is_read_in_time_with_its_length() {
    let alike = "- Small task\n".repeat(20_000);
    let plan = WrittenPlan::new(&alike, Vec::new(), PlanUse::Planted);
    assert_eq!(plan.steps().len(), 20_001);
    assert_eq!(plan.steps()[20_000].label(), "Small task (20000)");

    let open = format!(
        "# Original roadmap\n<!-- windmill:roadmap 2 -->\n- {}",
        "&#".repeat(500_000)
    );
    let plan = WrittenPlan::new(&open, Vec::new(), PlanUse::Planted);
    assert_eq!(plan.steps()[0].label(), "&#".repeat(100));
}
