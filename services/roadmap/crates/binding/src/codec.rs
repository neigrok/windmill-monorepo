use std::collections::BTreeMap;
use std::sync::Arc;

use domain::changes::{Change, Changes};
use domain::coach::{CoachMessage, CoachProposal, CoachThread, CoachWriteFate, MessageState};
use domain::ids::{KindId, MessageId, ProposalId, StepId, ThreadId, TreeId, WriteFateId};
use domain::intent::{
    MessageRegister, MetaRegister, OverlayRecord, StepRegister, TreeRegister, Write,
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
use sync_server::ports::product::{Effects, IntentDelta, ServerDelta, WriteStamp};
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

// The born stamps of the rows an admission read, so a death it writes carries the record's own.
#[derive(Default)]
pub struct Borns {
    stamps: BTreeMap<RowAddress, Stamp>,
}

impl Borns {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn keep(&mut self, scope: &ScopeKey, row: &Row) {
        let Some(born) = row.record().lattices().born() else {
            return;
        };
        let key = RecordKey::new(row.record().type_decl().id(), row.id().clone());
        self.stamps.insert(RowAddress::new(scope.clone(), key), born.stamp());
    }

    pub fn born(&self, address: &RowAddress) -> Option<Stamp> {
        self.stamps.get(address).copied()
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

    pub fn field(&self, roadmap_type: RoadmapType, name: &'static str) -> &FieldDecl {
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

    // The domain's tree of an engine's tree scope, or its overlay's.
    pub fn place_tree(&self, scope: &ScopeKey) -> Option<TreeId> {
        let tree = match scope.place() {
            ScopePlace::Tree(tree) | ScopePlace::Overlay { tree, .. } => tree,
            ScopePlace::Product { .. } => return None,
        };
        TreeId::new(tree.as_str()).ok()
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
            .map(|stamp| domain_stamp(&stamp));
        let guide_inherited = self.value(registers, RoadmapType::Meta, "guideInherited");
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
            .with_guide_inherited(guide_inherited.and_then(Json::as_bool).unwrap_or(false))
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

        let ord = self.value(registers, RoadmapType::Node, "ord").and_then(Json::as_str);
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
                let set_at = record_stamp(registers.stamp(branch_field));
                Some(Branch::new(
                    self.tree_value(address, "branch", tree)?,
                    set_at,
                ))
            }
        };

        let born = record_stamp(registers.born());
        let step = Step::new(
            self.step_id(address)?,
            born,
            domain::ids::FracKey::new(ord.unwrap_or("")),
        )
        .with_label(text("label")?)
        .with_icon(text("icon")?)
        .with_color(self.hue(address, registers, RoadmapType::Node, "color")?)
        .with_status(status)
        .with_description(text("description")?)
        .with_links(links)
        .with_branch(branch);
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
        let ord = self.value(registers, RoadmapType::Kind, "ord").and_then(Json::as_str);
        let text = |name: &'static str| self.text(address, registers, RoadmapType::Kind, name);

        let born = record_stamp(registers.born());
        let kind = Kind::new(kind_id, born, domain::ids::FracKey::new(ord.unwrap_or("")))
            .with_hue(self.hue(address, registers, RoadmapType::Kind, "hue")?)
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

        let set_at = record_stamp(registers.stamp(opens_field));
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
            Some(_) => vec![domain::intent::KindRegister::Life],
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

    // The domain's consequences as the server's deltas, each in its scope; a death carries the record's born.
    pub fn encode(
        &self,
        changes: &Changes,
        account: &ScopeKey,
        borns: &Borns,
    ) -> Effects<ServerDelta> {
        let mut effects = Effects::new();
        for change in changes.changes() {
            let (scope, delta) = match change {
                Change::ReachWritten { tree, reach } => {
                    let reach = Json::String(visibility_name(*reach).into());
                    (self.tree_scope(*tree), self.meta_register("reach", reach))
                }
                Change::GuideOwned { tree } => {
                    let owned = Json::Bool(false);
                    (
                        self.tree_scope(*tree),
                        self.meta_register("guideInherited", owned),
                    )
                }
                Change::StepRevived { tree, step } => {
                    let scope = self.tree_scope(*tree);
                    let id = RecordId::named(step.as_str());
                    (
                        scope.clone(),
                        self.life(&scope, RoadmapType::Node, id, LifeState::Alive, borns),
                    )
                }
                Change::KindRevived { tree, kind } => {
                    let scope = self.tree_scope(*tree);
                    let id = RecordId::named(kind.as_str());
                    (
                        scope.clone(),
                        self.life(&scope, RoadmapType::Kind, id, LifeState::Alive, borns),
                    )
                }
                Change::StepEnded { tree, step } => {
                    let scope = self.tree_scope(*tree);
                    let id = RecordId::named(step.as_str());
                    (
                        scope.clone(),
                        self.life(&scope, RoadmapType::Node, id, LifeState::Dead, borns),
                    )
                }
                Change::SubtreeEnded { tree } => {
                    let id = RecordId::named(&tree.text());
                    let delta = self.life(account, RoadmapType::Tree, id, LifeState::Dead, borns);
                    (account.clone(), delta)
                }
                Change::ThreadEnded { thread } => {
                    let id = RecordId::named(thread.as_str());
                    let delta = self.life(
                        account,
                        RoadmapType::CoachThread,
                        id,
                        LifeState::Dead,
                        borns,
                    );
                    (account.clone(), delta)
                }
                Change::MessageEnded { message } => {
                    let id = RecordId::named(message.as_str());
                    let delta = self.life(
                        account,
                        RoadmapType::CoachMessage,
                        id,
                        LifeState::Dead,
                        borns,
                    );
                    (account.clone(), delta)
                }
                Change::ProposalEnded { proposal } => {
                    let id = RecordId::named(proposal.as_str());
                    let delta = self.life(
                        account,
                        RoadmapType::CoachProposal,
                        id,
                        LifeState::Dead,
                        borns,
                    );
                    (account.clone(), delta)
                }
                Change::WriteFateEnded { write_fate } => {
                    let id = RecordId::named(write_fate.as_str());
                    let delta = self.life(
                        account,
                        RoadmapType::CoachWriteFate,
                        id,
                        LifeState::Dead,
                        borns,
                    );
                    (account.clone(), delta)
                }
            };
            effects.push(scope, delta);
        }
        effects
    }

    // A server write to a stored record, carrying the record's born.
    pub fn existing(&self, roadmap_type: RoadmapType, row: &Row) -> ServerDelta {
        let delta = ServerDelta::new(Arc::clone(self.type_decl(roadmap_type)), row.id().clone());
        match row.record().lattices().born() {
            Some(born) => delta.with_born(WriteStamp::Carried(born.stamp())),
            None => delta,
        }
    }

    // A kind the server plants, every register at the server stamp.
    pub fn planted_kind(&self, kind: &Kind) -> ServerDelta {
        let id = RecordId::named(kind.id().as_str());
        let planted = ServerDelta::new(Arc::clone(self.type_decl(RoadmapType::Kind)), id)
            .with_born(WriteStamp::Minted)
            .with_life(LifeState::Alive, WriteStamp::Minted);
        let registers = [
            ("hue", Json::String(kind.hue().name().into())),
            ("label", Json::String(kind.label().into())),
            ("description", Json::String(kind.description().into())),
            ("ord", Json::String(kind.ord().as_str().into())),
        ];
        registers.into_iter().fold(planted, |planted, (name, value)| {
            let field = self.field(RoadmapType::Kind, name);
            let Ok(planted) = planted.with_register(field, value, WriteStamp::Minted) else {
                unreachable!("the field is one of kind's own registers");
            };
            planted
        })
    }

    // A server write of one register of a type's own, at the server stamp.
    pub fn register(
        &self,
        delta: ServerDelta,
        roadmap_type: RoadmapType,
        name: &'static str,
        value: Json,
    ) -> ServerDelta {
        let field = self.field(roadmap_type, name);
        let Ok(delta) = delta.with_register(field, value, WriteStamp::Minted) else {
            unreachable!("the field is one of the type's own registers");
        };
        delta
    }

    // A server write of one of meta's own registers, at the server stamp.
    pub fn meta_register(&self, name: &'static str, value: Json) -> ServerDelta {
        let meta = ServerDelta::new(
            Arc::clone(self.type_decl(RoadmapType::Meta)),
            RecordId::named("meta"),
        );
        let field = self.field(RoadmapType::Meta, name);
        let Ok(delta) = meta.with_register(field, value, WriteStamp::Minted) else {
            unreachable!("the field is one of meta's own registers");
        };
        delta
    }

    // A life written at the server stamp, the record's stored born beside it where it has one.
    pub fn life(
        &self,
        scope: &ScopeKey,
        roadmap_type: RoadmapType,
        id: RecordId,
        state: LifeState,
        borns: &Borns,
    ) -> ServerDelta {
        let address = self.address(scope, roadmap_type, &id);
        let delta = ServerDelta::new(Arc::clone(self.type_decl(roadmap_type)), id);
        let delta = match borns.born(&address) {
            Some(born) => delta.with_born(WriteStamp::Carried(born)),
            None => delta,
        };
        delta.with_life(state, WriteStamp::Minted)
    }

    pub fn value<'r, R: Registers>(
        &self,
        registers: &'r R,
        roadmap_type: RoadmapType,
        name: &'static str,
    ) -> Option<&'r Json> {
        registers.value(self.field(roadmap_type, name))
    }

    pub fn tree_value(
        &self,
        address: &RowAddress,
        field: &'static str,
        value: &Json,
    ) -> Result<TreeId, CodecError> {
        let tree = value.as_str().and_then(|text| TreeId::new(text).ok());
        tree.ok_or_else(|| CodecError::new(address.clone(), field, Some(value)))
    }

    pub fn text<R: Registers>(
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

    pub fn visibility<R: Registers>(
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

    pub fn hue<R: Registers>(
        &self,
        address: &RowAddress,
        registers: &R,
        roadmap_type: RoadmapType,
        name: &'static str,
    ) -> Result<Hue, CodecError> {
        let Some(value) = self.value(registers, roadmap_type, name) else {
            return Ok(Hue::UNNAMED);
        };
        let hue = Hue::palette().into_iter().find(|hue| Some(hue.name()) == value.as_str());
        hue.ok_or_else(|| CodecError::new(address.clone(), name, Some(value)))
    }

    pub fn parent<R: Registers>(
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

    pub fn place(&self, parent: &Parent) -> Json {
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

pub fn visibility_name(visibility: Visibility) -> &'static str {
    match visibility {
        Visibility::Private => "private",
        Visibility::Public => "public",
    }
}

pub fn domain_stamp(stamp: &Stamp) -> DomainStamp {
    DomainStamp::new(stamp.ms(), stamp.counter(), stamp.actor().as_str())
}

pub fn record_stamp(stamp: Option<Stamp>) -> RecordStamp {
    match stamp {
        Some(stamp) => RecordStamp::Minted(domain_stamp(&stamp)),
        None => RecordStamp::Unstamped,
    }
}
