use std::collections::{BTreeMap, BTreeSet};

use domain::account::Account;
use domain::folders::{Folder, FolderName, Folders};
use domain::ids::{AccountId, FolderId, FracKey, KindId, StepId, TreeId};
use domain::reads::summaries::TreeDates;
use domain::records::{
    Branch, Edge, Hue, Kind, Mark, MarkStatus, Meta, Parent, Pointer, Step, Tree, Visibility,
};
use domain::roadmap::Roadmap;
use domain::time::{EpochMillis, RecordStamp, Stamp};
use serde_json::Value;

// Vector names ("A", "C0") map onto TreeIds in their own byte order, so every order among roadmaps stays the vectors'.
pub struct Names {
    ids: BTreeMap<String, TreeId>,
    names: BTreeMap<TreeId, String>,
}

impl Names {
    pub fn new(input: &Value) -> Names {
        let records = input["trees"]
            .as_array()
            .into_iter()
            .flatten()
            .chain(input.get("tree").filter(|tree| tree.is_object()));

        let mut named: BTreeSet<&str> = BTreeSet::new();
        for record in records {
            let nodes = record["nodes"].as_array().into_iter().flatten();
            let pointers = record["pointers"].as_array().into_iter().flatten();
            named.insert(record["id"].as_str().unwrap_or(""));
            named.extend(record["parent"]["tree"].as_str());
            named.extend(nodes.filter_map(|node| node["branch"].as_str()));
            named.extend(pointers.filter_map(|pointer| pointer["opens"].as_str()));
        }
        named.extend(input["tree"].as_str());

        let ids: BTreeMap<String, TreeId> = named
            .into_iter()
            .enumerate()
            .map(|(index, name)| {
                let id = TreeId::new(&format!("t_{index:016x}")).unwrap();
                (name.to_owned(), id)
            })
            .collect();
        let names = ids.iter().map(|(name, &id)| (id, name.clone())).collect();

        Names { ids, names }
    }

    pub fn id(&self, name: &str) -> TreeId {
        self.ids[name]
    }

    pub fn name(&self, id: TreeId) -> &str {
        &self.names[&id]
    }
}

pub fn account(input: &Value, names: &Names) -> Account {
    let mut trees = Vec::new();
    let mut roadmaps = Vec::new();
    for record in input["trees"].as_array().into_iter().flatten() {
        let id = names.id(record["id"].as_str().unwrap_or(""));
        let parent = record["parent"].as_object().map(|parent| {
            let tree = names.id(parent["tree"].as_str().unwrap());
            Parent::new(tree, step_id(&parent["step"]))
        });
        let present = record["present"].as_bool().unwrap_or(true);
        let folder = record["folder"].as_str().map(|folder| FolderId::new(folder).unwrap());
        trees.push(Tree::new(id, parent).with_present(present).with_folder(folder));

        if record["read"].as_str().unwrap_or("loaded") == "loaded" {
            roadmaps.push(roadmap(record, names));
        }
    }

    let folders = input["folders"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|record| {
            let id = FolderId::new(record["id"].as_str().unwrap()).unwrap();
            let name = FolderName::new(record["name"].as_str().unwrap_or(""));
            Folder::new(id, stamp(&record["born"]), name)
                .with_present(record["present"].as_bool().unwrap_or(true))
                .with_guide(record["guide"].as_str().unwrap_or("").to_owned())
        })
        .collect();

    Account::new(AccountId::new("John Doe"), trees, roadmaps)
        .unwrap()
        .with_folders(Folders::new(folders).unwrap())
}

// When each tree was last written, by which the list orders the trees; a tree the case gives no time stands last.
pub fn dates(input: &Value, names: &Names) -> BTreeMap<TreeId, TreeDates> {
    input["trees"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|record| {
            let updated_at = EpochMillis::new(record["updatedAt"].as_u64().unwrap_or(0));
            let tree = names.id(record["id"].as_str().unwrap_or(""));
            (tree, TreeDates::new(updated_at, updated_at))
        })
        .collect()
}

pub fn roadmap(record: &Value, names: &Names) -> Roadmap {
    let tree = names.id(record["id"].as_str().unwrap_or(""));

    let meta = match record.get("meta") {
        None => Some(Meta::new(String::new())),
        Some(Value::Null) => None,
        Some(meta) => {
            let title = meta["title"].as_str().unwrap_or("").to_owned();
            let guide = meta["guide"].as_str().unwrap_or("").to_owned();
            let guide_inherited = meta["guideInherited"].as_bool().unwrap_or(false);
            let visibility = match meta["visibility"].as_str() {
                Some("public") => Visibility::Public,
                Some(_) | None => Visibility::Private,
            };
            let reach = match meta["reach"].as_str() {
                Some("public") => Visibility::Public,
                Some(_) | None => Visibility::Private,
            };
            let decoded = Meta::new(title)
                .with_guide(guide)
                .with_guide_inherited(guide_inherited)
                .with_visibility(visibility)
                .with_reach(reach);
            Some(decoded)
        }
    };

    let steps = record["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|node| {
            let step = Step::new(step_id(&node["id"]), stamp(&node["born"]));
            let step = match node["ord"].as_str() {
                Some(ord) => step.with_ord(FracKey::new(ord)),
                None => step,
            };
            let step = step
                .with_present(node["present"].as_bool().unwrap_or(true))
                .with_label(node["label"].as_str().unwrap_or("").to_owned())
                .with_icon(node["icon"].as_str().unwrap_or("").to_owned())
                .with_color(hue(node["color"].as_str().unwrap_or("terracotta")))
                .with_description(node["description"].as_str().unwrap_or("").to_owned());

            match node["branch"].as_str() {
                Some(branch) => step.with_branch(Some(Branch::new(
                    names.id(branch),
                    stamp(&node["branchStamp"]),
                ))),
                None => step,
            }
        })
        .collect();

    let edges = record["edges"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|edge| {
            let present = edge["present"].as_bool().unwrap_or(true);
            Edge::new(step_id(&edge["from"]), step_id(&edge["to"])).with_present(present)
        })
        .collect();

    let kinds = record["kinds"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|kind| {
            let id = KindId::new(kind["id"].as_str().unwrap()).unwrap();
            let kind_record = Kind::new(id, stamp(&kind["born"]));
            let kind_record = match kind["ord"].as_str() {
                Some(ord) => kind_record.with_ord(FracKey::new(ord)),
                None => kind_record,
            };
            kind_record
                .with_present(kind["present"].as_bool().unwrap_or(true))
                .with_hue(hue(kind["hue"].as_str().unwrap_or("")))
                .with_label(kind["label"].as_str().unwrap_or("").to_owned())
        })
        .collect();

    let marks = record["marks"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|mark| {
            let status = match mark["status"].as_str() {
                Some("complete") => MarkStatus::Complete,
                Some(_) | None => MarkStatus::Unmarked,
            };
            let decoded = Mark::new(step_id(&mark["node"]), status, stamp(&mark["stamp"]));

            let decoded = match mark["recordedAt"].as_u64() {
                Some(at) => decoded.with_recorded_at(EpochMillis::new(at)),
                None => decoded,
            };
            match mark["deviceAt"].as_u64() {
                Some(at) => decoded.with_device_at(EpochMillis::new(at)),
                None => decoded,
            }
        })
        .collect();

    let pointers = record["pointers"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|pointer| {
            let opens = names.id(pointer["opens"].as_str().unwrap());
            let present = pointer["present"].as_bool().unwrap_or(true);
            Pointer::new(step_id(&pointer["node"]), opens, stamp(&pointer["setAt"]))
                .with_present(present)
        })
        .collect();

    Roadmap::new(tree, meta, steps, edges, kinds, marks, pointers).unwrap()
}

fn step_id(value: &Value) -> StepId {
    StepId::new(value.as_str().unwrap()).unwrap()
}

fn hue(name: &str) -> Hue {
    Hue::palette().into_iter().find(|hue| hue.name() == name).unwrap()
}

fn stamp(value: &Value) -> RecordStamp {
    let Some(text) = value.as_str() else {
        return RecordStamp::Unstamped;
    };

    let mut parts = text.splitn(3, ':');
    let ms = parts.next().unwrap().parse().unwrap();
    let counter = parts.next().unwrap().parse().unwrap();
    let actor = parts.next().unwrap();

    RecordStamp::Minted(Stamp::new(ms, counter, actor))
}
