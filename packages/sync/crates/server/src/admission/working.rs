use std::collections::{BTreeMap, BTreeSet};
use std::mem;
use std::sync::Arc;

use sync_core::clock::EpochMs;
use sync_core::declarations::types::DeadRows;
use sync_core::delta::{TextBase, TextWrite};
use sync_core::digest::RowHash;
use sync_core::id::{AccountId, FieldId, RecordKey, ScopeKey, ScopePlace};
use sync_core::json::Json;
use sync_core::limits::ByteCount;
use sync_core::record::Record;
use sync_core::row::Row;
use sync_core::seq::{Seq, Serial};
use sync_core::stamp::ServerStamp;

use crate::access::Reader;
use crate::admission::identity::{Identified, Op};
use crate::admission::result;
use crate::admission::shape::Intent;
use crate::errors::StoreFault;
use crate::ports::product::{
    Change, CommandDelta, CommandOutcome, Effects, IdState, IntentDelta, IntentView, Origin,
    ServerDelta, Source, TextReplacement,
};
use crate::ports::store::{
    Epoch, HeldScope, Revision, RevisionKey, RowAddress, RowWrite, ScopeHead, Stored, StoredRow,
    TextField,
};

// One admission's working set: the intent, what its locks loaded and what its stages decided.
#[derive(Debug)]
pub struct Working {
    intent: Intent,
    server_now: EpochMs,
    heads: BTreeMap<ScopeKey, ScopeHead>,
    seen: BTreeMap<ScopeKey, ScopeHead>,
    created: BTreeSet<ScopeKey>,
    rows: BTreeMap<RowAddress, HeldRow>,
    holders: BTreeSet<RowAddress>,
    elsewhere: BTreeSet<RecordKey>,
    trees: BTreeMap<ScopeKey, ScopeHead>,
    revisions: BTreeMap<RevisionKey, Revision>,
    identified: BTreeMap<RecordKey, Identified>,
    built_detail: Option<Json>,
    command: Option<CommandOutcome>,
    generated_bytes: ByteCount,
    appended: Vec<Appended>,
    records: Records,
    intent_joined: bool,
    write_stamp: Option<ServerStamp>,
}

impl Working {
    pub fn new(intent: Intent, server_now: EpochMs) -> Self {
        Self {
            intent,
            server_now,
            heads: BTreeMap::new(),
            seen: BTreeMap::new(),
            created: BTreeSet::new(),
            rows: BTreeMap::new(),
            holders: BTreeSet::new(),
            elsewhere: BTreeSet::new(),
            trees: BTreeMap::new(),
            revisions: BTreeMap::new(),
            identified: BTreeMap::new(),
            built_detail: None,
            command: None,
            generated_bytes: ByteCount::new(0),
            appended: Vec::new(),
            records: Records::new(),
            intent_joined: false,
            write_stamp: None,
        }
    }

    // §6.3: the intent a builder built from what the locks of the one it opened hold.
    pub fn with_intent(self, intent: Intent) -> Self {
        Self { intent, ..self }
    }

    // What a builder that called no command read or minted for its result.
    pub fn with_built_detail(self, built_detail: Option<Json>) -> Self {
        Self {
            built_detail,
            ..self
        }
    }

    // §6.4: the scopes an inverse read without a lock that holds their rows still, each as last read.
    pub fn with_seen(mut self, seen: Vec<ScopeHead>) -> Self {
        self.seen.extend(seen.into_iter().map(|head| (head.key().clone(), head)));
        self
    }

    // The scopes a lock pass held, each read again under its lock; those it inserted are created by this
    // admission.
    pub fn with_locked(mut self, held: Vec<HeldScope>) -> Self {
        for scope in held {
            if scope.inserted() {
                self.created.insert(scope.head().key().clone());
            }
            let head = scope.into_head();
            self.seen.remove(head.key());
            self.heads.insert(head.key().clone(), head);
        }
        self
    }

    // §6.4: an inverse reads a tree its caller may not read as an absent one, for the whole admission.
    pub fn without_unreadable_trees(mut self, caller: &AccountId) -> Self {
        let reader = Reader::new(Some(caller));
        let is_readable = |scope: &ScopeKey, head: &mut ScopeHead| match scope.place() {
            ScopePlace::Tree(_) => !reader.hides(head),
            ScopePlace::Product { .. } | ScopePlace::Overlay { .. } => true,
        };
        self.heads.retain(is_readable);
        self.seen.retain(is_readable);
        self
    }

    // Step 14: a governing create's tree, inserted alive at seq 0 before the rows it receives.
    pub fn with_created_tree(mut self, tree: ScopeHead) -> Self {
        self.created.insert(tree.key().clone());
        self.heads.insert(tree.key().clone(), tree);
        self
    }

    pub fn with_rows(mut self, rows: Vec<StoredRow>) -> Result<Self, StoreFault> {
        for row in rows {
            let held = HeldRow::new(&row)?;
            self.rows.insert(row.address().clone(), held);
        }
        Ok(self)
    }

    pub fn with_holders(mut self, holders: Vec<RowAddress>) -> Self {
        self.holders.extend(holders);
        self
    }

    // Global ids the product holds outside every scope (§2.3), each foreign wherever it is fresh.
    pub fn with_elsewhere(mut self, keys: Vec<RecordKey>) -> Self {
        self.elsewhere.extend(keys);
        self
    }

    pub fn with_trees(mut self, trees: Vec<ScopeHead>) -> Self {
        let trees = trees.into_iter().map(|tree| (tree.key().clone(), tree));
        self.trees.extend(trees);
        self
    }

    pub fn with_revisions(mut self, revisions: Vec<Revision>) -> Self {
        let revisions = revisions.into_iter().map(|revision| (revision.key().clone(), revision));
        self.revisions.extend(revisions);
        self
    }

    pub fn with_identified(self, identified: BTreeMap<RecordKey, Identified>) -> Self {
        Self { identified, ..self }
    }

    // Step 8's command run: its write map and detail for the result, its deltas for the join.
    pub fn with_command(self, command: CommandOutcome) -> Self {
        Self {
            command: Some(command),
            ..self
        }
    }

    pub fn with_appended(mut self, appended: Vec<Appended>) -> Self {
        self.appended.extend(appended);
        self
    }

    pub fn with_generated_bytes(self, generated_bytes: ByteCount) -> Self {
        Self {
            generated_bytes,
            ..self
        }
    }

    // A join pass's records. The first pass's stamp is the one the write map carries.
    pub fn with_joined(mut self, records: Records, minted: Option<ServerStamp>) -> Self {
        if !self.intent_joined {
            self.write_stamp = minted;
        }
        self.records = records;
        self.intent_joined = true;
        self.appended.clear();
        self
    }

    pub fn with_numbered(mut self, numbered: &[Numbered]) -> Self {
        let records = self.take_records();
        self.records = numbered.iter().fold(records, Records::with_serial);
        self
    }

    pub fn take_records(&mut self) -> Records {
        mem::take(&mut self.records)
    }

    pub fn intent(&self) -> &Intent {
        &self.intent
    }

    pub fn server_now(&self) -> EpochMs {
        self.server_now
    }

    // A scope as its lock holds it.
    pub fn head(&self, scope: &ScopeKey) -> Option<&ScopeHead> {
        self.heads.get(scope)
    }

    // The head of a scope as an inverse last saw it, or else as its lock holds it.
    pub fn known_head(&self, scope: &ScopeKey) -> Option<&ScopeHead> {
        self.seen.get(scope).or_else(|| self.head(scope))
    }

    // The scopes an inverse read and no lock holds still: what its evidence reads, and it writes nothing into.
    pub fn seen(&self) -> &BTreeMap<ScopeKey, ScopeHead> {
        &self.seen
    }

    // The origin scope as step 3.5 locked it.
    pub fn origin_head(&self) -> &ScopeHead {
        let Some(head) = self.head(self.intent.scope()) else {
            unreachable!(
                "step 3.5 locks the origin scope, and step 3.7 refuses one it found absent"
            );
        };
        head
    }

    pub fn created(&self) -> &BTreeSet<ScopeKey> {
        &self.created
    }

    pub fn row(&self, address: &RowAddress) -> Option<&HeldRow> {
        self.rows.get(address)
    }

    // Whether a global id is held in another scope, or by the product outside every scope.
    pub fn is_held_elsewhere(&self, address: &RowAddress) -> bool {
        let mut same_key = self.holders.iter().filter(|holder| holder.key() == address.key());
        let other_scope = same_key.any(|holder| holder.scope() != address.scope());
        other_scope || self.elsewhere.contains(address.key())
    }

    pub fn tree(&self, scope: &ScopeKey) -> Option<&ScopeHead> {
        self.trees.get(scope)
    }

    // The kept revisions of one text field, as the store returned them.
    pub fn revision(&self, key: &RevisionKey) -> Option<&Revision> {
        self.revisions.get(key)
    }

    pub fn identified(&self) -> &BTreeMap<RecordKey, Identified> {
        &self.identified
    }

    pub fn command(&self) -> Option<&CommandOutcome> {
        self.command.as_ref()
    }

    // The `EFFECT_MAX_BYTES` budget this admission has taken so far.
    pub fn generated_bytes(&self) -> ByteCount {
        self.generated_bytes
    }

    pub fn appended(&self) -> &[Appended] {
        &self.appended
    }

    pub fn records(&self) -> &Records {
        &self.records
    }

    // Whether the intent's own deltas have joined: the first pass, which also stamps the write map.
    pub fn intent_joined(&self) -> bool {
        self.intent_joined
    }

    // The deltas the next join pass takes: the intent's own on the first, then every appended one.
    pub fn pending(&self) -> impl Iterator<Item = Pending<'_>> {
        let first_pass = !self.intent_joined;
        let identified = self.intent.deltas().iter().filter(move |delta| {
            let key = RecordKey::new(delta.type_decl().id(), delta.id().clone());
            first_pass && self.identified.contains_key(&key)
        });
        let intent = identified.map(Pending::Intent);
        intent.chain(self.appended.iter().map(Pending::Effect))
    }

    // The `{rev}` bases the next join pass's text writes name, read by key before it merges. A scope no
    // lock found keeps none.
    pub fn pending_revision_bases(&self) -> Vec<RevisionKey> {
        let pending = self.pending();
        let bases = pending.flat_map(|pending| pending.revision_bases(self.intent.scope()));
        let held = bases.filter(|base| self.heads.contains_key(base.field().row().scope()));
        let bases: BTreeSet<RevisionKey> = held.collect();
        bases.into_iter().collect()
    }

    // The write map an `ok` carries for a command, its stamps the ones the first pass minted.
    pub fn write_map(&self) -> Option<Json> {
        let command = self.command.as_ref()?;
        Some(result::write_map(
            command.write(),
            self.write_stamp.as_ref(),
        ))
    }

    // The intent as a product's rule or command reads it.
    pub fn view<'w>(
        &'w self,
        caller: &'w AccountId,
        origin: &'w Origin,
        epoch: &'w Epoch,
    ) -> IntentView<'w> {
        let intent = &self.intent;
        IntentView::new(
            intent.scope(),
            caller,
            origin,
            self.server_now,
            epoch,
            intent.deltas(),
            intent.guards(),
        )
        .with_restorable_slots(intent.restorable_slots())
    }

    // The result's own detail: the command's once one ran, else the one a builder gave.
    pub fn detail(&self) -> Option<&Json> {
        match &self.command {
            Some(command) => command.detail(),
            None => self.built_detail.as_ref(),
        }
    }

    // The seq a scope's change takes: one past its head.
    pub fn next_seq(&self, scope: &ScopeKey) -> Seq {
        match self.heads.get(scope) {
            Some(head) => head.seq().next(),
            None => Seq::FIRST,
        }
    }

    // A joined record as step 13 stores it: at its scope's next seq, `rc` kept, `ru` now.
    pub fn staged_row(&self, record: &JoinedRecord) -> Row {
        let held = self.rows.get(record.address()).and_then(HeldRow::row);
        let rc = held.map_or(self.server_now, Row::rc);
        let seq = self.next_seq(record.address().scope());
        let id = record.address().key().id().clone();
        Row::new(id, record.after().clone(), seq, rc, self.server_now)
    }

    // A joined record as step 13 writes it: its row, or under `deadRows: spent` its thin form.
    pub fn row_write(&self, record: &JoinedRecord, after: &Row) -> RowWrite {
        let type_decl = after.type_decl();
        let spent = !after.record().is_alive()
            && !type_decl.revivable()
            && type_decl.dead_rows() == Some(DeadRows::Spent);
        let scope = record.address().scope().clone();
        if !spent {
            return RowWrite::new(scope, after);
        }

        let thin = after.page_form().canonical().clone();
        let id = record.address().key().id().clone();
        RowWrite::spent(scope, Arc::clone(type_decl), id, after.seq(), thin)
    }

    // Every record joined so far, as step 10's check reads them.
    pub fn staged_changes(&self) -> Vec<Change> {
        let staged = self.records.in_order().map(|record| {
            let before = self.rows.get(record.address()).and_then(HeldRow::row).cloned();
            let scope = record.address().scope().clone();
            let created_by = record.created_by().clone();
            Change::new(scope, before, self.staged_row(record), created_by)
        });
        staged.collect()
    }
}

// A row as step 5 locked it: the record as stored, and the share its page form adds to the digest.
#[derive(Clone, Debug, PartialEq)]
pub struct HeldRow {
    stored: Stored,
    hash: Option<RowHash>,
}

impl HeldRow {
    pub fn new(row: &StoredRow) -> Result<Self, StoreFault> {
        Ok(Self {
            stored: row.stored()?,
            hash: row.hash(),
        })
    }

    pub fn stored(&self) -> &Stored {
        &self.stored
    }

    pub fn hash(&self) -> Option<RowHash> {
        self.hash
    }

    // The record in its place, or the thin record a spent id died in.
    pub fn record(&self) -> &Record {
        self.stored.record()
    }

    pub fn row(&self) -> Option<&Row> {
        match &self.stored {
            Stored::Row(row) => Some(row),
            Stored::Spent(_) => None,
        }
    }

    pub fn id_state(&self) -> IdState {
        IdState::new(&self.stored)
    }
}

// A delta a command or a rule appended, as identity admitted it into its scope.
#[derive(Clone, Debug, PartialEq)]
pub struct Appended {
    scope: ScopeKey,
    identified: Identified,
    effect: Effect,
}

impl Appended {
    pub fn new(scope: ScopeKey, identified: Identified, effect: Effect) -> Self {
        Self {
            scope,
            identified,
            effect,
        }
    }

    pub fn scope(&self) -> &ScopeKey {
        &self.scope
    }

    pub fn identified(&self) -> Identified {
        self.identified
    }

    pub fn effect(&self) -> &Effect {
        &self.effect
    }

    pub fn address(&self) -> RowAddress {
        let delta = self.effect.delta();
        let key = RecordKey::new(delta.type_decl().id(), delta.id().clone());
        RowAddress::new(self.scope.clone(), key)
    }
}

// Who appended a delta: the command, which may replace a text head, or a rule.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Command(CommandDelta),
    Check(ServerDelta),
}

impl Effect {
    pub fn delta(&self) -> &ServerDelta {
        match self {
            Self::Command(command) => command.delta(),
            Self::Check(delta) => delta,
        }
    }

    pub fn to_json(&self) -> Json {
        match self {
            Self::Command(command) => command.to_json(),
            Self::Check(delta) => delta.to_json(),
        }
    }
}

// What a command or the check generated, by scope in admission order: the origin, then the targets.
#[derive(Debug)]
pub struct ScopedEffects {
    scopes: Vec<(ScopeKey, Vec<Effect>)>,
}

impl ScopedEffects {
    // A command's deltas, as step 8 appends them.
    pub fn commanded(origin: &ScopeKey, effects: &Effects<CommandDelta>) -> Self {
        let scopes = effects.deltas().iter().map(|(scope, deltas)| {
            let deltas = deltas.iter().cloned().map(Effect::Command).collect();
            (scope.clone(), deltas)
        });
        Self::new(origin, scopes.collect())
    }

    // The rules' deltas, as step 10 appends them.
    pub fn checked(origin: &ScopeKey, effects: &Effects<ServerDelta>) -> Self {
        let scopes = effects.deltas().iter().map(|(scope, deltas)| {
            let deltas = deltas.iter().cloned().map(Effect::Check).collect();
            (scope.clone(), deltas)
        });
        Self::new(origin, scopes.collect())
    }

    pub fn new(origin: &ScopeKey, mut scopes: BTreeMap<ScopeKey, Vec<Effect>>) -> Self {
        let origin_first = scopes.remove_entry(origin);
        Self {
            scopes: origin_first.into_iter().chain(scopes).collect(),
        }
    }

    pub fn in_order(&self) -> impl Iterator<Item = (&ScopeKey, &[Effect])> {
        self.scopes.iter().map(|(scope, effects)| (scope, effects.as_slice()))
    }

    // The effects of the first `scopes` scopes alone.
    pub fn first(mut self, scopes: usize) -> Self {
        self.scopes.truncate(scopes);
        self
    }

    pub fn addresses(&self) -> impl Iterator<Item = RowAddress> {
        self.in_order().flat_map(|(scope, effects)| {
            effects.iter().map(|effect| {
                let delta = effect.delta();
                let key = RecordKey::new(delta.type_decl().id(), delta.id().clone());
                RowAddress::new(scope.clone(), key)
            })
        })
    }
}

// One delta of a join pass: the intent's own, or one a command or a rule appended.
#[derive(Clone, Copy, Debug)]
pub enum Pending<'w> {
    Intent(&'w IntentDelta),
    Effect(&'w Appended),
}

impl<'w> Pending<'w> {
    // The row it writes: an intent delta's in the intent's scope, an effect's in the scope it named.
    pub fn address(&self, intent_scope: &ScopeKey) -> RowAddress {
        match self {
            Self::Intent(delta) => {
                let key = RecordKey::new(delta.type_decl().id(), delta.id().clone());
                RowAddress::new(intent_scope.clone(), key)
            }
            Self::Effect(appended) => appended.address(),
        }
    }

    // Who wrote it: the intent, or the command or the check that appended it.
    pub fn source(&self) -> Source {
        match self {
            Self::Intent(_) => Source::Intent,
            Self::Effect(appended) => match appended.effect() {
                Effect::Command(_) => Source::Command,
                Effect::Check(_) => Source::Check,
            },
        }
    }

    // The server's delta it carries: a server intent's own or any effect, never a replica's.
    pub fn server_delta(&self) -> Option<&'w ServerDelta> {
        match self {
            Self::Intent(IntentDelta::Server(delta)) => Some(delta),
            Self::Intent(IntentDelta::Replica { .. }) => None,
            Self::Effect(appended) => Some(appended.effect().delta()),
        }
    }

    // Every text it writes, by field: a merge, or a command's replacement.
    pub fn texts(&self) -> BTreeMap<FieldId, HeadWrite<'w>> {
        let server_delta = match self {
            Self::Intent(IntentDelta::Replica { delta, .. }) => {
                let merges = delta.texts();
                return merges
                    .map(|(field, write)| (field.id(), HeadWrite::Merge(write)))
                    .collect();
            }
            Self::Intent(IntentDelta::Server(delta)) => delta,
            Self::Effect(appended) => appended.effect().delta(),
        };
        let replacements = match self {
            Self::Intent(_) => None,
            Self::Effect(appended) => match appended.effect() {
                Effect::Command(command) => Some(command.replacements()),
                Effect::Check(_) => None,
            },
        };

        let merges =
            server_delta.texts().iter().map(|(field, write)| (*field, HeadWrite::Merge(write)));
        let replacements = replacements.into_iter().flatten();
        let replacements =
            replacements.map(|(field, replacement)| (*field, HeadWrite::Replace(replacement)));
        merges.chain(replacements).collect()
    }

    // The kept revisions its merges name as `{rev}` bases.
    pub fn revision_bases(&self, intent_scope: &ScopeKey) -> Vec<RevisionKey> {
        let address = self.address(intent_scope);
        let bases = self.texts().into_iter().filter_map(|(field, write)| match write {
            HeadWrite::Merge(write) => Some((field, write.base())),
            HeadWrite::Replace(_) => None,
        });

        let revisions = bases.filter_map(|(field, base)| match base {
            TextBase::Rev(rev) => Some(RevisionKey::new(
                TextField::new(address.clone(), field),
                *rev,
            )),
            TextBase::Text(_) => None,
        });
        revisions.collect()
    }
}

// One text as a delta writes it: merged over its base, or whole in place of the head.
#[derive(Clone, Copy, Debug)]
pub enum HeadWrite<'w> {
    Merge(&'w TextWrite),
    Replace(&'w TextReplacement),
}

// The records an admission joined, in the order it first joined each.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Records {
    joined: BTreeMap<RowAddress, JoinedRecord>,
    order: Vec<RowAddress>,
}

impl Records {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, address: &RowAddress) -> Option<&JoinedRecord> {
        self.joined.get(address)
    }

    pub fn with_record(mut self, record: JoinedRecord) -> Self {
        let address = record.address().clone();
        if !self.joined.contains_key(&address) {
            self.order.push(address.clone());
        }
        self.joined.insert(address, record);
        self
    }

    pub fn with_serial(mut self, numbered: &Numbered) -> Self {
        let Some(record) = self.joined.remove(numbered.address()) else {
            unreachable!("step 11 numbers only records the admission joined");
        };

        let type_decl = Arc::clone(record.after().type_decl());
        let field = type_decl.field_by_id(numbered.field());
        let after = record.after().clone();
        let after = field.and_then(|field| after.with_serial(field, numbered.serial()).ok());
        let Some(after) = after else {
            unreachable!("step 11 numbers only the serial fields of the record's own type");
        };

        self.joined.insert(numbered.address().clone(), record.with_after(after));
        self
    }

    // Each record in the order the admission first joined it.
    pub fn in_order(&self) -> impl Iterator<Item = &JoinedRecord> {
        self.order.iter().filter_map(|address| self.joined.get(address))
    }

    pub fn is_empty(&self) -> bool {
        self.joined.is_empty()
    }
}

// A record after every join of this admission so far, what wrote it, and what apply owes it.
#[derive(Clone, Debug, PartialEq)]
pub struct JoinedRecord {
    address: RowAddress,
    after: Record,
    is_new: bool,
    changed: bool,
    archived: Vec<Revision>,
    ops: BTreeSet<Op>,
    created_by: BTreeSet<Source>,
    parent: Option<Json>,
}

impl JoinedRecord {
    // A record step 11 numbers: new to its scope, alive, and of a type that bears a serial field.
    pub fn is_numbered(&self) -> bool {
        let bears_serial = self.after.type_decl().serial_fields().next().is_some();
        self.is_new && self.after.is_alive() && bears_serial
    }

    pub fn new(address: RowAddress, after: Record, is_new: bool, changed: bool) -> Self {
        Self {
            address,
            after,
            is_new,
            changed,
            archived: Vec::new(),
            ops: BTreeSet::new(),
            created_by: BTreeSet::new(),
            parent: None,
        }
    }

    pub fn with_after(self, after: Record) -> Self {
        Self { after, ..self }
    }

    // What the earlier joins of this record archived and which ops wrote it, kept by a later one.
    pub fn with_earlier(mut self, earlier: Option<&JoinedRecord>) -> Self {
        let Some(earlier) = earlier else {
            return self;
        };
        self.archived.extend(earlier.archived.iter().cloned());
        self.ops.extend(earlier.ops.iter().copied());
        self.created_by.extend(earlier.created_by.iter().copied());
        self
    }

    // The superseded text heads this record's joins pushed out, for the revision table.
    pub fn with_archived(mut self, archived: Vec<Revision>) -> Self {
        self.archived.extend(archived);
        self
    }

    // One delta identity admitted for it: its op, and who created it when the op is a create.
    pub fn with_write(mut self, op: Op, source: Source) -> Self {
        self.ops.insert(op);
        if op == Op::Create {
            self.created_by.insert(source);
        }
        self
    }

    // The parent reference as the join wrote it, read before G1 drops a dead record's fields.
    pub fn with_parent(self, parent: Option<Json>) -> Self {
        Self { parent, ..self }
    }

    pub fn address(&self) -> &RowAddress {
        &self.address
    }

    pub fn after(&self) -> &Record {
        &self.after
    }

    // Whether the id was none or foreign before this admission, so a serial numbers it.
    pub fn is_new(&self) -> bool {
        self.is_new
    }

    // Whether the joined record differs from the stored one, so apply writes it.
    pub fn changed(&self) -> bool {
        self.changed
    }

    pub fn archived(&self) -> &[Revision] {
        &self.archived
    }

    pub fn ops(&self) -> &BTreeSet<Op> {
        &self.ops
    }

    pub fn created_by(&self) -> &BTreeSet<Source> {
        &self.created_by
    }

    pub fn parent(&self) -> Option<&Json> {
        self.parent.as_ref()
    }
}

// Step 11's number for one serial field of one new record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Numbered {
    address: RowAddress,
    field: FieldId,
    serial: Serial,
}

impl Numbered {
    pub fn new(address: RowAddress, field: FieldId, serial: Serial) -> Self {
        Self {
            address,
            field,
            serial,
        }
    }

    pub fn address(&self) -> &RowAddress {
        &self.address
    }

    pub fn field(&self) -> FieldId {
        self.field
    }

    pub fn serial(&self) -> Serial {
        self.serial
    }
}

#[cfg(test)]
mod tests {
    use sync_core::declarations::registry::Registry;
    use sync_core::id::{RecordId, ScopeRef, TreeId};

    use super::*;
    use crate::admission::shape;

    #[test]
    fn a_text_names_the_revision_it_merges_over_where_a_lock_found_its_scope_alone() {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let mark = registry.type_decl("mark").unwrap();
        let memo = mark.field("memo").unwrap();

        let john = AccountId::new("John Doe").unwrap();
        let server = Origin::Server { request: None };
        let server_now = EpochMs::new(1_000_000).unwrap();
        let capture = Json::parse(
            br#"{"scope": "self/probe", "cmd": {"name": "probe.capture", "args": {}}}"#,
        )
        .unwrap();
        let intent = shape::check(&registry, &john, &server, &capture, server_now).unwrap();

        let held = ScopeHead::overlay(john.clone(), TreeId::new("b_00000001").unwrap());
        let overlay = |tree: &str| {
            let overlay = ScopeRef::new(&format!("self/overlay/{tree}")).unwrap();
            ScopeKey::new(&overlay, Some(&john)).unwrap()
        };
        let marked = |scope: ScopeKey| {
            let write = TextWrite::new("Big memo", TextBase::Rev(Seq::new(1).unwrap()));
            let delta = ServerDelta::new(Arc::clone(mark), RecordId::named("oak"));
            let delta = CommandDelta::new(delta.with_text(memo, write).unwrap());
            Appended::new(
                scope,
                Identified::new(Op::Write, IdState::None),
                Effect::Command(delta),
            )
        };
        let working = Working::new(intent, server_now)
            .with_locked(vec![HeldScope::new(held, false)])
            .with_appended(vec![
                marked(overlay("b_00000001")),
                marked(overlay("b_00000002")),
            ]);

        let oak = RecordKey::new(mark.id(), RecordId::named("oak"));
        let field = TextField::new(RowAddress::new(overlay("b_00000001"), oak), memo.id());
        assert_eq!(
            working.pending_revision_bases(),
            [RevisionKey::new(field, Seq::new(1).unwrap())]
        );
    }
}
