use device_kit::draft::RecordWrite;
use product_roadmap::folders::{Folder, FolderName};
use product_roadmap::ids::{FolderId, FracKey, KindId, StepId, TreeId};
use product_roadmap::records::{
    Branch, Edge, EdgeKey, Hue, Kind, Link, Mark, MarkStatus, Meta, Parent, Pointer, Step, Tree,
    Visibility,
};
use product_roadmap::time::{EpochMillis, RecordStamp, Stamp};
use sync_core::id::{RecordId, ScopeRef};
use sync_core::json::{Json, ObjectBuilder};
use sync_core::record::{Record, Register};
use sync_core::stamp;
use sync_replica::errors::FrameFault;
use sync_replica::model::references::RecordName;

use crate::errors::Unreadable;
use crate::step::workspace::{ItemId, OwnLink, Subtask};

// Where roadmap's records lie: a person's own list, a roadmap's steps, and what its owner set over them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoadmapScope {
    Account,
    Tree(TreeId),
    Overlay(TreeId),
}

impl RoadmapScope {
    pub fn name(self) -> String {
        match self {
            RoadmapScope::Account => "self/roadmap".to_owned(),
            RoadmapScope::Tree(tree) => format!("tree/{}", tree.text()),
            RoadmapScope::Overlay(tree) => format!("self/overlay/{}", tree.text()),
        }
    }

    // The roadmap whose records lie there. None of the person's own list.
    pub fn named_tree(scope: &ScopeRef) -> Option<TreeId> {
        let name = scope.to_string();
        let tree = name.strip_prefix("tree/").or_else(|| name.strip_prefix("self/overlay/"))?;

        TreeId::new(tree).ok()
    }

    pub fn reference(self) -> Result<ScopeRef, FrameFault> {
        ScopeRef::new(&self.name()).map_err(|_| FrameFault::shape("scope", "one of roadmap's"))
    }
}

// The server's times for a record it has received: when it first did, and when it last did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Receipt {
    first: EpochMillis,
    last: EpochMillis,
}

impl Receipt {
    pub fn new(first: EpochMillis, last: EpochMillis) -> Receipt {
        Receipt { first, last }
    }

    pub fn last(self) -> EpochMillis {
        self.last
    }
}

// A record as the phone draws it, read into roadmap's own values.
#[derive(Clone, Copy)]
pub struct DrawnRecord<'r> {
    name: &'r RecordName,
    record: &'r Record,
    receipt: Option<Receipt>,
    is_queued: bool,
}

impl<'r> DrawnRecord<'r> {
    pub const TREE: &'static str = "tree";
    pub const FOLDER: &'static str = "folder";
    pub const META: &'static str = "meta";
    pub const STEP: &'static str = "node";
    pub const EDGE: &'static str = "edge";
    pub const KIND: &'static str = "kind";
    pub const MARK: &'static str = "progress";
    pub const POINTER: &'static str = "pointer";
    pub const NOTE: &'static str = "stepNote";
    pub const SUBTASK: &'static str = "subtask";
    pub const OWN_LINK: &'static str = "stepLink";
    pub const THREAD: &'static str = "coachThread";
    pub const MESSAGE: &'static str = "coachMessage";
    pub const PROPOSAL: &'static str = "coachProposal";
    pub const WRITE_FATE: &'static str = "coachWriteFate";

    pub fn new(name: &'r RecordName, record: &'r Record) -> DrawnRecord<'r> {
        DrawnRecord {
            name,
            record,
            receipt: None,
            is_queued: false,
        }
    }

    pub fn step_id(step: &StepId) -> RecordId {
        RecordId::named(step.as_str())
    }

    // A change carries the step's life, so one that was deleted comes back with it.
    pub fn revival(step: &StepId) -> RecordWrite {
        RecordWrite::revive(DrawnRecord::STEP, DrawnRecord::step_id(step))
    }

    pub fn marking(step: &StepId, status: MarkStatus, out_of_order: bool) -> RecordWrite {
        let mark =
            ObjectBuilder::new().str("status", status.name()).bool("outOfOrder", out_of_order);

        RecordWrite::new(DrawnRecord::MARK, step.as_str()).with_value("mark", mark.object())
    }

    pub fn edge_id(edge: &EdgeKey) -> Result<RecordId, FrameFault> {
        let ends = [edge.from(), edge.to()].map(|end| Json::String(end.as_str().into()));
        let id = RecordId::new(&Json::Array(ends.into()));

        id.map_err(|_| FrameFault::shape("id", "the two steps a link joins"))
    }

    pub fn with_receipt(self, receipt: Option<Receipt>) -> DrawnRecord<'r> {
        DrawnRecord { receipt, ..self }
    }

    // Whether a write that waits for the server still changes it.
    pub fn with_queued(self, is_queued: bool) -> DrawnRecord<'r> {
        DrawnRecord { is_queued, ..self }
    }

    pub fn type_name(&self) -> &str {
        self.name.type_name()
    }

    pub fn record_id(&self) -> &'r RecordId {
        self.name.id()
    }

    pub fn record(&self) -> &'r Record {
        self.record
    }

    pub fn receipt(&self) -> Option<Receipt> {
        self.receipt
    }

    // The time of the newest stamp on it, whichever part of it that stands on.
    pub fn stamped_at(&self) -> Option<EpochMillis> {
        let lattices = self.record.lattices();
        let life = lattices.life().map(|life| life.stamp());
        let born = lattices.born().map(|born| born.stamp());
        let registers = lattices.registers().map(|(_, register)| register.stamp());

        let newest = registers.chain(life).chain(born).map(|stamp| stamp.ms()).max();
        newest.map(EpochMillis::new)
    }

    pub fn tree(&self) -> Result<Tree, Unreadable> {
        let id = self.id(DrawnRecord::TREE)?;
        let id = TreeId::new(&id).map_err(|_| Unreadable::Id {
            type_name: DrawnRecord::TREE,
        })?;
        let parent = self.parent(DrawnRecord::TREE)?;
        let folder = self.text(DrawnRecord::TREE, "folder")?.map(FolderId::new);
        let folder = folder.transpose().map_err(|_| Unreadable::Field {
            type_name: DrawnRecord::TREE,
            field: "folder",
        })?;

        Ok(Tree::new(id, parent)
            .with_born(self.born())
            .with_present(self.record.is_alive())
            .with_folder(folder))
    }

    pub fn folder(&self) -> Result<Folder, Unreadable> {
        let type_name = DrawnRecord::FOLDER;
        let id = FolderId::new(&self.id(type_name)?).map_err(|_| Unreadable::Id { type_name })?;
        let name = self.text(type_name, "name")?.unwrap_or_default();
        let guide = self.text(type_name, "guide")?.unwrap_or_default();

        Ok(Folder::new(id, self.born(), FolderName::new(name))
            .with_present(self.record.is_alive())
            .with_guide(guide.to_owned()))
    }

    pub fn meta(&self) -> Result<Meta, Unreadable> {
        let type_name = DrawnRecord::META;
        let title = self.text(type_name, "title")?;
        let guide = self.text(type_name, "guide")?;
        let guide_set_at = self.register("guide").map(|guide| DrawnRecord::stamp(guide.stamp()));
        let depth = self.value("depth").and_then(Json::as_number);
        let depth = depth.and_then(|depth| depth.safe_count()).unwrap_or_default();
        let depth = usize::try_from(depth).map_err(|_| Unreadable::Field {
            type_name,
            field: "depth",
        })?;

        Ok(Meta::new(title.unwrap_or_default().to_owned())
            .with_guide(guide.unwrap_or_default().to_owned())
            .with_guide_set_at(guide_set_at.and_then(|set_at| set_at.minted().cloned()))
            .with_guide_inherited(self.is_true("guideInherited"))
            .with_visibility(self.visibility("visibility")?)
            .with_reach(self.visibility("reach")?)
            .with_root(self.named_tree(type_name, "root")?)
            .with_parent(self.parent(type_name)?)
            .with_depth(depth)
            .with_forked_from(self.named_tree(type_name, "forkedFrom")?))
    }

    pub fn step(&self) -> Result<Step, Unreadable> {
        let type_name = DrawnRecord::STEP;
        let id = StepId::new(&self.id(type_name)?).map_err(|_| Unreadable::Id { type_name })?;
        let label = self.text(type_name, "label")?;
        let icon = self.text(type_name, "icon")?;
        let description = self.text(type_name, "description")?;
        let status = self.text(type_name, "status")?;
        let status = status.map(|status| DrawnRecord::status(type_name, "status", status));
        let opens = self.named_tree(type_name, "branch")?;
        let set_at = self.set_at("branch");

        let step = Step::new(id, self.born())
            .with_present(self.record.is_alive())
            .with_label(label.unwrap_or_default().to_owned())
            .with_icon(icon.unwrap_or_default().to_owned())
            .with_description(description.unwrap_or_default().to_owned())
            .with_status(status.transpose()?)
            .with_links(self.links()?)
            .with_branch(opens.map(|tree| Branch::new(tree, set_at)));
        let step = match self.text(type_name, "ord")? {
            Some(ord) => step.with_ord(FracKey::new(ord)),
            None => step,
        };
        let step = match self.hue(type_name, "color")? {
            Some(color) => step.with_color(color),
            None => step,
        };

        match self.receipt {
            Some(receipt) => Ok(step.with_recorded_at(receipt.first)),
            None => Ok(step),
        }
    }

    pub fn edge(&self) -> Result<Edge, Unreadable> {
        let broken = Unreadable::Id {
            type_name: DrawnRecord::EDGE,
        };
        let id = self.name.id().to_json();
        let Some([from, to]) = id.as_array() else {
            return Err(broken);
        };
        let end = |end: &Json| end.as_str().and_then(|end| StepId::new(end).ok()).ok_or(broken);

        Ok(Edge::new(end(from)?, end(to)?).with_present(self.record.is_alive()))
    }

    pub fn kind(&self) -> Result<Kind, Unreadable> {
        let type_name = DrawnRecord::KIND;
        let id = KindId::new(&self.id(type_name)?).map_err(|_| Unreadable::Id { type_name })?;
        let label = self.text(type_name, "label")?;
        let description = self.text(type_name, "description")?;

        let kind = Kind::new(id, self.born())
            .with_present(self.record.is_alive())
            .with_hue(self.hue(type_name, "hue")?.unwrap_or(Hue::UNNAMED))
            .with_label(label.unwrap_or_default().to_owned())
            .with_description(description.unwrap_or_default().to_owned());

        match self.text(type_name, "ord")? {
            Some(ord) => Ok(kind.with_ord(FracKey::new(ord))),
            None => Ok(kind),
        }
    }

    // A mark's time is the server's once nothing that waits still changes it; until then it is the phone's alone.
    pub fn mark(&self) -> Result<Mark, Unreadable> {
        let type_name = DrawnRecord::MARK;
        let broken = Unreadable::Field {
            type_name,
            field: "mark",
        };
        let step = StepId::new(&self.id(type_name)?).map_err(|_| Unreadable::Id { type_name })?;
        let Some(register) = self.register("mark") else {
            return Ok(Mark::new(
                step,
                MarkStatus::Unmarked,
                RecordStamp::Unstamped,
            ));
        };
        let status = register.value().get("status").and_then(Json::as_str).ok_or(broken)?;
        let out_of_order = register.value().get("outOfOrder").and_then(Json::as_bool);

        let status = DrawnRecord::status(type_name, "mark", status)?;
        let mark = Mark::new(step, status, DrawnRecord::stamp(register.stamp()))
            .with_out_of_order(out_of_order.ok_or(broken)?)
            .with_device_at(EpochMillis::new(register.stamp().ms()));

        match self.receipt {
            Some(receipt) if !self.is_queued => Ok(mark.with_recorded_at(receipt.last)),
            Some(_) | None => Ok(mark),
        }
    }

    // None of a pointer that says no roadmap, as one that was deleted before it was ever drawn here does.
    pub fn pointer(&self) -> Result<Option<Pointer>, Unreadable> {
        let type_name = DrawnRecord::POINTER;
        let step = StepId::new(&self.id(type_name)?).map_err(|_| Unreadable::Id { type_name })?;
        let opens = self.named_tree(type_name, "opens")?;

        Ok(opens.map(|opens| {
            Pointer::new(step, opens, self.set_at("opens")).with_present(self.record.is_alive())
        }))
    }

    // The step that something the person keeps beside one belongs to. A note is named by its step, and is none once it is empty.
    pub fn beside(&self, type_name: &'static str) -> Result<Option<StepId>, Unreadable> {
        if !self.record.is_alive() {
            return Ok(None);
        }

        let is_note = type_name == DrawnRecord::NOTE;
        if is_note && self.note().is_empty() {
            return Ok(None);
        }
        let step = match is_note {
            true => self.name.id().text(),
            false => self.text(type_name, "step")?.map(Box::from),
        };
        let broken = Unreadable::Field {
            type_name,
            field: "step",
        };
        step.and_then(|step| StepId::new(&step).ok()).ok_or(broken).map(Some)
    }

    pub fn subtask(&self) -> Result<Subtask, Unreadable> {
        let type_name = DrawnRecord::SUBTASK;
        let label = self.text(type_name, "label")?.unwrap_or_default();

        Ok(Subtask::new(
            ItemId::new(&self.id(type_name)?),
            label.to_owned(),
            self.is_true("done"),
        ))
    }

    pub fn own_link(&self) -> Result<OwnLink, Unreadable> {
        let type_name = DrawnRecord::OWN_LINK;
        let url = self.text(type_name, "url")?.unwrap_or_default();
        let title = self.text(type_name, "title")?.unwrap_or_default();

        Ok(OwnLink::new(
            ItemId::new(&self.id(type_name)?),
            url.to_owned(),
            title.to_owned(),
        ))
    }

    // The words of a note, which are joined and not replaced where two devices write them.
    pub fn note(&self) -> &'r str {
        let text = self.record.type_decl().field("text");
        let text = text.and_then(|text| self.record.text(text));

        text.map_or("", |text| text.text())
    }

    // Where a record stands in the list of its type.
    pub fn ord(&self, type_name: &'static str) -> Result<Option<&'r str>, Unreadable> {
        self.text(type_name, "ord")
    }

    pub fn id(&self, type_name: &'static str) -> Result<Box<str>, Unreadable> {
        self.name.id().text().ok_or(Unreadable::Id { type_name })
    }

    pub fn born(&self) -> RecordStamp {
        let born = self.record.lattices().born();
        born.map_or(RecordStamp::Unstamped, |born| {
            DrawnRecord::stamp(born.stamp())
        })
    }

    fn set_at(&self, field: &str) -> RecordStamp {
        let register = self.register(field);
        register.map_or(RecordStamp::Unstamped, |register| {
            DrawnRecord::stamp(register.stamp())
        })
    }

    pub fn stamp(stamp: stamp::Stamp) -> RecordStamp {
        if stamp.is_unset() {
            return RecordStamp::Unstamped;
        }

        RecordStamp::Minted(Stamp::new(
            stamp.ms(),
            stamp.counter(),
            stamp.actor().as_str(),
        ))
    }

    fn status(
        type_name: &'static str,
        field: &'static str,
        name: &str,
    ) -> Result<MarkStatus, Unreadable> {
        let known = [MarkStatus::Unmarked, MarkStatus::Complete];
        let status = known.into_iter().find(|status| status.name() == name);

        status.ok_or(Unreadable::Field { type_name, field })
    }

    fn hue(&self, type_name: &'static str, field: &'static str) -> Result<Option<Hue>, Unreadable> {
        let Some(name) = self.text(type_name, field)? else {
            return Ok(None);
        };
        let hue = Hue::palette().into_iter().find(|hue| hue.name() == name);

        hue.map(Some).ok_or(Unreadable::Field { type_name, field })
    }

    fn visibility(&self, field: &'static str) -> Result<Visibility, Unreadable> {
        let type_name = DrawnRecord::META;
        let Some(name) = self.text(type_name, field)? else {
            return Ok(Visibility::Private);
        };
        let known = [Visibility::Private, Visibility::Public];
        let visibility = known.into_iter().find(|visibility| visibility.name() == name);

        visibility.ok_or(Unreadable::Field { type_name, field })
    }

    fn named_tree(
        &self,
        type_name: &'static str,
        field: &'static str,
    ) -> Result<Option<TreeId>, Unreadable> {
        let Some(name) = self.text(type_name, field)? else {
            return Ok(None);
        };

        TreeId::new(name).map(Some).map_err(|_| Unreadable::Field { type_name, field })
    }

    fn parent(&self, type_name: &'static str) -> Result<Option<Parent>, Unreadable> {
        let Some(place) = self.value("parent") else {
            return Ok(None);
        };
        let tree = place.get("tree").and_then(Json::as_str);
        let tree = tree.and_then(|tree| TreeId::new(tree).ok());
        let step = place.get("step").and_then(Json::as_str);
        let step = step.and_then(|step| StepId::new(step).ok());

        match (tree, step) {
            (Some(tree), Some(step)) => Ok(Some(Parent::new(tree, step))),
            (Some(_), None) | (None, Some(_)) | (None, None) => Err(Unreadable::Field {
                type_name,
                field: "parent",
            }),
        }
    }

    fn links(&self) -> Result<Vec<Link>, Unreadable> {
        let broken = Unreadable::Field {
            type_name: DrawnRecord::STEP,
            field: "links",
        };
        let Some(links) = self.value("links") else {
            return Ok(Vec::new());
        };

        let links = links.as_array().ok_or(broken)?.iter().map(|link| {
            let url = link.get("url").and_then(Json::as_str).ok_or(broken)?;
            let label = link.get("label").and_then(Json::as_str).ok_or(broken)?;
            Ok(Link::new(url.to_owned(), label.to_owned()))
        });
        links.collect()
    }

    fn is_true(&self, field: &str) -> bool {
        self.value(field).and_then(Json::as_bool).unwrap_or(false)
    }

    pub fn text(
        &self,
        type_name: &'static str,
        field: &'static str,
    ) -> Result<Option<&'r str>, Unreadable> {
        match self.value(field) {
            None => Ok(None),
            Some(value) => match value.as_str() {
                Some(text) => Ok(Some(text)),
                None => Err(Unreadable::Field { type_name, field }),
            },
        }
    }

    // A field that says null says nothing, as one never written does.
    pub fn value(&self, field: &str) -> Option<&'r Json> {
        self.register(field).map(Register::value).filter(|value| **value != Json::Null)
    }

    fn register(&self, field: &str) -> Option<&'r Register> {
        let declared = self.record.type_decl().field(field)?;
        self.record.lattices().register(declared)
    }
}
