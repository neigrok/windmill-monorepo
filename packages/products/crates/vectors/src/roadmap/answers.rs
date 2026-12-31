use product_roadmap::account::{Account, Counts, OpeningKind, OpeningStatus, Standing};
use product_roadmap::folders::Folders;
use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::reads::diagnostics::{
    Counted, Diagnostics, Listed, PointerDiagnostics, SmellKind,
};
use product_roadmap::reads::graph::{Bridged, Debt, FollowGraph, Followed, StepState};
use product_roadmap::reads::guides::{GuideSource, Guides};
use product_roadmap::reads::legend::{Legend, LegendEntry};
use product_roadmap::reads::progress::Progress;
use product_roadmap::reads::summaries::TreeSummaries;
use product_roadmap::records::{Edge, Step};
use serde_json::{Value, json};

use crate::roadmap::records::Names;

pub fn account(account: &Account, names: &Names) -> Value {
    let trees: Vec<Value> = account
        .trees()
        .into_iter()
        .map(|tree| {
            let id = tree.id();
            let standing = match account.standing(id) {
                Standing::Stands { .. } => "standing",
                Standing::Hidden => "hidden",
                Standing::Unknown => "unknown",
            };
            let place = match account.standing(id) {
                Standing::Stands { root, depth } => {
                    let parent = tree.parent().map(|parent| {
                        json!({"tree": names.name(parent.tree()), "step": parent.step().as_str()})
                    });
                    let path: Vec<Value> = account
                        .path(id)
                        .into_iter()
                        .map(|place| {
                            json!({
                                "tree": names.name(place.tree()),
                                "step": place.step().as_str(),
                                "title": account.title(place.tree()),
                            })
                        })
                        .collect();
                    json!({"root": names.name(root), "parent": parent, "path": path, "depth": depth})
                }
                Standing::Hidden | Standing::Unknown => Value::Null,
            };
            let read = match account.roadmap(id) {
                Some(_) => "loaded",
                None => "unread",
            };

            json!({
                "id": names.name(id),
                "standing": standing,
                "place": place,
                "title": account.title(id),
                "read": read,
                "counts": counts(account.counts(id)),
                "complete": account.is_complete(id),
                "openings": openings(account, id, names),
            })
        })
        .collect();

    let loops: Vec<Vec<&str>> = account
        .loops()
        .iter()
        .map(|members| members.iter().map(|&member| names.name(member)).collect())
        .collect();

    json!({"trees": trees, "loops": loops})
}

pub fn openings(account: &Account, tree: TreeId, names: &Names) -> Value {
    account
        .openings(tree)
        .iter()
        .map(|opening| {
            let kind = match opening.kind() {
                OpeningKind::Subtree => "subtree",
                OpeningKind::Pointer => "pointer",
            };
            let status = match opening.status() {
                OpeningStatus::Loaded => "loaded",
                OpeningStatus::Unread => "unread",
                OpeningStatus::Unknown => "unknown",
                OpeningStatus::Dangling => "dangling",
            };
            let standing = OpeningStatus::standing().contains(&opening.status());

            json!({
                "node": opening.step().as_str(),
                "kind": kind,
                "tree": names.name(opening.tree()),
                "status": status,
                "complete": account.is_complete(opening.tree()),
                "counts": counts(account.counts(opening.tree())),
                "loop": standing && account.shares_a_loop(tree, opening.tree()),
            })
        })
        .collect()
}

fn counts(counts: Option<Counts>) -> Value {
    match counts {
        Some(counts) => json!({"done": counts.done(), "total": counts.total()}),
        None => Value::Null,
    }
}

pub fn graph(graph: &FollowGraph<'_>, subjects: &[StepId]) -> Value {
    let present_ids: Vec<&str> = graph.steps().iter().map(|step| step.id().as_str()).collect();
    let states: Vec<Value> = graph
        .steps()
        .iter()
        .map(|step| {
            let state = graph.state(step.id()).map(|state| match state {
                StepState::Complete => "complete",
                StepState::Available => "available",
                StepState::Locked => "locked",
            });
            json!({"id": step.id().as_str(), "state": state})
        })
        .collect();

    let debt = Debt::new(graph);
    let details: Vec<Value> = subjects
        .iter()
        .map(|step| {
            let followed = followed(step, &graph.followed(step));
            let unmet = graph.unmet(step);
            let owed = debt.owed(step);
            let unlocks = graph.unlocks(step);

            json!({
                "id": step.as_str(),
                "followed": followed,
                "unmet": unmet.iter().map(|step| step.id().as_str()).collect::<Vec<_>>(),
                "owed": owed.iter().map(|step| step.id().as_str()).collect::<Vec<_>>(),
                "owedCount": owed.len(),
                "unlocks": unlocks.iter().map(|step| step.id().as_str()).collect::<Vec<_>>(),
            })
        })
        .collect();

    json!({"presentIds": present_ids, "states": states, "steps": details})
}

pub fn landing(bridged: &[Bridged<'_>]) -> Value {
    bridged
        .iter()
        .map(|bridged| {
            let step = bridged.step().id();
            json!({
                "node": step.as_str(),
                "incoming": incoming(step, bridged.linked_from()),
                "followed": followed(step, bridged.followed()),
            })
        })
        .collect()
}

fn followed(step: &StepId, followed: &[Followed<'_>]) -> Value {
    followed
        .iter()
        .map(|followed| {
            json!({
                "id": followed.step().id().as_str(),
                "incoming": incoming(step, followed.linked_from()),
                "throughAbsent": followed.through_absent(),
            })
        })
        .collect()
}

fn incoming(step: &StepId, linked_from: &[&StepId]) -> Value {
    linked_from.iter().map(|from| json!([from.as_str(), step.as_str()])).collect()
}

pub fn progress(progress: Option<Progress<'_>>) -> Value {
    let Some(progress) = progress else {
        return Value::Null;
    };

    let completed: Vec<&str> =
        progress.completed().iter().map(|dated| dated.step().as_str()).collect();
    let dates: Vec<Value> = progress
        .completed()
        .iter()
        .map(|dated| {
            let at = dated.at().map(|at| at.millis());
            json!({"node": dated.step().as_str(), "at": at})
        })
        .collect();

    json!({"completed": completed, "dates": dates})
}

pub fn guides(guides: &Guides<'_>, names: &Names) -> Value {
    guides
        .farthest_first()
        .iter()
        .map(|guide| match guide.source() {
            GuideSource::Roadmap(tree) => json!({
                "tree": names.name(tree),
                "title": guide.title(),
                "text": guide.text(),
                "own": guide.own(),
            }),
            GuideSource::Folder(folder) => json!({
                "folder": folder.text(),
                "title": guide.title(),
                "text": guide.text(),
                "own": guide.own(),
            }),
        })
        .collect()
}

// The person's folders as their list shows them, each with the trees listed in it, in the list's order.
pub fn folders(folders: &Folders, summaries: &TreeSummaries, names: &Names) -> Value {
    folders
        .listed()
        .into_iter()
        .map(|folder| {
            let filed = summaries.in_folder(folder.id()).unwrap_or_default();
            let roadmaps: Vec<&str> =
                filed.iter().map(|summary| names.name(summary.tree())).collect();
            json!({
                "id": folder.id().text(),
                "name": folder.name().text(),
                "guide": folder.guide(),
                "roadmaps": roadmaps,
            })
        })
        .collect()
}

// Each listed folder that has twins, with the younger ones in the order they were born.
pub fn twins(folders: &Folders) -> Value {
    folders
        .listed()
        .into_iter()
        .filter_map(|folder| {
            let mut younger = folders.younger_twins(folder.id());
            if younger.is_empty() {
                return None;
            }

            younger.sort_by_key(|twin| (twin.born().clone(), twin.id()));
            let twins: Vec<String> = younger.iter().map(|twin| twin.id().text()).collect();
            Some(json!({"folder": folder.id().text(), "twins": twins}))
        })
        .collect()
}

pub fn legend(legend: &Legend<'_>) -> Value {
    let ids: Vec<&str> = legend.kinds().iter().map(|kind| kind.id().as_str()).collect();
    let owners: Vec<Value> = legend
        .owners()
        .iter()
        .map(|owner| json!({"hue": owner.hue().name(), "id": owner.id().as_str()}))
        .collect();
    let collisions: Vec<Value> = legend
        .collisions()
        .iter()
        .map(|collision| {
            let others: Vec<&str> = collision.others().iter().map(|other| other.as_str()).collect();
            json!({"hue": collision.hue().name(), "owner": collision.owner().as_str(), "others": others})
        })
        .collect();
    let shown: Vec<Value> = legend
        .shown()
        .iter()
        .map(|entry| {
            let mut encoded = legend_entry(entry);
            encoded["steps"] = json!(entry.steps());
            encoded
        })
        .collect();
    let choices: Vec<Value> = legend.choices().iter().map(legend_entry).collect();
    let filters: Vec<Value> = legend.filters().iter().map(legend_entry).collect();
    let removable: Vec<&str> = legend.removable().iter().map(|kind| kind.as_str()).collect();

    json!({
        "ids": ids,
        "owners": owners,
        "collisions": collisions,
        "shown": shown,
        "choices": choices,
        "free": legend.free_hue().map(|hue| hue.name()),
        "filters": filters,
        "removable": removable,
    })
}

fn legend_entry(entry: &LegendEntry<'_>) -> Value {
    json!({"hue": entry.hue().name(), "id": entry.kind().map(|kind| kind.as_str())})
}

pub fn search(ranked: &[&Step]) -> Value {
    let ids: Vec<&str> = ranked.iter().map(|step| step.id().as_str()).collect();

    json!(ids)
}

pub fn diagnostics(diagnostics: &Diagnostics<'_>) -> Value {
    let mut smells = Vec::new();
    let mut unclaimed_hues = Vec::new();
    for smell in diagnostics.smells() {
        let nodes = counted(smell.steps());
        match smell.kind() {
            SmellKind::LabelTooLong => {
                smells.push(json!({"kind": "label-too-long", "nodes": nodes}))
            }
            SmellKind::EmptyIcon => smells.push(json!({"kind": "empty-icon", "nodes": nodes})),
            SmellKind::HighInDegree => {
                smells.push(json!({"kind": "high-in-degree", "nodes": nodes}))
            }
            SmellKind::UnclaimedHue(hue) => {
                unclaimed_hues.push(json!({"hue": hue.name(), "nodes": nodes}))
            }
        }
    }

    json!({
        "cycles": listed(diagnostics.faults().cycles(), counted),
        "absentCycles": listed(diagnostics.faults().absent_cycles(), counted),
        "missingEdges": listed(diagnostics.faults().missing_edges(), edge),
        "selfEdges": listed(diagnostics.faults().self_edges(), edge),
        "smells": smells,
        "legendEmpty": diagnostics.legend_empty(),
        "unclaimedHues": unclaimed_hues,
    })
}

fn counted(counted: &Counted<'_>) -> Value {
    let named: Vec<&str> = counted.named().iter().map(|step| step.as_str()).collect();

    json!({"count": counted.count(), "named": named})
}

fn edge(edge: &&Edge) -> Value {
    json!([edge.from().as_str(), edge.to().as_str()])
}

fn listed<T>(listed: &Listed<T>, encode: fn(&T) -> Value) -> Value {
    let entries: Vec<Value> = listed.entries().iter().map(encode).collect();

    json!({"entries": entries, "omitted": listed.omitted()})
}

pub fn pointers(diagnostics: &PointerDiagnostics<'_>, account: &Account, names: &Names) -> Value {
    let tree_loops: Vec<Value> = diagnostics
        .tree_loops()
        .entries()
        .iter()
        .map(|tree_loop| {
            let path: Vec<Value> = tree_loop
                .path()
                .iter()
                .map(|&tree| json!({"tree": names.name(tree), "title": account.title(tree)}))
                .collect();
            json!({
                "node": tree_loop.step().as_str(),
                "path": path,
                "pathOmitted": tree_loop.path_omitted(),
            })
        })
        .collect();
    let dangling: Vec<Value> = diagnostics
        .dangling()
        .entries()
        .iter()
        .map(|opening| json!({"node": opening.step().as_str(), "tree": names.name(opening.tree())}))
        .collect();
    let stale_branches: Vec<Value> = diagnostics
        .stale_branches()
        .entries()
        .iter()
        .map(|stale| json!({"node": stale.step().as_str(), "tree": names.name(stale.tree())}))
        .collect();

    json!({
        "treeLoops": tree_loops,
        "treeLoopsOmitted": diagnostics.tree_loops().omitted(),
        "danglingPointers": dangling,
        "danglingPointersOmitted": diagnostics.dangling().omitted(),
        "staleBranches": stale_branches,
        "staleBranchesOmitted": diagnostics.stale_branches().omitted(),
    })
}
