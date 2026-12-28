#![cfg(test)]

mod addresses;
mod decode;
mod derive;
mod encode;
mod genesis;
mod link_urls;

use std::fs;
use std::path::Path;

use domain::ids::KindId;
use domain::reads::diagnostics::{Diagnostics, PointerDiagnostics};
use domain::reads::graph::FollowGraph;
use domain::reads::guides::Guides;
use domain::reads::legend::Legend;
use domain::reads::progress::Progress;
use domain::reads::search::StepSearch;
use domain::reads::summaries::TreeSummaries;
use domain::records::Hue;
use serde_json::Value;

use crate::decode::Names;

#[test]
fn the_server_answers_every_case_of_its_files_and_names_every_other_file_a_device_s() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../packages/api-contract/roadmap/domain");
    let claimed = [
        "account",
        "diagnostics",
        "folders",
        "graph",
        "guides",
        "legend",
        "pointers",
        "progress",
        "search",
    ];
    let devices = [
        "activity",
        "apply-actions",
        "board",
        "conversation-actions",
        "effects",
        "folders-actions",
        "folders-undo",
        "kinds-actions",
        "landing",
        "landing-actions",
        "progress-actions",
        "proposal-review",
        "replica",
        "roadmaps-actions",
        "rules",
        "steps-actions",
        "turn-records-actions",
        "undo",
        "values",
        "workspace-actions",
    ];

    let mut unnamed: Vec<String> = fs::read_dir(&corpus)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "json"))
        .filter_map(|path| path.file_stem().and_then(|stem| stem.to_str()).map(str::to_owned))
        .filter(|file| !claimed.contains(&file.as_str()) && !devices.contains(&file.as_str()))
        .collect();
    unnamed.sort();

    let mut failures = Vec::new();
    for file in claimed {
        let text = fs::read_to_string(corpus.join(format!("{file}.json"))).unwrap();
        let cases: Vec<Value> = serde_json::from_str(&text).unwrap();
        assert!(!cases.is_empty(), "{file}.json holds no case");

        for case in &cases {
            let answered = answer(&case["input"]);
            let expected = &case["expect"];
            if answered != *expected {
                let name = &case["name"];
                failures.push(format!(
                    "{file}: {name}\n  expected {expected}\n  answered {answered}"
                ));
            }
        }
    }

    assert_eq!(unnamed, Vec::<String>::new());
    assert_eq!(failures, Vec::<String>::new());
}

fn answer(input: &Value) -> Value {
    let names = Names::new(input);

    match input["operation"].as_str().unwrap() {
        "account" => {
            let account = decode::account(input, &names);
            encode::account(&account, &names)
        }
        "progress" => {
            let account = decode::account(input, &names);
            let tree = names.id(input["tree"].as_str().unwrap());
            encode::progress(Progress::new(&account, tree))
        }
        "folders" => {
            let account = decode::account(input, &names);
            let summaries = TreeSummaries::new(&account, &decode::dates(input, &names));
            encode::folders(account.folders(), &summaries, &names)
        }
        "folderOf" => {
            let account = decode::account(input, &names);
            let tree = names.id(input["tree"].as_str().unwrap());
            account.folder(tree).map_or(Value::Null, |folder| Value::String(folder.id().text()))
        }
        "twins" => encode::twins(decode::account(input, &names).folders()),
        "guides" => {
            let account = decode::account(input, &names);
            let tree = names.id(input["tree"].as_str().unwrap());
            encode::guides(&Guides::new(&account, tree), &names)
        }
        "pointers" => {
            let account = decode::account(input, &names);
            let tree = names.id(input["tree"].as_str().unwrap());
            let diagnostics = PointerDiagnostics::new(&account, tree);
            encode::pointers(&diagnostics, &account, &names)
        }
        "legend" => {
            let roadmap = decode::roadmap(&input["tree"], &names);
            encode::legend(&Legend::new(&roadmap))
        }
        "search" => {
            let roadmap = decode::roadmap(&input["tree"], &names);
            let query = &input["query"];

            let search = StepSearch::new(query["query"].as_str().unwrap_or(""));
            let search = match query["color"].as_str() {
                Some(color) => {
                    let hue = Hue::palette().into_iter().find(|hue| hue.name() == color).unwrap();
                    search.with_color(hue)
                }
                None => search,
            };
            let search = match query["kind"].as_str() {
                Some(kind) => search.with_kind(KindId::new(kind).unwrap()),
                None => search,
            };

            encode::search(&search.find(&roadmap))
        }
        "graph" => {
            let roadmap = decode::roadmap(&input["tree"], &names);
            let completed = roadmap.completed_by_own_marks();
            let graph = FollowGraph::new(&roadmap, &completed);
            encode::graph(&graph, &input["subjects"])
        }
        "diagnostics" => {
            let roadmap = decode::roadmap(&input["tree"], &names);
            let completed = roadmap.completed_by_own_marks();
            let graph = FollowGraph::new(&roadmap, &completed);
            encode::diagnostics(&Diagnostics::new(&graph))
        }
        operation => panic!("no server read claims the operation {operation}"),
    }
}
