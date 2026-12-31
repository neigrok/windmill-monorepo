use std::collections::BTreeSet;

use product_roadmap::ids::{KindId, StepId};
use product_roadmap::reads::diagnostics::{Diagnostics, PointerDiagnostics};
use product_roadmap::reads::graph::FollowGraph;
use product_roadmap::reads::guides::Guides;
use product_roadmap::reads::legend::Legend;
use product_roadmap::reads::progress::Progress;
use product_roadmap::reads::search::StepSearch;
use product_roadmap::reads::summaries::TreeSummaries;
use product_roadmap::records::EdgeKey;
use serde::Deserialize;
use serde_json::Value;

use crate::errors::CaseError;
use crate::roadmap::answers;
use crate::roadmap::records::{FolderRecord, HueName, Names, RoadmapRecord};
use crate::verdict::Verdict;

pub fn answer_cases(text: &str) -> Result<Verdict, CaseError> {
    let cases: Vec<Case> = serde_json::from_str(text)?;

    let mut verdict = Verdict::default();
    for case in cases {
        let answered = case.input.answer()?;
        verdict = verdict.with_answer(&case.name, &case.expect, &answered);
    }
    Ok(verdict)
}

#[derive(Deserialize)]
struct Case {
    name: String,
    input: ReadCall,
    expect: Value,
}

#[derive(Deserialize)]
#[serde(tag = "operation", rename_all = "camelCase")]
enum ReadCall {
    Account {
        trees: Vec<RoadmapRecord>,
    },
    Progress {
        trees: Vec<RoadmapRecord>,
        tree: String,
    },
    Folders {
        trees: Vec<RoadmapRecord>,
        folders: Vec<FolderRecord>,
    },
    FolderOf {
        trees: Vec<RoadmapRecord>,
        folders: Vec<FolderRecord>,
        tree: String,
    },
    Twins {
        folders: Vec<FolderRecord>,
    },
    Guides {
        trees: Vec<RoadmapRecord>,
        #[serde(default)]
        folders: Vec<FolderRecord>,
        tree: String,
    },
    Pointers {
        trees: Vec<RoadmapRecord>,
        tree: String,
    },
    Legend {
        tree: RoadmapRecord,
    },
    Search {
        tree: RoadmapRecord,
        query: SearchAsk,
    },
    Graph {
        tree: RoadmapRecord,
        #[serde(default)]
        subjects: Vec<String>,
    },
    Landing {
        tree: RoadmapRecord,
        edges: Vec<[String; 2]>,
    },
    Diagnostics {
        tree: RoadmapRecord,
    },
}

#[derive(Deserialize)]
struct SearchAsk {
    #[serde(default)]
    query: String,
    color: Option<HueName>,
    kind: Option<String>,
}

impl SearchAsk {
    fn search(&self) -> Result<StepSearch, CaseError> {
        let mut search = StepSearch::new(&self.query);
        if let Some(color) = &self.color {
            search = search.with_color(color.hue()?);
        }
        if let Some(kind) = &self.kind {
            search = search.with_kind(KindId::new(kind)?);
        }
        Ok(search)
    }
}

impl ReadCall {
    fn answer(&self) -> Result<Value, CaseError> {
        match self {
            ReadCall::Account { trees } => {
                let names = Names::new(trees, None)?;
                let account = RoadmapRecord::account(trees, &names)?;
                Ok(answers::account(&account, &names))
            }
            ReadCall::Progress { trees, tree } => {
                let names = Names::new(trees, Some(tree))?;
                let account = RoadmapRecord::account(trees, &names)?;
                Ok(answers::progress(Progress::new(&account, names.id(tree)?)))
            }
            ReadCall::Folders { trees, folders } => {
                let names = Names::new(trees, None)?;
                let account = RoadmapRecord::account(trees, &names)?;
                let account = account.with_folders(FolderRecord::folders(folders)?);
                let dates = RoadmapRecord::dates(trees, &names)?;
                let summaries = TreeSummaries::new(&account, &dates);
                Ok(answers::folders(account.folders(), &summaries, &names))
            }
            ReadCall::FolderOf {
                trees,
                folders,
                tree,
            } => {
                let names = Names::new(trees, Some(tree))?;
                let account = RoadmapRecord::account(trees, &names)?;
                let account = account.with_folders(FolderRecord::folders(folders)?);
                let folder = account.folder(names.id(tree)?);
                Ok(folder.map_or(Value::Null, |folder| Value::String(folder.id().text())))
            }
            ReadCall::Twins { folders } => Ok(answers::twins(&FolderRecord::folders(folders)?)),
            ReadCall::Guides {
                trees,
                folders,
                tree,
            } => {
                let names = Names::new(trees, Some(tree))?;
                let account = RoadmapRecord::account(trees, &names)?;
                let account = account.with_folders(FolderRecord::folders(folders)?);
                Ok(answers::guides(
                    &Guides::new(&account, names.id(tree)?),
                    &names,
                ))
            }
            ReadCall::Pointers { trees, tree } => {
                let names = Names::new(trees, Some(tree))?;
                let account = RoadmapRecord::account(trees, &names)?;
                let diagnostics = PointerDiagnostics::new(&account, names.id(tree)?);
                Ok(answers::pointers(&diagnostics, &account, &names))
            }
            ReadCall::Legend { tree } => {
                let roadmap = tree.roadmap(&tree.names()?)?;
                Ok(answers::legend(&Legend::new(&roadmap)))
            }
            ReadCall::Search { tree, query } => {
                let roadmap = tree.roadmap(&tree.names()?)?;
                Ok(answers::search(&query.search()?.find(&roadmap)))
            }
            ReadCall::Graph { tree, subjects } => {
                let roadmap = tree.roadmap(&tree.names()?)?;
                let subjects: Result<Vec<StepId>, _> =
                    subjects.iter().map(|subject| StepId::new(subject)).collect();

                let completed = roadmap.completed_by_own_marks();
                let graph = FollowGraph::new(&roadmap, &completed);
                Ok(answers::graph(&graph, &subjects?))
            }
            ReadCall::Landing { tree, edges } => {
                let roadmap = tree.roadmap(&tree.names()?)?;
                let links: Result<BTreeSet<EdgeKey>, CaseError> = edges
                    .iter()
                    .map(|[from, to]| Ok(EdgeKey::new(StepId::new(from)?, StepId::new(to)?)))
                    .collect();

                let graph = FollowGraph::new(&roadmap, &[]);
                Ok(answers::landing(&graph.bridged(&links?)))
            }
            ReadCall::Diagnostics { tree } => {
                let roadmap = tree.roadmap(&tree.names()?)?;
                let completed = roadmap.completed_by_own_marks();
                let graph = FollowGraph::new(&roadmap, &completed);
                Ok(answers::diagnostics(&Diagnostics::new(&graph)))
            }
        }
    }
}
