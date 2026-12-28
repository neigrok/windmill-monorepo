use std::collections::{BTreeMap, BTreeSet};

use product_roadmap::account::Account;
use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::reads::effects::Effects;
use product_roadmap::reads::graph::FollowGraph;
use product_roadmap::records::Parent;
use product_roadmap::rules::roadmap_death::RoadmapDeath;

use crate::held::RoadmapDates;
use crate::list::RoadmapList;

// The steps elsewhere that open a roadmap which goes, or one under it. They stay, and have nothing to open.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Openers {
    steps: usize,
    roadmaps: Vec<Option<String>>,
    opens_under: bool,
}

impl Openers {
    // None until the phone has read every roadmap of the person's own: a count from fewer would say less than goes.
    pub fn new(
        account: &Account,
        own: &BTreeMap<TreeId, RoadmapDates>,
        ending: &[TreeId],
    ) -> Option<Openers> {
        if own.keys().any(|&tree| account.roadmap(tree).is_none()) {
            return None;
        }

        let death = RoadmapDeath::new(account.branches(), account.roadmaps());
        let mut steps: BTreeMap<TreeId, Vec<Parent>> = BTreeMap::new();
        for place in death.openers(&death.ended(ending), None) {
            steps.entry(place.tree()).or_default().push(place);
        }

        // One that is hidden is counted last, and not named.
        let list = RoadmapList::new(account, own).with_subtrees(account);
        let mut holders: Vec<TreeId> = steps.keys().copied().collect();
        let place = |tree: &TreeId| list.iter().position(|listed| listed == tree);
        holders.sort_by_key(|tree| place(tree).unwrap_or(list.len()));

        let opens_under = steps.values().flatten().any(|place| {
            let pointer =
                account.roadmap(place.tree()).and_then(|roadmap| roadmap.pointer(place.step()));
            pointer.is_some_and(|pointer| !ending.contains(&pointer.opens()))
        });
        Some(Openers {
            steps: steps.values().map(Vec::len).sum(),
            roadmaps: holders
                .into_iter()
                .map(|tree| {
                    let title = account.title(tree).filter(|_| account.standing(tree).stands());
                    title.map(str::to_owned)
                })
                .collect(),
            opens_under,
        })
    }

    pub fn steps(&self) -> usize {
        self.steps
    }

    // The titles of the roadmaps that hold them, as they are listed, and none of a hidden one.
    pub fn roadmaps(&self) -> &[Option<String>] {
        &self.roadmaps
    }

    // Whether one of them opens a roadmap under the one that goes, and not that one.
    pub fn opens_under(&self) -> bool {
        self.opens_under
    }
}

// What goes with a roadmap: what others open of it, and the words on its steps' pages that nobody saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoadmapLosses {
    openers: Option<Openers>,
    loses_words: bool,
}

impl RoadmapLosses {
    pub fn new(openers: Option<Openers>, loses_words: bool) -> RoadmapLosses {
        RoadmapLosses {
            openers,
            loses_words,
        }
    }

    // None while a roadmap that may hold one is still on its way.
    pub fn openers(&self) -> Option<&Openers> {
        self.openers.as_ref()
    }

    pub fn loses_words(&self) -> bool {
        self.loses_words
    }
}

// How much the person keeps beside some steps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Beside {
    pub notes: usize,
    pub subtasks: usize,
    pub links: usize,
}

// A roadmap that a step owns, and that goes with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnedRoadmap {
    tree: TreeId,
    title: Option<String>,
    steps: Option<usize>,
}

impl OwnedRoadmap {
    pub fn new(account: &Account, tree: TreeId) -> OwnedRoadmap {
        OwnedRoadmap {
            tree,
            title: account.title(tree).map(str::to_owned),
            steps: account.counts(tree).map(|counts| counts.total()),
        }
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    // Neither title nor steps of one that is still on its way.
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    pub fn steps(&self) -> Option<usize> {
        self.steps
    }
}

// What goes with the steps that are to be deleted, told before a person is asked for their word.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepLosses {
    steps: usize,
    keeps_start: bool,
    owned: Vec<OwnedRoadmap>,
    beside: Beside,
    openers: Option<Openers>,
    loses_words: bool,
}

impl StepLosses {
    // Steps that own no roadmap leave nobody's step without one to open.
    pub fn new(account: &Account, tree: TreeId, steps: &[StepId], beside: Beside) -> StepLosses {
        let roadmap = account.roadmap(tree);
        let chosen: BTreeSet<&StepId> = steps.iter().collect();
        let present =
            chosen.into_iter().filter(|step| roadmap.is_some_and(|roadmap| roadmap.has_step(step)));
        let present: Vec<&StepId> = present.collect();

        let owned = present.iter().filter_map(|step| account.owned_subtree(tree, step));
        let owned = owned.filter(|&owned| account.standing(owned).stands());
        let keeps_start = roadmap.is_some_and(|roadmap| {
            let graph = FollowGraph::new(roadmap, &[]);
            Effects::new(&graph, steps).takes_every_start()
        });

        StepLosses {
            steps: present.len(),
            keeps_start,
            owned: owned.map(|owned| OwnedRoadmap::new(account, owned)).collect(),
            beside,
            openers: Some(Openers::default()),
            loses_words: false,
        }
    }

    // Whether something typed on one of their pages, or in a roadmap that goes with them, was never saved.
    pub fn with_loses_words(self, loses_words: bool) -> StepLosses {
        StepLosses {
            loses_words,
            ..self
        }
    }

    pub fn with_openers(self, openers: Option<Openers>) -> StepLosses {
        StepLosses { openers, ..self }
    }

    // Those of the steps chosen that still stand.
    pub fn steps(&self) -> usize {
        self.steps
    }

    // Whether they are all that the roadmap starts with, so that their delete is refused.
    pub fn keeps_start(&self) -> bool {
        self.keeps_start
    }

    pub fn owned(&self) -> &[OwnedRoadmap] {
        &self.owned
    }

    pub fn beside(&self) -> Beside {
        self.beside
    }

    pub fn openers(&self) -> Option<&Openers> {
        self.openers.as_ref()
    }

    pub fn loses_words(&self) -> bool {
        self.loses_words
    }
}

#[cfg(test)]
mod tests {
    use product_roadmap::time::EpochMillis;
    use product_vectors::roadmap::records::{Names, RoadmapRecord};
    use serde_json::{Value, json};

    use super::*;

    // The roadmaps of a case, and those of them that are the person's own and stand.
    fn read(trees: &Value) -> (Account, Names, BTreeMap<TreeId, RoadmapDates>) {
        let records: Vec<RoadmapRecord> = serde_json::from_value(trees.clone()).unwrap();
        let names = Names::new(&records, None).unwrap();
        let account = RoadmapRecord::account(&records, &names).unwrap();

        let own = trees.as_array().unwrap().iter();
        let own = own.filter(|tree| tree["own"] != false && tree["present"] != false);
        let own = own.map(|tree| {
            let updated = tree["updatedAt"].as_u64().map(EpochMillis::new);
            let id = names.id(tree["id"].as_str().unwrap()).unwrap();
            (id, RoadmapDates::new(updated, None))
        });
        let own = own.collect();
        (account, names, own)
    }

    #[test]
    fn the_steps_that_open_what_goes_are_counted_as_the_shared_cases_say() {
        let cases = include_str!("../../../../api-contract/roadmap/domain/replica.json");
        let cases: Vec<Value> = serde_json::from_str(cases).unwrap();

        let mut answered = 0;
        for case in cases.iter().filter(|case| case["input"]["operation"] == "openers") {
            answered += 1;
            let (account, names, own) = read(&case["input"]["trees"]);
            let ending = names.id(case["input"]["tree"].as_str().unwrap()).unwrap();
            let openers = Openers::new(&account, &own, &[ending]).unwrap();

            let expected = case["expect"].as_array().unwrap();
            let steps = expected.iter().map(|held| held["steps"].as_array().unwrap().len());
            assert_eq!(openers.steps(), steps.sum::<usize>(), "{}", case["name"]);

            // They are named in the list's order, and the cases have them by their ids.
            let title = |held: &Value| {
                let tree = names.id(held["tree"].as_str().unwrap()).unwrap();
                let title = account.title(tree).filter(|_| account.standing(tree).stands());
                title.map(str::to_owned)
            };
            let mut expected: Vec<Option<String>> = expected.iter().map(title).collect();
            let mut named = openers.roadmaps().to_vec();
            expected.sort();
            named.sort();
            assert_eq!(named, expected, "{}", case["name"]);
        }
        assert_eq!(answered, 3);
    }

    // Whether a step may be pointed at one of them is asked on its own page.
    #[test]
    fn each_roadmap_is_followed_by_those_under_it_as_the_shared_cases_say() {
        let cases = include_str!("../../../../api-contract/roadmap/domain/replica.json");
        let cases: Vec<Value> = serde_json::from_str(cases).unwrap();

        let mut answered = 0;
        for case in cases.iter().filter(|case| case["input"]["operation"] == "openable") {
            answered += 1;
            let (account, names, own) = read(&case["input"]["trees"]);
            let listed = RoadmapList::new(&account, &own).with_subtrees(&account);

            let expected = case["expect"].as_array().unwrap().iter();
            let expected: Vec<&str> = expected.map(|row| row["id"].as_str().unwrap()).collect();
            let listed: Vec<&str> = listed.iter().map(|&tree| names.name(tree)).collect();
            assert_eq!(listed, expected, "{}", case["name"]);
        }
        assert_eq!(answered, 2);
    }

    #[test]
    fn a_step_takes_the_roadmap_it_owns_and_leaves_those_that_open_it() {
        let trees = |unread: Value| {
            json!([
                { "id": "Home", "meta": { "title": "Original roadmap" }, "nodes": [
                    { "id": "big", "label": "Small roadmap", "branch": "Below" }, { "id": "small" }, { "id": "last" },
                ], "pointers": [{ "node": "small", "present": true, "opens": "Below" }] },
                { "id": "Below", "parent": { "tree": "Home", "step": "big" },
                    "nodes": [{ "id": "one", "branch": "Deep" }, { "id": "two" }] },
                { "id": "Deep", "parent": { "tree": "Below", "step": "one" }, "nodes": [] },
                { "id": "Other", "meta": { "title": "Second roadmap" },
                    "nodes": [{ "id": "opener" }],
                    "pointers": [{ "node": "opener", "present": true, "opens": "Deep" }] },
                unread,
            ])
        };
        let losses = |trees: Value, step: &str| {
            let (account, names, own) = read(&trees);
            let steps = [StepId::new(step).unwrap()];
            let home = names.id("Home").unwrap();
            let losses = StepLosses::new(&account, home, &steps, Beside::default());
            let ending: Vec<TreeId> = losses.owned().iter().map(OwnedRoadmap::tree).collect();
            let openers = Openers::new(&account, &own, &ending);
            (losses.with_openers(openers), names.id("Below").unwrap())
        };

        let read = json!({ "id": "Last", "nodes": [] });
        let (big, below) = losses(trees(read.clone()), "big");
        let small_roadmap = OwnedRoadmap {
            tree: below,
            title: Some("Small roadmap".to_owned()),
            steps: Some(2),
        };
        assert_eq!(big.owned(), [small_roadmap]);
        let titles = ["Original roadmap", "Second roadmap"].map(|title| Some(title.to_owned()));
        let openers = Openers {
            steps: 2,
            roadmaps: titles.to_vec(),
            opens_under: true,
        };
        assert_eq!(big.openers(), Some(&openers));

        let (small, _) = losses(trees(read), "small");
        assert_eq!(
            (small.owned(), small.openers().map(Openers::steps)),
            (&[][..], Some(0))
        );

        // Of one on its way nobody knows what its steps open.
        let coming = json!({ "id": "Last", "read": "unread" });
        assert_eq!(losses(trees(coming), "big").0.openers(), None);
    }
}
