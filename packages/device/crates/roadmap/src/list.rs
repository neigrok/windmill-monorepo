use std::cmp::Reverse;
use std::collections::BTreeMap;

use device_kit::syncing::awaits::Awaits;
use product_roadmap::account::{Account, Counts, Standing};
use product_roadmap::folders::{Folder, FolderName};
use product_roadmap::ids::{FolderId, TreeId};
use product_roadmap::reads::legend::Legend;
use product_roadmap::records::{Hue, Life, Step};
use product_roadmap::roadmap::Roadmap;
use product_roadmap::time::EpochMillis;

use crate::held::RoadmapDates;
use crate::set_aside::changes::SetAside;

// A roadmap that stands, as a list shows it. One still on its way has no title, no counts and no hue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listing {
    tree: TreeId,
    title: Option<String>,
    counts: Option<Counts>,
    updated_at: Option<EpochMillis>,
    hue: Option<Hue>,
    folder: Option<FolderId>,
    is_on_its_way: bool,
}

impl Listing {
    pub fn new(account: &Account, tree: TreeId, dates: RoadmapDates) -> Option<Listing> {
        if !account.standing(tree).stands() {
            return None;
        }

        Some(Listing {
            tree,
            title: account.title(tree).map(str::to_owned),
            counts: account.counts(tree),
            updated_at: dates.updated_at(),
            hue: account.roadmap(tree).and_then(Listing::worn_hue),
            folder: account.folder(tree).map(Folder::id),
            is_on_its_way: account.roadmap(tree).is_none(),
        })
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    pub fn counts(&self) -> Option<Counts> {
        self.counts
    }

    pub fn updated_at(&self) -> Option<EpochMillis> {
        self.updated_at
    }

    pub fn hue(&self) -> Option<Hue> {
        self.hue
    }

    // The folder it is read in, which of twins is the eldest.
    pub fn folder(&self) -> Option<FolderId> {
        self.folder
    }

    // It was made on another phone, and what is in it is not here yet.
    pub fn is_on_its_way(&self) -> bool {
        self.is_on_its_way
    }

    // The hue most of its steps wear, and of hues that tie the one of the step with the smallest id, as the server's list has it.
    fn worn_hue(roadmap: &Roadmap) -> Option<Hue> {
        let legend = Legend::new(roadmap);
        let most = Hue::palette().into_iter().map(|hue| legend.steps(hue)).max()?;

        let present = roadmap.steps().iter().filter(|step| step.present());
        let wearing_most = present.filter(|step| legend.steps(step.color()) == most);
        wearing_most.min_by_key(|step| step.id()).map(Step::color)
    }
}

// A folder of the person's as a list shows it, with those of the listed roadmaps that are in it. Twins are one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListedFolder {
    id: FolderId,
    name: FolderName,
    guide: String,
    roadmaps: Vec<TreeId>,
}

impl ListedFolder {
    pub fn new(folder: &Folder, listings: &[Listing]) -> ListedFolder {
        let filed = listings.iter().filter(|listing| listing.folder() == Some(folder.id()));

        ListedFolder {
            id: folder.id(),
            name: folder.name().clone(),
            guide: folder.guide().to_owned(),
            roadmaps: filed.map(Listing::tree).collect(),
        }
    }

    pub fn id(&self) -> FolderId {
        self.id
    }

    pub fn name(&self) -> &str {
        self.name.text()
    }

    pub fn guide(&self) -> &str {
        &self.guide
    }

    pub fn roadmaps(&self) -> &[TreeId] {
        &self.roadmaps
    }
}

// The person's own top-level roadmaps, the last changed first, and their folders by name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoadmapList {
    listings: Vec<Listing>,
    // The listed one that each of the person's own stands in, itself where it is listed.
    roots: BTreeMap<TreeId, TreeId>,
    folders: Vec<ListedFolder>,
    has_twins: bool,
    // What the rest of the list waits for. None where all of it is here.
    awaits: Option<Awaits>,
    set_aside: SetAside,
}

impl RoadmapList {
    // Each roadmap in the person's own list comes with its dates.
    pub fn new(account: &Account, own: &BTreeMap<TreeId, RoadmapDates>) -> RoadmapList {
        let roots: BTreeMap<TreeId, TreeId> = own
            .keys()
            .filter_map(|&tree| match account.standing(tree) {
                Standing::Stands { root, .. } => Some((tree, root)),
                Standing::Hidden | Standing::Unknown => None,
            })
            .collect();

        let mut listed: Vec<(TreeId, RoadmapDates)> = own
            .iter()
            .map(|(&tree, &dates)| (tree, dates))
            .filter(|(tree, _)| roots.get(tree) == Some(tree))
            .collect();
        // One without any time comes last.
        listed.sort_by_key(|&(tree, dates)| (Reverse(dates.latest()), tree));

        let listings =
            listed.into_iter().filter_map(|(tree, dates)| Listing::new(account, tree, dates));
        let listings: Vec<Listing> = listings.collect();
        let folders = account.folders().listed().into_iter();
        RoadmapList {
            folders: folders.map(|folder| ListedFolder::new(folder, &listings)).collect(),
            has_twins: !account.folders().twins_ending().is_empty(),
            listings,
            roots,
            awaits: None,
            set_aside: SetAside::default(),
        }
    }

    pub fn with_set_aside(self, set_aside: SetAside) -> RoadmapList {
        RoadmapList { set_aside, ..self }
    }

    // What the person wrote that none of their roadmaps holds.
    pub fn set_aside(&self) -> &SetAside {
        &self.set_aside
    }

    pub fn with_awaits(self, awaits: Option<Awaits>) -> RoadmapList {
        RoadmapList { awaits, ..self }
    }

    pub fn awaits(&self) -> Option<Awaits> {
        self.awaits
    }

    pub fn listings(&self) -> &[Listing] {
        &self.listings
    }

    // None of a roadmap that is not the person's own.
    pub fn root(&self, tree: TreeId) -> Option<TreeId> {
        self.roots.get(&tree).copied()
    }

    pub fn folders(&self) -> &[ListedFolder] {
        &self.folders
    }

    // Whether folders that two phones made under one name are to become one. A roadmap still to come may be in either.
    pub fn has_twins_to_settle(&self) -> bool {
        self.has_twins && self.awaits.is_none()
    }

    // The folder that one seen earlier is read as now. Of one that was settled into its twin only the name is left to tell.
    pub fn standing_folder(&self, seen: FolderId, seen_name: &str) -> Option<&ListedFolder> {
        let seen_name = FolderName::new(seen_name);
        let mut namesakes = self.folders.iter().filter(|folder| folder.name.collides(&seen_name));

        self.folders.iter().find(|folder| folder.id == seen).or_else(|| namesakes.next())
    }

    // The one to show before a person chooses: the last that was open, or else the last changed.
    pub fn first(&self, last_open: Option<TreeId>) -> Option<TreeId> {
        let mut listed = self.listings.iter().map(Listing::tree);
        let last_open = last_open.filter(|&last_open| listed.any(|tree| tree == last_open));

        last_open.or_else(|| self.listings.first().map(Listing::tree))
    }

    // Those whose title holds the words: all of them where there are none.
    pub fn search(&self, words: &str) -> Vec<&Listing> {
        let needle = words.trim().to_lowercase();
        let holds = |listing: &&Listing| {
            let title = listing.title().unwrap_or_default();
            needle.is_empty() || title.to_lowercase().contains(&needle)
        };

        self.listings.iter().filter(holds).collect()
    }

    // Each followed by the roadmaps under it, depth first, as the steps that own them stand.
    pub fn with_subtrees(&self, account: &Account) -> Vec<TreeId> {
        let mut waiting: Vec<TreeId> = self.listings.iter().rev().map(Listing::tree).collect();
        let mut listed = Vec::new();
        while let Some(tree) = waiting.pop() {
            listed.push(tree);

            let steps = account.roadmap(tree).map(Roadmap::steps).unwrap_or_default();
            let owned = steps.iter().filter_map(|step| account.owned_subtree(tree, step.id()));
            let owned = owned.filter(|&owned| account.standing(owned).stands());
            waiting.extend(owned.collect::<Vec<TreeId>>().into_iter().rev());
        }

        listed
    }
}

#[cfg(test)]
mod tests {
    use product_roadmap::folders::Folders;
    use product_roadmap::ids::AccountId;
    use product_roadmap::records::Tree;
    use product_roadmap::time::{RecordStamp, Stamp};
    use product_vectors::roadmap::records::{Names, RoadmapRecord};
    use serde_json::{Value, json};

    use super::*;

    fn answer(listing: &Listing, names: &Names) -> Value {
        let counts = listing.counts();

        json!({
            "id": names.name(listing.tree()),
            "title": listing.title(),
            "counts": counts.map(|counts| json!({ "done": counts.done(), "total": counts.total() })),
            "updatedAt": listing.updated_at().map(EpochMillis::millis),
            "hue": listing.hue().map(Hue::name),
        })
    }

    #[test]
    fn roadmaps_are_listed_as_the_shared_cases_say() {
        let cases = include_str!("../../../../api-contract/roadmap/domain/replica.json");
        let cases: Vec<Value> = serde_json::from_str(cases).unwrap();
        let time = |tree: &Value, member: &str| tree[member].as_u64().map(EpochMillis::new);
        let dates =
            |tree: &Value| RoadmapDates::new(time(tree, "updatedAt"), time(tree, "stampedAt"));

        let mut answered = 0;
        for case in &cases {
            let input = &case["input"];
            let operation = input["operation"].as_str().unwrap();
            if !["list", "listing"].contains(&operation) {
                continue;
            }
            answered += 1;

            let records: Vec<RoadmapRecord> =
                serde_json::from_value(input["trees"].clone()).unwrap();
            let names = Names::new(&records, None).unwrap();
            let account = RoadmapRecord::account(&records, &names).unwrap();
            let trees = input["trees"].as_array().unwrap();
            let id = |tree: &Value| names.id(tree["id"].as_str().unwrap()).unwrap();

            let listed = if operation == "list" {
                let own = trees.iter().filter(|tree| tree["own"] == true);
                let own = own.map(|tree| (id(tree), dates(tree))).collect();
                let list = RoadmapList::new(&account, &own);
                list.listings().iter().map(|listing| answer(listing, &names)).collect()
            } else {
                let tree = trees.iter().find(|tree| tree["id"] == input["tree"]).unwrap();
                let listing = Listing::new(&account, id(tree), dates(tree));
                listing.map_or(Value::Null, |listing| answer(&listing, &names))
            };
            assert_eq!(listed, case["expect"], "{}", case["name"]);
        }
        assert_eq!(answered, 10);
    }

    #[test]
    fn the_last_roadmap_open_is_shown_first_while_it_is_listed() {
        let records: Vec<RoadmapRecord> = serde_json::from_value(
            json!([{ "id": "New", "nodes": [] }, { "id": "Old", "nodes": [] }]),
        )
        .unwrap();
        let names = Names::new(&records, Some("Gone")).unwrap();
        let account = RoadmapRecord::account(&records, &names).unwrap();
        let id = |name: &str| names.id(name).unwrap();
        let dates = |at: u64| RoadmapDates::new(Some(EpochMillis::new(at)), None);

        let own = BTreeMap::from([(id("Old"), dates(1000)), (id("New"), dates(2000))]);
        let list = RoadmapList::new(&account, &own);
        let first =
            [Some(id("Old")), Some(id("Gone")), None].map(|last_open| list.first(last_open));
        assert_eq!(first, [Some(id("Old")), Some(id("New")), Some(id("New"))]);

        let nothing = RoadmapList::new(&account, &BTreeMap::new());
        assert_eq!(nothing.first(Some(id("Old"))), None);
    }

    #[test]
    fn a_roadmap_of_the_persons_own_is_found_by_the_listed_one_that_it_stands_in() {
        let records: Vec<RoadmapRecord> = serde_json::from_value(json!([
            { "id": "Home", "nodes": [{ "id": "garden" }] },
            { "id": "Garden", "parent": { "tree": "Home", "step": "garden" }, "nodes": [{ "id": "pond" }] },
            { "id": "Pond", "parent": { "tree": "Garden", "step": "pond" }, "nodes": [] },
            { "id": "Deleted", "present": false, "nodes": [] },
            { "id": "Somebody else's", "nodes": [] },
        ]))
        .unwrap();
        let names = Names::new(&records, None).unwrap();
        let account = RoadmapRecord::account(&records, &names).unwrap();
        let id = |name: &str| names.id(name).unwrap();

        let own = ["Home", "Garden", "Pond", "Deleted"].map(|name| (id(name), Default::default()));
        let list = RoadmapList::new(&account, &BTreeMap::from(own));
        let asked = ["Home", "Garden", "Pond", "Deleted", "Somebody else's"];
        let found = asked.map(|name| list.root(id(name)).map(|root| names.name(root)));

        assert_eq!(
            found,
            [Some("Home"), Some("Home"), Some("Home"), None, None]
        );
    }

    #[test]
    fn a_folder_counts_all_that_is_listed_in_it_and_in_its_twins() {
        let records = json!([{ "id": "Big", "nodes": [] }, { "id": "Loose", "nodes": [] }]);
        let records: Vec<RoadmapRecord> = serde_json::from_value(records).unwrap();
        let names = Names::new(&records, Some("On its way")).unwrap();
        let here = RoadmapRecord::account(&records, &names).unwrap();
        let id = |name: &str| names.id(name).unwrap();

        let folder = |digits: u64, name: &str| {
            let born = RecordStamp::Minted(Stamp::new(digits, 0, "r_aaaaaaaaaaaa"));
            Folder::new(FolderId::derived(digits), born, FolderName::new(name))
        };
        let folders = vec![folder(1, "Work"), folder(2, " work"), folder(3, "Old")];
        let filed = |name: &str, folder: Option<u64>| {
            Tree::new(id(name), None).with_folder(folder.map(FolderId::derived))
        };
        let trees = vec![
            filed("Big", Some(1)),
            filed("On its way", Some(2)),
            filed("Loose", None),
        ];
        let roadmaps = ["Big", "Loose"].map(|name| here.roadmap(id(name)).unwrap().clone());
        let account = Account::new(AccountId::new("John Doe"), trees, roadmaps.into()).unwrap();
        let account = account.with_folders(Folders::new(folders).unwrap());

        let own = ["Big", "On its way", "Loose"].map(|name| (id(name), RoadmapDates::default()));
        let list = RoadmapList::new(&account, &BTreeMap::from(own));
        let folders = list.folders().iter();
        let counted: Vec<(&str, usize)> =
            folders.map(|folder| (folder.name(), folder.roadmaps().len())).collect();
        assert_eq!(counted, [("Old", 0), ("Work", 2)]);

        let listings = list.listings().iter();
        let filed: BTreeMap<&str, Option<FolderId>> =
            listings.map(|listing| (names.name(listing.tree()), listing.folder())).collect();
        let work = Some(FolderId::derived(1));
        let expected = [("Big", work), ("Loose", None), ("On its way", work)];
        assert_eq!(filed, BTreeMap::from(expected));
    }

    #[test]
    fn a_folder_seen_earlier_is_the_same_one_or_else_the_one_that_has_its_name() {
        let folder = |digits: u64, name: &str| {
            let born = RecordStamp::Minted(Stamp::new(digits, 0, "r_aaaaaaaaaaaa"));
            Folder::new(FolderId::derived(digits), born, FolderName::new(name))
        };
        let folders = vec![
            folder(1, "Work"),
            folder(2, " work"),
            folder(3, "Old, renamed"),
        ];
        let account = Account::new(AccountId::new("John Doe"), vec![], vec![]).unwrap();
        let account = account.with_folders(Folders::new(folders).unwrap());
        let list = RoadmapList::new(&account, &BTreeMap::new());

        let standing = |seen: u64, seen_name: &str| {
            let folder = list.standing_folder(FolderId::derived(seen), seen_name);
            folder.map(ListedFolder::name)
        };
        assert_eq!(standing(1, "Work"), Some("Work"));
        assert_eq!(standing(3, "Work"), Some("Old, renamed"));
        assert_eq!(standing(2, " work"), Some("Work"));
        assert_eq!(standing(4, "WORK "), Some("Work"));
        assert_eq!(standing(4, "Old"), None);
    }

    #[test]
    fn folders_of_one_name_wait_to_become_one_until_the_whole_list_is_here() {
        let folder = |digits: u64, name: &str| {
            let born = RecordStamp::Minted(Stamp::new(digits, 0, "r_aaaaaaaaaaaa"));
            Folder::new(FolderId::derived(digits), born, FolderName::new(name))
        };
        let list = |folders: Vec<Folder>, awaits: Option<Awaits>| {
            let account = Account::new(AccountId::new("John Doe"), vec![], vec![]).unwrap();
            let account = account.with_folders(Folders::new(folders).unwrap());
            RoadmapList::new(&account, &BTreeMap::new()).with_awaits(awaits)
        };
        let twins = || vec![folder(1, "Work"), folder(2, " work")];

        assert!(list(twins(), None).has_twins_to_settle());
        assert!(!list(twins(), Some(Awaits::Answers)).has_twins_to_settle());
        assert!(!list(vec![folder(1, "Work"), folder(3, "Old")], None).has_twins_to_settle());
    }

    #[test]
    fn hues_that_tie_go_to_the_step_with_the_smallest_id_of_those_that_wear_them() {
        let nodes = json!([
            { "id": "b", "color": "plum" },
            { "id": "c", "color": "olive" },
            { "id": "d", "color": "plum" },
            { "id": "e", "color": "olive" },
            { "id": "a", "color": "gold" },
        ]);
        let records = json!([{ "id": "Home", "nodes": nodes }]);
        let records: Vec<RoadmapRecord> = serde_json::from_value(records).unwrap();
        let names = Names::new(&records, None).unwrap();
        let account = RoadmapRecord::account(&records, &names).unwrap();

        let home = names.id("Home").unwrap();
        let listing = Listing::new(&account, home, RoadmapDates::default()).unwrap();
        assert_eq!(listing.hue(), Some(Hue::Plum));
    }
}
