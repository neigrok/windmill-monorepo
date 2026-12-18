use std::collections::BTreeMap;
use std::sync::Arc;

use domain::changes::{Change, Changes};
use domain::coach::{CoachMessage, CoachProposal, CoachThread, CoachWriteFate, MessageState};
use domain::commands::inverses::Proof;
use domain::ids::{FracKey, KindId, MessageId, ProposalId, StepId, ThreadId, TreeId, WriteFateId};
use domain::intent::{
    KindRegister, MessageRegister, MetaRegister, OverlayRecord, StepRegister, TreeRegister, Write,
};
use domain::records::{
    Branch, Hue, Kind, Link, MarkStatus, Meta, Parent, Pointer, Step, Tree, Visibility,
};
use domain::time::{RecordStamp, Stamp as DomainStamp};
use sync_core::declarations::fields::FieldDecl;
use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::TypeDecl;
use sync_core::id::{
    AccountId, ProductName, RecordId, RecordKey, ScopeKey, ScopePlace, TreeId as ScopeTree, TypeId,
};
use sync_core::json::{Json, ObjectBuilder};
use sync_core::number::Number;
use sync_core::record::{Lattices, LifeState};
use sync_core::row::Row;
use sync_core::stamp::Stamp;
use sync_core::versions::Slot;
use sync_server::ports::inverse::Evidence;
use sync_server::ports::product::{
    CommandDelta, Effects, IntentDelta, IntentView, ServerDelta, WriteEntry, WriteStamp,
};
use sync_server::ports::store::RowAddress;

use crate::errors::{BindError, CodecError};

// The registry's types, as roadmap names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RoadmapType {
    Tree,
    Folder,
    Meta,
    Node,
    Edge,
    Kind,
    Progress,
    Pointer,
    Subtask,
    StepLink,
    StepNote,
    CoachThread,
    CoachMessage,
    CoachProposal,
    CoachWriteFate,
}

impl RoadmapType {
    pub const ALL: [RoadmapType; 15] = [
        RoadmapType::Tree,
        RoadmapType::Folder,
        RoadmapType::Meta,
        RoadmapType::Node,
        RoadmapType::Edge,
        RoadmapType::Kind,
        RoadmapType::Progress,
        RoadmapType::Pointer,
        RoadmapType::Subtask,
        RoadmapType::StepLink,
        RoadmapType::StepNote,
        RoadmapType::CoachThread,
        RoadmapType::CoachMessage,
        RoadmapType::CoachProposal,
        RoadmapType::CoachWriteFate,
    ];

    pub fn name(self) -> &'static str {
        match self {
            RoadmapType::Tree => "tree",
            RoadmapType::Folder => "folder",
            RoadmapType::Meta => "meta",
            RoadmapType::Node => "node",
            RoadmapType::Edge => "edge",
            RoadmapType::Kind => "kind",
            RoadmapType::Progress => "progress",
            RoadmapType::Pointer => "pointer",
            RoadmapType::Subtask => "subtask",
            RoadmapType::StepLink => "stepLink",
            RoadmapType::StepNote => "stepNote",
            RoadmapType::CoachThread => "coachThread",
            RoadmapType::CoachMessage => "coachMessage",
            RoadmapType::CoachProposal => "coachProposal",
            RoadmapType::CoachWriteFate => "coachWriteFate",
        }
    }

    // The fields roadmap reads or writes, each resolved when the codec is built.
    pub fn fields(self) -> &'static [&'static str] {
        match self {
            RoadmapType::Tree => &["parent", "folder"],
            RoadmapType::Meta => &[
                "title",
                "guide",
                "guideInherited",
                "visibility",
                "reach",
                "root",
                "parent",
                "depth",
                "forkedFrom",
            ],
            RoadmapType::Node => &[
                "label",
                "icon",
                "color",
                "ord",
                "status",
                "description",
                "links",
                "branch",
            ],
            RoadmapType::Kind => &["hue", "label", "description", "ord"],
            RoadmapType::Pointer => &["opens"],
            RoadmapType::CoachThread => &["treeId"],
            RoadmapType::CoachMessage => &[
                "threadId",
                "role",
                "replica",
                "text",
                "state",
                "truncated",
                "refusal",
                "calls",
                "receipts",
                "proposalId",
                "pictures",
                "at",
            ],
            RoadmapType::CoachProposal => &["treeId", "threadId"],
            RoadmapType::CoachWriteFate => &["messageId"],
            RoadmapType::Folder
            | RoadmapType::Edge
            | RoadmapType::Progress
            | RoadmapType::Subtask
            | RoadmapType::StepLink
            | RoadmapType::StepNote => &[],
        }
    }

    pub fn overlay_record(self) -> Option<OverlayRecord> {
        match self {
            RoadmapType::Progress => Some(OverlayRecord::Progress),
            RoadmapType::Pointer => Some(OverlayRecord::Pointer),
            RoadmapType::Subtask => Some(OverlayRecord::Subtask),
            RoadmapType::StepLink => Some(OverlayRecord::StepLink),
            RoadmapType::StepNote => Some(OverlayRecord::StepNote),
            RoadmapType::Tree
            | RoadmapType::Folder
            | RoadmapType::Meta
            | RoadmapType::Node
            | RoadmapType::Edge
            | RoadmapType::Kind
            | RoadmapType::CoachThread
            | RoadmapType::CoachMessage
            | RoadmapType::CoachProposal
            | RoadmapType::CoachWriteFate => None,
        }
    }
}

// What a record holds or a delta writes, read alike: a stored row's lattices, a replica's delta or the server's.
pub trait Registers {
    fn value(&self, field: &FieldDecl) -> Option<&Json>;

    // The stamp the register stands at; none where it is unset or the server mints it.
    fn stamp(&self, field: &FieldDecl) -> Option<Stamp>;

    fn life(&self) -> Option<LifeState>;

    fn born(&self) -> Option<Stamp>;
}

impl Registers for Lattices {
    fn value(&self, field: &FieldDecl) -> Option<&Json> {
        self.register(field).map(|register| register.value())
    }

    fn stamp(&self, field: &FieldDecl) -> Option<Stamp> {
        self.register(field).map(|register| register.stamp())
    }

    fn life(&self) -> Option<LifeState> {
        Lattices::life(self).map(|life| life.state())
    }

    fn born(&self) -> Option<Stamp> {
        Lattices::born(self).map(|born| born.stamp())
    }
}

impl Registers for ServerDelta {
    fn value(&self, field: &FieldDecl) -> Option<&Json> {
        self.registers().get(&field.id()).map(|register| register.value())
    }

    fn stamp(&self, field: &FieldDecl) -> Option<Stamp> {
        let register = self.registers().get(&field.id())?;
        match register.stamp() {
            WriteStamp::Carried(stamp) => Some(stamp),
            WriteStamp::Minted => None,
        }
    }

    fn life(&self) -> Option<LifeState> {
        ServerDelta::life(self).map(|life| *life.value())
    }

    fn born(&self) -> Option<Stamp> {
        match ServerDelta::born(self)? {
            WriteStamp::Carried(stamp) => Some(stamp),
            WriteStamp::Minted => None,
        }
    }
}

// The stamps of the rows an admission read, the latest of each record: its born, so a server write carries it, and
// its death where it is dead, so a write of a register keeps it.
#[derive(Default)]
pub struct StoredStamps {
    borns: BTreeMap<RowAddress, Stamp>,
    deaths: BTreeMap<RowAddress, Stamp>,
}

impl StoredStamps {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn keep(&mut self, scope: &ScopeKey, row: &Row) {
        let key = RecordKey::new(row.record().type_decl().id(), row.id().clone());
        let address = RowAddress::new(scope.clone(), key);
        let lattices = row.record().lattices();

        if let Some(born) = lattices.born() {
            self.borns.insert(address.clone(), born.stamp());
        }
        match lattices.life().filter(|life| !life.is_alive()) {
            Some(death) => self.deaths.insert(address, death.stamp()),
            None => self.deaths.remove(&address),
        };
    }

    pub fn born(&self, address: &RowAddress) -> Option<Stamp> {
        self.borns.get(address).copied()
    }

    pub fn death(&self, address: &RowAddress) -> Option<Stamp> {
        self.deaths.get(address).copied()
    }
}

// The one place that knows both shapes: engine records and deltas on one side, domain records and changes on the
// other.
pub struct RecordCodec {
    types: BTreeMap<RoadmapType, Arc<TypeDecl>>,
    by_id: BTreeMap<TypeId, RoadmapType>,
    product: ProductName,
}

impl RecordCodec {
    pub fn new(registry: &Registry) -> Result<Self, BindError> {
        let mut types = BTreeMap::new();
        let mut by_id = BTreeMap::new();
        for roadmap_type in RoadmapType::ALL {
            let type_name = roadmap_type.name();
            let decl = registry.type_decl(type_name).ok_or(BindError::NoType(type_name))?;
            for &field in roadmap_type.fields() {
                if decl.field(field).is_none() {
                    return Err(BindError::NoField { type_name, field });
                }
            }
            by_id.insert(decl.id(), roadmap_type);
            types.insert(roadmap_type, Arc::clone(decl));
        }

        let Ok(product) = ProductName::new("roadmap") else {
            unreachable!("roadmap is a product name");
        };
        Ok(Self {
            types,
            by_id,
            product,
        })
    }

    pub fn type_decl(&self, roadmap_type: RoadmapType) -> &Arc<TypeDecl> {
        let Some(decl) = self.types.get(&roadmap_type) else {
            unreachable!("every type was resolved when the codec was built");
        };
        decl
    }

    fn field(&self, roadmap_type: RoadmapType, name: &'static str) -> &FieldDecl {
        let Some(field) = self.type_decl(roadmap_type).field(name) else {
            unreachable!("every field the codec names was resolved when it was built");
        };
        field
    }

    pub fn roadmap_type(&self, type_decl: &TypeDecl) -> RoadmapType {
        let Some(roadmap_type) = self.by_id.get(&type_decl.id()) else {
            unreachable!("the engine holds the types of the registry the binding was built with");
        };
        *roadmap_type
    }

    pub fn account_scope(&self, account: &AccountId) -> ScopeKey {
        ScopeKey::named(&ScopePlace::Product {
            account: account.clone(),
            product: self.product.clone(),
        })
    }

    pub fn tree_scope(&self, tree: TreeId) -> ScopeKey {
        ScopeKey::tree(&self.scope_tree(tree))
    }

    pub fn overlay_scope(&self, account: &AccountId, tree: TreeId) -> ScopeKey {
        ScopeKey::named(&ScopePlace::Overlay {
            account: account.clone(),
            tree: self.scope_tree(tree),
        })
    }

    pub fn scope_tree(&self, tree: TreeId) -> ScopeTree {
        let Ok(tree) = ScopeTree::new(&tree.text()) else {
            unreachable!("a domain tree id is a tree id of the engine's");
        };
        tree
    }

    // The domain's tree of an engine's tree scope, or its overlay's; none for an account's product scope.
    pub fn place_tree(&self, scope: &ScopeKey) -> Option<TreeId> {
        match scope.place() {
            ScopePlace::Tree(tree) | ScopePlace::Overlay { tree, .. } => {
                Some(self.domain_tree(&tree))
            }
            ScopePlace::Product { .. } => None,
        }
    }

    pub fn domain_tree(&self, tree: &ScopeTree) -> TreeId {
        let Ok(tree) = TreeId::new(tree.as_str()) else {
            unreachable!("the registry's tree id pattern is the domain's");
        };
        tree
    }

    // The tree a type of a tree or an overlay scope sits in.
    pub fn held_tree(&self, scope: &ScopeKey) -> TreeId {
        let Some(tree) = self.place_tree(scope) else {
            unreachable!(
                "the registry places meta, node, kind and pointer in tree and overlay scopes"
            );
        };
        tree
    }

    pub fn address(
        &self,
        scope: &ScopeKey,
        roadmap_type: RoadmapType,
        id: &RecordId,
    ) -> RowAddress {
        let key = RecordKey::new(self.type_decl(roadmap_type).id(), id.clone());
        RowAddress::new(scope.clone(), key)
    }

    pub fn tree_id(&self, address: &RowAddress) -> Result<TreeId, CodecError> {
        let id = address.key().id().to_json();
        let tree = id.as_str().and_then(|text| TreeId::new(text).ok());
        tree.ok_or_else(|| CodecError::new(address.clone(), "id", Some(&id)))
    }

    pub fn step_id(&self, address: &RowAddress) -> Result<StepId, CodecError> {
        let id = address.key().id().to_json();
        let step = id.as_str().and_then(|text| StepId::new(text).ok());
        step.ok_or_else(|| CodecError::new(address.clone(), "id", Some(&id)))
    }

    pub fn tree<R: Registers>(
        &self,
        address: &RowAddress,
        registers: &R,
    ) -> Result<Tree, CodecError> {
        let parent = self.parent(address, registers, RoadmapType::Tree)?;
        let folder = self.value(registers, RoadmapType::Tree, "folder");
        let folder = match folder {
            None | Some(Json::Null) => None,
            Some(folder) => {
                let id = folder.as_str().and_then(|text| domain::ids::FolderId::new(text).ok());
                Some(id.ok_or_else(|| CodecError::new(address.clone(), "folder", Some(folder)))?)
            }
        };

        let tree = Tree::new(self.tree_id(address)?, parent).with_folder(folder);
        Ok(tree.with_present(registers.life() != Some(LifeState::Dead)))
    }

    pub fn meta<R: Registers>(
        &self,
        address: &RowAddress,
        registers: &R,
    ) -> Result<Meta, CodecError> {
        let text = |name: &'static str| self.text(address, registers, RoadmapType::Meta, name);
        let visibility =
            |name: &'static str| self.visibility(address, registers, RoadmapType::Meta, name);

        let guide_set_at = registers
            .stamp(self.field(RoadmapType::Meta, "guide"))
            .map(|stamp| self.domain_stamp(&stamp));
        let guide_inherited = match self.value(registers, RoadmapType::Meta, "guideInherited") {
            None => false,
            Some(Json::Bool(inherited)) => *inherited,
            Some(value) => {
                return Err(CodecError::new(
                    address.clone(),
                    "guideInherited",
                    Some(value),
                ));
            }
        };
        let root = match self.value(registers, RoadmapType::Meta, "root") {
            None | Some(Json::Null) => None,
            Some(root) => Some(self.tree_value(address, "root", root)?),
        };
        let depth = self.value(registers, RoadmapType::Meta, "depth");
        let depth = match depth {
            None => 0,
            Some(depth) => {
                let count = depth.as_number().and_then(Number::safe_count);
                let count = count.and_then(|count| usize::try_from(count).ok());
                count.ok_or_else(|| CodecError::new(address.clone(), "depth", Some(depth)))?
            }
        };
        let forked_from = match self.value(registers, RoadmapType::Meta, "forkedFrom") {
            None | Some(Json::Null) => None,
            Some(source) => Some(self.tree_value(address, "forkedFrom", source)?),
        };

        let meta = Meta::new(text("title")?)
            .with_guide(text("guide")?)
            .with_guide_set_at(guide_set_at)
            .with_guide_inherited(guide_inherited)
            .with_visibility(visibility("visibility")?)
            .with_reach(visibility("reach")?)
            .with_root(root)
            .with_parent(self.parent(address, registers, RoadmapType::Meta)?)
            .with_depth(depth)
            .with_forked_from(forked_from);
        Ok(meta)
    }

    pub fn step<R: Registers>(
        &self,
        address: &RowAddress,
        registers: &R,
    ) -> Result<Step, CodecError> {
        let text = |name: &'static str| self.text(address, registers, RoadmapType::Node, name);

        let ord = self.ord(address, registers, RoadmapType::Node)?;
        let status = match self.value(registers, RoadmapType::Node, "status") {
            None | Some(Json::Null) => None,
            Some(Json::String(status)) if &**status == "none" => Some(MarkStatus::Unmarked),
            Some(Json::String(status)) if &**status == "complete" => Some(MarkStatus::Complete),
            Some(status) => return Err(CodecError::new(address.clone(), "status", Some(status))),
        };
        let links = match self.value(registers, RoadmapType::Node, "links") {
            None | Some(Json::Null) => Vec::new(),
            Some(links) => {
                let Some(items) = links.as_array() else {
                    return Err(CodecError::new(address.clone(), "links", Some(links)));
                };
                let mut read = Vec::new();
                for item in items {
                    let url = item.get("url").and_then(Json::as_str);
                    let label = item.get("label").and_then(Json::as_str);
                    let (Some(url), Some(label)) = (url, label) else {
                        return Err(CodecError::new(address.clone(), "links", Some(links)));
                    };
                    read.push(Link::new(url.to_owned(), label.to_owned()));
                }
                read
            }
        };
        let branch_field = self.field(RoadmapType::Node, "branch");
        let branch = match registers.value(branch_field) {
            None | Some(Json::Null) => None,
            Some(tree) => {
                let set_at = self.record_stamp(registers.stamp(branch_field));
                Some(Branch::new(
                    self.tree_value(address, "branch", tree)?,
                    set_at,
                ))
            }
        };

        let born = self.record_stamp(registers.born());
        let step = Step::new(self.step_id(address)?, born, ord)
            .with_label(text("label")?)
            .with_icon(text("icon")?)
            .with_status(status)
            .with_description(text("description")?)
            .with_links(links)
            .with_branch(branch);
        let step = match self.hue(address, registers, RoadmapType::Node, "color")? {
            Some(color) => step.with_color(color),
            None => step,
        };
        Ok(step.with_present(registers.life() != Some(LifeState::Dead)))
    }

    pub fn kind<R: Registers>(
        &self,
        address: &RowAddress,
        registers: &R,
    ) -> Result<Kind, CodecError> {
        let id = address.key().id().to_json();
        let kind_id = id.as_str().and_then(|text| KindId::new(text).ok());
        let Some(kind_id) = kind_id else {
            return Err(CodecError::new(address.clone(), "id", Some(&id)));
        };
        let ord = self.ord(address, registers, RoadmapType::Kind)?;
        let text = |name: &'static str| self.text(address, registers, RoadmapType::Kind, name);

        let born = self.record_stamp(registers.born());
        let hue = self.hue(address, registers, RoadmapType::Kind, "hue")?;
        let kind = Kind::new(kind_id, born, ord)
            .with_hue(hue.unwrap_or(Hue::Terracotta))
            .with_label(text("label")?)
            .with_description(text("description")?);
        Ok(kind.with_present(registers.life() != Some(LifeState::Dead)))
    }

    // A pointer that opens no tree is none: it was never set, or its delete carried no value.
    pub fn pointer<R: Registers>(
        &self,
        address: &RowAddress,
        registers: &R,
    ) -> Result<Option<Pointer>, CodecError> {
        let opens_field = self.field(RoadmapType::Pointer, "opens");
        let opens = match registers.value(opens_field) {
            None | Some(Json::Null) => return Ok(None),
            Some(opens) => self.tree_value(address, "opens", opens)?,
        };

        let set_at = self.record_stamp(registers.stamp(opens_field));
        let pointer = Pointer::new(self.step_id(address)?, opens, set_at);
        Ok(Some(
            pointer.with_present(registers.life() != Some(LifeState::Dead)),
        ))
    }

    pub fn thread<R: Registers>(
        &self,
        address: &RowAddress,
        registers: &R,
    ) -> Result<CoachThread, CodecError> {
        let id = self.minted(address, ThreadId::new)?;
        let tree = match self.value(registers, RoadmapType::CoachThread, "treeId") {
            None | Some(Json::Null) => None,
            Some(tree) => Some(self.tree_value(address, "treeId", tree)?),
        };

        let thread = CoachThread::new(id, tree);
        Ok(thread.with_present(registers.life() != Some(LifeState::Dead)))
    }

    pub fn message<R: Registers>(
        &self,
        address: &RowAddress,
        registers: &R,
    ) -> Result<CoachMessage, CodecError> {
        let id = self.minted(address, MessageId::new)?;
        let thread = self.value(registers, RoadmapType::CoachMessage, "threadId");
        let thread = thread.and_then(Json::as_str).and_then(|text| ThreadId::new(text).ok());
        let Some(thread) = thread else {
            let value = self.value(registers, RoadmapType::CoachMessage, "threadId");
            return Err(CodecError::new(address.clone(), "threadId", value));
        };
        let state = self.value(registers, RoadmapType::CoachMessage, "state");
        let state = match state.and_then(Json::as_str) {
            None => MessageState::Running,
            Some("running") => MessageState::Running,
            Some("interrupted") => MessageState::Interrupted,
            Some("completed") => MessageState::Completed,
            Some("declined") => MessageState::Declined,
            Some("failed") => MessageState::Failed,
            Some("stopped") => MessageState::Stopped,
            Some(_) => return Err(CodecError::new(address.clone(), "state", state)),
        };

        let message = CoachMessage::new(id, thread, state);
        Ok(message.with_present(registers.life() != Some(LifeState::Dead)))
    }

    pub fn proposal<R: Registers>(
        &self,
        address: &RowAddress,
        registers: &R,
    ) -> Result<CoachProposal, CodecError> {
        let id = self.minted(address, ProposalId::new)?;
        let thread = self.value(registers, RoadmapType::CoachProposal, "threadId");
        let thread = thread.and_then(Json::as_str).and_then(|text| ThreadId::new(text).ok());
        let Some(thread) = thread else {
            let value = self.value(registers, RoadmapType::CoachProposal, "threadId");
            return Err(CodecError::new(address.clone(), "threadId", value));
        };
        let tree = self.value(registers, RoadmapType::CoachProposal, "treeId");
        let Some(tree) = tree else {
            return Err(CodecError::new(address.clone(), "treeId", None));
        };

        let proposal = CoachProposal::new(id, thread, self.tree_value(address, "treeId", tree)?);
        Ok(proposal.with_present(registers.life() != Some(LifeState::Dead)))
    }

    pub fn write_fate<R: Registers>(
        &self,
        address: &RowAddress,
        registers: &R,
    ) -> Result<CoachWriteFate, CodecError> {
        let id = self.minted(address, WriteFateId::new)?;
        let message = self.value(registers, RoadmapType::CoachWriteFate, "messageId");
        let message = message.and_then(Json::as_str).and_then(|text| MessageId::new(text).ok());
        let Some(message) = message else {
            let value = self.value(registers, RoadmapType::CoachWriteFate, "messageId");
            return Err(CodecError::new(address.clone(), "messageId", value));
        };

        let write_fate = CoachWriteFate::new(id, message);
        Ok(write_fate.with_present(registers.life() != Some(LifeState::Dead)))
    }

    pub fn tree_registers(&self, delta: &IntentDelta) -> Vec<TreeRegister> {
        let mut registers = Vec::new();
        if delta.life().is_some() {
            registers.push(TreeRegister::Life);
        }
        if delta.register_stamp(self.field(RoadmapType::Tree, "parent")).is_some() {
            registers.push(TreeRegister::Parent);
        }
        if delta.register_stamp(self.field(RoadmapType::Tree, "folder")).is_some() {
            registers.push(TreeRegister::Folder);
        }
        registers
    }

    pub fn meta_registers(&self, delta: &IntentDelta) -> Vec<MetaRegister> {
        let named = [
            ("title", MetaRegister::Title),
            ("guide", MetaRegister::Guide),
            ("guideInherited", MetaRegister::GuideInherited),
            ("visibility", MetaRegister::Visibility),
            ("reach", MetaRegister::Reach),
            ("root", MetaRegister::Root),
            ("parent", MetaRegister::Parent),
            ("depth", MetaRegister::Depth),
            ("forkedFrom", MetaRegister::ForkedFrom),
        ];
        let written = named.into_iter().filter(|(name, _)| {
            delta.register_stamp(self.field(RoadmapType::Meta, name)).is_some()
        });
        written.map(|(_, register)| register).collect()
    }

    pub fn step_registers(&self, delta: &IntentDelta) -> Vec<StepRegister> {
        let named = [
            ("label", StepRegister::Label),
            ("icon", StepRegister::Icon),
            ("color", StepRegister::Color),
            ("ord", StepRegister::Ord),
            ("status", StepRegister::Status),
            ("description", StepRegister::Description),
            ("links", StepRegister::Links),
            ("branch", StepRegister::Branch),
        ];
        let written = named.into_iter().filter(|(name, _)| {
            delta.register_stamp(self.field(RoadmapType::Node, name)).is_some()
        });
        let life = delta.life().map(|_| StepRegister::Life);
        life.into_iter().chain(written.map(|(_, register)| register)).collect()
    }

    pub fn message_registers(&self, delta: &IntentDelta) -> Vec<MessageRegister> {
        let named = [
            MessageRegister::ThreadId,
            MessageRegister::Role,
            MessageRegister::Replica,
            MessageRegister::Text,
            MessageRegister::State,
            MessageRegister::Truncated,
            MessageRegister::Refusal,
            MessageRegister::Calls,
            MessageRegister::Receipts,
            MessageRegister::ProposalId,
            MessageRegister::Pictures,
            MessageRegister::At,
        ];
        let field = |register: &MessageRegister| {
            let decl = self.type_decl(RoadmapType::CoachMessage).field(register.name());
            decl.is_some_and(|field| delta.register_stamp(field).is_some())
        };
        named.into_iter().filter(field).collect()
    }

    // Writes of a step's life and kind's are domain `Write`s of the delta's own values.
    pub fn step_write(
        &self,
        address: &RowAddress,
        delta: &IntentDelta,
    ) -> Result<Write<Step>, CodecError> {
        let step = match delta {
            IntentDelta::Replica { delta, .. } => self.step(address, delta.lattices())?,
            IntentDelta::Server(delta) => self.step(address, delta)?,
        };
        Ok(Write::new(step, &self.step_registers(delta)))
    }

    pub fn kind_write(
        &self,
        address: &RowAddress,
        delta: &IntentDelta,
    ) -> Result<Write<Kind>, CodecError> {
        let kind = match delta {
            IntentDelta::Replica { delta, .. } => self.kind(address, delta.lattices())?,
            IntentDelta::Server(delta) => self.kind(address, delta)?,
        };
        let registers = match delta.life() {
            Some(_) => vec![KindRegister::Life],
            None => Vec::new(),
        };
        Ok(Write::new(kind, &registers))
    }

    pub fn tree_write(
        &self,
        address: &RowAddress,
        delta: &IntentDelta,
    ) -> Result<Write<Tree>, CodecError> {
        let tree = match delta {
            IntentDelta::Replica { delta, .. } => self.tree(address, delta.lattices())?,
            IntentDelta::Server(delta) => self.tree(address, delta)?,
        };
        Ok(Write::new(tree, &self.tree_registers(delta)))
    }

    pub fn meta_write(
        &self,
        address: &RowAddress,
        delta: &IntentDelta,
    ) -> Result<Write<Meta>, CodecError> {
        let meta = match delta {
            IntentDelta::Replica { delta, .. } => self.meta(address, delta.lattices())?,
            IntentDelta::Server(delta) => self.meta(address, delta)?,
        };
        Ok(Write::new(meta, &self.meta_registers(delta)))
    }

    // Whether a tree intent writes or restores its meta's visibility.
    pub fn writes_visibility(&self, intent: &IntentView<'_>) -> bool {
        let visibility = self.field(RoadmapType::Meta, "visibility");
        let meta = self.type_decl(RoadmapType::Meta).id();

        let by_delta = intent.deltas().iter().any(|delta| {
            delta.type_decl().id() == meta && delta.register_stamp(visibility).is_some()
        });
        let by_restore = intent.restorable_slots().iter().any(|(key, slot)| {
            key.type_id() == meta && *slot == Slot::Field(Box::from(visibility.name()))
        });
        by_delta || by_restore
    }

    // Whether an inverse's evidence names all its proof asks: owned branches, created records and created scopes.
    pub fn proves(&self, evidence: &Evidence, account: &ScopeKey, proof: &Proof) -> bool {
        let branch = Slot::Field(Box::from(self.field(RoadmapType::Node, "branch").name()));
        let owns_branches = proof.owned_branches().iter().all(|place| {
            let step = RecordId::named(place.step().as_str());
            let address = self.address(&self.tree_scope(place.tree()), RoadmapType::Node, &step);
            evidence.owns(&address, &branch)
        });
        let covers_records = proof.created_trees().iter().all(|&tree| {
            let id = RecordId::named(&tree.text());
            evidence.covers_record(&self.address(account, RoadmapType::Tree, &id))
        });
        let covers_scopes = proof
            .created_scopes()
            .iter()
            .all(|&tree| evidence.covers_scope(&self.tree_scope(tree)));

        owns_branches && covers_records && covers_scopes
    }

    // The domain's changes as the server's deltas, one a record, each in its scope. A delta carries the record's
    // stored born, and a write of a register to a dead record keeps its stored life, as no change revives it.
    pub fn encode(
        &self,
        changes: &Changes,
        account: &ScopeKey,
        stamps: &StoredStamps,
    ) -> Effects<ServerDelta> {
        let mut by_record: BTreeMap<RowAddress, Vec<&Change>> = BTreeMap::new();
        for change in changes.changes() {
            let address = self.changed_record(change, account);
            by_record.entry(address).or_default().push(change);
        }

        let mut effects = Effects::new();
        for (address, changes) in by_record {
            let decl = Arc::clone(self.type_decl(self.roadmap_type_id(address.key().type_id())));
            let delta = ServerDelta::new(decl, address.key().id().clone());
            let delta = match stamps.born(&address) {
                Some(born) => delta.with_born(WriteStamp::Carried(born)),
                None => delta,
            };
            let delta =
                changes.into_iter().fold(delta, |delta, change| self.written(delta, change));

            let keeps_death = delta.life().is_none() && !delta.registers().is_empty();
            let delta = match stamps.death(&address).filter(|_| keeps_death) {
                Some(death) => delta.with_life(LifeState::Dead, WriteStamp::Carried(death)),
                None => delta,
            };
            effects.push(address.scope().clone(), delta);
        }
        effects
    }

    // A command's changes as the deltas it writes.
    pub fn command_effects(
        &self,
        changes: &Changes,
        account: &ScopeKey,
        stamps: &StoredStamps,
    ) -> Effects<CommandDelta> {
        let encoded = self.encode(changes, account, stamps);

        let mut effects = Effects::new();
        for (scope, deltas) in encoded.deltas() {
            for delta in deltas {
                effects.push(scope.clone(), CommandDelta::new(delta.clone()));
            }
        }
        effects
    }

    // The write a command answers for the trees it plants: each at the server's born, its place at the server stamp.
    pub fn planted_writes(&self, changes: &Changes) -> Vec<WriteEntry> {
        let tree = self.type_decl(RoadmapType::Tree);
        let parent = self.field(RoadmapType::Tree, "parent");

        let mut writes = Vec::new();
        for change in changes.changes() {
            let Change::RoadmapPlanted { tree: planted, .. } = change else {
                continue;
            };
            let entry = WriteEntry::new(Arc::clone(tree), RecordId::named(&planted.text()))
                .with_born(WriteStamp::Minted)
                .with_field(parent, WriteStamp::Minted);
            let Ok(entry) = entry else {
                unreachable!("parent is one of tree's own fields");
            };
            writes.push(entry);
        }
        writes
    }

    // The record a change writes.
    pub fn changed_record(&self, change: &Change, account: &ScopeKey) -> RowAddress {
        let meta = RecordId::named("meta");
        match change {
            Change::ReachWritten { tree, .. }
            | Change::GuideOwned { tree }
            | Change::MetaPlanted { tree, .. } => {
                self.address(&self.tree_scope(*tree), RoadmapType::Meta, &meta)
            }
            Change::StepRevived { tree, step }
            | Change::StepEnded { tree, step }
            | Change::BranchWritten { tree, step, .. }
            | Change::StepRecoloured { tree, step, .. } => {
                let id = RecordId::named(step.as_str());
                self.address(&self.tree_scope(*tree), RoadmapType::Node, &id)
            }
            Change::KindRevived { tree, kind } | Change::KindRecoloured { tree, kind, .. } => {
                let id = RecordId::named(kind.as_str());
                self.address(&self.tree_scope(*tree), RoadmapType::Kind, &id)
            }
            Change::KindPlanted { tree, kind } => {
                let id = RecordId::named(kind.id().as_str());
                self.address(&self.tree_scope(*tree), RoadmapType::Kind, &id)
            }
            Change::RoadmapEnded { tree } | Change::RoadmapPlanted { tree, .. } => {
                self.address(account, RoadmapType::Tree, &RecordId::named(&tree.text()))
            }
            Change::ThreadEnded { thread } => {
                let id = RecordId::named(thread.as_str());
                self.address(account, RoadmapType::CoachThread, &id)
            }
            Change::MessageEnded { message } => {
                let id = RecordId::named(message.as_str());
                self.address(account, RoadmapType::CoachMessage, &id)
            }
            Change::ProposalEnded { proposal } => {
                let id = RecordId::named(proposal.as_str());
                self.address(account, RoadmapType::CoachProposal, &id)
            }
            Change::WriteFateEnded { write_fate } => {
                let id = RecordId::named(write_fate.as_str());
                self.address(account, RoadmapType::CoachWriteFate, &id)
            }
        }
    }

    // One change written onto its record's delta, at the server stamp.
    pub fn written(&self, delta: ServerDelta, change: &Change) -> ServerDelta {
        let text = |value: &str| Json::String(value.into());
        let registers: Vec<(RoadmapType, &'static str, Json)> = match change {
            Change::ReachWritten { reach, .. } => {
                vec![(RoadmapType::Meta, "reach", text(reach.name()))]
            }
            Change::GuideOwned { .. } => {
                vec![(RoadmapType::Meta, "guideInherited", Json::Bool(false))]
            }
            Change::MetaPlanted {
                root,
                place,
                depth,
                reach,
                ..
            } => vec![
                (RoadmapType::Meta, "root", text(&root.text())),
                (RoadmapType::Meta, "parent", self.place(place)),
                (
                    RoadmapType::Meta,
                    "depth",
                    Json::Number(Number::count(*depth as u64)),
                ),
                (RoadmapType::Meta, "reach", text(reach.name())),
            ],
            Change::RoadmapPlanted { place, .. } => {
                vec![(RoadmapType::Tree, "parent", self.place(place))]
            }
            Change::KindPlanted { kind, .. } => vec![
                (RoadmapType::Kind, "hue", text(kind.hue().name())),
                (RoadmapType::Kind, "label", text(kind.label())),
                (RoadmapType::Kind, "description", text(kind.description())),
                (RoadmapType::Kind, "ord", text(kind.ord().as_str())),
            ],
            Change::BranchWritten { branch, .. } => {
                let branch = branch.map_or(Json::Null, |tree| text(&tree.text()));
                vec![(RoadmapType::Node, "branch", branch)]
            }
            Change::KindRecoloured { hue, .. } => {
                vec![(RoadmapType::Kind, "hue", text(hue.name()))]
            }
            Change::StepRecoloured { hue, .. } => {
                vec![(RoadmapType::Node, "color", text(hue.name()))]
            }
            Change::StepRevived { .. }
            | Change::KindRevived { .. }
            | Change::StepEnded { .. }
            | Change::RoadmapEnded { .. }
            | Change::ThreadEnded { .. }
            | Change::MessageEnded { .. }
            | Change::ProposalEnded { .. }
            | Change::WriteFateEnded { .. } => Vec::new(),
        };

        let delta = match change {
            Change::StepRevived { .. } | Change::KindRevived { .. } => {
                delta.with_life(LifeState::Alive, WriteStamp::Minted)
            }
            Change::RoadmapPlanted { .. } | Change::KindPlanted { .. } => {
                delta.with_born(WriteStamp::Minted).with_life(LifeState::Alive, WriteStamp::Minted)
            }
            Change::StepEnded { .. }
            | Change::RoadmapEnded { .. }
            | Change::ThreadEnded { .. }
            | Change::MessageEnded { .. }
            | Change::ProposalEnded { .. }
            | Change::WriteFateEnded { .. } => delta.with_life(LifeState::Dead, WriteStamp::Minted),
            Change::ReachWritten { .. }
            | Change::GuideOwned { .. }
            | Change::MetaPlanted { .. }
            | Change::BranchWritten { .. }
            | Change::KindRecoloured { .. }
            | Change::StepRecoloured { .. } => delta,
        };

        registers.into_iter().fold(delta, |delta, (roadmap_type, name, value)| {
            let field = self.field(roadmap_type, name);
            let Ok(delta) = delta.with_register(field, value, WriteStamp::Minted) else {
                unreachable!("the codec writes each type's own registers");
            };
            delta
        })
    }

    pub fn roadmap_type_id(&self, type_id: TypeId) -> RoadmapType {
        let Some(roadmap_type) = self.by_id.get(&type_id) else {
            unreachable!("the codec addresses only the registry's types");
        };
        *roadmap_type
    }

    fn value<'r, R: Registers>(
        &self,
        registers: &'r R,
        roadmap_type: RoadmapType,
        name: &'static str,
    ) -> Option<&'r Json> {
        registers.value(self.field(roadmap_type, name))
    }

    fn tree_value(
        &self,
        address: &RowAddress,
        field: &'static str,
        value: &Json,
    ) -> Result<TreeId, CodecError> {
        let tree = value.as_str().and_then(|text| TreeId::new(text).ok());
        tree.ok_or_else(|| CodecError::new(address.clone(), field, Some(value)))
    }

    fn text<R: Registers>(
        &self,
        address: &RowAddress,
        registers: &R,
        roadmap_type: RoadmapType,
        name: &'static str,
    ) -> Result<String, CodecError> {
        match self.value(registers, roadmap_type, name) {
            None => Ok(String::new()),
            Some(Json::String(text)) => Ok(text.to_string()),
            Some(value) => Err(CodecError::new(address.clone(), name, Some(value))),
        }
    }

    fn visibility<R: Registers>(
        &self,
        address: &RowAddress,
        registers: &R,
        roadmap_type: RoadmapType,
        name: &'static str,
    ) -> Result<Visibility, CodecError> {
        match self.value(registers, roadmap_type, name).map(|value| (value, value.as_str())) {
            None => Ok(Visibility::Private),
            Some((_, Some("private"))) => Ok(Visibility::Private),
            Some((_, Some("public"))) => Ok(Visibility::Public),
            Some((value, _)) => Err(CodecError::new(address.clone(), name, Some(value))),
        }
    }

    // A hue as written; none where it is unset.
    fn hue<R: Registers>(
        &self,
        address: &RowAddress,
        registers: &R,
        roadmap_type: RoadmapType,
        name: &'static str,
    ) -> Result<Option<Hue>, CodecError> {
        let Some(value) = self.value(registers, roadmap_type, name) else {
            return Ok(None);
        };
        let hue = Hue::palette().into_iter().find(|hue| Some(hue.name()) == value.as_str());
        let hue = hue.ok_or_else(|| CodecError::new(address.clone(), name, Some(value)))?;
        Ok(Some(hue))
    }

    // An order key as written; the unset key where none is, as a record written before keys were may hold.
    fn ord<R: Registers>(
        &self,
        address: &RowAddress,
        registers: &R,
        roadmap_type: RoadmapType,
    ) -> Result<FracKey, CodecError> {
        match self.value(registers, roadmap_type, "ord") {
            None => Ok(FracKey::unset()),
            Some(Json::String(ord)) => Ok(FracKey::new(ord)),
            Some(value) => Err(CodecError::new(address.clone(), "ord", Some(value))),
        }
    }

    fn domain_stamp(&self, stamp: &Stamp) -> DomainStamp {
        DomainStamp::new(stamp.ms(), stamp.counter(), stamp.actor().as_str())
    }

    fn record_stamp(&self, stamp: Option<Stamp>) -> RecordStamp {
        match stamp {
            Some(stamp) => RecordStamp::Minted(self.domain_stamp(&stamp)),
            None => RecordStamp::Unstamped,
        }
    }

    fn parent<R: Registers>(
        &self,
        address: &RowAddress,
        registers: &R,
        roadmap_type: RoadmapType,
    ) -> Result<Option<Parent>, CodecError> {
        let value = self.value(registers, roadmap_type, "parent");
        let Some(place) = value.filter(|value| !matches!(value, Json::Null)) else {
            return Ok(None);
        };
        let tree = place.get("tree").and_then(Json::as_str).and_then(|text| TreeId::new(text).ok());
        let step = place.get("step").and_then(Json::as_str).and_then(|text| StepId::new(text).ok());
        let (Some(tree), Some(step)) = (tree, step) else {
            return Err(CodecError::new(address.clone(), "parent", Some(place)));
        };
        Ok(Some(Parent::new(tree, step)))
    }

    fn place(&self, parent: &Parent) -> Json {
        ObjectBuilder::new()
            .str("tree", &parent.tree().text())
            .str("step", parent.step().as_str())
            .object()
    }

    pub fn minted<I, E>(
        &self,
        address: &RowAddress,
        parse: fn(&str) -> Result<I, E>,
    ) -> Result<I, CodecError> {
        let id = address.key().id().to_json();
        let parsed = id.as_str().and_then(|text| parse(text).ok());
        parsed.ok_or_else(|| CodecError::new(address.clone(), "id", Some(&id)))
    }
}

#[cfg(test)]
mod tests {
    use std::slice;

    use domain::ids::StepId;
    use sync_core::jcs::Canonical;

    use crate::binding::RoadmapBinding;

    use super::*;

    fn encoded(
        binding: &RoadmapBinding,
        codec: &RecordCodec,
        changes: &[Change],
        stored: &[(&ScopeKey, &str)],
    ) -> Vec<String> {
        let mut stamps = StoredStamps::new();
        for (scope, row) in stored {
            let row =
                Row::decode(binding.registry(), &Json::parse(row.as_bytes()).unwrap()).unwrap();
            stamps.keep(scope, &row);
        }

        let account = codec.account_scope(&AccountId::new("A").unwrap());
        let effects = codec.encode(&Changes::new(changes.to_vec()), &account, &stamps);
        let deltas = effects.deltas().iter().flat_map(|(scope, deltas)| {
            deltas.iter().map(move |delta| {
                format!(
                    "{} {}",
                    scope.as_str(),
                    Canonical::new(&delta.to_json()).as_str()
                )
            })
        });
        deltas.collect()
    }

    #[test]
    fn a_register_written_on_a_dead_step_keeps_its_stored_life_and_a_revival_does_not() {
        let binding = RoadmapBinding::new().unwrap();
        let codec = RecordCodec::new(binding.registry()).unwrap();
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let scope = codec.tree_scope(tree);
        let dead = r#"{"t":"node","id":"basics","born":"1000:0:r_aaaaaaaaaaaa","life":["dead","1500:0:r_aaaaaaaaaaaa"],
            "f":{"branch":["t_0000000000000002","1200:0:srv"]},"seq":2,"rc":100,"ru":200}"#;
        let cleared = Change::BranchWritten {
            tree,
            step: StepId::new("basics").unwrap(),
            branch: None,
        };
        let revived = Change::StepRevived {
            tree,
            step: StepId::new("basics").unwrap(),
        };

        let kept = encoded(
            &binding,
            &codec,
            slice::from_ref(&cleared),
            &[(&scope, dead)],
        );
        let brought_back = encoded(&binding, &codec, &[cleared, revived], &[(&scope, dead)]);

        assert_eq!(
            kept,
            [
                r#"tree:t_0000000000000001 {"born":"1000:0:r_aaaaaaaaaaaa","f":{"branch":[null,null]},"id":"basics","life":["dead","1500:0:r_aaaaaaaaaaaa"],"t":"node"}"#
            ]
        );
        assert_eq!(
            brought_back,
            [
                r#"tree:t_0000000000000001 {"born":"1000:0:r_aaaaaaaaaaaa","f":{"branch":[null,null]},"id":"basics","life":["alive",null],"t":"node"}"#
            ]
        );
    }

    #[test]
    fn a_planted_subtree_encodes_its_record_and_meta_at_the_server_stamp() {
        let binding = RoadmapBinding::new().unwrap();
        let codec = RecordCodec::new(binding.registry()).unwrap();
        let holder = TreeId::new("t_0000000000000001").unwrap();
        let subtree = TreeId::new("t_0000000000000002").unwrap();
        let place = Parent::new(holder, StepId::new("basics").unwrap());
        let planted = [
            Change::RoadmapPlanted {
                tree: subtree,
                place: place.clone(),
            },
            Change::MetaPlanted {
                tree: subtree,
                root: holder,
                place,
                depth: 1,
                reach: Visibility::Public,
            },
        ];

        let deltas = encoded(&binding, &codec, &planted, &[]);

        assert_eq!(
            deltas,
            [
                r#"acct:A/roadmap {"born":null,"f":{"parent":[{"step":"basics","tree":"t_0000000000000001"},null]},"id":"t_0000000000000002","life":["alive",null],"t":"tree"}"#,
                r#"tree:t_0000000000000002 {"f":{"depth":[1,null],"parent":[{"step":"basics","tree":"t_0000000000000001"},null],"reach":["public",null],"root":["t_0000000000000001",null]},"id":"meta","t":"meta"}"#,
            ]
        );
    }

    #[test]
    fn an_unset_colour_and_order_stay_unset_where_a_written_colour_reads_as_written() {
        let binding = RoadmapBinding::new().unwrap();
        let codec = RecordCodec::new(binding.registry()).unwrap();
        let scope = codec.tree_scope(TreeId::new("t_0000000000000001").unwrap());
        let decoded = |row: &str| {
            let row =
                Row::decode(binding.registry(), &Json::parse(row.as_bytes()).unwrap()).unwrap();
            let address = codec.address(&scope, RoadmapType::Node, row.id());
            let step = codec.step(&address, row.record().lattices()).unwrap();
            (step.written_color(), step.color(), step.ord().clone())
        };

        let unset = decoded(
            r#"{"t":"node","id":"basics","life":["alive","1000:0:r_aaaaaaaaaaaa"],"seq":1,"rc":1,"ru":1}"#,
        );
        let written = decoded(
            r#"{"t":"node","id":"basics","life":["alive","1000:0:r_aaaaaaaaaaaa"],"f":{"color":["plum","1000:0:r_aaaaaaaaaaaa"],"ord":["a0","1000:0:r_aaaaaaaaaaaa"]},"seq":1,"rc":1,"ru":1}"#,
        );

        assert_eq!(unset, (None, Hue::Terracotta, FracKey::unset()));
        assert_eq!(written, (Some(Hue::Plum), Hue::Plum, FracKey::new("a0")));
    }
}
