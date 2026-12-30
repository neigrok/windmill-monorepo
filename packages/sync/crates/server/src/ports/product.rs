use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Debug};
use std::future::Future;
use std::marker::PhantomData;
use std::sync::Arc;

use sync_core::clock::EpochMs;
use sync_core::declarations::fields::FieldDecl;
use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::TypeDecl;
use sync_core::delta::{Delta, TextWrite};
use sync_core::digest::RegistryFingerprint;
use sync_core::errors::{RecordError, RecordFault};
use sync_core::id::{
    AccountId, CommandId, FieldId, GestureId, ProductName, RecordId, RecordKey, ReplicaId,
    RequestId, ScopeKey, ScopePlace, ScopeRef, TreeId, TypeId,
};
use sync_core::json::{Json, Object};
use sync_core::number::Number;
use sync_core::record::{Born, Lattices, Life, LifeState, ObjectMembers, Part, Register};
use sync_core::row::Row;
use sync_core::seq::{IntentNumber, Serial};
use sync_core::stamp::{ServerStamp, Stamp};
use sync_core::versions::Slot;

use crate::access::Reader;
use crate::errors::{BindingError, RuleError, StoreFault};
use crate::ports::store::{Epoch, RowAddress, ScopeHead, Stored, TextField};
use crate::revisions::{BudgetPrune, RevisionBudget, RevisionPrune};

// A product plugged into the engine, each part generic over the store's product storage it keeps its tables in.
pub struct Binding<R, C, I, E, P> {
    registry: Arc<Registry>,
    rules: R,
    commands: C,
    inverses: I,
    elsewhere: E,
    projection: P,
    revisions_kept: RevisionsKept,
}

impl<R, C, I, E, P> Binding<R, C, I, E, P>
where
    R: ResolvedPart,
    C: ResolvedPart,
    I: ResolvedPart,
    E: ResolvedPart,
    P: ResolvedPart,
{
    // Every part resolved under the binding's registry, whichever load; a part of another is refused, named.
    pub fn new(
        registry: Arc<Registry>,
        rules: R,
        commands: C,
        inverses: I,
        elsewhere: E,
        projection: P,
        revisions_kept: RevisionsKept,
    ) -> Result<Self, BindingError> {
        for part in BindingPart::all() {
            let resolved = match part {
                BindingPart::Rules => rules.registry_fingerprint(),
                BindingPart::Commands => commands.registry_fingerprint(),
                BindingPart::Inverses => inverses.registry_fingerprint(),
                BindingPart::Elsewhere => elsewhere.registry_fingerprint(),
                BindingPart::Projection => projection.registry_fingerprint(),
            };
            match resolved {
                Some(foreign_registry) if foreign_registry != registry.fingerprint() => {
                    return Err(BindingError::ForeignPart {
                        part,
                        foreign_registry,
                        registry: registry.fingerprint(),
                    });
                }
                Some(_) | None => {}
            }
        }

        Ok(Self {
            registry,
            rules,
            commands,
            inverses,
            elsewhere,
            projection,
            revisions_kept,
        })
    }
}

// A part of a binding, as a refusal names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindingPart {
    Rules,
    Commands,
    Inverses,
    Elsewhere,
    Projection,
}

impl BindingPart {
    pub fn all() -> [Self; 5] {
        [
            Self::Rules,
            Self::Commands,
            Self::Inverses,
            Self::Elsewhere,
            Self::Projection,
        ]
    }
}

impl fmt::Display for BindingPart {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::Rules => "rules",
            Self::Commands => "commands",
            Self::Inverses => "inverses",
            Self::Elsewhere => "elsewhere",
            Self::Projection => "projection",
        };
        formatter.write_str(name)
    }
}

impl<R, C, I, E, P> Binding<R, C, I, E, P> {
    pub fn registry(&self) -> &Arc<Registry> {
        &self.registry
    }

    pub fn rules(&self) -> &R {
        &self.rules
    }

    pub fn commands(&self) -> &C {
        &self.commands
    }

    pub fn inverses(&self) -> &I {
        &self.inverses
    }

    pub fn elsewhere(&self) -> &E {
        &self.elsewhere
    }

    pub fn projection(&self) -> &P {
        &self.projection
    }

    pub fn revisions_kept(&self) -> RevisionsKept {
        self.revisions_kept
    }
}

// The registry a product part resolved its declarations under, none for a part that holds no declaration.
pub trait ResolvedPart {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint>;
}

// Which superseded text heads the revision table keeps: every one, each field's latest, or those within a budget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevisionsKept {
    All,
    Latest(usize),
    Within(RevisionBudget),
}

impl RevisionsKept {
    // The cut an admission at `now` owes the histories it added to; none where it replaced no text.
    pub fn prune(self, replaced: BTreeSet<TextField>, now: EpochMs) -> Option<RevisionPrune> {
        if replaced.is_empty() {
            return None;
        }

        match self {
            Self::All => None,
            Self::Latest(latest) => {
                let latest_by_field = replaced.into_iter().map(|field| (field, latest));
                Some(RevisionPrune::Latest(latest_by_field.collect()))
            }
            Self::Within(budget) => Some(RevisionPrune::Within(BudgetPrune::new(
                budget, replaced, now,
            ))),
        }
    }
}

// Only the engine makes one, tied to its view, so a read no access rule answered, or kept for later, does not compile.
pub struct ReadScope<L> {
    key: ScopeKey,
    view: PhantomData<fn(L)>,
}

impl<L> ReadScope<L> {
    pub(crate) fn new(key: ScopeKey) -> Self {
        Self {
            key,
            view: PhantomData,
        }
    }

    pub fn key(&self) -> &ScopeKey {
        &self.key
    }
}

// All a step 7 replay rule reads: the intent's own locked scope and the product's storage; it proves no other scope.
pub trait OwnScope<T>: Send + Sized {
    // The product's own tables, which reach no engine repository, so engine rows are read only by the proofs below.
    fn storage(&mut self) -> &mut T;

    // The intent's own scope, which step 3.7 cleared.
    fn own_scope(&self) -> ReadScope<Self>;

    // The scope's head as locked, or as the admission's reads of it stand to the closing read; none where none stands.
    fn head(&mut self, scope: &ReadScope<Self>) -> Option<&ScopeHead>;

    // The account the scope belongs to, which no write changes, so reading it stands on nothing.
    fn owner(&self, scope: &ReadScope<Self>) -> Option<&AccountId>;

    // A child type's rows as stored under these parents, each in its parent's scope; a foreign type is a fault.
    fn find_children(
        &mut self,
        parents: &[(ReadScope<Self>, RecordKey)],
        child_type: &TypeDecl,
    ) -> impl Future<Output = Result<BTreeMap<RowAddress, Row>, RuleError>> + Send;

    // Records by id as the scope holds them, staged or stored, spent ids included; a foreign type is a fault.
    fn find_stored(
        &mut self,
        scope: &ReadScope<Self>,
        type_decl: &TypeDecl,
        ids: &[RecordId],
    ) -> impl Future<Output = Result<Vec<Stored>, RuleError>> + Send;

    // Every alive row the scope stores, by type and id.
    fn find_alive_rows(
        &mut self,
        scope: &ReadScope<Self>,
    ) -> impl Future<Output = Result<Vec<Row>, RuleError>> + Send;

    // Every row of one type the scope stores, dead ones included, by id; a foreign type is a fault.
    fn find_rows(
        &mut self,
        scope: &ReadScope<Self>,
        type_decl: &TypeDecl,
    ) -> impl Future<Output = Result<Vec<Row>, RuleError>> + Send;

    // The scope's alive rows whose field names one of the ids; any field but a declared non-parent ref is a fault.
    fn find_by_ref(
        &mut self,
        scope: &ReadScope<Self>,
        field: &FieldDecl,
        ids: &[RecordId],
    ) -> impl Future<Output = Result<Vec<Row>, RuleError>> + Send;
}

// What an admission holds or has seen, by cleared scope; an overlay's tree is guarded only, unless named to hold it.
pub trait Locked<T>: OwnScope<T> {
    // Whether `declared` answers the scope: a rule that reads what its discovery chose asks first.
    fn declares(&self, scope: &ScopeKey) -> bool;

    // The intent's own scope or one step 8 declared and cleared, evidence's included; an undeclared scope is a fault.
    fn declared(&self, scope: &ScopeKey) -> Result<ReadScope<Self>, StoreFault>;

    // A named tree he reads, held to the commit as `head` is; private, dead or absent: `not-found`; unnamed: a fault.
    fn readable(&mut self, tree: &TreeId) -> Result<ReadScope<Self>, RuleError>;

    // One of his scopes its builder named as own, keyed for him by the library; one it never named is a fault.
    fn named_own(&self, scope: &ScopeRef) -> Result<ReadScope<Self>, StoreFault>;

    // Each id's state in the scope; a global id the scope does not hold is locked, then looked up elsewhere.
    fn find_id_states(
        &mut self,
        scope: &ReadScope<Self>,
        type_decl: &TypeDecl,
        ids: &[RecordId],
    ) -> impl Future<Output = Result<BTreeMap<RecordId, IdState>, RuleError>> + Send;
}

// Step 8's discovery: his own scopes unlocked, which only his lock moves while alive; the sweep may purge a dead tree.
pub trait Discovery<T>: Locked<T> {
    // A type's rows, dead ones included, in his product scope or each alive overlay of his own trees, in one read.
    fn find_own_rows(
        &mut self,
        type_decl: &TypeDecl,
    ) -> impl Future<Output = Result<BTreeMap<RowAddress, Row>, RuleError>> + Send;

    // A tree type's rows at the ids asked, dead ones included, in his alive trees alone, in one read.
    fn find_own_tree_rows(
        &mut self,
        type_decl: &TypeDecl,
        ids: &BTreeMap<TreeId, BTreeSet<RecordId>>,
    ) -> impl Future<Output = Result<BTreeMap<RowAddress, Row>, RuleError>> + Send;

    // An overlay type's alive rows whose field (as `find_by_ref` finds it) names an id, in his overlays of his own trees.
    fn find_own_by_ref(
        &mut self,
        trees: &[TreeId],
        field: &FieldDecl,
        ids: &[RecordId],
    ) -> impl Future<Output = Result<BTreeMap<RowAddress, Row>, RuleError>> + Send;

    // The heads of those of these trees the caller owns, alive or dead; another's or an absent one answers none.
    fn find_own_trees(
        &mut self,
        trees: &[TreeId],
    ) -> impl Future<Output = Result<Vec<ScopeHead>, RuleError>> + Send;
}

// A check, a replay, a run or an undo that asks for a `Discovery` does not compile.
#[cfg(doctest)]
#[doc = include_str!("discovery_bounds.md")]
pub struct DiscoveryBounds;

// A replay rule that asks step 7 for a `Locked`, a tree, a declared scope or id states does not compile.
#[cfg(doctest)]
#[doc = include_str!("own_scope_bounds.md")]
pub struct OwnScopeBounds;

// The rules: the scopes an intent reaches, then the check that may refuse or append deltas.
pub trait Rules<T>: Send + Sync {
    fn declare<D: Discovery<T>>(
        &self,
        intent: &IntentView<'_>,
        discovery: &mut D,
    ) -> impl Future<Output = Result<Declared, RuleError>> + Send;

    fn check<L: Locked<T>>(
        &self,
        intent: &IntentView<'_>,
        joined: &[Change],
        locked: &mut L,
    ) -> impl Future<Output = Result<Effects<ServerDelta>, RuleError>> + Send;
}

// A replay is found in the intent's own scope before guards; every call declares its scopes, then answers under locks.
pub trait Commands<T>: Send + Sync {
    // What a replay rule finds in the intent's own scope, carried to the answer it gives under step 8's locks.
    type Replay: Send;

    // Step 7: a call's replay of one answered, past its guards, read in the intent's scope alone.
    fn find_replay<O: OwnScope<T>>(
        &self,
        call: &CommandCall<'_>,
        own: &mut O,
    ) -> impl Future<Output = Result<Option<Self::Replay>, RuleError>> + Send;

    // Step 8: the scopes a call reaches, a replay's as a first call's.
    fn declare<D: Discovery<T>>(
        &self,
        call: &CommandCall<'_>,
        discovery: &mut D,
    ) -> impl Future<Output = Result<Declared, RuleError>> + Send;

    // Step 8, under the locks: the answer of the replay step 7 found.
    fn replay<L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        replay: Self::Replay,
        locked: &mut L,
    ) -> impl Future<Output = Result<CommandOutcome, RuleError>> + Send;

    // Step 8, under the locks: a first call's run.
    fn run<L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        locked: &mut L,
    ) -> impl Future<Output = Result<CommandOutcome, RuleError>> + Send;
}

// For a product declaring no command; a registry that declares one is refused, so no call reaches it unbound.
pub struct NoCommands(RegistryFingerprint);

impl NoCommands {
    pub fn new(registry: &Registry) -> Result<Self, BindingError> {
        let mut products = registry.commands().iter().filter(|command| command.engine().is_none());
        match products.find(|command| !command.inverse()) {
            Some(unbound) => Err(BindingError::UnboundCommand(unbound.name().into())),
            None => Ok(Self(registry.fingerprint())),
        }
    }
}

impl ResolvedPart for NoCommands {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        Some(self.0)
    }
}

impl<T> Commands<T> for NoCommands {
    type Replay = ();

    async fn find_replay<O: OwnScope<T>>(
        &self,
        _call: &CommandCall<'_>,
        _own: &mut O,
    ) -> Result<Option<()>, RuleError> {
        unreachable!("the registry declares no command")
    }

    async fn declare<D: Discovery<T>>(
        &self,
        _call: &CommandCall<'_>,
        _discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        unreachable!("the registry declares no command")
    }

    async fn replay<L: Locked<T>>(
        &self,
        _call: &CommandCall<'_>,
        _replay: (),
        _locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        unreachable!("the registry declares no command")
    }

    async fn run<L: Locked<T>>(
        &self,
        _call: &CommandCall<'_>,
        _locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        unreachable!("the registry declares no command")
    }
}

// What a product holds outside every scope: global ids, read under their locks, and the owners an account hides.
pub trait Elsewhere<T>: Send + Sync {
    fn held<L: Locked<T>>(
        &self,
        keys: &[RecordKey],
        locked: &mut L,
    ) -> impl Future<Output = Result<Vec<RecordKey>, StoreFault>> + Send;

    // Which of these owners' open trees the account is not shown.
    fn find_hidden_owners(
        &self,
        account: &AccountId,
        owners: &BTreeSet<AccountId>,
        storage: &mut T,
    ) -> impl Future<Output = Result<HiddenOwners, StoreFault>> + Send;
}

// Whose open trees an account is not shown, as its product says: each answers it as a private one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HiddenOwners {
    owners: BTreeSet<AccountId>,
}

impl HiddenOwners {
    pub fn new(owners: BTreeSet<AccountId>) -> Self {
        Self { owners }
    }

    // The product is asked of open trees of other accounts alone: any other answers as it does without it, and as soon.
    pub async fn find<T: Send, E: Elsewhere<T>>(
        elsewhere: &E,
        reader: Reader<'_>,
        heads: &[ScopeHead],
        storage: &mut T,
    ) -> Result<Self, StoreFault> {
        let Some(account) = reader.principal() else {
            return Ok(Self::default());
        };

        let strangers = heads.iter().filter(|head| head.readership().open() && !reader.owns(head));
        let strangers: BTreeSet<AccountId> = strangers.map(|head| head.owner().clone()).collect();
        if strangers.is_empty() {
            return Ok(Self::default());
        }

        elsewhere.find_hidden_owners(account, &strangers, storage).await
    }

    pub fn with(self, other: Self) -> Self {
        Self {
            owners: self.owners.into_iter().chain(other.owners).collect(),
        }
    }

    pub fn contains(&self, owner: &AccountId) -> bool {
        self.owners.contains(owner)
    }
}

// For a product that holds nothing outside its scopes.
pub struct NothingElsewhere;

impl ResolvedPart for NothingElsewhere {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        None
    }
}

impl<T: Send> Elsewhere<T> for NothingElsewhere {
    async fn held<L: Locked<T>>(
        &self,
        _keys: &[RecordKey],
        _locked: &mut L,
    ) -> Result<Vec<RecordKey>, StoreFault> {
        Ok(Vec::new())
    }

    async fn find_hidden_owners(
        &self,
        _account: &AccountId,
        _owners: &BTreeSet<AccountId>,
        _storage: &mut T,
    ) -> Result<HiddenOwners, StoreFault> {
        Ok(HiddenOwners::default())
    }
}

// A pure projection of the committed admission, written in its commit through the product storage it is handed.
pub trait Projection<T>: Send + Sync {
    type Writes: Send;

    fn project(&self, committed: &Committed) -> Self::Writes;

    fn write(
        &self,
        writes: Self::Writes,
        storage: &mut T,
    ) -> impl Future<Output = Result<(), StoreFault>> + Send;

    // What the product keeps of scopes whose rows are purged for good goes in the same commit.
    fn scopes_purged(
        &self,
        scopes: &[ScopeKey],
        storage: &mut T,
    ) -> impl Future<Output = Result<(), StoreFault>> + Send;

    // Deletes an account's product data in the commit closing it, tree listings included; a rerun finds its work done.
    fn account_erased(
        &self,
        account: &AccountId,
        storage: &mut T,
    ) -> impl Future<Output = Result<(), StoreFault>> + Send;
}

// A product asking for an engine repository through `OwnScope::storage()` or a `Projection`'s storage does not compile.
#[cfg(doctest)]
#[doc = include_str!("product_storage_bounds.md")]
pub struct ProductStorageBounds;

// A product's commands as one enum, so dispatch is an exhaustive match over its `Commands` and `Inverses`.
pub trait ProductCommand: Copy + Debug + Send + Sync + 'static {
    const ALL: &'static [Self];
    const INVERSE: bool;

    fn name(self) -> &'static str;
}

// The registry's product commands of one port, resolved to the product's enum as the binding is built.
#[derive(Debug)]
pub struct CommandTable<K> {
    registry_fingerprint: RegistryFingerprint,
    commands: BTreeMap<CommandId, K>,
}

impl<K: ProductCommand> CommandTable<K> {
    pub fn new(registry: &Registry) -> Result<Self, BindingError> {
        let mut commands = BTreeMap::new();
        let products = registry.commands().iter().filter(|declared| declared.engine().is_none());
        for declared in products.filter(|declared| declared.inverse() == K::INVERSE) {
            let Some(command) = K::ALL.iter().find(|command| command.name() == declared.name())
            else {
                return Err(BindingError::UnboundCommand(declared.name().into()));
            };
            commands.insert(declared.id(), *command);
        }

        let bound: BTreeSet<&str> = commands.values().map(|command| command.name()).collect();
        let mut named = K::ALL.iter().map(|command| command.name());
        if let Some(undeclared) = named.find(|name| !bound.contains(name)) {
            return Err(BindingError::UndeclaredCommand(undeclared.into()));
        }

        Ok(Self {
            registry_fingerprint: registry.fingerprint(),
            commands,
        })
    }

    pub fn registry_fingerprint(&self) -> RegistryFingerprint {
        self.registry_fingerprint
    }

    // The product's command for an id; one of the engine's or of the other port answers none.
    pub fn command(&self, id: CommandId) -> Option<K> {
        self.commands.get(&id).copied()
    }
}

// A product's record types as one enum, each with every field the product reads of it.
pub trait ProductType: Copy + Ord + Send + Sync + 'static {
    const ALL: &'static [Self];

    fn name(self) -> &'static str;

    fn fields(self) -> &'static [&'static str];
}

// What the registry declares, by the product's own names: resolved as the binding is built, none unknown to either.
pub struct TypeTable<K> {
    registry: Arc<Registry>,
    product: ProductName,
    declarations: BTreeMap<K, Arc<TypeDecl>>,
    types: BTreeMap<TypeId, K>,
}

impl<K: ProductType> TypeTable<K> {
    pub fn new(product: &'static str, registry: Arc<Registry>) -> Result<Self, BindingError> {
        for declared in registry.types() {
            let Some(bound) = K::ALL.iter().find(|bound| bound.name() == declared.name()) else {
                return Err(BindingError::UnboundType {
                    product,
                    type_name: declared.name().into(),
                });
            };

            let mut fields = declared.fields().iter().map(FieldDecl::name);
            if let Some(unbound) = fields.find(|field| !bound.fields().contains(field)) {
                return Err(BindingError::UnboundField {
                    product,
                    type_name: bound.name(),
                    field: unbound.into(),
                });
            }
        }

        let mut declarations = BTreeMap::new();
        let mut types = BTreeMap::new();
        for &bound in K::ALL {
            let type_name = bound.name();
            let Some(declared) = registry.type_decl(type_name) else {
                return Err(BindingError::UndeclaredType { product, type_name });
            };

            let mut fields = bound.fields().iter();
            if let Some(&field) = fields.find(|field| declared.field(field).is_none()) {
                return Err(BindingError::UndeclaredField {
                    product,
                    type_name,
                    field,
                });
            }

            types.insert(declared.id(), bound);
            declarations.insert(bound, Arc::clone(declared));
        }

        let Some(product_id) = registry.product_id(product) else {
            return Err(BindingError::UndeclaredProduct(product));
        };
        let product = registry.product(product_id).name().clone();

        Ok(Self {
            registry,
            product,
            declarations,
            types,
        })
    }

    // The registry every declaration was resolved under.
    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    pub fn type_decl(&self, product_type: K) -> &Arc<TypeDecl> {
        let Some(declared) = self.declarations.get(&product_type) else {
            unreachable!("every type of the product was resolved with the table");
        };
        declared
    }

    pub fn field(&self, product_type: K, name: &'static str) -> &FieldDecl {
        let Some(field) = self.type_decl(product_type).field(name) else {
            unreachable!("every field a product's type names was resolved with the table");
        };
        field
    }

    // The product's type of an id of its own registry, the one its engine holds.
    pub fn product_type(&self, id: TypeId) -> K {
        let Some(product_type) = self.types.get(&id) else {
            unreachable!("the engine holds the types of the registry the product was bound with");
        };
        *product_type
    }

    // The one scope of the product an account's own records live in.
    pub fn account_scope(&self, account: &AccountId) -> ScopeKey {
        ScopeKey::named(&ScopePlace::Product {
            account: account.clone(),
            product: self.product.clone(),
        })
    }
}

// Who an intent came from (D-23): a replica's numbered intent, or the server, with its request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    Replica { replica: ReplicaId, n: IntentNumber },
    Server { request: Option<RequestId> },
}

// One intent delta as shaped: a replica's as stamped, or the server's, whose null stamps step 9 mints.
#[derive(Clone, Debug, PartialEq)]
pub enum IntentDelta {
    Replica { id: RecordId, delta: Delta },
    Server(ServerDelta),
}

impl IntentDelta {
    pub fn id(&self) -> &RecordId {
        match self {
            Self::Replica { id, .. } => id,
            Self::Server(delta) => delta.id(),
        }
    }

    pub fn type_decl(&self) -> &Arc<TypeDecl> {
        match self {
            Self::Replica { delta, .. } => delta.type_decl(),
            Self::Server(delta) => delta.type_decl(),
        }
    }

    pub fn born(&self) -> Option<WriteStamp> {
        match self {
            Self::Replica { delta, .. } => {
                let born = delta.lattices().born();
                born.map(|born| WriteStamp::Carried(born.stamp()))
            }
            Self::Server(delta) => delta.born(),
        }
    }

    pub fn life(&self) -> Option<Stamped<LifeState>> {
        match self {
            Self::Replica { delta, .. } => {
                let life = delta.lattices().life();
                life.map(|life| Stamped::new(life.state(), WriteStamp::Carried(life.stamp())))
            }
            Self::Server(delta) => delta.life().cloned(),
        }
    }

    // The stamp the delta writes a register at, none when it leaves the register alone.
    pub fn register_stamp(&self, field: &FieldDecl) -> Option<WriteStamp> {
        match self {
            Self::Replica { delta, .. } => {
                let register = delta.lattices().register(field);
                register.map(|register| WriteStamp::Carried(register.stamp()))
            }
            Self::Server(delta) => {
                let register = delta.registers().get(&field.id());
                register.map(Stamped::stamp)
            }
        }
    }
}

// D-19: a register's stamp the intent expects as stored, or none for an unset register.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Guard {
    key: RecordKey,
    field: FieldId,
    stamp: Option<Stamp>,
}

impl Guard {
    pub fn new(key: RecordKey, field: FieldId, stamp: Option<Stamp>) -> Self {
        Self { key, field, stamp }
    }

    pub fn key(&self) -> &RecordKey {
        &self.key
    }

    pub fn field(&self) -> FieldId {
        self.field
    }

    pub fn stamp(&self) -> Option<&Stamp> {
        self.stamp.as_ref()
    }
}

// An intent as a product sees it, with the slots its restore may write, declared by its rules as deltas are.
#[derive(Clone, Copy, Debug)]
pub struct IntentView<'i> {
    scope: &'i ScopeKey,
    caller: &'i AccountId,
    origin: &'i Origin,
    server_now: EpochMs,
    epoch: &'i Epoch,
    deltas: &'i [IntentDelta],
    guards: &'i [Guard],
    restorable_slots: &'i [(RecordKey, Slot)],
}

impl<'i> IntentView<'i> {
    pub fn new(
        scope: &'i ScopeKey,
        caller: &'i AccountId,
        origin: &'i Origin,
        server_now: EpochMs,
        epoch: &'i Epoch,
        deltas: &'i [IntentDelta],
        guards: &'i [Guard],
    ) -> Self {
        Self {
            scope,
            caller,
            origin,
            server_now,
            epoch,
            deltas,
            guards,
            restorable_slots: &[],
        }
    }

    pub fn with_restorable_slots(self, restorable_slots: &'i [(RecordKey, Slot)]) -> Self {
        Self {
            restorable_slots,
            ..self
        }
    }

    pub fn scope(&self) -> &'i ScopeKey {
        self.scope
    }

    pub fn caller(&self) -> &'i AccountId {
        self.caller
    }

    pub fn origin(&self) -> &'i Origin {
        self.origin
    }

    pub fn server_now(&self) -> EpochMs {
        self.server_now
    }

    pub fn epoch(&self) -> &'i Epoch {
        self.epoch
    }

    pub fn deltas(&self) -> &'i [IntentDelta] {
        self.deltas
    }

    pub fn guards(&self) -> &'i [Guard] {
        self.guards
    }

    // The slots a restore writes where its conditions hold, a whole record being its life; joined changes say which.
    pub fn restorable_slots(&self) -> &'i [(RecordKey, Slot)] {
        self.restorable_slots
    }
}

// A command as an intent calls it: its arguments with times clamped, and as they were sent.
#[derive(Clone, Copy, Debug)]
pub struct CommandCall<'c> {
    intent: IntentView<'c>,
    command: CommandId,
    args: &'c Json,
    sent_args: &'c Json,
}

impl<'c> CommandCall<'c> {
    pub fn new(
        intent: IntentView<'c>,
        command: CommandId,
        args: &'c Json,
        sent_args: &'c Json,
    ) -> Self {
        Self {
            intent,
            command,
            args,
            sent_args,
        }
    }

    pub fn intent(&self) -> &IntentView<'c> {
        &self.intent
    }

    pub fn command(&self) -> CommandId {
        self.command
    }

    // What the command writes from: no time in them is past the skew bound.
    pub fn args(&self) -> &'c Json {
        self.args
    }

    // What a replay is compared by: the same call sent again holds the same.
    pub fn sent_args(&self) -> &'c Json {
        self.sent_args
    }
}

// An id's state in a scope as a rule reads it: none, alive, dead, or held elsewhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdState {
    None,
    Alive { born: Option<Born> },
    Dead { born: Option<Born> },
    Foreign,
}

impl IdState {
    // The state of an id its scope stores: alive or dead with its born, dead for good once spent.
    pub fn new(stored: &Stored) -> Self {
        let born = stored.record().lattices().born().copied();
        match stored.alive_row() {
            Some(_) => Self::Alive { born },
            None => Self::Dead { born },
        }
    }

    // An unstored id's state: foreign when held elsewhere or when the tree it would govern is another record's.
    pub fn fresh(address: &RowAddress, held_elsewhere: bool, governed: Option<&ScopeHead>) -> Self {
        let governor = governed.map(ScopeHead::governor);
        let governed_by_another = governor.is_some_and(|governor| governor != Some(address));
        if held_elsewhere || governed_by_another {
            return Self::Foreign;
        }
        Self::None
    }
}

// Every scope an intent may touch, declared before locks: targets, and trees reached in place, targets if readable.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Declared {
    scopes: BTreeSet<ScopeKey>,
    standing_trees: BTreeSet<TreeId>,
}

impl Declared {
    pub fn new(scopes: BTreeSet<ScopeKey>) -> Self {
        Self {
            scopes,
            standing_trees: BTreeSet::new(),
        }
    }

    pub fn with_standing_trees(self, standing_trees: BTreeSet<TreeId>) -> Self {
        Self {
            standing_trees,
            ..self
        }
    }

    pub fn scopes(&self) -> &BTreeSet<ScopeKey> {
        &self.scopes
    }

    pub fn standing_trees(&self) -> &BTreeSet<TreeId> {
        &self.standing_trees
    }
}

// A stamp a server write names: one step 9 mints, or one the record already carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteStamp {
    Minted,
    Carried(Stamp),
}

impl WriteStamp {
    // As a server's wire writes it: a stamp, or the null step 9 mints.
    pub fn decode(stamp: &Json) -> Result<Self, RecordError> {
        match stamp {
            Json::Null => Ok(Self::Minted),
            Json::String(_)
            | Json::Bool(_)
            | Json::Number(_)
            | Json::Array(_)
            | Json::Object(_) => {
                let stamp = Stamp::decode(stamp);
                let stamp =
                    stamp.map_err(|error| RecordError::new("", RecordFault::Stamp(error)))?;
                Ok(Self::Carried(stamp))
            }
        }
    }

    pub fn to_json(self) -> Json {
        match self {
            Self::Minted => Json::Null,
            Self::Carried(stamp) => stamp.to_json(),
        }
    }
}

// A life or a register value a server delta writes, at the stamp it names.
#[derive(Clone, Debug, PartialEq)]
pub struct Stamped<T> {
    value: T,
    stamp: WriteStamp,
}

impl<T> Stamped<T> {
    pub fn new(value: T, stamp: WriteStamp) -> Self {
        Self { value, stamp }
    }

    pub fn value(&self) -> &T {
        &self.value
    }

    pub fn stamp(&self) -> WriteStamp {
        self.stamp
    }
}

impl Stamped<Json> {
    // `[value, stamp]`, as a register's wire writes it.
    pub fn decode(register: &Json) -> Result<Self, RecordError> {
        let Some([value, stamp]) = register.as_array() else {
            let fault = RecordFault::NotARegister(register.kind());
            return Err(RecordError::new("", fault));
        };
        Ok(Self::new(value.clone(), WriteStamp::decode(stamp)?))
    }

    pub fn to_json(&self) -> Json {
        Json::Array([self.value.clone(), self.stamp.to_json()].into())
    }
}

impl Stamped<LifeState> {
    // `['alive'|'dead', stamp]`, as a life's wire writes it.
    pub fn decode(life: &Json) -> Result<Self, RecordError> {
        let Some([state, stamp]) = life.as_array() else {
            return Err(RecordError::new("", RecordFault::NotALife(life.kind())));
        };
        Ok(Self::new(
            LifeState::decode(state)?,
            WriteStamp::decode(stamp)?,
        ))
    }

    pub fn to_json(&self) -> Json {
        let state = Json::String(self.value.name().into());
        Json::Array([state, self.stamp.to_json()].into())
    }
}

// A command's internal replacement of a text head, which no intent's text write can be.
#[derive(Clone, Debug, PartialEq)]
pub struct TextReplacement(Box<str>);

impl TextReplacement {
    pub fn new(text: &str) -> Self {
        Self(text.into())
    }

    pub fn text(&self) -> &str {
        &self.0
    }

    pub fn to_json(&self) -> Json {
        let members = [
            ("replace".into(), Json::Bool(true)),
            ("text".into(), Json::String(self.0.clone())),
        ];
        Json::Object(Object::new(members.into()))
    }
}

// A delta the server builds: stamps minted at step 9 or carried, and texts merged as a replica's.
#[derive(Clone, Debug, PartialEq)]
pub struct ServerDelta {
    type_decl: Arc<TypeDecl>,
    id: RecordId,
    born: Option<WriteStamp>,
    life: Option<Stamped<LifeState>>,
    registers: BTreeMap<FieldId, Stamped<Json>>,
    texts: BTreeMap<FieldId, TextWrite>,
    serials: BTreeMap<FieldId, Serial>,
}

impl ServerDelta {
    const MEMBERS: [&str; 7] = ["born", "f", "id", "life", "t", "v", "x"];

    pub fn new(type_decl: Arc<TypeDecl>, id: RecordId) -> Self {
        Self {
            type_decl,
            id,
            born: None,
            life: None,
            registers: BTreeMap::new(),
            texts: BTreeMap::new(),
            serials: BTreeMap::new(),
        }
    }

    // A delta as the wire writes it, typed and nothing more: `DeltaShape` says what it must hold.
    pub fn decode(registry: &Registry, delta: &Json) -> Result<Self, RecordError> {
        let members = ObjectMembers::new(delta, &Self::MEMBERS)?;

        let type_name = members.required("t")?;
        let Some(type_name) = type_name.as_str() else {
            let fault = RecordFault::NotATypeName(type_name.kind());
            return Err(RecordError::new("t", fault));
        };
        let Some(type_decl) = registry.type_decl(type_name) else {
            let fault = RecordFault::UndeclaredType(type_name.into());
            return Err(RecordError::new("t", fault));
        };

        let id = members.required("id")?;
        let id =
            RecordId::new(id).map_err(|error| RecordError::new("id", RecordFault::Id(error)))?;
        let mut decoded = Self::new(Arc::clone(type_decl), id);

        if let Some(born) = members.get("born") {
            let born = WriteStamp::decode(born).map_err(|error| error.within("born"))?;
            decoded = decoded.with_born(born);
        }
        if let Some(life) = members.get("life") {
            let life = Stamped::<LifeState>::decode(life).map_err(|error| error.within("life"))?;
            decoded = decoded.with_life(*life.value(), life.stamp());
        }

        for part in Part::ALL {
            for (name, written) in part.members(members.object())? {
                let Some(field) = type_decl.field(name) else {
                    let fault = RecordFault::UndeclaredField {
                        type_name: type_name.into(),
                    };
                    return Err(RecordError::new(part.name(), fault));
                };

                let held = match part {
                    Part::Registers => Stamped::<Json>::decode(written).and_then(|register| {
                        let stamp = register.stamp();
                        decoded.with_register(field, register.value, stamp)
                    }),
                    Part::Texts => {
                        TextWrite::decode(written).and_then(|write| decoded.with_text(field, write))
                    }
                    Part::Serials => Serial::parse(written)
                        .ok_or_else(|| {
                            RecordError::new("", RecordFault::NotASerial(written.kind()))
                        })
                        .and_then(|serial| decoded.with_serial(field, serial)),
                };
                decoded = held.map_err(|error| error.within(&format!("{}.{name}", part.name())))?;
            }
        }

        Ok(decoded)
    }

    pub fn with_born(self, born: WriteStamp) -> Self {
        Self {
            born: Some(born),
            ..self
        }
    }

    pub fn with_life(self, state: LifeState, stamp: WriteStamp) -> Self {
        Self {
            life: Some(Stamped::new(state, stamp)),
            ..self
        }
    }

    // A value of one of the type's own register fields.
    pub fn with_register(
        mut self,
        field: &FieldDecl,
        value: Json,
        stamp: WriteStamp,
    ) -> Result<Self, RecordError> {
        self.type_decl.check_own(field)?;
        Part::Registers.check(field)?;

        self.registers.insert(field.id(), Stamped::new(value, stamp));
        Ok(self)
    }

    // A write of one of the type's own text fields, merged against its base.
    pub fn with_text(mut self, field: &FieldDecl, write: TextWrite) -> Result<Self, RecordError> {
        self.type_decl.check_own(field)?;
        Part::Texts.check(field)?;

        self.texts.insert(field.id(), write);
        Ok(self)
    }

    // A value of one of the type's own serial fields.
    pub fn with_serial(mut self, field: &FieldDecl, serial: Serial) -> Result<Self, RecordError> {
        self.type_decl.check_own(field)?;
        Part::Serials.check(field)?;

        self.serials.insert(field.id(), serial);
        Ok(self)
    }

    pub fn type_decl(&self) -> &Arc<TypeDecl> {
        &self.type_decl
    }

    pub fn id(&self) -> &RecordId {
        &self.id
    }

    pub fn born(&self) -> Option<WriteStamp> {
        self.born
    }

    pub fn life(&self) -> Option<&Stamped<LifeState>> {
        self.life.as_ref()
    }

    pub fn registers(&self) -> &BTreeMap<FieldId, Stamped<Json>> {
        &self.registers
    }

    pub fn texts(&self) -> &BTreeMap<FieldId, TextWrite> {
        &self.texts
    }

    pub fn serials(&self) -> &BTreeMap<FieldId, Serial> {
        &self.serials
    }

    // Every stamp the delta names: its born's, its life's, then its registers'.
    pub fn stamps(&self) -> impl Iterator<Item = WriteStamp> {
        let life = self.life.as_ref().map(Stamped::stamp);
        let registers = self.registers.values().map(Stamped::stamp);
        self.born.into_iter().chain(life).chain(registers)
    }

    // Whether the delta leaves a stamp to step 9.
    pub fn mints(&self) -> bool {
        self.stamps().any(|stamp| stamp == WriteStamp::Minted)
    }

    // The delta as the wire writes it, each part it holds nothing of left out.
    pub fn to_json(&self) -> Json {
        self.to_json_with(&BTreeMap::new())
    }

    // The wire form of a command's delta, the texts it replaces beside those it merges.
    pub fn to_json_with(&self, replacements: &BTreeMap<FieldId, TextReplacement>) -> Json {
        let name = |field_id: &FieldId| {
            let Some(field) = self.type_decl.field_by_id(*field_id) else {
                unreachable!("a server delta holds its own type's fields alone");
            };
            Box::<str>::from(field.name())
        };
        let part = |values: BTreeMap<Box<str>, Json>| {
            (!values.is_empty()).then(|| Json::Object(Object::new(values)))
        };

        let registers =
            self.registers.iter().map(|(field, register)| (name(field), register.to_json()));
        let serials = self
            .serials
            .iter()
            .map(|(field, serial)| (name(field), Json::Number(Number::count(serial.get()))));
        let texts = self.texts.iter().map(|(field, write)| (name(field), write.to_json()));
        let replaced = replacements.iter().map(|(field, text)| (name(field), text.to_json()));

        let members = [
            ("t", Some(Json::String(self.type_decl.name().into()))),
            ("id", Some(self.id.to_json())),
            ("born", self.born.map(WriteStamp::to_json)),
            (
                "life",
                self.life.as_ref().map(Stamped::<LifeState>::to_json),
            ),
            ("f", part(registers.collect())),
            ("x", part(texts.chain(replaced).collect())),
            ("v", part(serials.collect())),
        ];
        let held = members.into_iter().filter_map(|(name, member)| Some((name.into(), member?)));
        Json::Object(Object::new(held.collect()))
    }

    // The delta as it joins, each stamp it leaves to step 9 the one the pass minted.
    pub fn stamped(&self, minted: Option<&ServerStamp>) -> Result<Delta, RecordError> {
        let joined_stamp = |stamp: WriteStamp| match (stamp, minted) {
            (WriteStamp::Minted, Some(minted)) => *minted.stamp(),
            (WriteStamp::Minted, None) => {
                unreachable!("a pass that joins a delta leaving a stamp to step 9 mints one")
            }
            (WriteStamp::Carried(carried), Some(_) | None) => carried,
        };

        let mut lattices = Lattices::new(&self.type_decl);
        if let Some(born) = self.born {
            lattices = lattices.with_born(Born::new(joined_stamp(born)))?;
        }
        if let Some(life) = &self.life {
            lattices = lattices.with_life(Life::new(*life.value(), joined_stamp(life.stamp())))?;
        }
        for (field_id, register) in &self.registers {
            let Some(field) = self.type_decl.field_by_id(*field_id) else {
                unreachable!("a server delta holds registers of its own type's fields alone");
            };
            let register = Register::new(register.value().clone(), joined_stamp(register.stamp()));
            lattices = lattices.with_register(field, register)?;
        }

        let mut delta = Delta::new(lattices);
        for (field_id, write) in &self.texts {
            let Some(field) = self.type_decl.field_by_id(*field_id) else {
                unreachable!("a server delta holds texts of its own type's fields alone");
            };
            delta = delta.with_text(field, write.clone())?;
        }
        Ok(delta)
    }
}

// A command's delta: a server delta, and the text heads it replaces outright, which no rule can.
#[derive(Clone, Debug, PartialEq)]
pub struct CommandDelta {
    delta: ServerDelta,
    replacements: BTreeMap<FieldId, TextReplacement>,
}

impl CommandDelta {
    pub fn new(delta: ServerDelta) -> Self {
        Self {
            delta,
            replacements: BTreeMap::new(),
        }
    }

    pub fn with_life(self, state: LifeState, stamp: WriteStamp) -> Self {
        Self {
            delta: self.delta.with_life(state, stamp),
            ..self
        }
    }

    pub fn with_register(
        self,
        field: &FieldDecl,
        value: Json,
        stamp: WriteStamp,
    ) -> Result<Self, RecordError> {
        Ok(Self {
            delta: self.delta.with_register(field, value, stamp)?,
            ..self
        })
    }

    // A merge into one of the delta's own text fields, in place of any replacement it held there.
    pub fn with_text(mut self, field: &FieldDecl, write: TextWrite) -> Result<Self, RecordError> {
        self.delta = self.delta.with_text(field, write)?;
        self.replacements.remove(&field.id());
        Ok(self)
    }

    // A replacement of one of the delta's own text fields, in place of any write it merged there.
    pub fn with_replacement(
        mut self,
        field: &FieldDecl,
        replacement: TextReplacement,
    ) -> Result<Self, RecordError> {
        self.delta.type_decl.check_own(field)?;
        Part::Texts.check(field)?;

        self.delta.texts.remove(&field.id());
        self.replacements.insert(field.id(), replacement);
        Ok(self)
    }

    pub fn delta(&self) -> &ServerDelta {
        &self.delta
    }

    pub fn replacements(&self) -> &BTreeMap<FieldId, TextReplacement> {
        &self.replacements
    }

    // The delta as the receipt counts it.
    pub fn to_json(&self) -> Json {
        self.delta.to_json_with(&self.replacements)
    }
}

// Deltas a product appends, by the scope each lands in: a rule's server deltas, a command's own.
#[derive(Clone, Debug, PartialEq)]
pub struct Effects<D> {
    deltas: BTreeMap<ScopeKey, Vec<D>>,
}

impl<D> Default for Effects<D> {
    fn default() -> Self {
        Self::new()
    }
}

impl<D> Effects<D> {
    pub fn new() -> Self {
        Self {
            deltas: BTreeMap::new(),
        }
    }

    pub fn push(&mut self, scope: ScopeKey, delta: D) {
        self.deltas.entry(scope).or_default().push(delta);
    }

    pub fn deltas(&self) -> &BTreeMap<ScopeKey, Vec<D>> {
        &self.deltas
    }

    pub fn is_empty(&self) -> bool {
        self.deltas.is_empty()
    }
}

// D-20: a record a command wrote or resolved to, the id it came from, its born and its fields.
#[derive(Clone, Debug, PartialEq)]
pub struct WriteEntry {
    type_decl: Arc<TypeDecl>,
    id: RecordId,
    from: Option<RecordId>,
    born: Option<WriteStamp>,
    fields: BTreeMap<FieldId, WriteStamp>,
}

impl WriteEntry {
    pub fn new(type_decl: Arc<TypeDecl>, id: RecordId) -> Self {
        Self {
            type_decl,
            id,
            from: None,
            born: None,
            fields: BTreeMap::new(),
        }
    }

    // A record the call resolved to: born as stored, `from` the called id where it is another.
    pub fn resolved(row: &Row, called: &RecordId) -> Self {
        let entry = Self::new(Arc::clone(row.type_decl()), row.id().clone());
        let entry = match row.record().lattices().born() {
            Some(born) => entry.with_born(WriteStamp::Carried(born.stamp())),
            None => entry,
        };
        if row.id() == called {
            return entry;
        }
        entry.with_from(called.clone())
    }

    pub fn with_from(self, from: RecordId) -> Self {
        Self {
            from: Some(from),
            ..self
        }
    }

    pub fn with_born(self, born: WriteStamp) -> Self {
        Self {
            born: Some(born),
            ..self
        }
    }

    pub fn with_field(mut self, field: &FieldDecl, stamp: WriteStamp) -> Result<Self, RecordError> {
        self.type_decl.check_own(field)?;

        self.fields.insert(field.id(), stamp);
        Ok(self)
    }

    pub fn type_decl(&self) -> &Arc<TypeDecl> {
        &self.type_decl
    }

    pub fn id(&self) -> &RecordId {
        &self.id
    }

    pub fn from(&self) -> Option<&RecordId> {
        self.from.as_ref()
    }

    pub fn born(&self) -> Option<WriteStamp> {
        self.born
    }

    pub fn fields(&self) -> &BTreeMap<FieldId, WriteStamp> {
        &self.fields
    }
}

// A command's run: the deltas it writes, its write map, and its detail for the result.
#[derive(Clone, Debug, PartialEq)]
pub struct CommandOutcome {
    effects: Effects<CommandDelta>,
    write: Vec<WriteEntry>,
    detail: Option<Json>,
}

impl CommandOutcome {
    pub fn new(
        effects: Effects<CommandDelta>,
        write: Vec<WriteEntry>,
        detail: Option<Json>,
    ) -> Self {
        Self {
            effects,
            write,
            detail,
        }
    }

    // A call that writes no delta: the record it resolved to, or none where that record is gone.
    pub fn resolved(write: Option<WriteEntry>) -> Self {
        Self::new(Effects::new(), write.into_iter().collect(), None)
    }

    pub fn effects(&self) -> &Effects<CommandDelta> {
        &self.effects
    }

    pub fn write(&self) -> &[WriteEntry] {
        &self.write
    }

    pub fn detail(&self) -> Option<&Json> {
        self.detail.as_ref()
    }

    pub fn with_effects(self, effects: Effects<CommandDelta>) -> Self {
        Self { effects, ..self }
    }
}

// Who wrote a delta into an admission: the intent itself, its command, or a rule's check.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    Intent,
    Command,
    Check,
}

// One record an admission changed in a scope: as locked, as joined, and which sources created it.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    scope: ScopeKey,
    before: Option<Row>,
    after: Row,
    created_by: BTreeSet<Source>,
}

impl Change {
    pub fn new(
        scope: ScopeKey,
        before: Option<Row>,
        after: Row,
        created_by: BTreeSet<Source>,
    ) -> Self {
        Self {
            scope,
            before,
            after,
            created_by,
        }
    }

    pub fn scope(&self) -> &ScopeKey {
        &self.scope
    }

    pub fn before(&self) -> Option<&Row> {
        self.before.as_ref()
    }

    pub fn after(&self) -> &Row {
        &self.after
    }

    pub fn created_by(&self) -> &BTreeSet<Source> {
        &self.created_by
    }
}

// An admission as it commits: who and when, the records it changed, the scopes it made.
#[derive(Clone, Debug, PartialEq)]
pub struct Committed {
    caller: AccountId,
    origin: Origin,
    gesture: Option<GestureId>,
    server_now: EpochMs,
    changes: Vec<Change>,
    forgotten_texts: BTreeSet<TextField>,
    created: BTreeSet<ScopeKey>,
}

impl Committed {
    pub fn new(
        caller: AccountId,
        origin: Origin,
        gesture: Option<GestureId>,
        server_now: EpochMs,
        changes: Vec<Change>,
        forgotten_texts: BTreeSet<TextField>,
        created: BTreeSet<ScopeKey>,
    ) -> Self {
        Self {
            caller,
            origin,
            gesture,
            server_now,
            changes,
            forgotten_texts,
            created,
        }
    }

    // The account the admission wrote as: a replica's, or the call's.
    pub fn caller(&self) -> &AccountId {
        &self.caller
    }

    pub fn origin(&self) -> &Origin {
        &self.origin
    }

    // What the admissions of one gesture share, or those of one server-origin call.
    pub fn gesture(&self) -> Option<&GestureId> {
        self.gesture.as_ref()
    }

    pub fn server_now(&self) -> EpochMs {
        self.server_now
    }

    pub fn changes(&self) -> &[Change] {
        &self.changes
    }

    // The texts whose every older version went, of a record that no change names too.
    pub fn forgotten_texts(&self) -> &BTreeSet<TextField> {
        &self.forgotten_texts
    }

    pub fn created(&self) -> &BTreeSet<ScopeKey> {
        &self.created
    }
}

#[cfg(test)]
mod tests {
    use sync_core::delta::TextBase;
    use sync_core::record::Record;

    use super::*;

    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    enum DeskType {
        Task,
        Note,
    }

    impl ProductType for DeskType {
        const ALL: &'static [Self] = &[Self::Task, Self::Note];

        fn name(self) -> &'static str {
            match self {
                Self::Task => "task",
                Self::Note => "note",
            }
        }

        fn fields(self) -> &'static [&'static str] {
            match self {
                Self::Task => &["title", "done"],
                Self::Note => &["text"],
            }
        }
    }

    // A registry of the types given, each with the fields it is to declare.
    fn desk_registry(types: &[(&str, &[&str])]) -> Arc<Registry> {
        let types = types.iter().map(|(name, fields)| {
            let fields = fields.iter().map(|field| {
                format!(r#""{field}": {{"kind": "lww", "writer": "client"}}"#)
            });
            let fields: Vec<String> = fields.collect();
            format!(
                r#"{{"type": "{name}", "scope": "product:desk", "identity": "keyed", "idPattern": "^[a-z]{{1,8}}$",
                    "life": false, "origins": ["replica"], "fields": {{{}}}}}"#,
                fields.join(", ")
            )
        });
        let types: Vec<String> = types.collect();
        let document = format!(
            r#"{{"registry": "desk", "version": 1, "minVersion": 1, "products": {{"desk": {{}}}}, "commands": [],
                "types": [{}]}}"#,
            types.join(", ")
        );
        Arc::new(Registry::load(&Json::parse(document.as_bytes()).unwrap()).unwrap())
    }

    #[test]
    fn a_product_binds_no_command_only_where_its_registry_declares_none_and_answers_that_registry()
    {
        let documents = [
            include_bytes!("../../../../../api-contract/gym/sync/gym.registry.json").as_slice(),
            include_bytes!("../../../../../api-contract/journal/sync/journal.registry.json")
                .as_slice(),
        ];
        let registries =
            documents.map(|document| Registry::load(&Json::parse(document).unwrap()).unwrap());

        let bound = registries.each_ref().map(|registry| {
            NoCommands::new(registry).map(|commands| commands.registry_fingerprint())
        });

        let [_, journal] = registries;
        assert_eq!(
            bound,
            [
                Err(BindingError::UnboundCommand("gym.applyProposal".into())),
                Ok(Some(journal.fingerprint())),
            ]
        );
    }

    #[test]
    fn a_type_table_finds_each_type_by_the_products_own_name_and_by_its_id() {
        let registry = desk_registry(&[("note", &["text"]), ("task", &["done", "title"])]);

        let table = TypeTable::<DeskType>::new("desk", Arc::clone(&registry)).unwrap();
        let found = [DeskType::Task, DeskType::Note].map(|desk_type| {
            let declared = table.type_decl(desk_type);
            (declared.name(), table.product_type(declared.id()))
        });

        assert_eq!(found, [("task", DeskType::Task), ("note", DeskType::Note)]);
        assert_eq!(table.field(DeskType::Task, "done").name(), "done");
        assert_eq!(table.registry().fingerprint(), registry.fingerprint());
    }

    #[test]
    fn a_type_table_names_an_accounts_scope_by_the_product_its_registry_declares() {
        let registry = desk_registry(&[("note", &["text"]), ("task", &["done", "title"])]);
        let john = AccountId::new("John Doe").unwrap();

        let table = TypeTable::<DeskType>::new("desk", Arc::clone(&registry)).unwrap();
        let undeclared = TypeTable::<DeskType>::new("shelf", registry).err();

        assert_eq!(table.account_scope(&john).as_str(), "acct:John Doe/desk");
        assert_eq!(
            undeclared.map(|error| error.to_string()),
            Some(r#"the registry declares no product "shelf""#.to_owned())
        );
    }

    #[test]
    fn a_type_or_a_field_that_only_the_registry_or_only_the_product_names_does_not_bind() {
        let registries = [
            desk_registry(&[
                ("list", &[]),
                ("note", &["text"]),
                ("task", &["done", "title"]),
            ]),
            desk_registry(&[("note", &["text"]), ("task", &["done", "owner", "title"])]),
            desk_registry(&[("task", &["done", "title"])]),
            desk_registry(&[("note", &["text"]), ("task", &["title"])]),
            desk_registry(&[("note", &["mood"]), ("task", &["title"])]),
        ];

        let refused = registries.map(|registry| {
            let table = TypeTable::<DeskType>::new("desk", registry);
            table.err().map(|error| error.to_string())
        });

        assert_eq!(
            refused,
            [
                r#"the registry declares a type "list", which desk does not decode"#,
                r#"the registry's "task" declares a field "owner", which desk does not decode"#,
                r#"the registry declares no type "note", which desk reads"#,
                r#"the registry's "task" declares no field "done", which desk reads"#,
                r#"the registry's "note" declares a field "mood", which desk does not decode"#,
            ]
            .map(|told| Some(told.to_owned()))
        );
    }

    #[test]
    fn a_server_delta_takes_each_of_its_own_fields_through_the_part_the_field_is_carried_in() {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let mark = registry.type_decl("mark").unwrap();
        let done = mark.field("done").unwrap();
        let memo = mark.field("memo").unwrap();
        let title = registry.type_decl("card").unwrap().field("title").unwrap();
        let id = RecordId::new(&Json::String("big-tag".into())).unwrap();
        let carried = WriteStamp::Carried(Stamp::parse("1000:0:r_aaaaaaaaaaaa").unwrap());
        let write = TextWrite::new("Big memo", TextBase::Text("".into()));
        let replacement = TextReplacement::new("Big memo");

        let delta = ServerDelta::new(Arc::clone(mark), id)
            .with_register(done, Json::Bool(true), carried)
            .and_then(|delta| delta.with_text(memo, write.clone()))
            .unwrap();
        let command_delta =
            CommandDelta::new(delta.clone()).with_replacement(memo, replacement.clone()).unwrap();

        let merged = command_delta.clone().with_text(memo, write.clone()).unwrap();
        let memo_value = Json::String("Big memo".into());
        let title_value = Json::String("Big task".into());
        let refusals = [
            delta.clone().with_register(memo, memo_value, WriteStamp::Minted).err(),
            delta.clone().with_text(done, write.clone()).err(),
            delta.clone().with_register(title, title_value, WriteStamp::Minted).err(),
            delta.clone().with_text(title, write.clone()).err(),
            command_delta.clone().with_replacement(done, replacement.clone()).err(),
        ]
        .map(|refused| refused.map(|error| error.to_string()));

        let foreign = "the field title is not the type mark's own but another type's";
        assert_eq!(
            delta.registers(),
            &BTreeMap::from([(done.id(), Stamped::new(Json::Bool(true), carried))])
        );
        assert_eq!(merged, CommandDelta::new(delta.clone()));
        assert_eq!(delta.texts(), &BTreeMap::from([(memo.id(), write)]));
        assert_eq!(command_delta.delta().texts(), &BTreeMap::new());
        assert_eq!(
            command_delta.replacements(),
            &BTreeMap::from([(memo.id(), replacement)])
        );
        assert_eq!(
            refusals,
            [
                Some("a text field is not carried in f".into()),
                Some("a lww field is not carried in x".into()),
                Some(foreign.into()),
                Some(foreign.into()),
                Some("a lww field is not carried in x".into()),
            ]
        );
    }

    #[test]
    fn a_server_delta_joins_under_the_stamp_step_nine_minted_where_it_left_one_to_mint() {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let card = registry.type_decl("card").unwrap();
        let title = card.field("title").unwrap();
        let body = card.field("body").unwrap();
        let id = RecordId::new(&Json::String("card0001".into())).unwrap();
        let carried = Stamp::parse("1000:0:r_aaaaaaaaaaaa").unwrap();
        let minted = ServerStamp::new(Stamp::parse("2000:0:srv").unwrap()).unwrap();

        let delta = ServerDelta::new(Arc::clone(card), id)
            .with_born(WriteStamp::Carried(carried))
            .with_register(title, Json::String("Big task".into()), WriteStamp::Minted)
            .and_then(|delta| {
                let small = Json::String("Small task".into());
                delta.with_register(body, small, WriteStamp::Carried(carried))
            })
            .unwrap();

        let stamped = delta.stamped(Some(&minted)).unwrap();
        let record = Record::new(stamped.lattices().clone());

        assert_eq!(
            record.encode().as_str(),
            r#"{"born":"1000:0:r_aaaaaaaaaaaa","f":{"body":["Small task","1000:0:r_aaaaaaaaaaaa"],"title":["Big task","2000:0:srv"]}}"#
        );
    }
}
