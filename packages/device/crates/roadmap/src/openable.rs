use std::collections::{BTreeMap, BTreeSet};

use product_roadmap::account::{Account, Counts};
use product_roadmap::ids::TreeId;
use product_roadmap::reads::leads_back::{BarredRoadmaps, LeadsBack};
use product_roadmap::records::Tree;

use crate::held::RoadmapDates;
use crate::list::RoadmapList;

// A roadmap that a step may be pointed at, where it stands among the others, and why this step may not open it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenableRoadmap {
    tree: TreeId,
    title: Option<String>,
    counts: Option<Counts>,
    above: Vec<TreeId>,
    leads_back: Option<LeadsBack>,
    is_on_its_way: bool,
}

impl OpenableRoadmap {
    pub fn new(
        account: &Account,
        tree: TreeId,
        above: Vec<TreeId>,
        leads_back: Option<LeadsBack>,
    ) -> OpenableRoadmap {
        OpenableRoadmap {
            tree,
            title: account.title(tree).map(str::to_owned),
            counts: account.counts(tree),
            above,
            leads_back,
            is_on_its_way: account.roadmap(tree).is_none(),
        }
    }

    // What is in it is not here yet.
    pub fn is_on_its_way(&self) -> bool {
        self.is_on_its_way
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    // Neither title nor counts of one that is still on its way.
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    pub fn counts(&self) -> Option<Counts> {
        self.counts
    }

    // The roadmaps it stands under, the top one first.
    pub fn above(&self) -> &[TreeId] {
        &self.above
    }

    pub fn leads_back(&self) -> Option<LeadsBack> {
        self.leads_back
    }
}

// Every roadmap of the person's in the list's order, each followed by those under it, as a step of one of them may open them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenableRoadmaps {
    rows: Vec<OpenableRoadmap>,
}

impl OpenableRoadmaps {
    pub fn new(
        account: &Account,
        own: &BTreeMap<TreeId, RoadmapDates>,
        from: TreeId,
    ) -> OpenableRoadmaps {
        let barred = BarredRoadmaps::new(account, from);
        let listed = RoadmapList::new(account, own).with_subtrees(account);

        // One that holds others stands before them, so the way above it is known by then.
        let mut above: BTreeMap<TreeId, Vec<TreeId>> = BTreeMap::new();
        let rows = listed.into_iter().map(|tree| {
            let parent = account.tree(tree).and_then(Tree::parent).map(|parent| parent.tree());
            let way = parent.map(|parent| {
                let mut way = above.get(&parent).cloned().unwrap_or_default();
                way.push(parent);
                way
            });
            let way = way.unwrap_or_default();
            above.insert(tree, way.clone());

            OpenableRoadmap::new(account, tree, way, barred.reason(tree))
        });
        OpenableRoadmaps {
            rows: rows.collect(),
        }
    }

    pub fn rows(&self) -> &[OpenableRoadmap] {
        &self.rows
    }

    pub fn row(&self, tree: TreeId) -> Option<&OpenableRoadmap> {
        self.rows.iter().find(|row| row.tree == tree)
    }

    pub fn holds_others(&self, tree: TreeId) -> bool {
        self.rows.iter().any(|row| row.above.last() == Some(&tree))
    }

    // Those that no folded one hides.
    pub fn unfolded(&self, unfolded: &BTreeSet<TreeId>) -> Vec<&OpenableRoadmap> {
        let is_shown =
            |row: &&OpenableRoadmap| row.above.iter().all(|above| unfolded.contains(above));

        self.rows.iter().filter(is_shown).collect()
    }

    // Those whose title holds the words, however deep they stand, each under the ones above it.
    pub fn found(&self, words: &str) -> Vec<&OpenableRoadmap> {
        let needle = words.trim().to_lowercase();
        let holds = |row: &&OpenableRoadmap| {
            row.title().is_some_and(|title| title.to_lowercase().contains(&needle))
        };
        let shown: BTreeSet<TreeId> = self
            .rows
            .iter()
            .filter(holds)
            .flat_map(|row| row.above.iter().copied().chain([row.tree]))
            .collect();

        self.rows.iter().filter(|row| shown.contains(&row.tree)).collect()
    }
}

#[cfg(test)]
mod tests {
    use product_roadmap::time::EpochMillis;
    use product_vectors::roadmap::records::{Names, RoadmapRecord};
    use serde_json::{Value, json};

    use super::*;

    fn read(trees: &Value, from: &str) -> (Account, Names, OpenableRoadmaps) {
        let records: Vec<RoadmapRecord> = serde_json::from_value(trees.clone()).unwrap();
        let names = Names::new(&records, None).unwrap();
        let account = RoadmapRecord::account(&records, &names).unwrap();

        let own = trees.as_array().unwrap().iter().filter(|tree| tree["own"] != false);
        let own = own.map(|tree| {
            let updated = tree["updatedAt"].as_u64().map(EpochMillis::new);
            let id = names.id(tree["id"].as_str().unwrap()).unwrap();
            (id, RoadmapDates::new(updated, None))
        });
        let own = own.collect();
        let openable = OpenableRoadmaps::new(&account, &own, names.id(from).unwrap());
        (account, names, openable)
    }

    #[test]
    fn a_step_may_be_pointed_at_the_roadmaps_the_shared_cases_say() {
        let cases = include_str!("../../../../api-contract/roadmap/domain/replica.json");
        let cases: Vec<Value> = serde_json::from_str(cases).unwrap();

        let mut answered = 0;
        for case in cases.iter().filter(|case| case["input"]["operation"] == "openable") {
            answered += 1;
            let input = &case["input"];
            let (account, names, openable) = read(&input["trees"], input["tree"].as_str().unwrap());

            let rows = openable.rows().iter().map(|row| {
                let parent = account.tree(row.tree()).and_then(Tree::parent).map(|parent| {
                    json!({ "tree": names.name(parent.tree()), "step": parent.step().as_str() })
                });
                let counts = row.counts();
                json!({
                    "id": names.name(row.tree()),
                    "title": row.title(),
                    "parent": parent,
                    "depth": row.above().len(),
                    "counts": counts.map(|counts| json!({ "done": counts.done(), "total": counts.total() })),
                    "loops": row.leads_back().is_some(),
                })
            });
            assert_eq!(
                Value::Array(rows.collect()),
                case["expect"],
                "{}",
                case["name"]
            );

            let coming = openable.rows().iter().filter(|row| row.is_on_its_way());
            let coming: Vec<&str> = coming.map(|row| names.name(row.tree())).collect();
            let trees = input["trees"].as_array().unwrap().iter();
            let unread = trees.filter(|tree| tree["read"] == "unread");
            let unread: Vec<&str> = unread.map(|tree| tree["id"].as_str().unwrap()).collect();
            assert_eq!(coming, unread, "{}", case["name"]);
        }
        assert_eq!(answered, 2);
    }

    #[test]
    fn a_roadmap_says_why_it_leads_back_and_those_under_it_are_found_or_folded() {
        let trees = json!([
            { "id": "Year", "meta": { "title": "Year" }, "updatedAt": 400,
              "nodes": [{ "id": "own", "label": "Small roadmap", "branch": "Small" }] },
            { "id": "Small", "parent": { "tree": "Year", "step": "own" },
              "nodes": [{ "id": "deep", "label": "Deep roadmap", "branch": "Deep" }] },
            { "id": "Deep", "parent": { "tree": "Small", "step": "deep" }, "nodes": [{ "id": "one" }] },
            { "id": "Far", "meta": { "title": "Far roadmap" }, "nodes": [{ "id": "one" }], "updatedAt": 300,
              "pointers": [{ "node": "one", "opens": "Near" }] },
            { "id": "Near", "meta": { "title": "Near roadmap" }, "nodes": [{ "id": "one" }], "updatedAt": 200,
              "pointers": [{ "node": "one", "opens": "Year" }] },
            { "id": "Free", "meta": { "title": "Free roadmap" }, "nodes": [], "updatedAt": 100 },
        ]);
        let (_, names, openable) = read(&trees, "Small");
        let named = |rows: Vec<&OpenableRoadmap>| -> Vec<String> {
            rows.iter().map(|row| names.name(row.tree()).to_owned()).collect()
        };

        let reasons = openable.rows().iter().map(|row| (names.name(row.tree()), row.leads_back()));
        assert_eq!(
            reasons.collect::<Vec<_>>(),
            [
                ("Year", Some(LeadsBack::Holds)),
                ("Small", Some(LeadsBack::This)),
                ("Deep", None),
                ("Far", Some(LeadsBack::Opens)),
                ("Near", Some(LeadsBack::Opens)),
                ("Free", None),
            ]
        );

        let id = |name: &str| names.id(name).unwrap();
        let folded = openable.unfolded(&BTreeSet::new());
        assert_eq!(named(folded), ["Year", "Far", "Near", "Free"]);
        let half = openable.unfolded(&BTreeSet::from([id("Small")]));
        assert_eq!(named(half), ["Year", "Far", "Near", "Free"]);
        let year = openable.unfolded(&BTreeSet::from([id("Year")]));
        assert_eq!(named(year), ["Year", "Small", "Far", "Near", "Free"]);

        assert_eq!(named(openable.found(" DEEP ")), ["Year", "Small", "Deep"]);
        assert_eq!(named(openable.found("nothing")), Vec::<String>::new());
        assert_eq!(
            ["Year", "Deep"].map(|name| openable.holds_others(id(name))),
            [true, false]
        );
    }
}
