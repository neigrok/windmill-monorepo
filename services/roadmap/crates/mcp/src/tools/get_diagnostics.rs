use product_roadmap::ids::TreeId;
use product_roadmap::reads::diagnostics::{
    Counted, Diagnostics, Listed, PointerDiagnostics, SmellKind,
};
use product_roadmap::reads::reading::TreeRead;
use product_roadmap::records::Edge;
use serde_json::{Map, Value, json};
use service_mcp::arguments::Arguments;

use crate::arguments::{Refusal, RoadmapArguments};

// `get_diagnostics`: what is wrong with the tree's graph, and to its owner what is wrong among the trees it opens.
pub struct GetDiagnostics {
    tree: TreeId,
    include_pointers: bool,
}

impl GetDiagnostics {
    pub fn new(arguments: &Arguments<'_>) -> Result<GetDiagnostics, Refusal> {
        let tree = arguments.tree_id()?;
        let include_pointers = arguments.optional_bool("includePointers")?;

        Ok(GetDiagnostics {
            tree,
            include_pointers: include_pointers.unwrap_or(true),
        })
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    // Each list shows its first entries, and the count of the rest beside it where there is one.
    pub fn answer(&self, read: &TreeRead) -> Value {
        let graph = read.graph();
        let found = Diagnostics::new(&graph);
        let counted = |steps: &Counted<'_>| {
            let named: Vec<&str> = steps.named().iter().map(|step| step.as_str()).collect();
            json!({"count": steps.count(), "nodes": named})
        };
        let edge = |edge: &&Edge| json!({"from": edge.from().as_str(), "to": edge.to().as_str()});

        let mut answer = Map::new();
        let mut listed = |key: &str, entries: Vec<Value>, omitted: usize| {
            answer.insert(key.to_owned(), Value::Array(entries));
            if omitted > 0 {
                answer.insert(format!("{key}Omitted"), json!(omitted));
            }
        };
        let faults = found.faults();
        let cycles: &Listed<Counted<'_>> = faults.cycles();
        listed(
            "cycles",
            cycles.entries().iter().map(counted).collect(),
            cycles.omitted(),
        );
        let dangling = faults.missing_edges();
        listed(
            "dangling",
            dangling.entries().iter().map(edge).collect(),
            dangling.omitted(),
        );
        let self_edges = faults.self_edges();
        listed(
            "selfEdges",
            self_edges.entries().iter().map(edge).collect(),
            self_edges.omitted(),
        );

        let mut smells = Vec::new();
        if found.legend_empty() {
            smells.push(json!({"kind": "empty-legend"}));
        }
        for smell in found.smells() {
            let mut shown = counted(smell.steps());
            match smell.kind() {
                SmellKind::UnclaimedHue(hue) => {
                    shown["kind"] = json!("unclaimed-hue");
                    shown["hue"] = json!(hue.name());
                }
                SmellKind::LabelTooLong => shown["kind"] = json!("label-too-long"),
                SmellKind::EmptyIcon => shown["kind"] = json!("empty-icon"),
                SmellKind::HighInDegree => shown["kind"] = json!("high-in-degree"),
            }
            smells.push(shown);
        }
        listed("smells", smells, 0);

        if !self.include_pointers || !read.is_owned() {
            return Value::Object(answer);
        }

        let pointers = PointerDiagnostics::new(read.account(), self.tree);
        let loops = pointers.tree_loops();
        let shown_loops = loops
            .entries()
            .iter()
            .map(|tree_loop| {
                let path: Vec<Value> = tree_loop
                    .path()
                    .iter()
                    .map(|&tree| {
                        let title = read.account().title(tree).unwrap_or("");
                        json!({"treeId": tree.text(), "title": title})
                    })
                    .collect();
                let mut shown = json!({"node": tree_loop.step().as_str(), "path": path});
                if tree_loop.path_omitted() > 0 {
                    shown["pathOmitted"] = json!(tree_loop.path_omitted());
                }
                shown
            })
            .collect();
        listed("treeLoops", shown_loops, loops.omitted());
        let dangling_pointers = pointers.dangling();
        let shown_dangling = dangling_pointers
            .entries()
            .iter()
            .map(
                |opening| json!({"node": opening.step().as_str(), "treeId": opening.tree().text()}),
            )
            .collect();
        listed(
            "danglingPointers",
            shown_dangling,
            dangling_pointers.omitted(),
        );

        Value::Object(answer)
    }
}

#[cfg(test)]
mod tests {
    use product_roadmap::account::Account;
    use product_roadmap::ids::{AccountId, FracKey, KindId, StepId, TreeSeq};
    use product_roadmap::plans::planned::{Caller, Grant};
    use product_roadmap::records::{Hue, Kind, Meta, Pointer, Step, Tree, Visibility};
    use product_roadmap::roadmap::Roadmap;
    use product_roadmap::time::RecordStamp;

    use super::*;

    // A test's step ids are written by hand, so one that does not parse fails the test it is written in.
    fn step(id: &str) -> StepId {
        StepId::new(id).unwrap()
    }

    // John Doe's public roadmap with one of each fault and smell, and a pointer to a tree he removed.
    fn account() -> Account {
        let home = TreeId::new("t_0000000000000001").unwrap();
        let gone = TreeId::new("t_00000000000000ff").unwrap();

        let task = |id: &str, hue: Hue| {
            Step::new(step(id), RecordStamp::Unstamped).with_color(hue).with_icon("star".to_owned())
        };
        let steps = vec![
            task("Big task", Hue::Terracotta),
            task("Small task", Hue::Terracotta),
            task("Lone task", Hue::Sky),
            Step::new(step("Long task"), RecordStamp::Unstamped)
                .with_color(Hue::Plum)
                .with_label("x".repeat(257)),
            task("Hub task", Hue::Terracotta),
            task("Task 1", Hue::Terracotta),
            task("Task 2", Hue::Terracotta),
            task("Task 3", Hue::Terracotta),
            task("Task 4", Hue::Terracotta),
            task("Task 5", Hue::Terracotta),
            task("Pointer task", Hue::Terracotta),
        ];
        let ordered = steps
            .into_iter()
            .enumerate()
            .map(|(index, step)| step.with_ord(FracKey::new(&format!("a{index:02}"))))
            .collect();

        let mut edges = vec![
            Edge::new(step("Big task"), step("Small task")),
            Edge::new(step("Small task"), step("Big task")),
            Edge::new(step("Big task"), step("Absent task")),
            Edge::new(step("Lone task"), step("Lone task")),
        ];
        let hub_edges = ["Task 1", "Task 2", "Task 3", "Task 4", "Task 5"]
            .map(|id| Edge::new(step(id), step("Hub task")));
        edges.extend(hub_edges);

        let build = Kind::new(KindId::new("build").unwrap(), RecordStamp::Unstamped)
            .with_ord(FracKey::new("a0"))
            .with_hue(Hue::Terracotta)
            .with_label("Build".to_owned());
        let pointer = Pointer::new(step("Pointer task"), gone, RecordStamp::Unstamped);
        let meta = Meta::new("Home".to_owned())
            .with_visibility(Visibility::Public)
            .with_reach(Visibility::Public);
        let roadmap = Roadmap::new(
            home,
            Some(meta),
            ordered,
            edges,
            vec![build],
            vec![],
            vec![pointer],
        )
        .unwrap();

        let trees = vec![
            Tree::new(home, None),
            Tree::new(gone, None).with_present(false),
        ];
        Account::new(AccountId::new("john-doe"), trees, vec![roadmap]).unwrap()
    }

    #[test]
    fn faults_come_before_smells_and_the_owner_alone_reads_what_is_wrong_among_his_trees() {
        let home = TreeId::new("t_0000000000000001").unwrap();
        let owner = Caller::new(AccountId::new("john-doe"), &[Grant::Read]);
        let reader = Caller::new(AccountId::new("jane-roe"), &[Grant::Read]);
        let owned = TreeRead::new(account(), &owner, home, TreeSeq::new(1)).unwrap();
        let read = TreeRead::new(account(), &reader, home, TreeSeq::new(1)).unwrap();

        let all = json!({"treeId": home.text()});
        let without_pointers = json!({"treeId": home.text(), "includePointers": false});
        let diagnostics =
            |sent: &Value| GetDiagnostics::new(&Arguments::new(sent).unwrap()).unwrap();
        let owners = diagnostics(&all).answer(&owned);
        let readers = diagnostics(&all).answer(&read);
        let unpointed = diagnostics(&without_pointers).answer(&owned);

        let keys = |answer: &Value| -> Vec<String> {
            answer.as_object().unwrap().keys().cloned().collect()
        };
        assert_eq!(
            owners,
            json!({
                "cycles": [
                    {"count": 2, "nodes": ["Big task", "Small task"]},
                    {"count": 1, "nodes": ["Lone task"]},
                ],
                "dangling": [{"from": "Big task", "to": "Absent task"}],
                "selfEdges": [{"from": "Lone task", "to": "Lone task"}],
                "smells": [
                    {"count": 1, "hue": "sky", "kind": "unclaimed-hue", "nodes": ["Lone task"]},
                    {"count": 1, "hue": "plum", "kind": "unclaimed-hue", "nodes": ["Long task"]},
                    {"count": 1, "kind": "label-too-long", "nodes": ["Long task"]},
                    {"count": 1, "kind": "empty-icon", "nodes": ["Long task"]},
                    {"count": 1, "kind": "high-in-degree", "nodes": ["Hub task"]},
                ],
                "treeLoops": [],
                "danglingPointers": [{"node": "Pointer task", "treeId": "t_00000000000000ff"}],
            })
        );
        assert_eq!(
            keys(&readers),
            ["cycles", "dangling", "selfEdges", "smells"]
        );
        assert_eq!(
            keys(&unpointed),
            ["cycles", "dangling", "selfEdges", "smells"]
        );
    }
}
