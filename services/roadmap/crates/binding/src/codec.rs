use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use domain::changes::{Change, Changes};
use domain::coach::{
    CoachMessage, CoachProposal, CoachThread, CoachWriteFate, MessageRole, MessageState, Payload,
    ProposalState, WriteFateKind,
};
use domain::commands::inverses::Proof;
use domain::folders::{Folder, FolderName};
use domain::ids::{
    AccountId as DomainAccount, FolderId, FracKey, KindId, MessageId, ProposalId, ReplicaId,
    StepId, StepLinkId, SubtaskId, ThreadId, TreeId, WriteFateId,
};
use domain::intent::{
    AccountWrites, FolderRegister, KindRegister, MessageRegister, MetaRegister, OverlayRecord,
    OverlayWrites, PointerRegister, RoadmapWrites, StepRegister, TreeRegister, Write,
};
use domain::records::{
    Branch, Edge, Hue, Kind, Life, Link, Mark, MarkStatus, Meta, Parent, Pointer, Step, StepLink,
    StepNote, Subtask, Tree, Visibility,
};
use domain::time::{EpochMillis, RecordStamp, Stamp as DomainStamp};
use sync_core::declarations::fields::FieldDecl;
use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::TypeDecl;
use sync_core::delta::{Delta, TextBase, TextWrite};
use sync_core::digest::RegistryFingerprint;
use sync_core::id::{
    AccountId, ProductName, RecordId, RecordKey, ScopeKey, ScopePlace, TreeId as ScopeTree, TypeId,
};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::number::Number;
use sync_core::record::{Born, LifeState, Record, Text};
use sync_core::row::Row;
use sync_core::seq::Seq;
use sync_core::stamp::{Actor, Stamp};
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

    // Every field of the type, each resolved when the codec is built.
    pub fn fields(self) -> &'static [&'static str] {
        match self {
            RoadmapType::Tree => &["parent", "folder"],
            RoadmapType::Folder => &["name", "guide"],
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
            RoadmapType::Edge => &[],
            RoadmapType::Kind => &["hue", "label", "description", "ord"],
            RoadmapType::Progress => &["mark"],
            RoadmapType::Pointer => &["opens"],
            RoadmapType::Subtask => &["step", "label", "done", "ord"],
            RoadmapType::StepLink => &["step", "url", "title", "ord"],
            RoadmapType::StepNote => &["text"],
            RoadmapType::CoachThread => &["treeId", "stepId", "title"],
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
            RoadmapType::CoachProposal => &[
                "treeId",
                "threadId",
                "messageId",
                "base",
                "changes",
                "state",
                "undone",
            ],
            RoadmapType::CoachWriteFate => &["messageId", "receipt", "fate", "code"],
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

// How the store finds the records a link names: by a ref through its index, or as children under their parent.
#[derive(Clone, Copy, Debug)]
pub enum LinkRead {
    ByRef,
    Children,
}

// The links roadmap reads records by, each one the store finds rows through, so no read walks a scope.
#[derive(Clone, Copy, Debug)]
pub enum RoadmapLink {
    PointerOpens,
    ThreadTree,
    ProposalTree,
    ProposalThread,
    MessageThread,
    WriteFateMessage,
}

impl RoadmapLink {
    pub const ALL: [RoadmapLink; 6] = [
        RoadmapLink::PointerOpens,
        RoadmapLink::ThreadTree,
        RoadmapLink::ProposalTree,
        RoadmapLink::ProposalThread,
        RoadmapLink::MessageThread,
        RoadmapLink::WriteFateMessage,
    ];

    pub fn roadmap_type(self) -> RoadmapType {
        match self {
            RoadmapLink::PointerOpens => RoadmapType::Pointer,
            RoadmapLink::ThreadTree => RoadmapType::CoachThread,
            RoadmapLink::ProposalTree | RoadmapLink::ProposalThread => RoadmapType::CoachProposal,
            RoadmapLink::MessageThread => RoadmapType::CoachMessage,
            RoadmapLink::WriteFateMessage => RoadmapType::CoachWriteFate,
        }
    }

    pub fn field(self) -> &'static str {
        match self {
            RoadmapLink::PointerOpens => "opens",
            RoadmapLink::ThreadTree | RoadmapLink::ProposalTree => "treeId",
            RoadmapLink::ProposalThread | RoadmapLink::MessageThread => "threadId",
            RoadmapLink::WriteFateMessage => "messageId",
        }
    }

    pub fn target(self) -> RoadmapType {
        match self {
            RoadmapLink::PointerOpens | RoadmapLink::ThreadTree | RoadmapLink::ProposalTree => {
                RoadmapType::Tree
            }
            RoadmapLink::ProposalThread | RoadmapLink::MessageThread => RoadmapType::CoachThread,
            RoadmapLink::WriteFateMessage => RoadmapType::CoachMessage,
        }
    }

    pub fn read(self) -> LinkRead {
        match self {
            RoadmapLink::PointerOpens
            | RoadmapLink::ThreadTree
            | RoadmapLink::ProposalTree
            | RoadmapLink::ProposalThread => LinkRead::ByRef,
            RoadmapLink::MessageThread | RoadmapLink::WriteFateMessage => LinkRead::Children,
        }
    }

    // The store finds records by a ref off its type's parent and children only under it, each by its target's id.
    pub fn check(self, field: &FieldDecl, target: Option<RoadmapType>) -> Result<(), BindError> {
        let type_name = self.roadmap_type().name();
        match (self.read(), field.parent()) {
            (LinkRead::ByRef, true) => {
                return Err(BindError::RefParent {
                    type_name,
                    field: self.field(),
                });
            }
            (LinkRead::Children, false) => {
                return Err(BindError::NotParent {
                    type_name,
                    field: self.field(),
                });
            }
            (LinkRead::ByRef, false) | (LinkRead::Children, true) => {}
        }

        let Some(target) = target else {
            return Err(BindError::RefUndeclared {
                type_name,
                field: self.field(),
            });
        };

        if !field.kind().holds_ids() {
            return Err(BindError::RefKind {
                type_name,
                field: self.field(),
                kind: field.kind().name(),
            });
        }

        if target != self.target() {
            return Err(BindError::RefTarget {
                type_name,
                field: self.field(),
                expected: self.target().name(),
                named: target.name(),
            });
        }

        Ok(())
    }
}

// What a record holds or a delta writes, read alike: a stored row's record, a replica's delta or the server's.
pub trait Registers {
    fn value(&self, field: &FieldDecl) -> Option<&Json>;

    // The stamp the register stands at; none where it is unset or the server mints it.
    fn stamp(&self, field: &FieldDecl) -> Option<Stamp>;

    fn text(&self, field: &FieldDecl) -> Option<&str>;

    fn life(&self) -> Option<LifeState>;

    fn born(&self) -> Option<Stamp>;
}

impl Registers for Delta {
    fn value(&self, field: &FieldDecl) -> Option<&Json> {
        self.lattices().register(field).map(|register| register.value())
    }

    fn stamp(&self, field: &FieldDecl) -> Option<Stamp> {
        self.lattices().register(field).map(|register| register.stamp())
    }

    fn text(&self, field: &FieldDecl) -> Option<&str> {
        let mut texts = self.texts();
        let written = texts.find(|(decl, _)| decl.id() == field.id());
        written.map(|(_, write)| write.text())
    }

    fn life(&self) -> Option<LifeState> {
        self.lattices().life().map(|life| life.state())
    }

    fn born(&self) -> Option<Stamp> {
        self.lattices().born().map(|born| born.stamp())
    }
}

impl Registers for Record {
    fn value(&self, field: &FieldDecl) -> Option<&Json> {
        self.lattices().register(field).map(|register| register.value())
    }

    fn stamp(&self, field: &FieldDecl) -> Option<Stamp> {
        self.lattices().register(field).map(|register| register.stamp())
    }

    fn text(&self, field: &FieldDecl) -> Option<&str> {
        Record::text(self, field).map(Text::text)
    }

    fn life(&self) -> Option<LifeState> {
        self.lattices().life().map(|life| life.state())
    }

    fn born(&self) -> Option<Stamp> {
        self.lattices().born().map(|born| born.stamp())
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

    fn text(&self, field: &FieldDecl) -> Option<&str> {
        self.texts().get(&field.id()).map(TextWrite::text)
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

// Of each row an admission read: its born, which a server write carries, and its death, which a register write keeps.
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

// The one place that knows both shapes: engine records and deltas, and domain records and changes.
pub struct RecordCodec {
    registry: Arc<Registry>,
    types: BTreeMap<RoadmapType, Arc<TypeDecl>>,
    by_id: BTreeMap<TypeId, RoadmapType>,
    product: ProductName,
}

impl RecordCodec {
    pub fn new(registry: Arc<Registry>) -> Result<Self, BindError> {
        // Every type and field the registry holds is one the codec decodes, so no row it meets is of an unknown type.
        for decl in registry.types() {
            let named = RoadmapType::ALL.into_iter().find(|known| known.name() == decl.name());
            let Some(roadmap_type) = named else {
                return Err(BindError::UndecodedType(decl.name().into()));
            };
            for field in decl.fields() {
                if !roadmap_type.fields().contains(&field.name()) {
                    return Err(BindError::UndecodedField {
                        type_name: roadmap_type.name(),
                        field: field.name().into(),
                    });
                }
            }
        }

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
        let codec = Self {
            registry,
            types,
            by_id,
            product,
        };

        for link in RoadmapLink::ALL {
            let field = codec.field(link.roadmap_type(), link.field());
            let target = field.target().map(|target| codec.roadmap_type_id(target));
            link.check(field, target)?;
        }

        Ok(codec)
    }

    // The registry every declaration the codec holds was resolved under.
    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    pub fn registry_fingerprint(&self) -> RegistryFingerprint {
        self.registry.fingerprint()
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

    // A field roadmap reads its type's records by, which the store finds through its index.
    pub fn ref_field(&self, link: RoadmapLink) -> &FieldDecl {
        self.field(link.roadmap_type(), link.field())
    }

    // The type of the children found under a parent of its target type.
    pub fn child_type(&self, link: RoadmapLink) -> &Arc<TypeDecl> {
        self.type_decl(link.roadmap_type())
    }

    // The record ids refs to these trees hold.
    pub fn tree_record_ids(&self, trees: &BTreeSet<TreeId>) -> Vec<RecordId> {
        trees.iter().map(|tree| RecordId::named(&tree.text())).collect()
    }

    pub fn roadmap_type(&self, type_decl: &TypeDecl) -> RoadmapType {
        let Some(roadmap_type) = self.by_id.get(&type_decl.id()) else {
            unreachable!("the engine holds the types of the registry the binding was built with");
        };
        *roadmap_type
    }

    // The engine's id of a domain account; none for one the engine cannot name, which holds nothing.
    pub fn engine_account(&self, account: &DomainAccount) -> Option<AccountId> {
        AccountId::new(account.as_str()).ok()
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

    // The one meta a tree scope holds.
    pub fn meta_id(&self) -> RecordId {
        RecordId::named("meta")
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
                let id = folder.as_str().and_then(|text| FolderId::new(text).ok());
                Some(id.ok_or_else(|| CodecError::new(address.clone(), "folder", Some(folder)))?)
            }
        };

        let born = self.record_stamp(registers.born());
        let tree = Tree::new(self.tree_id(address)?, parent).with_born(born).with_folder(folder);
        Ok(tree.with_present(registers.life() != Some(LifeState::Dead)))
    }

    pub fn folder<R: Registers>(
        &self,
        address: &RowAddress,
        registers: &R,
    ) -> Result<Folder, CodecError> {
        let id = self.minted(address, FolderId::new)?;
        let name = self.required(address, registers, RoadmapType::Folder, "name")?;
        let Some(name) = name.as_str() else {
            return Err(CodecError::new(address.clone(), "name", Some(name)));
        };
        let guide = self.text(address, registers, RoadmapType::Folder, "guide")?;

        let born = self.record_stamp(registers.born());
        let folder = Folder::new(id, born, FolderName::new(name)).with_guide(guide);
        Ok(folder.with_present(registers.life() != Some(LifeState::Dead)))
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
        let step = Step::new(self.step_id(address)?, born)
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
        let step = match ord {
            Some(ord) => step.with_ord(ord),
            None => step,
        };
        Ok(step.with_present(registers.life() != Some(LifeState::Dead)))
    }

    pub fn edge<R: Registers>(
        &self,
        address: &RowAddress,
        registers: &R,
    ) -> Result<Edge, CodecError> {
        let id = address.key().id().to_json();
        let ends = id.as_array().map(|ends| {
            let end = |at: usize| {
                ends.get(at).and_then(Json::as_str).and_then(|text| StepId::new(text).ok())
            };
            (end(0), end(1), ends.len())
        });
        let Some((Some(from), Some(to), 2)) = ends else {
            return Err(CodecError::new(address.clone(), "id", Some(&id)));
        };

        let edge = Edge::new(from, to);
        Ok(edge.with_present(registers.life() != Some(LifeState::Dead)))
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
        let kind = Kind::new(kind_id, born)
            .with_hue(hue.unwrap_or(Hue::UNNAMED))
            .with_label(text("label")?)
            .with_description(text("description")?);
        let kind = match ord {
            Some(ord) => kind.with_ord(ord),
            None => kind,
        };
        Ok(kind.with_present(registers.life() != Some(LifeState::Dead)))
    }

    // A step's mark, unmarked where none is written.
    pub fn mark<R: Registers>(
        &self,
        address: &RowAddress,
        registers: &R,
    ) -> Result<Mark, CodecError> {
        let mark_field = self.field(RoadmapType::Progress, "mark");
        let set_at = self.record_stamp(registers.stamp(mark_field));
        let Some(value) = registers.value(mark_field) else {
            return Ok(Mark::new(
                self.step_id(address)?,
                MarkStatus::Unmarked,
                set_at,
            ));
        };

        let status = match value.get("status").and_then(Json::as_str) {
            Some("none") => MarkStatus::Unmarked,
            Some("complete") => MarkStatus::Complete,
            Some(_) | None => return Err(CodecError::new(address.clone(), "mark", Some(value))),
        };
        let Some(out_of_order) = value.get("outOfOrder").and_then(Json::as_bool) else {
            return Err(CodecError::new(address.clone(), "mark", Some(value)));
        };

        let mark = Mark::new(self.step_id(address)?, status, set_at);
        Ok(mark.with_out_of_order(out_of_order))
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

    pub fn subtask<R: Registers>(
        &self,
        address: &RowAddress,
        registers: &R,
    ) -> Result<Subtask, CodecError> {
        let id = self.minted(address, SubtaskId::new)?;
        let step = self.step_value(address, registers, RoadmapType::Subtask, "step")?;
        let label = self.text(address, registers, RoadmapType::Subtask, "label")?;
        let done = self.flag(address, registers, RoadmapType::Subtask, "done")?;
        let ord = self.ord(address, registers, RoadmapType::Subtask)?;

        let subtask = Subtask::new(id, step).with_label(label).with_done(done);
        let subtask = match ord {
            Some(ord) => subtask.with_ord(ord),
            None => subtask,
        };
        Ok(subtask.with_present(registers.life() != Some(LifeState::Dead)))
    }

    pub fn step_link<R: Registers>(
        &self,
        address: &RowAddress,
        registers: &R,
    ) -> Result<StepLink, CodecError> {
        let id = self.minted(address, StepLinkId::new)?;
        let step = self.step_value(address, registers, RoadmapType::StepLink, "step")?;
        let url = self.written_text(address, registers, RoadmapType::StepLink, "url")?;
        let title = self.text(address, registers, RoadmapType::StepLink, "title")?;
        let ord = self.ord(address, registers, RoadmapType::StepLink)?;

        let link = StepLink::new(id, step).with_url(url).with_title(title);
        let link = match ord {
            Some(ord) => link.with_ord(ord),
            None => link,
        };
        Ok(link.with_present(registers.life() != Some(LifeState::Dead)))
    }

    pub fn step_note<R: Registers>(
        &self,
        address: &RowAddress,
        registers: &R,
    ) -> Result<StepNote, CodecError> {
        let text = registers.text(self.field(RoadmapType::StepNote, "text"));
        Ok(StepNote::new(
            self.step_id(address)?,
            text.unwrap_or_default().to_owned(),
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
        let step = match self.value(registers, RoadmapType::CoachThread, "stepId") {
            None | Some(Json::Null) => None,
            Some(step) => {
                let parsed = step.as_str().and_then(|text| StepId::new(text).ok());
                Some(parsed.ok_or_else(|| CodecError::new(address.clone(), "stepId", Some(step)))?)
            }
        };
        let title = self.written_text(address, registers, RoadmapType::CoachThread, "title")?;

        let thread = CoachThread::new(id, tree).with_step(step).with_title(title);
        Ok(thread.with_present(registers.life() != Some(LifeState::Dead)))
    }

    pub fn message<R: Registers>(
        &self,
        address: &RowAddress,
        registers: &R,
    ) -> Result<CoachMessage, CodecError> {
        let id = self.minted(address, MessageId::new)?;
        let thread =
            match self.value(registers, RoadmapType::CoachMessage, "threadId") {
                None => None,
                Some(thread) => {
                    let parsed = thread.as_str().and_then(|text| ThreadId::new(text).ok());
                    Some(parsed.ok_or_else(|| {
                        CodecError::new(address.clone(), "threadId", Some(thread))
                    })?)
                }
            };
        let state = self.named(
            address,
            registers,
            RoadmapType::CoachMessage,
            "state",
            &MessageState::all(),
            MessageState::name,
        )?;
        let role = self.named(
            address,
            registers,
            RoadmapType::CoachMessage,
            "role",
            &MessageRole::all(),
            MessageRole::name,
        )?;
        let replica =
            self.written_text(address, registers, RoadmapType::CoachMessage, "replica")?;
        let text = self.written_text(address, registers, RoadmapType::CoachMessage, "text")?;
        let truncated = self.flag(address, registers, RoadmapType::CoachMessage, "truncated")?;
        let refusal =
            self.written_text(address, registers, RoadmapType::CoachMessage, "refusal")?;
        let proposal = match self.value(registers, RoadmapType::CoachMessage, "proposalId") {
            None | Some(Json::Null) => None,
            Some(proposal) => {
                let parsed = proposal.as_str().and_then(|text| ProposalId::new(text).ok());
                Some(parsed.ok_or_else(|| {
                    CodecError::new(address.clone(), "proposalId", Some(proposal))
                })?)
            }
        };
        let at = match self.value(registers, RoadmapType::CoachMessage, "at") {
            None => None,
            Some(at) => {
                let millis = at.as_number().and_then(Number::safe_count);
                Some(EpochMillis::new(millis.ok_or_else(|| {
                    CodecError::new(address.clone(), "at", Some(at))
                })?))
            }
        };
        let payload = |name: &'static str| self.payload(registers, RoadmapType::CoachMessage, name);

        let message = CoachMessage::new(id, thread, state.unwrap_or(MessageState::Running))
            .with_role(role)
            .with_replica(replica.as_deref().map(ReplicaId::new))
            .with_text(text)
            .with_truncated(truncated)
            .with_refusal(refusal)
            .with_calls(payload("calls"))
            .with_receipts(payload("receipts"))
            .with_proposal(proposal)
            .with_pictures(payload("pictures"))
            .with_at(at);
        Ok(message.with_present(registers.life() != Some(LifeState::Dead)))
    }

    pub fn proposal<R: Registers>(
        &self,
        address: &RowAddress,
        registers: &R,
    ) -> Result<CoachProposal, CodecError> {
        let id = self.minted(address, ProposalId::new)?;
        let thread =
            match self.value(registers, RoadmapType::CoachProposal, "threadId") {
                None => None,
                Some(thread) => {
                    let parsed = thread.as_str().and_then(|text| ThreadId::new(text).ok());
                    Some(parsed.ok_or_else(|| {
                        CodecError::new(address.clone(), "threadId", Some(thread))
                    })?)
                }
            };
        let tree = match self.value(registers, RoadmapType::CoachProposal, "treeId") {
            None => None,
            Some(tree) => Some(self.tree_value(address, "treeId", tree)?),
        };
        let message =
            match self.value(registers, RoadmapType::CoachProposal, "messageId") {
                None => None,
                Some(message) => {
                    let parsed = message.as_str().and_then(|text| MessageId::new(text).ok());
                    Some(parsed.ok_or_else(|| {
                        CodecError::new(address.clone(), "messageId", Some(message))
                    })?)
                }
            };
        let state = self.named(
            address,
            registers,
            RoadmapType::CoachProposal,
            "state",
            &ProposalState::all(),
            ProposalState::name,
        )?;
        let undone = self.flag(address, registers, RoadmapType::CoachProposal, "undone")?;
        let payload =
            |name: &'static str| self.payload(registers, RoadmapType::CoachProposal, name);

        let proposal = CoachProposal::new(id, thread, tree)
            .with_message(message)
            .with_base(payload("base"))
            .with_changes(payload("changes"))
            .with_state(state.unwrap_or(ProposalState::Pending))
            .with_undone(undone);
        Ok(proposal.with_present(registers.life() != Some(LifeState::Dead)))
    }

    pub fn write_fate<R: Registers>(
        &self,
        address: &RowAddress,
        registers: &R,
    ) -> Result<CoachWriteFate, CodecError> {
        let id = self.minted(address, WriteFateId::new)?;
        let message =
            match self.value(registers, RoadmapType::CoachWriteFate, "messageId") {
                None => None,
                Some(message) => {
                    let parsed = message.as_str().and_then(|text| MessageId::new(text).ok());
                    Some(parsed.ok_or_else(|| {
                        CodecError::new(address.clone(), "messageId", Some(message))
                    })?)
                }
            };
        let receipt =
            match self.value(registers, RoadmapType::CoachWriteFate, "receipt") {
                None => None,
                Some(receipt) => {
                    let count = receipt.as_number().and_then(Number::safe_count);
                    Some(count.ok_or_else(|| {
                        CodecError::new(address.clone(), "receipt", Some(receipt))
                    })?)
                }
            };
        let fate = self.named(
            address,
            registers,
            RoadmapType::CoachWriteFate,
            "fate",
            &WriteFateKind::all(),
            WriteFateKind::name,
        )?;
        let code = self.written_text(address, registers, RoadmapType::CoachWriteFate, "code")?;

        let write_fate =
            CoachWriteFate::new(id, message).with_receipt(receipt).with_fate(fate).with_code(code);
        Ok(write_fate.with_present(registers.life() != Some(LifeState::Dead)))
    }

    pub fn tree_delta(&self, tree: &Tree) -> ServerDelta {
        let delta = self.new_delta(RoadmapType::Tree, RecordId::named(&tree.id().text()));
        let delta = delta.with_born(self.write_stamp(tree.born()));
        let parent = tree.parent().map_or(Json::Null, |parent| self.place(parent));
        let folder = tree.folder().map_or(Json::Null, |folder| Json::String(folder.text().into()));

        let delta = self.registered(
            delta,
            RoadmapType::Tree,
            vec![
                ("parent", parent, WriteStamp::Minted),
                ("folder", folder, WriteStamp::Minted),
            ],
        );
        self.lived(delta, tree.present())
    }

    pub fn folder_delta(&self, folder: &Folder) -> ServerDelta {
        let delta = self.new_delta(RoadmapType::Folder, RecordId::named(&folder.id().text()));
        let delta = delta.with_born(self.write_stamp(folder.born()));
        let text = |value: &str| Json::String(value.into());

        let delta = self.registered(
            delta,
            RoadmapType::Folder,
            vec![
                ("name", text(folder.name().text()), WriteStamp::Minted),
                ("guide", text(folder.guide()), WriteStamp::Minted),
            ],
        );
        self.lived(delta, folder.present())
    }

    pub fn meta_delta(&self, meta: &Meta) -> ServerDelta {
        let delta = self.new_delta(RoadmapType::Meta, self.meta_id());
        let text = |value: &str| Json::String(value.into());
        let guide_at = match meta.guide_set_at() {
            Some(stamp) => WriteStamp::Carried(self.wire_stamp(stamp)),
            None => WriteStamp::Minted,
        };
        let parent = meta.parent().map_or(Json::Null, |parent| self.place(parent));
        let depth = Json::Number(Number::count(meta.depth() as u64));

        let mut registers = vec![
            ("title", text(meta.title()), WriteStamp::Minted),
            ("guide", text(meta.guide()), guide_at),
            (
                "guideInherited",
                Json::Bool(meta.guide_inherited()),
                WriteStamp::Minted,
            ),
            (
                "visibility",
                text(meta.visibility().name()),
                WriteStamp::Minted,
            ),
            ("reach", text(meta.reach().name()), WriteStamp::Minted),
            ("parent", parent, WriteStamp::Minted),
            ("depth", depth, WriteStamp::Minted),
        ];
        if let Some(root) = meta.root() {
            registers.push(("root", text(&root.text()), WriteStamp::Minted));
        }
        if let Some(source) = meta.forked_from() {
            registers.push(("forkedFrom", text(&source.text()), WriteStamp::Minted));
        }
        self.registered(delta, RoadmapType::Meta, registers)
    }

    pub fn step_delta(&self, step: &Step) -> ServerDelta {
        let delta = self.new_delta(RoadmapType::Node, RecordId::named(step.id().as_str()));
        let delta = delta.with_born(self.write_stamp(step.born()));
        let text = |value: &str| Json::String(value.into());
        let status = match step.status() {
            None => Json::Null,
            Some(MarkStatus::Unmarked) => text("none"),
            Some(MarkStatus::Complete) => text("complete"),
        };
        let links = step.links().iter().map(|link| {
            ObjectBuilder::new().str("url", link.url()).str("label", link.label()).object()
        });
        let (branch, branch_at) = match step.branch() {
            None => (Json::Null, WriteStamp::Minted),
            Some(branch) => (
                text(&branch.tree().text()),
                self.write_stamp(branch.set_at()),
            ),
        };

        let mut registers = vec![
            ("label", text(step.label()), WriteStamp::Minted),
            ("icon", text(step.icon()), WriteStamp::Minted),
            ("status", status, WriteStamp::Minted),
            ("description", text(step.description()), WriteStamp::Minted),
            ("links", Json::Array(links.collect()), WriteStamp::Minted),
            ("branch", branch, branch_at),
        ];
        if let Some(color) = step.written_color() {
            registers.push(("color", text(color.name()), WriteStamp::Minted));
        }
        if let Some(ord) = step.ord() {
            registers.push(("ord", text(ord.as_str()), WriteStamp::Minted));
        }
        let delta = self.registered(delta, RoadmapType::Node, registers);
        self.lived(delta, step.present())
    }

    pub fn edge_delta(&self, edge: &Edge) -> ServerDelta {
        let ends = [edge.from(), edge.to()].map(|end| Json::String(end.as_str().into()));
        let Ok(id) = RecordId::new(&Json::Array(ends.into())) else {
            unreachable!("an edge is keyed by its two step ids");
        };

        let delta = self.new_delta(RoadmapType::Edge, id);
        self.lived(delta, edge.present())
    }

    pub fn kind_delta(&self, kind: &Kind) -> ServerDelta {
        let delta = self.new_delta(RoadmapType::Kind, RecordId::named(kind.id().as_str()));
        let delta = delta.with_born(self.write_stamp(kind.born()));
        let text = |value: &str| Json::String(value.into());

        let mut registers = vec![
            ("hue", text(kind.hue().name()), WriteStamp::Minted),
            ("label", text(kind.label()), WriteStamp::Minted),
            ("description", text(kind.description()), WriteStamp::Minted),
        ];
        if let Some(ord) = kind.ord() {
            registers.push(("ord", text(ord.as_str()), WriteStamp::Minted));
        }
        let delta = self.registered(delta, RoadmapType::Kind, registers);
        self.lived(delta, kind.present())
    }

    pub fn mark_delta(&self, mark: &Mark) -> ServerDelta {
        let delta = self.new_delta(RoadmapType::Progress, RecordId::named(mark.step().as_str()));
        let value = ObjectBuilder::new()
            .str("status", mark.status().name())
            .bool("outOfOrder", mark.out_of_order())
            .object();

        let stamp = self.write_stamp(mark.stamp());
        self.registered(delta, RoadmapType::Progress, vec![("mark", value, stamp)])
    }

    pub fn pointer_delta(&self, pointer: &Pointer) -> ServerDelta {
        let delta = self.new_delta(
            RoadmapType::Pointer,
            RecordId::named(pointer.step().as_str()),
        );
        let opens = Json::String(pointer.opens().text().into());

        let stamp = self.write_stamp(pointer.set_at());
        let delta = self.registered(delta, RoadmapType::Pointer, vec![("opens", opens, stamp)]);
        self.lived(delta, pointer.present())
    }

    pub fn subtask_delta(&self, subtask: &Subtask) -> ServerDelta {
        let delta = self.new_delta(RoadmapType::Subtask, RecordId::named(subtask.id().as_str()));
        let text = |value: &str| Json::String(value.into());

        let mut registers = vec![
            ("step", text(subtask.step().as_str()), WriteStamp::Minted),
            ("label", text(subtask.label()), WriteStamp::Minted),
            ("done", Json::Bool(subtask.done()), WriteStamp::Minted),
        ];
        if let Some(ord) = subtask.ord() {
            registers.push(("ord", text(ord.as_str()), WriteStamp::Minted));
        }
        let delta = self.registered(delta, RoadmapType::Subtask, registers);
        self.lived(delta, subtask.present())
    }

    pub fn step_link_delta(&self, link: &StepLink) -> ServerDelta {
        let delta = self.new_delta(RoadmapType::StepLink, RecordId::named(link.id().as_str()));
        let text = |value: &str| Json::String(value.into());

        let mut registers = vec![
            ("step", text(link.step().as_str()), WriteStamp::Minted),
            ("title", text(link.title()), WriteStamp::Minted),
        ];
        if let Some(url) = link.url() {
            registers.push(("url", text(url), WriteStamp::Minted));
        }
        if let Some(ord) = link.ord() {
            registers.push(("ord", text(ord.as_str()), WriteStamp::Minted));
        }
        let delta = self.registered(delta, RoadmapType::StepLink, registers);
        self.lived(delta, link.present())
    }

    pub fn step_note_delta(&self, note: &StepNote) -> ServerDelta {
        let delta = self.new_delta(RoadmapType::StepNote, RecordId::named(note.step().as_str()));
        let write = TextWrite::new(note.text(), TextBase::Rev(Seq::ZERO));

        let Ok(delta) = delta.with_text(self.field(RoadmapType::StepNote, "text"), write) else {
            unreachable!("text is a step note's own text field");
        };
        delta
    }

    pub fn thread_delta(&self, thread: &CoachThread) -> ServerDelta {
        let delta = self.new_delta(
            RoadmapType::CoachThread,
            RecordId::named(thread.id().as_str()),
        );
        let text = |value: &str| Json::String(value.into());
        let tree = thread.tree().map_or(Json::Null, |tree| text(&tree.text()));
        let step = thread.step().map_or(Json::Null, |step| text(step.as_str()));

        let mut registers = vec![
            ("treeId", tree, WriteStamp::Minted),
            ("stepId", step, WriteStamp::Minted),
        ];
        if let Some(title) = thread.title() {
            registers.push(("title", text(title), WriteStamp::Minted));
        }
        let delta = self.registered(delta, RoadmapType::CoachThread, registers);
        self.lived(delta, thread.present())
    }

    pub fn message_delta(&self, message: &CoachMessage) -> ServerDelta {
        let delta = self.new_delta(
            RoadmapType::CoachMessage,
            RecordId::named(message.id().as_str()),
        );
        let text = |value: &str| Json::String(value.into());
        let refusal = message.refusal().map_or(Json::Null, text);
        let proposal = message.proposal().map_or(Json::Null, |proposal| text(proposal.as_str()));

        let mut registers = vec![
            ("state", text(message.state().name()), WriteStamp::Minted),
            (
                "truncated",
                Json::Bool(message.truncated()),
                WriteStamp::Minted,
            ),
            ("refusal", refusal, WriteStamp::Minted),
            ("proposalId", proposal, WriteStamp::Minted),
        ];
        let written = [
            (
                "threadId",
                message.thread().map(|thread| text(thread.as_str())),
            ),
            ("role", message.role().map(|role| text(role.name()))),
            (
                "replica",
                message.replica().map(|replica| text(replica.as_str())),
            ),
            ("text", message.text().map(text)),
            (
                "calls",
                message.calls().map(|calls| self.payload_value(calls)),
            ),
            (
                "receipts",
                message.receipts().map(|receipts| self.payload_value(receipts)),
            ),
            (
                "pictures",
                message.pictures().map(|pictures| self.payload_value(pictures)),
            ),
            (
                "at",
                message.at().map(|at| Json::Number(Number::count(at.millis()))),
            ),
        ];
        for (name, value) in written {
            if let Some(value) = value {
                registers.push((name, value, WriteStamp::Minted));
            }
        }
        let delta = self.registered(delta, RoadmapType::CoachMessage, registers);
        self.lived(delta, message.present())
    }

    pub fn proposal_delta(&self, proposal: &CoachProposal) -> ServerDelta {
        let delta = self.new_delta(
            RoadmapType::CoachProposal,
            RecordId::named(proposal.id().as_str()),
        );
        let text = |value: &str| Json::String(value.into());

        let mut registers = vec![
            ("state", text(proposal.state().name()), WriteStamp::Minted),
            ("undone", Json::Bool(proposal.undone()), WriteStamp::Minted),
        ];
        let written = [
            ("treeId", proposal.tree().map(|tree| text(&tree.text()))),
            (
                "threadId",
                proposal.thread().map(|thread| text(thread.as_str())),
            ),
            (
                "messageId",
                proposal.message().map(|message| text(message.as_str())),
            ),
            ("base", proposal.base().map(|base| self.payload_value(base))),
            (
                "changes",
                proposal.changes().map(|changes| self.payload_value(changes)),
            ),
        ];
        for (name, value) in written {
            if let Some(value) = value {
                registers.push((name, value, WriteStamp::Minted));
            }
        }
        let delta = self.registered(delta, RoadmapType::CoachProposal, registers);
        self.lived(delta, proposal.present())
    }

    pub fn write_fate_delta(&self, write_fate: &CoachWriteFate) -> ServerDelta {
        let id = RecordId::named(write_fate.id().as_str());
        let delta = self.new_delta(RoadmapType::CoachWriteFate, id);
        let text = |value: &str| Json::String(value.into());
        let code = write_fate.code().map_or(Json::Null, text);

        let mut registers = vec![("code", code, WriteStamp::Minted)];
        let written = [
            (
                "messageId",
                write_fate.message().map(|message| text(message.as_str())),
            ),
            (
                "receipt",
                write_fate.receipt().map(|receipt| Json::Number(Number::count(receipt))),
            ),
            ("fate", write_fate.fate().map(|fate| text(fate.name()))),
        ];
        for (name, value) in written {
            if let Some(value) = value {
                registers.push((name, value, WriteStamp::Minted));
            }
        }
        let delta = self.registered(delta, RoadmapType::CoachWriteFate, registers);
        self.lived(delta, write_fate.present())
    }

    // A plan's writes of the owner's scope as a server intent's deltas: trees, then folders.
    pub fn account_write_deltas(&self, writes: &AccountWrites) -> Vec<ServerDelta> {
        let trees = writes.trees().writes().into_iter().map(|write| self.tree_write_delta(write));
        let folders =
            writes.folders().writes().into_iter().map(|write| self.folder_write_delta(write));
        trees.chain(folders).collect()
    }

    // A plan's writes of a tree scope but its meta, as a server intent's deltas: kinds, steps, then edges.
    pub fn roadmap_write_deltas(&self, writes: &RoadmapWrites) -> Vec<ServerDelta> {
        let kinds = writes.kinds().writes().into_iter().map(|write| self.kind_write_delta(write));
        let steps = writes.steps().writes().into_iter().map(|write| self.step_write_delta(write));
        let edges = writes.edges().writes().into_iter().map(|write| self.edge_write_delta(write));
        kinds.chain(steps).chain(edges).collect()
    }

    // A plan's writes of an overlay as a server intent's deltas: marks, then pointers.
    pub fn overlay_write_deltas(&self, writes: &OverlayWrites) -> Vec<ServerDelta> {
        let marks =
            writes.marks().writes().into_iter().map(|write| self.mark_delta(write.record()));
        let pointers =
            writes.pointers().writes().into_iter().map(|write| self.pointer_write_delta(write));
        marks.chain(pointers).collect()
    }

    // Each write below holds only the registers it names, stamped at step 9; a tree is never revived, only created.
    pub fn tree_write_delta(&self, write: &Write<Tree>) -> ServerDelta {
        let tree = write.record();
        let delta = self.new_delta(RoadmapType::Tree, RecordId::named(&tree.id().text()));
        let delta = delta.with_born(self.write_stamp(tree.born()));

        let mut registers = Vec::new();
        for register in write.registers() {
            match register {
                TreeRegister::Life => {}
                TreeRegister::Parent => {
                    let parent = tree.parent().map_or(Json::Null, |parent| self.place(parent));
                    registers.push(("parent", parent, WriteStamp::Minted));
                }
                TreeRegister::Folder => {
                    let folder = tree.folder().map(|folder| Json::String(folder.text().into()));
                    registers.push(("folder", folder.unwrap_or(Json::Null), WriteStamp::Minted));
                }
            }
        }
        let delta = self.registered(delta, RoadmapType::Tree, registers);

        if !write.writes(TreeRegister::Life) {
            return delta;
        }
        self.lived(delta, tree.present())
    }

    // A tree record's death, named by the born its row holds.
    pub fn tree_death_delta(&self, tree: TreeId, born: Born) -> ServerDelta {
        let delta = self.new_delta(RoadmapType::Tree, RecordId::named(&tree.text()));
        let delta = delta.with_born(WriteStamp::Carried(born.stamp()));
        self.lived(delta, false)
    }

    pub fn folder_write_delta(&self, write: &Write<Folder>) -> ServerDelta {
        let folder = write.record();
        let delta = self.new_delta(RoadmapType::Folder, RecordId::named(&folder.id().text()));
        let text = |value: &str| Json::String(value.into());

        let mut registers = Vec::new();
        for register in write.registers() {
            match register {
                FolderRegister::Life => {}
                FolderRegister::Name => {
                    registers.push(("name", text(folder.name().text()), WriteStamp::Minted));
                }
                FolderRegister::Guide => {
                    registers.push(("guide", text(folder.guide()), WriteStamp::Minted));
                }
            }
        }
        let delta = self.registered(delta, RoadmapType::Folder, registers);
        let delta = delta.with_born(self.write_stamp(folder.born()));

        if !write.writes(FolderRegister::Life) {
            return delta;
        }
        self.lived(delta, folder.present())
    }

    pub fn meta_write_delta(&self, write: &Write<Meta>) -> ServerDelta {
        let meta = write.record();
        let delta = self.new_delta(RoadmapType::Meta, self.meta_id());
        let text = |value: &str| Json::String(value.into());

        let mut registers = Vec::new();
        for &register in write.registers() {
            let value = match register {
                MetaRegister::Title => text(meta.title()),
                MetaRegister::Guide => text(meta.guide()),
                MetaRegister::GuideInherited => Json::Bool(meta.guide_inherited()),
                MetaRegister::Visibility => text(meta.visibility().name()),
                MetaRegister::Reach => text(meta.reach().name()),
                MetaRegister::Root => meta.root().map_or(Json::Null, |root| text(&root.text())),
                MetaRegister::Parent => {
                    meta.parent().map_or(Json::Null, |parent| self.place(parent))
                }
                MetaRegister::Depth => Json::Number(Number::count(meta.depth() as u64)),
                MetaRegister::ForkedFrom => {
                    meta.forked_from().map_or(Json::Null, |source| text(&source.text()))
                }
            };
            registers.push((self.meta_field(register), value, WriteStamp::Minted));
        }
        self.registered(delta, RoadmapType::Meta, registers)
    }

    // The meta field a register writes, by the registry's name.
    pub fn meta_field(&self, register: MetaRegister) -> &'static str {
        match register {
            MetaRegister::Title => "title",
            MetaRegister::Guide => "guide",
            MetaRegister::GuideInherited => "guideInherited",
            MetaRegister::Visibility => "visibility",
            MetaRegister::Reach => "reach",
            MetaRegister::Root => "root",
            MetaRegister::Parent => "parent",
            MetaRegister::Depth => "depth",
            MetaRegister::ForkedFrom => "forkedFrom",
        }
    }

    // The meta register a field of the registry's name holds.
    pub fn meta_register(&self, field: &str) -> Option<MetaRegister> {
        MetaRegister::all().into_iter().find(|&register| self.meta_field(register) == field)
    }

    // The meta registers a planned delta sets, read back by their fields' names: none for a delta of another type.
    pub fn written_meta(&self, delta: &Json) -> BTreeSet<MetaRegister> {
        let meta = self.type_decl(RoadmapType::Meta).name();
        if delta.get("t").and_then(Json::as_str) != Some(meta) {
            return BTreeSet::new();
        }

        let Some(fields) = delta.get("f").and_then(Json::as_object) else {
            return BTreeSet::new();
        };
        fields.members().iter().filter_map(|(field, _)| self.meta_register(field)).collect()
    }

    // A born type's every delta names its record's born, an update the one its row holds (identity.rs, `Op::new`).
    pub fn step_write_delta(&self, write: &Write<Step>) -> ServerDelta {
        let step = write.record();
        let delta = self.new_delta(RoadmapType::Node, RecordId::named(step.id().as_str()));
        let text = |value: &str| Json::String(value.into());

        let mut registers = Vec::new();
        for register in write.registers() {
            let (name, value) = match register {
                StepRegister::Life => continue,
                StepRegister::Label => ("label", text(step.label())),
                StepRegister::Icon => ("icon", text(step.icon())),
                StepRegister::Color => ("color", text(step.color().name())),
                StepRegister::Ord => {
                    let ord = step.ord().map(|ord| text(ord.as_str()));
                    ("ord", ord.unwrap_or(Json::Null))
                }
                StepRegister::Status => {
                    let status = match step.status() {
                        None => Json::Null,
                        Some(MarkStatus::Unmarked) => text("none"),
                        Some(MarkStatus::Complete) => text("complete"),
                    };
                    ("status", status)
                }
                StepRegister::Description => ("description", text(step.description())),
                StepRegister::Links => {
                    let links = step.links().iter().map(|link| {
                        ObjectBuilder::new()
                            .str("url", link.url())
                            .str("label", link.label())
                            .object()
                    });
                    ("links", Json::Array(links.collect()))
                }
                StepRegister::Branch => {
                    let branch = step.branch().map(|branch| text(&branch.tree().text()));
                    ("branch", branch.unwrap_or(Json::Null))
                }
            };
            registers.push((name, value, WriteStamp::Minted));
        }
        let delta = self.registered(delta, RoadmapType::Node, registers);
        let delta = delta.with_born(self.write_stamp(step.born()));

        if !write.writes(StepRegister::Life) {
            return delta;
        }
        self.lived(delta, step.present())
    }

    // An edge's one register is its life.
    pub fn edge_write_delta(&self, write: &Write<Edge>) -> ServerDelta {
        self.edge_delta(write.record())
    }

    pub fn kind_write_delta(&self, write: &Write<Kind>) -> ServerDelta {
        let kind = write.record();
        let delta = self.new_delta(RoadmapType::Kind, RecordId::named(kind.id().as_str()));
        let text = |value: &str| Json::String(value.into());

        let mut registers = Vec::new();
        for register in write.registers() {
            let (name, value) = match register {
                KindRegister::Life => continue,
                KindRegister::Hue => ("hue", text(kind.hue().name())),
                KindRegister::Label => ("label", text(kind.label())),
                KindRegister::Description => ("description", text(kind.description())),
                KindRegister::Ord => {
                    let ord = kind.ord().map(|ord| text(ord.as_str()));
                    ("ord", ord.unwrap_or(Json::Null))
                }
            };
            registers.push((name, value, WriteStamp::Minted));
        }
        let delta = self.registered(delta, RoadmapType::Kind, registers);
        let delta = delta.with_born(self.write_stamp(kind.born()));

        if !write.writes(KindRegister::Life) {
            return delta;
        }
        self.lived(delta, kind.present())
    }

    pub fn pointer_write_delta(&self, write: &Write<Pointer>) -> ServerDelta {
        let pointer = write.record();
        let delta = self.new_delta(
            RoadmapType::Pointer,
            RecordId::named(pointer.step().as_str()),
        );

        let mut registers = Vec::new();
        for register in write.registers() {
            match register {
                PointerRegister::Life => {}
                PointerRegister::Opens => {
                    let opens = Json::String(pointer.opens().text().into());
                    registers.push(("opens", opens, WriteStamp::Minted));
                }
            }
        }
        let delta = self.registered(delta, RoadmapType::Pointer, registers);

        if !write.writes(PointerRegister::Life) {
            return delta;
        }
        self.lived(delta, pointer.present())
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
        let written = MetaRegister::all().into_iter().filter(|&register| {
            let field = self.field(RoadmapType::Meta, self.meta_field(register));
            delta.register_stamp(field).is_some()
        });
        written.collect()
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
            ("threadId", MessageRegister::ThreadId),
            ("role", MessageRegister::Role),
            ("replica", MessageRegister::Replica),
            ("text", MessageRegister::Text),
            ("state", MessageRegister::State),
            ("truncated", MessageRegister::Truncated),
            ("refusal", MessageRegister::Refusal),
            ("calls", MessageRegister::Calls),
            ("receipts", MessageRegister::Receipts),
            ("proposalId", MessageRegister::ProposalId),
            ("pictures", MessageRegister::Pictures),
            ("at", MessageRegister::At),
        ];
        let written = named.into_iter().filter(|(name, _)| {
            delta.register_stamp(self.field(RoadmapType::CoachMessage, name)).is_some()
        });
        written.map(|(_, register)| register).collect()
    }

    // Writes of a step's life and kind's are domain `Write`s of the delta's own values.
    pub fn step_write(
        &self,
        address: &RowAddress,
        delta: &IntentDelta,
    ) -> Result<Write<Step>, CodecError> {
        let step = match delta {
            IntentDelta::Replica { delta, .. } => self.step(address, delta)?,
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
            IntentDelta::Replica { delta, .. } => self.kind(address, delta)?,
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
            IntentDelta::Replica { delta, .. } => self.tree(address, delta)?,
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
            IntentDelta::Replica { delta, .. } => self.meta(address, delta)?,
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

    // The steps whose life or birth a tree intent restores.
    pub fn restored_steps(&self, intent: &IntentView<'_>) -> Result<Vec<StepId>, CodecError> {
        let node = self.type_decl(RoadmapType::Node).id();
        let mut steps = Vec::new();
        for (key, slot) in intent.restorable_slots() {
            let whole_or_life = match slot {
                Slot::Life | Slot::Born => true,
                Slot::Field(_) | Slot::Text(_) => false,
            };
            if key.type_id() == node && whole_or_life {
                let address = self.address(intent.scope(), RoadmapType::Node, key.id());
                steps.push(self.step_id(&address)?);
            }
        }
        Ok(steps)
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

    // One delta a record in its scope, carrying the stored born; a register write to a dead record keeps it dead.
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

    // The write a command answers for each tree it plants or founds: born, a subtree's place, a filed root's folder.
    pub fn planted_writes(&self, changes: &Changes) -> Vec<WriteEntry> {
        let tree = self.type_decl(RoadmapType::Tree);

        let mut writes = Vec::new();
        for change in changes.changes() {
            let (planted, field) = match change {
                Change::RoadmapPlanted { tree, .. } => (tree, Some("parent")),
                Change::RoadmapFounded { tree, folder } => (tree, folder.map(|_| "folder")),
                Change::ReachWritten { .. }
                | Change::GuideOwned { .. }
                | Change::StepRevived { .. }
                | Change::KindRevived { .. }
                | Change::StepEnded { .. }
                | Change::RoadmapEnded { .. }
                | Change::MetaFounded { .. }
                | Change::MetaPlanted { .. }
                | Change::KindPlanted { .. }
                | Change::BranchWritten { .. }
                | Change::KindRecoloured { .. }
                | Change::StepRecoloured { .. }
                | Change::ThreadEnded { .. }
                | Change::MessageEnded { .. }
                | Change::ProposalEnded { .. }
                | Change::WriteFateEnded { .. } => continue,
            };
            let entry = WriteEntry::new(Arc::clone(tree), RecordId::named(&planted.text()))
                .with_born(WriteStamp::Minted);
            let entry = match field {
                Some(name) => {
                    entry.with_field(self.field(RoadmapType::Tree, name), WriteStamp::Minted)
                }
                None => Ok(entry),
            };
            let Ok(entry) = entry else {
                unreachable!("parent and folder are tree's own fields");
            };
            writes.push(entry);
        }
        writes
    }

    // The record a change writes.
    pub fn changed_record(&self, change: &Change, account: &ScopeKey) -> RowAddress {
        let meta = self.meta_id();
        match change {
            Change::ReachWritten { tree, .. }
            | Change::GuideOwned { tree }
            | Change::MetaFounded { tree, .. }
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
            Change::RoadmapEnded { tree }
            | Change::RoadmapFounded { tree, .. }
            | Change::RoadmapPlanted { tree, .. } => {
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
            Change::MetaFounded { title, .. } => vec![(RoadmapType::Meta, "title", text(title))],
            Change::RoadmapFounded { folder, .. } => folder
                .iter()
                .map(|folder| (RoadmapType::Tree, "folder", text(&folder.text())))
                .collect(),
            Change::RoadmapPlanted { place, .. } => {
                vec![(RoadmapType::Tree, "parent", self.place(place))]
            }
            Change::KindPlanted { kind, .. } => {
                let ord = kind.ord().map(|ord| (RoadmapType::Kind, "ord", text(ord.as_str())));
                let registers = [
                    (RoadmapType::Kind, "hue", text(kind.hue().name())),
                    (RoadmapType::Kind, "label", text(kind.label())),
                    (RoadmapType::Kind, "description", text(kind.description())),
                ];
                registers.into_iter().chain(ord).collect()
            }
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
            Change::RoadmapFounded { .. }
            | Change::RoadmapPlanted { .. }
            | Change::KindPlanted { .. } => {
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
            | Change::MetaFounded { .. }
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

    // An order key as written; none where none is, as a record written before keys were may hold.
    fn ord<R: Registers>(
        &self,
        address: &RowAddress,
        registers: &R,
        roadmap_type: RoadmapType,
    ) -> Result<Option<FracKey>, CodecError> {
        match self.value(registers, roadmap_type, "ord") {
            None => Ok(None),
            Some(Json::String(ord)) => Ok(Some(FracKey::new(ord))),
            Some(value) => Err(CodecError::new(address.clone(), "ord", Some(value))),
        }
    }

    // A text as written; none where none is.
    fn written_text<R: Registers>(
        &self,
        address: &RowAddress,
        registers: &R,
        roadmap_type: RoadmapType,
        name: &'static str,
    ) -> Result<Option<String>, CodecError> {
        match self.value(registers, roadmap_type, name) {
            None | Some(Json::Null) => Ok(None),
            Some(Json::String(text)) => Ok(Some(text.to_string())),
            Some(value) => Err(CodecError::new(address.clone(), name, Some(value))),
        }
    }

    // A flag as written; false where none is, as the registry defaults it.
    fn flag<R: Registers>(
        &self,
        address: &RowAddress,
        registers: &R,
        roadmap_type: RoadmapType,
        name: &'static str,
    ) -> Result<bool, CodecError> {
        match self.value(registers, roadmap_type, name) {
            None => Ok(false),
            Some(Json::Bool(flag)) => Ok(*flag),
            Some(value) => Err(CodecError::new(address.clone(), name, Some(value))),
        }
    }

    // One of a closed set of names as written; none where none is.
    fn named<R: Registers, N: Copy>(
        &self,
        address: &RowAddress,
        registers: &R,
        roadmap_type: RoadmapType,
        field: &'static str,
        known: &[N],
        name: fn(N) -> &'static str,
    ) -> Result<Option<N>, CodecError> {
        let Some(value) = self.value(registers, roadmap_type, field) else {
            return Ok(None);
        };
        let found = known.iter().copied().find(|&each| Some(name(each)) == value.as_str());
        let found = found.ok_or_else(|| CodecError::new(address.clone(), field, Some(value)))?;
        Ok(Some(found))
    }

    // A value its record cannot be read without.
    fn required<'r, R: Registers>(
        &self,
        address: &RowAddress,
        registers: &'r R,
        roadmap_type: RoadmapType,
        name: &'static str,
    ) -> Result<&'r Json, CodecError> {
        let value = self.value(registers, roadmap_type, name);
        value.ok_or_else(|| CodecError::new(address.clone(), name, None))
    }

    fn step_value<R: Registers>(
        &self,
        address: &RowAddress,
        registers: &R,
        roadmap_type: RoadmapType,
        name: &'static str,
    ) -> Result<StepId, CodecError> {
        let value = self.required(address, registers, roadmap_type, name)?;
        let step = value.as_str().and_then(|text| StepId::new(text).ok());
        step.ok_or_else(|| CodecError::new(address.clone(), name, Some(value)))
    }

    // A JSON value Coach carries whole, as the domain holds it.
    fn payload<R: Registers>(
        &self,
        registers: &R,
        roadmap_type: RoadmapType,
        name: &'static str,
    ) -> Option<Payload> {
        let value = self.value(registers, roadmap_type, name)?;
        Some(Payload::new(Canonical::new(value).as_str()))
    }

    fn payload_value(&self, payload: &Payload) -> Json {
        let Ok(value) = Json::parse(payload.as_str().as_bytes()) else {
            unreachable!("a payload holds the canonical text of a JSON value");
        };
        value
    }

    fn new_delta(&self, roadmap_type: RoadmapType, id: RecordId) -> ServerDelta {
        ServerDelta::new(Arc::clone(self.type_decl(roadmap_type)), id)
    }

    // Registers written onto a delta of their type.
    fn registered(
        &self,
        delta: ServerDelta,
        roadmap_type: RoadmapType,
        registers: Vec<(&'static str, Json, WriteStamp)>,
    ) -> ServerDelta {
        registers.into_iter().fold(delta, |delta, (name, value, stamp)| {
            let Ok(delta) = delta.with_register(self.field(roadmap_type, name), value, stamp)
            else {
                unreachable!("the codec writes each type's own registers");
            };
            delta
        })
    }

    // A whole record's life, at the server stamp.
    fn lived(&self, delta: ServerDelta, present: bool) -> ServerDelta {
        let state = match present {
            true => LifeState::Alive,
            false => LifeState::Dead,
        };
        delta.with_life(state, WriteStamp::Minted)
    }

    fn write_stamp(&self, stamp: &RecordStamp) -> WriteStamp {
        match stamp {
            RecordStamp::Minted(stamp) => WriteStamp::Carried(self.wire_stamp(stamp)),
            RecordStamp::Unstamped => WriteStamp::Minted,
        }
    }

    fn wire_stamp(&self, stamp: &DomainStamp) -> Stamp {
        let actor = Actor::new(stamp.actor());
        let stamp = actor.and_then(|actor| Stamp::new(stamp.ms(), stamp.counter(), actor));
        let Ok(stamp) = stamp else {
            unreachable!("a domain stamp is one the codec read from the wire");
        };
        stamp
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

    fn stored(binding: &RoadmapBinding, row: &str) -> Row {
        Row::decode(binding.registry(), &Json::parse(row.as_bytes()).unwrap()).unwrap()
    }

    fn canonical(delta: &ServerDelta) -> String {
        Canonical::new(&delta.to_json()).as_str().to_owned()
    }

    #[test]
    fn every_account_record_encodes_whole_and_decodes_back_to_itself() {
        let binding = RoadmapBinding::new().unwrap();
        let codec = RecordCodec::new(Arc::clone(binding.registry())).unwrap();
        let scope = codec.account_scope(&AccountId::new("A").unwrap());
        let tree = stored(
            &binding,
            r#"{"t":"tree","id":"t_0000000000000002","life":["alive","1000:0:r_aaaaaaaaaaaa"],"born":"1000:0:r_aaaaaaaaaaaa",
                "f":{"parent":[{"tree":"t_0000000000000001","step":"basics"},"1000:0:srv"],"folder":["f_0000000000000001","1000:0:r_aaaaaaaaaaaa"]},
                "seq":1,"rc":1,"ru":1}"#,
        );
        let folder = stored(
            &binding,
            r#"{"t":"folder","id":"f_0000000000000001","life":["alive","1000:0:r_aaaaaaaaaaaa"],"born":"1000:0:r_aaaaaaaaaaaa",
                "f":{"name":["Big goals","1000:0:r_aaaaaaaaaaaa"],"guide":["Read me first","1000:0:r_aaaaaaaaaaaa"]},"seq":1,"rc":1,"ru":1}"#,
        );
        let thread = stored(
            &binding,
            r#"{"t":"coachThread","id":"thread0001","life":["alive","1000:0:r_aaaaaaaaaaaa"],"born":"1000:0:r_aaaaaaaaaaaa",
                "f":{"treeId":["t_0000000000000001","1000:0:r_aaaaaaaaaaaa"],"stepId":["basics","1000:0:r_aaaaaaaaaaaa"],
                "title":["Plan my week","1000:0:r_aaaaaaaaaaaa"]},"seq":1,"rc":1,"ru":1}"#,
        );
        let message = stored(
            &binding,
            r#"{"t":"coachMessage","id":"message0001","life":["dead","2000:0:r_aaaaaaaaaaaa"],"born":"1000:0:r_aaaaaaaaaaaa",
                "f":{"threadId":["thread0001","1000:0:r_aaaaaaaaaaaa"],"role":["coach","1000:0:r_aaaaaaaaaaaa"],
                "replica":["rp_00000000000000000000000000000001","1000:0:r_aaaaaaaaaaaa"],"text":["Start small","1000:0:r_aaaaaaaaaaaa"],
                "state":["completed","1000:0:r_aaaaaaaaaaaa"],"truncated":[true,"1000:0:r_aaaaaaaaaaaa"],
                "refusal":["too-long","1000:0:r_aaaaaaaaaaaa"],"calls":[[{"name":"read"}],"1000:0:r_aaaaaaaaaaaa"],
                "receipts":[[{"ok":true}],"1000:0:r_aaaaaaaaaaaa"],"proposalId":["proposal001","1000:0:r_aaaaaaaaaaaa"],
                "pictures":[[{"id":"picture001","mediaType":"image/png","localOnly":true}],"1000:0:r_aaaaaaaaaaaa"],
                "at":[1000,"1000:0:r_aaaaaaaaaaaa"]},"seq":1,"rc":1,"ru":1}"#,
        );
        let proposal = stored(
            &binding,
            r#"{"t":"coachProposal","id":"proposal001","life":["alive","1000:0:r_aaaaaaaaaaaa"],"born":"1000:0:r_aaaaaaaaaaaa",
                "f":{"treeId":["t_0000000000000001","1000:0:r_aaaaaaaaaaaa"],"threadId":["thread0001","1000:0:r_aaaaaaaaaaaa"],
                "messageId":["message0001","1000:0:r_aaaaaaaaaaaa"],"base":[{"seq":1},"1000:0:r_aaaaaaaaaaaa"],
                "changes":[[{"op":"label"}],"1000:0:r_aaaaaaaaaaaa"],"state":["applied","1000:0:r_aaaaaaaaaaaa"],
                "undone":[true,"1000:0:r_aaaaaaaaaaaa"]},"seq":1,"rc":1,"ru":1}"#,
        );
        let write_fate = stored(
            &binding,
            r#"{"t":"coachWriteFate","id":"writefate001","life":["alive","1000:0:r_aaaaaaaaaaaa"],"born":"1000:0:r_aaaaaaaaaaaa",
                "f":{"messageId":["message0001","1000:0:r_aaaaaaaaaaaa"],"receipt":[2,"1000:0:r_aaaaaaaaaaaa"],
                "fate":["refused","1000:0:r_aaaaaaaaaaaa"],"code":["turn-final","1000:0:r_aaaaaaaaaaaa"]},"seq":1,"rc":1,"ru":1}"#,
        );
        let address =
            |roadmap_type: RoadmapType, row: &Row| codec.address(&scope, roadmap_type, row.id());

        let tree_address = address(RoadmapType::Tree, &tree);
        let decoded_tree = codec.tree(&tree_address, tree.record()).unwrap();

        let folder_address = address(RoadmapType::Folder, &folder);
        let decoded_folder = codec.folder(&folder_address, folder.record()).unwrap();

        let thread_address = address(RoadmapType::CoachThread, &thread);
        let decoded_thread = codec.thread(&thread_address, thread.record()).unwrap();

        let message_address = address(RoadmapType::CoachMessage, &message);
        let decoded_message = codec.message(&message_address, message.record()).unwrap();

        let proposal_address = address(RoadmapType::CoachProposal, &proposal);
        let decoded_proposal = codec.proposal(&proposal_address, proposal.record()).unwrap();

        let write_fate_address = address(RoadmapType::CoachWriteFate, &write_fate);
        let decoded_write_fate =
            codec.write_fate(&write_fate_address, write_fate.record()).unwrap();

        let tree_delta = codec.tree_delta(&decoded_tree);
        let folder_delta = codec.folder_delta(&decoded_folder);
        let thread_delta = codec.thread_delta(&decoded_thread);
        let message_delta = codec.message_delta(&decoded_message);
        let proposal_delta = codec.proposal_delta(&decoded_proposal);
        let write_fate_delta = codec.write_fate_delta(&decoded_write_fate);
        let deltas = [
            &tree_delta,
            &folder_delta,
            &thread_delta,
            &message_delta,
            &proposal_delta,
            &write_fate_delta,
        ]
        .map(canonical);

        assert_eq!(
            deltas,
            [
                r#"{"born":"1000:0:r_aaaaaaaaaaaa","f":{"folder":["f_0000000000000001",null],"parent":[{"step":"basics","tree":"t_0000000000000001"},null]},"id":"t_0000000000000002","life":["alive",null],"t":"tree"}"#,
                r#"{"born":"1000:0:r_aaaaaaaaaaaa","f":{"guide":["Read me first",null],"name":["Big goals",null]},"id":"f_0000000000000001","life":["alive",null],"t":"folder"}"#,
                r#"{"f":{"stepId":["basics",null],"title":["Plan my week",null],"treeId":["t_0000000000000001",null]},"id":"thread0001","life":["alive",null],"t":"coachThread"}"#,
                r#"{"f":{"at":[1000,null],"calls":[[{"name":"read"}],null],"pictures":[[{"id":"picture001","localOnly":true,"mediaType":"image/png"}],null],"proposalId":["proposal001",null],"receipts":[[{"ok":true}],null],"refusal":["too-long",null],"replica":["rp_00000000000000000000000000000001",null],"role":["coach",null],"state":["completed",null],"text":["Start small",null],"threadId":["thread0001",null],"truncated":[true,null]},"id":"message0001","life":["dead",null],"t":"coachMessage"}"#,
                r#"{"f":{"base":[{"seq":1},null],"changes":[[{"op":"label"}],null],"messageId":["message0001",null],"state":["applied",null],"threadId":["thread0001",null],"treeId":["t_0000000000000001",null],"undone":[true,null]},"id":"proposal001","life":["alive",null],"t":"coachProposal"}"#,
                r#"{"f":{"code":["turn-final",null],"fate":["refused",null],"messageId":["message0001",null],"receipt":[2,null]},"id":"writefate001","life":["alive",null],"t":"coachWriteFate"}"#,
            ]
        );
        assert_eq!(
            codec.tree(&tree_address, &tree_delta).unwrap(),
            decoded_tree
        );
        assert_eq!(
            codec.folder(&folder_address, &folder_delta).unwrap(),
            decoded_folder
        );
        assert_eq!(
            codec.thread(&thread_address, &thread_delta).unwrap(),
            decoded_thread
        );
        assert_eq!(
            codec.message(&message_address, &message_delta).unwrap(),
            decoded_message
        );
        assert_eq!(
            codec.proposal(&proposal_address, &proposal_delta).unwrap(),
            decoded_proposal
        );
        assert_eq!(
            codec.write_fate(&write_fate_address, &write_fate_delta).unwrap(),
            decoded_write_fate
        );
    }

    #[test]
    fn every_tree_record_encodes_whole_and_decodes_back_to_itself() {
        let binding = RoadmapBinding::new().unwrap();
        let codec = RecordCodec::new(Arc::clone(binding.registry())).unwrap();
        let scope = codec.tree_scope(TreeId::new("t_0000000000000002").unwrap());
        let meta = stored(
            &binding,
            r#"{"t":"meta","id":"meta","f":{"title":["Big task","1000:0:r_aaaaaaaaaaaa"],"guide":["Read me first","1100:0:r_aaaaaaaaaaaa"],
                "guideInherited":[true,"1000:0:srv"],"visibility":["public","1000:0:r_aaaaaaaaaaaa"],"reach":["public","1000:0:srv"],
                "root":["t_0000000000000001","1000:0:srv"],"parent":[{"tree":"t_0000000000000001","step":"basics"},"1000:0:srv"],
                "depth":[1,"1000:0:srv"],"forkedFrom":["t_0000000000000003","1000:0:srv"]},"seq":1,"rc":1,"ru":1}"#,
        );
        let step = stored(
            &binding,
            r#"{"t":"node","id":"basics","life":["alive","1000:0:r_aaaaaaaaaaaa"],"born":"1000:0:r_aaaaaaaaaaaa",
                "f":{"label":["Basics","1000:0:r_aaaaaaaaaaaa"],"icon":["book","1000:0:r_aaaaaaaaaaaa"],"color":["plum","1000:0:r_aaaaaaaaaaaa"],
                "ord":["a0","1000:0:r_aaaaaaaaaaaa"],"status":["complete","1000:0:r_aaaaaaaaaaaa"],
                "description":["Start here","1000:0:r_aaaaaaaaaaaa"],"links":[[{"url":"https://example.com","label":"Example"}],"1000:0:r_aaaaaaaaaaaa"],
                "branch":["t_0000000000000004","1200:0:srv"]},"seq":1,"rc":1,"ru":1}"#,
        );
        let edge = stored(
            &binding,
            r#"{"t":"edge","id":["basics","advanced"],"life":["dead","2000:0:r_aaaaaaaaaaaa"],"seq":1,"rc":1,"ru":1}"#,
        );
        let kind = stored(
            &binding,
            r#"{"t":"kind","id":"skill","life":["alive","1000:0:r_aaaaaaaaaaaa"],"born":"1000:0:r_aaaaaaaaaaaa",
                "f":{"hue":["sky","1000:0:r_aaaaaaaaaaaa"],"label":["Skill","1000:0:r_aaaaaaaaaaaa"],
                "description":["Something to learn","1000:0:r_aaaaaaaaaaaa"],"ord":["a1","1000:0:r_aaaaaaaaaaaa"]},"seq":1,"rc":1,"ru":1}"#,
        );
        let address =
            |roadmap_type: RoadmapType, row: &Row| codec.address(&scope, roadmap_type, row.id());

        let meta_address = address(RoadmapType::Meta, &meta);
        let decoded_meta = codec.meta(&meta_address, meta.record()).unwrap();

        let step_address = address(RoadmapType::Node, &step);
        let decoded_step = codec.step(&step_address, step.record()).unwrap();

        let edge_address = address(RoadmapType::Edge, &edge);
        let decoded_edge = codec.edge(&edge_address, edge.record()).unwrap();

        let kind_address = address(RoadmapType::Kind, &kind);
        let decoded_kind = codec.kind(&kind_address, kind.record()).unwrap();

        let meta_delta = codec.meta_delta(&decoded_meta);
        let step_delta = codec.step_delta(&decoded_step);
        let edge_delta = codec.edge_delta(&decoded_edge);
        let kind_delta = codec.kind_delta(&decoded_kind);
        let deltas = [&meta_delta, &step_delta, &edge_delta, &kind_delta].map(canonical);

        assert_eq!(
            deltas,
            [
                r#"{"f":{"depth":[1,null],"forkedFrom":["t_0000000000000003",null],"guide":["Read me first","1100:0:r_aaaaaaaaaaaa"],"guideInherited":[true,null],"parent":[{"step":"basics","tree":"t_0000000000000001"},null],"reach":["public",null],"root":["t_0000000000000001",null],"title":["Big task",null],"visibility":["public",null]},"id":"meta","t":"meta"}"#,
                r#"{"born":"1000:0:r_aaaaaaaaaaaa","f":{"branch":["t_0000000000000004","1200:0:srv"],"color":["plum",null],"description":["Start here",null],"icon":["book",null],"label":["Basics",null],"links":[[{"label":"Example","url":"https://example.com"}],null],"ord":["a0",null],"status":["complete",null]},"id":"basics","life":["alive",null],"t":"node"}"#,
                r#"{"id":["basics","advanced"],"life":["dead",null],"t":"edge"}"#,
                r#"{"born":"1000:0:r_aaaaaaaaaaaa","f":{"description":["Something to learn",null],"hue":["sky",null],"label":["Skill",null],"ord":["a1",null]},"id":"skill","life":["alive",null],"t":"kind"}"#,
            ]
        );
        assert_eq!(
            codec.meta(&meta_address, &meta_delta).unwrap(),
            decoded_meta
        );
        assert_eq!(
            codec.step(&step_address, &step_delta).unwrap(),
            decoded_step
        );
        assert_eq!(
            codec.edge(&edge_address, &edge_delta).unwrap(),
            decoded_edge
        );
        assert_eq!(
            codec.kind(&kind_address, &kind_delta).unwrap(),
            decoded_kind
        );
    }

    #[test]
    fn every_overlay_record_encodes_whole_and_decodes_back_to_itself() {
        let binding = RoadmapBinding::new().unwrap();
        let codec = RecordCodec::new(Arc::clone(binding.registry())).unwrap();
        let account = AccountId::new("A").unwrap();
        let scope = codec.overlay_scope(&account, TreeId::new("t_0000000000000001").unwrap());
        let mark = stored(
            &binding,
            r#"{"t":"progress","id":"basics","f":{"mark":[{"status":"complete","outOfOrder":true},"1000:0:r_aaaaaaaaaaaa"]},"seq":1,"rc":1,"ru":1}"#,
        );
        let pointer = stored(
            &binding,
            r#"{"t":"pointer","id":"basics","life":["alive","1000:0:r_aaaaaaaaaaaa"],
                "f":{"opens":["t_0000000000000002","1000:0:r_aaaaaaaaaaaa"]},"seq":1,"rc":1,"ru":1}"#,
        );
        let subtask = stored(
            &binding,
            r#"{"t":"subtask","id":"subtask0001","life":["alive","1000:0:r_aaaaaaaaaaaa"],"born":"1000:0:r_aaaaaaaaaaaa",
                "f":{"step":["basics","1000:0:r_aaaaaaaaaaaa"],"label":["Read chapter 1","1000:0:r_aaaaaaaaaaaa"],
                "done":[true,"1000:0:r_aaaaaaaaaaaa"],"ord":["a0","1000:0:r_aaaaaaaaaaaa"]},"seq":1,"rc":1,"ru":1}"#,
        );
        let step_link = stored(
            &binding,
            r#"{"t":"stepLink","id":"steplink001","life":["alive","1000:0:r_aaaaaaaaaaaa"],"born":"1000:0:r_aaaaaaaaaaaa",
                "f":{"step":["basics","1000:0:r_aaaaaaaaaaaa"],"url":["https://example.com","1000:0:r_aaaaaaaaaaaa"],
                "title":["Example","1000:0:r_aaaaaaaaaaaa"]},"seq":1,"rc":1,"ru":1}"#,
        );
        let step_note = stored(
            &binding,
            r#"{"t":"stepNote","id":"basics","x":{"text":{"text":"Start here.","rev":2,"merged":false}},"seq":2,"rc":1,"ru":1}"#,
        );
        let address =
            |roadmap_type: RoadmapType, row: &Row| codec.address(&scope, roadmap_type, row.id());

        let mark_address = address(RoadmapType::Progress, &mark);
        let decoded_mark = codec.mark(&mark_address, mark.record()).unwrap();

        let pointer_address = address(RoadmapType::Pointer, &pointer);
        let decoded_pointer = codec.pointer(&pointer_address, pointer.record()).unwrap().unwrap();

        let subtask_address = address(RoadmapType::Subtask, &subtask);
        let decoded_subtask = codec.subtask(&subtask_address, subtask.record()).unwrap();

        let step_link_address = address(RoadmapType::StepLink, &step_link);
        let decoded_step_link = codec.step_link(&step_link_address, step_link.record()).unwrap();

        let step_note_address = address(RoadmapType::StepNote, &step_note);
        let decoded_step_note = codec.step_note(&step_note_address, step_note.record()).unwrap();

        let mark_delta = codec.mark_delta(&decoded_mark);
        let pointer_delta = codec.pointer_delta(&decoded_pointer);
        let subtask_delta = codec.subtask_delta(&decoded_subtask);
        let step_link_delta = codec.step_link_delta(&decoded_step_link);
        let step_note_delta = codec.step_note_delta(&decoded_step_note);
        let deltas = [
            &mark_delta,
            &pointer_delta,
            &subtask_delta,
            &step_link_delta,
            &step_note_delta,
        ]
        .map(canonical);

        assert_eq!(
            deltas,
            [
                r#"{"f":{"mark":[{"outOfOrder":true,"status":"complete"},"1000:0:r_aaaaaaaaaaaa"]},"id":"basics","t":"progress"}"#,
                r#"{"f":{"opens":["t_0000000000000002","1000:0:r_aaaaaaaaaaaa"]},"id":"basics","life":["alive",null],"t":"pointer"}"#,
                r#"{"f":{"done":[true,null],"label":["Read chapter 1",null],"ord":["a0",null],"step":["basics",null]},"id":"subtask0001","life":["alive",null],"t":"subtask"}"#,
                r#"{"f":{"step":["basics",null],"title":["Example",null],"url":["https://example.com",null]},"id":"steplink001","life":["alive",null],"t":"stepLink"}"#,
                r#"{"id":"basics","t":"stepNote","x":{"text":{"base":{"rev":0},"text":"Start here."}}}"#,
            ]
        );
        assert_eq!(
            codec.mark(&mark_address, &mark_delta).unwrap(),
            decoded_mark
        );
        assert_eq!(
            codec.pointer(&pointer_address, &pointer_delta).unwrap().unwrap(),
            decoded_pointer
        );
        assert_eq!(
            codec.subtask(&subtask_address, &subtask_delta).unwrap(),
            decoded_subtask
        );
        assert_eq!(
            codec.step_link(&step_link_address, &step_link_delta).unwrap(),
            decoded_step_link
        );
        assert_eq!(
            codec.step_note(&step_note_address, &step_note_delta).unwrap(),
            decoded_step_note
        );
    }

    #[test]
    fn a_plain_update_of_each_born_type_carries_the_born_its_row_holds_and_a_created_tree_mints_its_own()
     {
        let binding = RoadmapBinding::new().unwrap();
        let codec = RecordCodec::new(Arc::clone(binding.registry())).unwrap();
        let tree_scope = codec.tree_scope(TreeId::new("t_0000000000000001").unwrap());
        let account_scope = codec.account_scope(&AccountId::new("A").unwrap());

        let step = stored(
            &binding,
            r#"{"t":"node","id":"basics","life":["alive","1000:0:r_aaaaaaaaaaaa"],"born":"1000:0:r_aaaaaaaaaaaa",
                "f":{"label":["Big task","1000:0:r_aaaaaaaaaaaa"]},"seq":1,"rc":1,"ru":1}"#,
        );
        let step_address = codec.address(&tree_scope, RoadmapType::Node, step.id());
        let step = codec.step(&step_address, step.record()).unwrap();

        let kind = stored(
            &binding,
            r#"{"t":"kind","id":"skill","life":["alive","1000:0:r_aaaaaaaaaaaa"],"born":"1100:0:r_aaaaaaaaaaaa",
                "f":{"label":["Skill","1100:0:r_aaaaaaaaaaaa"]},"seq":1,"rc":1,"ru":1}"#,
        );
        let kind_address = codec.address(&tree_scope, RoadmapType::Kind, kind.id());
        let kind = codec.kind(&kind_address, kind.record()).unwrap();

        let folder = stored(
            &binding,
            r#"{"t":"folder","id":"f_0000000000000001","life":["alive","1200:0:r_aaaaaaaaaaaa"],"born":"1200:0:r_aaaaaaaaaaaa",
                "f":{"name":["Big goals","1200:0:r_aaaaaaaaaaaa"]},"seq":1,"rc":1,"ru":1}"#,
        );
        let folder_address = codec.address(&account_scope, RoadmapType::Folder, folder.id());
        let folder = codec.folder(&folder_address, folder.record()).unwrap();

        let tree = stored(
            &binding,
            r#"{"t":"tree","id":"t_0000000000000001","life":["alive","1300:0:r_aaaaaaaaaaaa"],"born":"1300:0:r_aaaaaaaaaaaa",
                "seq":1,"rc":1,"ru":1}"#,
        );
        let tree_address = codec.address(&account_scope, RoadmapType::Tree, tree.id());
        let tree = codec.tree(&tree_address, tree.record()).unwrap();
        let holder = Parent::new(tree.id(), StepId::new("basics").unwrap());
        let filed = tree.clone().with_folder(Some(folder.id()));
        let killed = tree.with_present(false);
        let created = Tree::new(TreeId::new("t_0000000000000002").unwrap(), Some(holder));

        let deltas = [
            codec.step_write_delta(&Write::new(step, &[StepRegister::Label])),
            codec.kind_write_delta(&Write::new(kind, &[KindRegister::Label])),
            codec.folder_write_delta(&Write::new(folder, &[FolderRegister::Name])),
            codec.tree_write_delta(&Write::new(filed, &[TreeRegister::Folder])),
            codec.tree_write_delta(&Write::new(killed, &[TreeRegister::Life])),
            codec.tree_write_delta(&Write::new(
                created,
                &[TreeRegister::Life, TreeRegister::Parent],
            )),
        ];

        assert_eq!(
            deltas.each_ref().map(canonical),
            [
                r#"{"born":"1000:0:r_aaaaaaaaaaaa","f":{"label":["Big task",null]},"id":"basics","t":"node"}"#,
                r#"{"born":"1100:0:r_aaaaaaaaaaaa","f":{"label":["Skill",null]},"id":"skill","t":"kind"}"#,
                r#"{"born":"1200:0:r_aaaaaaaaaaaa","f":{"name":["Big goals",null]},"id":"f_0000000000000001","t":"folder"}"#,
                r#"{"born":"1300:0:r_aaaaaaaaaaaa","f":{"folder":["f_0000000000000001",null]},"id":"t_0000000000000001","t":"tree"}"#,
                r#"{"born":"1300:0:r_aaaaaaaaaaaa","id":"t_0000000000000001","life":["dead",null],"t":"tree"}"#,
                r#"{"born":null,"f":{"parent":[{"step":"basics","tree":"t_0000000000000001"},null]},"id":"t_0000000000000002","life":["alive",null],"t":"tree"}"#,
            ]
        );
    }

    #[test]
    fn a_register_written_on_a_dead_step_keeps_its_stored_life_and_a_revival_does_not() {
        let binding = RoadmapBinding::new().unwrap();
        let codec = RecordCodec::new(Arc::clone(binding.registry())).unwrap();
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
        let codec = RecordCodec::new(Arc::clone(binding.registry())).unwrap();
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
        let codec = RecordCodec::new(Arc::clone(binding.registry())).unwrap();
        let scope = codec.tree_scope(TreeId::new("t_0000000000000001").unwrap());
        let decoded = |row: &str| {
            let row =
                Row::decode(binding.registry(), &Json::parse(row.as_bytes()).unwrap()).unwrap();
            let address = codec.address(&scope, RoadmapType::Node, row.id());
            let step = codec.step(&address, row.record()).unwrap();
            (step.written_color(), step.color(), step.ord().cloned())
        };

        let unset = decoded(
            r#"{"t":"node","id":"basics","life":["alive","1000:0:r_aaaaaaaaaaaa"],"seq":1,"rc":1,"ru":1}"#,
        );
        let written = decoded(
            r#"{"t":"node","id":"basics","life":["alive","1000:0:r_aaaaaaaaaaaa"],"f":{"color":["plum","1000:0:r_aaaaaaaaaaaa"],"ord":["a0","1000:0:r_aaaaaaaaaaaa"]},"seq":1,"rc":1,"ru":1}"#,
        );

        assert_eq!(unset, (None, Hue::Terracotta, None));
        assert_eq!(
            written,
            (Some(Hue::Plum), Hue::Plum, Some(FracKey::new("a0")))
        );
    }

    #[test]
    fn the_codec_refuses_a_registry_type_or_field_it_does_not_decode() {
        let registry = String::from_utf8(RoadmapBinding::REGISTRY.to_vec()).unwrap();
        let refused = |registry: &str| {
            let registry = Registry::load(&Json::parse(registry.as_bytes()).unwrap()).unwrap();
            RecordCodec::new(Arc::new(registry)).err().map(|error| error.to_string())
        };

        let memo = r#"{ "type": "stepMemo", "scope": "overlay", "identity": "keyed", "key": { "ref": "node" }, "life": false, "visibleWhen": ["text"], "origins": ["replica"], "fields": { "text": { "kind": "text", "writer": "client", "unit": "chars", "max": 100 } } },"#;
        let with_type = registry.replacen(r#""types": ["#, &format!(r#""types": [{memo}"#), 1);

        let note =
            r#""text": { "kind": "text", "writer": "client", "unit": "chars", "max": 16000 }"#;
        let mood =
            r#""mood": { "kind": "lww", "writer": "client", "domain": { "type": "string" } }"#;
        let with_field = registry.replacen(note, &format!("{note}, {mood}"), 1);

        assert_eq!(
            refused(&with_type),
            Some(
                r#"the registry declares a type "stepMemo", which roadmap does not decode"#
                    .to_owned()
            )
        );
        assert_eq!(
            refused(&with_field),
            Some(
                r#"the registry's "stepNote" declares a field "mood", which roadmap does not decode"#
                    .to_owned()
            )
        );
    }

    #[test]
    fn the_codec_refuses_a_registry_whose_links_it_reads_records_by_are_not_what_it_reads_them_as()
    {
        let registry = String::from_utf8(RoadmapBinding::REGISTRY.to_vec()).unwrap();
        let refused = |registry: &str| {
            let registry = Registry::load(&Json::parse(registry.as_bytes()).unwrap()).unwrap();
            RecordCodec::new(Arc::new(registry)).err().map(|error| error.to_string())
        };

        let opens = r#""opens": { "kind": "lww", "writer": "client", "ref": "tree" }"#;
        let unref =
            r#""opens": { "kind": "lww", "writer": "client", "domain": { "type": "string" } }"#;
        let opens_by_no_ref = registry.replacen(opens, unref, 1);

        let proposal_thread =
            r#""threadId": { "kind": "const", "writer": "client", "ref": "coachThread" }"#;
        let parent = r#""threadId": { "kind": "const", "writer": "client", "ref": "coachThread", "parent": true }"#;
        let proposals_under_threads = registry.replacen(proposal_thread, parent, 1);

        let messages_beside_threads = registry.replacen(parent, proposal_thread, 1);

        let naming_messages =
            r#""threadId": { "kind": "const", "writer": "client", "ref": "coachMessage" }"#;
        let proposals_by_messages = registry.replacen(proposal_thread, naming_messages, 1);

        assert_eq!(
            refused(&opens_by_no_ref),
            Some(
                r#"the registry's "pointer" field "opens" declares no ref, and roadmap reads records by it as one"#
                    .to_owned()
            )
        );
        assert_eq!(
            refused(&proposals_under_threads),
            Some(
                r#"the registry's "coachProposal" field "threadId" is its type's parent, which the store finds children by, and roadmap reads records by it as a ref"#
                    .to_owned()
            )
        );
        assert_eq!(
            refused(&messages_beside_threads),
            Some(
                r#"the registry's "coachMessage" field "threadId" is not its type's parent, and roadmap reads its records as children under it"#
                    .to_owned()
            )
        );
        assert_eq!(
            refused(&proposals_by_messages),
            Some(
                r#"the registry's "coachProposal" field "threadId" names "coachMessage", and roadmap reads it as naming "coachThread""#
                    .to_owned()
            )
        );
    }
}
