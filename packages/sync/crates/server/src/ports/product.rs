use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Debug;
use std::future::Future;
use std::sync::Arc;

use sync_core::clock::EpochMs;
use sync_core::declarations::fields::FieldDecl;
use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::TypeDecl;
use sync_core::delta::{Delta, TextWrite};
use sync_core::errors::RecordError;
use sync_core::id::{
    AccountId, CommandId, FieldId, GestureId, RecordId, RecordKey, ReplicaId, RequestId, ScopeKey,
    TypeId,
};
use sync_core::json::{Json, Object};
use sync_core::record::{Born, Lattices, Life, LifeState, Part, Register};
use sync_core::row::Row;
use sync_core::seq::{IntentNumber, Serial};
use sync_core::stamp::{ServerStamp, Stamp};

use crate::errors::{BindingError, RuleError, StoreFault};
use crate::ports::store::{Epoch, RowAddress, ScopeHead, Stored};

// A product plugged into the engine, each part generic over the transaction the product stores in.
pub struct Binding<R, C, E, P> {
    registry: Arc<Registry>,
    rules: R,
    commands: C,
    elsewhere: E,
    projection: P,
    revisions_kept: RevisionsKept,
}

impl<R, C, E, P> Binding<R, C, E, P> {
    pub fn new(
        registry: Arc<Registry>,
        rules: R,
        commands: C,
        elsewhere: E,
        projection: P,
        revisions_kept: RevisionsKept,
    ) -> Self {
        Self {
            registry,
            rules,
            commands,
            elsewhere,
            projection,
            revisions_kept,
        }
    }

    pub fn registry(&self) -> &Arc<Registry> {
        &self.registry
    }

    pub fn rules(&self) -> &R {
        &self.rules
    }

    pub fn commands(&self) -> &C {
        &self.commands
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

// How many superseded heads of one text field the revision table keeps: every one, or the latest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevisionsKept {
    All,
    Latest(usize),
}

// What admission has locked, as a product reads it; a read past it is a contract failure.
pub trait Locked<T>: Send {
    // The product's own storage, in the admitting transaction.
    fn storage(&mut self) -> &mut T;

    // Whether the scope is one the admission declared and locked.
    fn declared(&self, scope: &ScopeKey) -> bool;

    // Whether the caller may read the scope by the engine's access rule, declared or not.
    fn is_readable(
        &mut self,
        scope: &ScopeKey,
    ) -> impl Future<Output = Result<bool, StoreFault>> + Send;

    fn find_scopes(
        &mut self,
        keys: &[ScopeKey],
    ) -> impl Future<Output = Result<Vec<ScopeHead>, StoreFault>> + Send;

    // A child type's rows as stored under these parents, each in its parent's locked scope.
    fn find_children(
        &mut self,
        parents: &[RowAddress],
        child_type: TypeId,
    ) -> impl Future<Output = Result<BTreeMap<RowAddress, Row>, StoreFault>> + Send;

    // Records by id as the scope holds them, staged or stored, spent ids included.
    fn find_stored(
        &mut self,
        scope: &ScopeKey,
        type_id: TypeId,
        ids: &[RecordId],
    ) -> impl Future<Output = Result<Vec<Stored>, StoreFault>> + Send;

    // Each id's state in the scope, its global id locked on demand when fresh.
    fn find_id_states(
        &mut self,
        scope: &ScopeKey,
        type_id: TypeId,
        ids: &[RecordId],
    ) -> impl Future<Output = Result<BTreeMap<RecordId, IdState>, StoreFault>> + Send;

    // Global ids a rule or a command reveals, locked in ascending order.
    fn lock_ids(
        &mut self,
        type_id: TypeId,
        ids: &[RecordId],
    ) -> impl Future<Output = Result<(), StoreFault>> + Send;
}

// The rules: the scopes an intent reaches, then the check that may refuse or append deltas.
pub trait Rules<T>: Send + Sync {
    fn declare<L: Locked<T>>(
        &self,
        intent: &IntentView<'_>,
        locked: &mut L,
    ) -> impl Future<Output = Result<Declared, RuleError>> + Send;

    fn check<L: Locked<T>>(
        &self,
        intent: &IntentView<'_>,
        joined: &[Change],
        locked: &mut L,
    ) -> impl Future<Output = Result<Effects<ServerDelta>, RuleError>> + Send;
}

// The commands, dispatched on the product's own enum: their scopes, their replays and their runs.
pub trait Commands<T>: Send + Sync {
    fn declare<L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        locked: &mut L,
    ) -> impl Future<Output = Result<Declared, RuleError>> + Send;

    fn replays<L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        locked: &mut L,
    ) -> impl Future<Output = Result<bool, RuleError>> + Send;

    fn run<L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        locked: &mut L,
    ) -> impl Future<Output = Result<CommandOutcome, RuleError>> + Send;
}

// Global ids a product holds outside every scope, read under step 3.6's lock of those ids.
pub trait Elsewhere<T>: Send + Sync {
    fn held<L: Locked<T>>(
        &self,
        keys: &[RecordKey],
        locked: &mut L,
    ) -> impl Future<Output = Result<Vec<RecordKey>, StoreFault>> + Send;
}

// The product's read models: a pure projection of the committed admission, written in its commit.
pub trait Projection<T>: Send + Sync {
    type Writes: Send;

    fn project(&self, committed: &Committed) -> Self::Writes;

    fn write(
        &self,
        writes: Self::Writes,
        storage: &mut T,
    ) -> impl Future<Output = Result<(), StoreFault>> + Send;
}

// A product's commands as one enum, so a dispatch is an exhaustive match.
pub trait ProductCommand: Copy + Debug + Send + Sync + 'static {
    const ALL: &'static [Self];

    fn name(self) -> &'static str;
}

// The registry's own-product command ids resolved to the product's commands when it binds.
#[derive(Debug)]
pub struct CommandTable<K> {
    commands: BTreeMap<CommandId, K>,
}

impl<K: ProductCommand> CommandTable<K> {
    pub fn new(registry: &Registry) -> Result<Self, BindingError> {
        let mut commands = BTreeMap::new();
        for declared in registry.commands().iter().filter(|declared| declared.engine().is_none()) {
            let command = K::ALL.iter().find(|command| command.name() == declared.name());
            let Some(command) = command else {
                return Err(BindingError::UnboundCommand(declared.name().into()));
            };
            commands.insert(declared.id(), *command);
        }

        let undeclared = K::ALL
            .iter()
            .find(|command| !commands.values().any(|bound| bound.name() == command.name()));
        if let Some(command) = undeclared {
            return Err(BindingError::UndeclaredCommand(command.name().into()));
        }

        Ok(Self { commands })
    }

    // The product's command for an id; an engine command's id answers none.
    pub fn command(&self, id: CommandId) -> Option<K> {
        self.commands.get(&id).copied()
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

// An intent as a product sees it: scope, caller, origin, time, epoch, parsed deltas and guards.
#[derive(Clone, Copy, Debug)]
pub struct IntentView<'i> {
    scope: &'i ScopeKey,
    caller: &'i AccountId,
    origin: &'i Origin,
    server_now: EpochMs,
    epoch: &'i Epoch,
    deltas: &'i [IntentDelta],
    guards: &'i [Guard],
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
}

#[derive(Clone, Copy, Debug)]
pub struct CommandCall<'c> {
    intent: IntentView<'c>,
    command: CommandId,
    args: &'c Json,
}

impl<'c> CommandCall<'c> {
    pub fn new(intent: IntentView<'c>, command: CommandId, args: &'c Json) -> Self {
        Self {
            intent,
            command,
            args,
        }
    }

    pub fn intent(&self) -> &IntentView<'c> {
        &self.intent
    }

    pub fn command(&self) -> CommandId {
        self.command
    }

    pub fn args(&self) -> &'c Json {
        self.args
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
    // §4.2's state of an id its scope stores: alive or dead with its born, dead for good once spent.
    pub fn new(stored: &Stored) -> Self {
        match stored {
            Stored::Row(row) if row.record().is_alive() => Self::Alive {
                born: row.record().lattices().born().copied(),
            },
            Stored::Row(row) => Self::Dead {
                born: row.record().lattices().born().copied(),
            },
            Stored::Spent(spent) => Self::Dead {
                born: spent.record().lattices().born().copied(),
            },
        }
    }
}

// Every scope an intent's consequences may touch, declared before admission locks them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Declared {
    scopes: BTreeSet<ScopeKey>,
}

impl Declared {
    pub fn new(scopes: BTreeSet<ScopeKey>) -> Self {
        Self { scopes }
    }

    pub fn scopes(&self) -> &BTreeSet<ScopeKey> {
        &self.scopes
    }
}

// A stamp a server write names: one step 9 mints, or one the record already carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteStamp {
    Minted,
    Carried(Stamp),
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

// A command's internal replacement of a text head, which no intent's text write can be.
#[derive(Clone, Debug, PartialEq)]
pub struct TextReplacement {
    text: Box<str>,
    archive_nonempty: bool,
    archive: Object,
}

impl TextReplacement {
    pub fn new(text: &str, archive_nonempty: bool, archive: Object) -> Self {
        Self {
            text: text.into(),
            archive_nonempty,
            archive,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    // Whether only a nonempty outgoing head is archived.
    pub fn archive_nonempty(&self) -> bool {
        self.archive_nonempty
    }

    // The binding's metadata for the archived head's revision.
    pub fn archive(&self) -> &Object {
        &self.archive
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

    // Whether the delta leaves a stamp to step 9.
    pub fn mints(&self) -> bool {
        let life = self.life.as_ref().map(Stamped::stamp);
        let registers = self.registers.values().map(Stamped::stamp);
        let mut stamps = self.born.into_iter().chain(life).chain(registers);
        stamps.any(|stamp| stamp == WriteStamp::Minted)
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

    // A replacement of one of the delta's own text fields.
    pub fn with_replacement(
        mut self,
        field: &FieldDecl,
        replacement: TextReplacement,
    ) -> Result<Self, RecordError> {
        self.delta.type_decl.check_own(field)?;
        Part::Texts.check(field)?;

        self.replacements.insert(field.id(), replacement);
        Ok(self)
    }

    pub fn delta(&self) -> &ServerDelta {
        &self.delta
    }

    pub fn replacements(&self) -> &BTreeMap<FieldId, TextReplacement> {
        &self.replacements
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

    pub fn effects(&self) -> &Effects<CommandDelta> {
        &self.effects
    }

    pub fn write(&self) -> &[WriteEntry] {
        &self.write
    }

    pub fn detail(&self) -> Option<&Json> {
        self.detail.as_ref()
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
    origin: Origin,
    gesture: Option<GestureId>,
    server_now: EpochMs,
    changes: Vec<Change>,
    created: BTreeSet<ScopeKey>,
}

impl Committed {
    pub fn new(
        origin: Origin,
        gesture: Option<GestureId>,
        server_now: EpochMs,
        changes: Vec<Change>,
        created: BTreeSet<ScopeKey>,
    ) -> Self {
        Self {
            origin,
            gesture,
            server_now,
            changes,
            created,
        }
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

    pub fn created(&self) -> &BTreeSet<ScopeKey> {
        &self.created
    }
}

#[cfg(test)]
mod tests {
    use sync_core::delta::TextBase;
    use sync_core::record::Record;

    use super::*;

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
        let replacement = TextReplacement::new("Big memo", true, Object::default());

        let delta = ServerDelta::new(Arc::clone(mark), id)
            .with_register(done, Json::Bool(true), carried)
            .and_then(|delta| delta.with_text(memo, write.clone()))
            .unwrap();
        let command_delta =
            CommandDelta::new(delta.clone()).with_replacement(memo, replacement.clone()).unwrap();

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

        let foreign = "the field title is not the type mark's own but another type's or registry's";
        assert_eq!(
            delta.registers(),
            &BTreeMap::from([(done.id(), Stamped::new(Json::Bool(true), carried))])
        );
        assert_eq!(delta.texts(), &BTreeMap::from([(memo.id(), write)]));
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
