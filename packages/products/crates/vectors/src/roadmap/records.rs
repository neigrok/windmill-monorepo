use std::collections::{BTreeMap, BTreeSet};
use std::slice;

use product_roadmap::account::Account;
use product_roadmap::folders::{Folder, FolderName, Folders};
use product_roadmap::ids::{AccountId, FolderId, FracKey, KindId, StepId, TreeId};
use product_roadmap::reads::summaries::TreeDates;
use product_roadmap::records::{
    Branch, Edge, Hue, Kind, Mark, MarkStatus, Meta, Parent, Pointer, Step, Tree, Visibility,
};
use product_roadmap::roadmap::Roadmap;
use product_roadmap::time::{EpochMillis, RecordStamp, Stamp};
use serde::Deserialize;

use crate::errors::CaseError;

// Vector names ("A", "C0") map onto TreeIds in their own byte order, so every order among roadmaps stays the vectors'.
pub struct Names {
    ids: BTreeMap<String, TreeId>,
    names: BTreeMap<TreeId, String>,
}

impl Names {
    pub fn new(records: &[RoadmapRecord], asked: Option<&str>) -> Result<Names, CaseError> {
        let mut named: BTreeSet<&str> = BTreeSet::new();
        for record in records {
            named.insert(&record.id);
            named.extend(record.parent.as_ref().map(|parent| parent.tree.as_str()));
            named.extend(record.nodes.iter().filter_map(|node| node.branch.as_deref()));
            named.extend(record.pointers.iter().map(|pointer| pointer.opens.as_str()));
        }
        named.extend(asked);

        let mut ids = BTreeMap::new();
        let mut names = BTreeMap::new();
        for (index, name) in named.into_iter().enumerate() {
            let id = TreeId::new(&format!("t_{index:016x}"))?;
            ids.insert(name.to_owned(), id);
            names.insert(id, name.to_owned());
        }
        Ok(Names { ids, names })
    }

    pub fn id(&self, name: &str) -> Result<TreeId, CaseError> {
        self.ids.get(name).copied().ok_or_else(|| CaseError::Unknown {
            what: "roadmap",
            name: name.to_owned(),
        })
    }

    pub fn name(&self, id: TreeId) -> &str {
        self.names.get(&id).map_or("", String::as_str)
    }
}

// One roadmap of a case, and every member it leaves out as the corpus reads it.
#[derive(Deserialize)]
pub struct RoadmapRecord {
    #[serde(default)]
    id: String,
    parent: Option<ParentRecord>,
    present: Option<bool>,
    read: Option<String>,
    folder: Option<String>,
    #[serde(rename = "updatedAt")]
    updated_at: Option<u64>,
    // A roadmap whose meta is null has none, and one that leaves it out has an empty one.
    #[serde(default = "MetaRecord::empty")]
    meta: Option<MetaRecord>,
    #[serde(default)]
    nodes: Vec<NodeRecord>,
    #[serde(default)]
    edges: Vec<EdgeRecord>,
    #[serde(default)]
    kinds: Vec<KindRecord>,
    #[serde(default)]
    marks: Vec<MarkRecord>,
    #[serde(default)]
    pointers: Vec<PointerRecord>,
}

impl RoadmapRecord {
    pub fn account(records: &[RoadmapRecord], names: &Names) -> Result<Account, CaseError> {
        let mut trees = Vec::new();
        let mut roadmaps = Vec::new();
        for record in records {
            let parent = match &record.parent {
                Some(parent) => Some(Parent::new(
                    names.id(&parent.tree)?,
                    StepId::new(&parent.step)?,
                )),
                None => None,
            };
            let tree = Tree::new(names.id(&record.id)?, parent);
            let folder = record.folder.as_deref().map(FolderId::new).transpose()?;
            trees.push(tree.with_present(record.present.unwrap_or(true)).with_folder(folder));

            if record.read.as_deref().unwrap_or("loaded") == "loaded" {
                roadmaps.push(record.roadmap(names)?);
            }
        }

        Ok(Account::new(AccountId::new("John Doe"), trees, roadmaps)?)
    }

    // When each roadmap was last written, by which the list orders them; one that the case gives no time stands last.
    pub fn dates(
        records: &[RoadmapRecord],
        names: &Names,
    ) -> Result<BTreeMap<TreeId, TreeDates>, CaseError> {
        let dates = records.iter().map(|record| {
            let updated_at = EpochMillis::new(record.updated_at.unwrap_or(0));
            Ok((
                names.id(&record.id)?,
                TreeDates::new(updated_at, updated_at),
            ))
        });
        dates.collect()
    }

    // The names of a case that holds this roadmap alone.
    pub fn names(&self) -> Result<Names, CaseError> {
        Names::new(slice::from_ref(self), None)
    }

    pub fn roadmap(&self, names: &Names) -> Result<Roadmap, CaseError> {
        let steps: Result<Vec<Step>, CaseError> =
            self.nodes.iter().map(|node| node.step(names)).collect();
        let edges: Result<Vec<Edge>, CaseError> = self.edges.iter().map(EdgeRecord::edge).collect();
        let kinds: Result<Vec<Kind>, CaseError> = self.kinds.iter().map(KindRecord::kind).collect();
        let marks: Result<Vec<Mark>, CaseError> = self.marks.iter().map(MarkRecord::mark).collect();
        let pointers: Result<Vec<Pointer>, CaseError> =
            self.pointers.iter().map(|pointer| pointer.pointer(names)).collect();

        Ok(Roadmap::new(
            names.id(&self.id)?,
            self.meta.as_ref().map(MetaRecord::meta),
            steps?,
            edges?,
            kinds?,
            marks?,
            pointers?,
        )?)
    }
}

// One folder of a person's, as a case writes it.
#[derive(Deserialize)]
pub struct FolderRecord {
    id: String,
    born: Option<StampText>,
    present: Option<bool>,
    #[serde(default)]
    name: String,
    #[serde(default)]
    guide: String,
}

impl FolderRecord {
    pub fn folders(records: &[FolderRecord]) -> Result<Folders, CaseError> {
        let folders: Result<Vec<Folder>, CaseError> =
            records.iter().map(FolderRecord::folder).collect();
        Ok(Folders::new(folders?)?)
    }

    fn folder(&self) -> Result<Folder, CaseError> {
        let born = StampText::stamp(self.born.as_ref())?;
        let folder = Folder::new(FolderId::new(&self.id)?, born, FolderName::new(&self.name));
        Ok(folder.with_present(self.present.unwrap_or(true)).with_guide(self.guide.clone()))
    }
}

#[derive(Deserialize)]
struct ParentRecord {
    tree: String,
    step: String,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct MetaRecord {
    title: String,
    guide: String,
    guide_inherited: bool,
    visibility: Option<String>,
    reach: Option<String>,
}

impl MetaRecord {
    fn empty() -> Option<MetaRecord> {
        Some(MetaRecord::default())
    }

    fn meta(&self) -> Meta {
        let seen = |name: &Option<String>| match name.as_deref() {
            Some("public") => Visibility::Public,
            Some(_) | None => Visibility::Private,
        };

        Meta::new(self.title.clone())
            .with_guide(self.guide.clone())
            .with_guide_inherited(self.guide_inherited)
            .with_visibility(seen(&self.visibility))
            .with_reach(seen(&self.reach))
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NodeRecord {
    id: String,
    born: Option<StampText>,
    ord: Option<String>,
    present: Option<bool>,
    #[serde(default)]
    label: String,
    #[serde(default)]
    icon: String,
    #[serde(default = "HueName::terracotta")]
    color: HueName,
    #[serde(default)]
    description: String,
    branch: Option<String>,
    branch_stamp: Option<StampText>,
    #[serde(rename = "rc")]
    recorded_at: Option<u64>,
}

impl NodeRecord {
    fn step(&self, names: &Names) -> Result<Step, CaseError> {
        let mut step = Step::new(
            StepId::new(&self.id)?,
            StampText::stamp(self.born.as_ref())?,
        )
        .with_present(self.present.unwrap_or(true))
        .with_label(self.label.clone())
        .with_icon(self.icon.clone())
        .with_color(self.color.hue()?)
        .with_description(self.description.clone());

        if let Some(ord) = &self.ord {
            step = step.with_ord(FracKey::new(ord));
        }
        if let Some(branch) = &self.branch {
            let stamp = StampText::stamp(self.branch_stamp.as_ref())?;
            step = step.with_branch(Some(Branch::new(names.id(branch)?, stamp)));
        }
        if let Some(at) = self.recorded_at {
            step = step.with_recorded_at(EpochMillis::new(at));
        }
        Ok(step)
    }
}

#[derive(Deserialize)]
struct EdgeRecord {
    from: String,
    to: String,
    present: Option<bool>,
}

impl EdgeRecord {
    fn edge(&self) -> Result<Edge, CaseError> {
        let edge = Edge::new(StepId::new(&self.from)?, StepId::new(&self.to)?);
        Ok(edge.with_present(self.present.unwrap_or(true)))
    }
}

#[derive(Deserialize)]
struct KindRecord {
    id: String,
    born: Option<StampText>,
    ord: Option<String>,
    present: Option<bool>,
    hue: HueName,
    #[serde(default)]
    label: String,
}

impl KindRecord {
    fn kind(&self) -> Result<Kind, CaseError> {
        let mut kind = Kind::new(
            KindId::new(&self.id)?,
            StampText::stamp(self.born.as_ref())?,
        )
        .with_present(self.present.unwrap_or(true))
        .with_hue(self.hue.hue()?)
        .with_label(self.label.clone());

        if let Some(ord) = &self.ord {
            kind = kind.with_ord(FracKey::new(ord));
        }
        Ok(kind)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MarkRecord {
    node: String,
    status: Option<String>,
    stamp: Option<StampText>,
    recorded_at: Option<u64>,
    device_at: Option<u64>,
}

impl MarkRecord {
    fn mark(&self) -> Result<Mark, CaseError> {
        let status = match self.status.as_deref() {
            Some("complete") => MarkStatus::Complete,
            Some(_) | None => MarkStatus::Unmarked,
        };

        let mut mark = Mark::new(
            StepId::new(&self.node)?,
            status,
            StampText::stamp(self.stamp.as_ref())?,
        );
        if let Some(at) = self.recorded_at {
            mark = mark.with_recorded_at(EpochMillis::new(at));
        }
        if let Some(at) = self.device_at {
            mark = mark.with_device_at(EpochMillis::new(at));
        }
        Ok(mark)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PointerRecord {
    node: String,
    opens: String,
    set_at: Option<StampText>,
    present: Option<bool>,
}

impl PointerRecord {
    fn pointer(&self, names: &Names) -> Result<Pointer, CaseError> {
        let set_at = StampText::stamp(self.set_at.as_ref())?;
        let pointer = Pointer::new(StepId::new(&self.node)?, names.id(&self.opens)?, set_at);
        Ok(pointer.with_present(self.present.unwrap_or(true)))
    }
}

#[derive(Deserialize)]
pub struct HueName(String);

impl HueName {
    // The colour of a step whose case names none.
    fn terracotta() -> HueName {
        HueName("terracotta".to_owned())
    }

    pub fn hue(&self) -> Result<Hue, CaseError> {
        Hue::palette().into_iter().find(|hue| hue.name() == self.0).ok_or_else(|| {
            CaseError::Unknown {
                what: "hue",
                name: self.0.clone(),
            }
        })
    }
}

// A stamp as the corpus writes it, "ms:counter:actor".
#[derive(Deserialize)]
struct StampText(String);

impl StampText {
    fn stamp(written: Option<&StampText>) -> Result<RecordStamp, CaseError> {
        let Some(StampText(text)) = written else {
            return Ok(RecordStamp::Unstamped);
        };

        let mut parts = text.splitn(3, ':');
        let ms = parts.next().and_then(|ms| ms.parse().ok());
        let counter = parts.next().and_then(|counter| counter.parse().ok());
        let (Some(ms), Some(counter), Some(actor)) = (ms, counter, parts.next()) else {
            return Err(CaseError::Unknown {
                what: "stamp",
                name: text.clone(),
            });
        };

        Ok(RecordStamp::Minted(Stamp::new(ms, counter, actor)))
    }
}
