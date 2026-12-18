use std::collections::{BTreeMap, BTreeSet};

use sync_core::declarations::fields::FieldDecl;
use sync_core::declarations::identity::IdSpace;
use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::{ScopeKind, TypeDecl};
use sync_core::id::{RecordId, RecordKey, ScopeKey, ScopePlace, TreeId, TypeId};
use sync_core::row::Row;

use crate::access::Reader;
use crate::admission::effects::Targets;
use crate::admission::moment::Moment;
use crate::admission::rows::KnownRows;
use crate::admission::working::Working;
use crate::errors::{FaultCause, RuleError, StoreFault};
use crate::ports::product::{Discovery, Elsewhere, IdState, Locked, OwnScope, ReadScope};
use crate::ports::store::{
    RowAddress, RowRepository, ScopeHead, ScopeRepository, Stored, StoredRow, WriteTransaction,
};
use crate::refusal::{Refusal, RefusalCode};

// What a product reads through: the transaction, lent to it as its product storage alone, the working set, step 8's
// targets and the moment of its unlocked reads.
pub struct LockedView<'a, W, E> {
    transaction: &'a mut W,
    registry: &'a Registry,
    elsewhere: &'a E,
    working: &'a Working,
    targets: &'a Targets,
    moment: &'a mut Moment,
}

impl<'a, W: WriteTransaction, E: Elsewhere<W::ProductStorage>> LockedView<'a, W, E> {
    pub fn new(
        transaction: &'a mut W,
        registry: &'a Registry,
        elsewhere: &'a E,
        working: &'a Working,
        targets: &'a Targets,
        moment: &'a mut Moment,
    ) -> Self {
        Self {
            transaction,
            registry,
            elsewhere,
            working,
            targets,
            moment,
        }
    }

    // The type whose rows a ref field finds: a ref of this registry's that holds ids and is no parent; else a fault.
    fn findable_type(&self, field: &FieldDecl) -> Result<&'a TypeDecl, StoreFault> {
        let Some(type_decl) = self.registry.owner(field) else {
            let fault = FaultCause::RefFieldForeign {
                field: field.name().into(),
            };
            return Err(StoreFault::Fault(fault));
        };
        if field.parent() {
            let fault = FaultCause::RefFieldParent {
                type_name: type_decl.name().into(),
                field: field.name().into(),
            };
            return Err(StoreFault::Fault(fault));
        }
        if field.target().is_none() {
            let fault = FaultCause::RefFieldUndeclared {
                type_name: type_decl.name().into(),
                field: field.name().into(),
            };
            return Err(StoreFault::Fault(fault));
        }
        if !field.kind().holds_ids() {
            let fault = FaultCause::RefFieldKind {
                type_name: type_decl.name().into(),
                field: field.name().into(),
                kind: field.kind().name(),
            };
            return Err(StoreFault::Fault(fault));
        }

        Ok(type_decl)
    }
}

impl<W: WriteTransaction, E: Elsewhere<W::ProductStorage>> OwnScope<W::ProductStorage>
    for LockedView<'_, W, E>
{
    fn storage(&mut self) -> &mut W::ProductStorage {
        self.transaction.product_storage()
    }

    fn own_scope(&self) -> ReadScope<Self> {
        ReadScope::new(self.working.intent().scope().clone())
    }

    fn head(&self, scope: &ReadScope<Self>) -> Option<&ScopeHead> {
        self.working.scopes().known_head(scope.key())
    }

    async fn find_children(
        &mut self,
        parents: &[(ReadScope<Self>, RecordKey)],
        child_type: TypeId,
    ) -> Result<BTreeMap<RowAddress, Row>, RuleError> {
        let parents: Vec<RowAddress> = parents
            .iter()
            .map(|(scope, parent)| RowAddress::new(scope.key().clone(), parent.clone()))
            .collect();

        let scopes = self.working.scopes();
        let found =
            KnownRows::new(self.transaction, scopes).find_children(&parents, child_type).await?;
        self.moment.stand_beside(&found, scopes);
        let stored = found.readable(scopes.reader())?;

        Ok(StoredRow::rows(&stored)?)
    }

    async fn find_stored(
        &mut self,
        scope: &ReadScope<Self>,
        type_id: TypeId,
        ids: &[RecordId],
    ) -> Result<Vec<Stored>, RuleError> {
        let addresses: Vec<RowAddress> = ids
            .iter()
            .map(|id| RowAddress::new(scope.key().clone(), RecordKey::new(type_id, id.clone())))
            .collect();
        let unheld: Vec<RowAddress> = addresses
            .iter()
            .filter(|address| self.working.records().get(address).is_none())
            .filter(|address| self.working.row(address).is_none())
            .cloned()
            .collect();

        let scopes = self.working.scopes();
        let (locked, found) = KnownRows::new(self.transaction, scopes).find(&unheld).await?;
        self.moment.stand_beside(&found, scopes);
        let found = found.readable(scopes.reader())?;
        let read: BTreeMap<&RowAddress, &StoredRow> =
            locked.iter().chain(&found).map(|row| (row.address(), row)).collect();

        let mut stored = Vec::new();
        for address in &addresses {
            if let Some(record) = self.working.records().get(address) {
                stored.push(Stored::Row(record.after().clone()));
                continue;
            }
            if let Some(held) = self.working.row(address) {
                stored.push(held.stored().clone());
                continue;
            }
            if let Some(row) = read.get(address) {
                stored.push(row.stored()?);
            }
        }
        Ok(stored)
    }

    async fn find_alive_rows(&mut self, scope: &ReadScope<Self>) -> Result<Vec<Row>, RuleError> {
        let scopes = self.working.scopes();
        let found = KnownRows::new(self.transaction, scopes).find_alive(scope.key()).await?;
        self.moment.stand_beside(&found, scopes);
        let stored = found.readable(scopes.reader())?;

        let mut alive = Vec::with_capacity(stored.len());
        for row in &stored {
            alive.extend(row.row()?);
        }
        Ok(alive)
    }

    async fn find_rows(
        &mut self,
        scope: &ReadScope<Self>,
        type_id: TypeId,
    ) -> Result<Vec<Row>, RuleError> {
        let scopes = self.working.scopes();
        let found =
            KnownRows::new(self.transaction, scopes).find_by_type(scope.key(), type_id).await?;
        self.moment.stand_beside(&found, scopes);
        let stored = found.readable(scopes.reader())?;

        let mut rows = Vec::with_capacity(stored.len());
        for row in &stored {
            rows.extend(row.row()?);
        }
        Ok(rows)
    }

    async fn find_by_ref(
        &mut self,
        scope: &ReadScope<Self>,
        field: &FieldDecl,
        ids: &[RecordId],
    ) -> Result<Vec<Row>, RuleError> {
        self.findable_type(field)?;

        let scopes = self.working.scopes();
        let found =
            KnownRows::new(self.transaction, scopes).find_by_ref(scope.key(), field, ids).await?;
        self.moment.stand_beside(&found, scopes);
        let stored = found.readable(scopes.reader())?;

        let mut rows = Vec::with_capacity(stored.len());
        for row in &stored {
            rows.extend(row.row()?);
        }
        Ok(rows)
    }
}

impl<W: WriteTransaction, E: Elsewhere<W::ProductStorage>> Locked<W::ProductStorage>
    for LockedView<'_, W, E>
{
    fn declares(&self, scope: &ScopeKey) -> bool {
        scope == self.working.intent().scope() || self.targets.declares(scope)
    }

    fn declared(&self, scope: &ScopeKey) -> Result<ReadScope<Self>, StoreFault> {
        if self.declares(scope) {
            return Ok(ReadScope::new(scope.clone()));
        }

        let scope = Box::new(scope.clone());
        Err(StoreFault::Fault(FaultCause::UnconfinedRead { scope }))
    }

    // Step 3 or 8 judged each tree the intent names; one found absent stands while the closing read finds it absent.
    fn readable(&mut self, tree: &TreeId) -> Result<ReadScope<Self>, RuleError> {
        let intent = self.working.intent();
        let named = intent.tree() == Some(tree)
            || intent.argument_trees().contains(tree)
            || self.targets.names(tree);
        if !named {
            let scope = Box::new(ScopeKey::tree(tree));
            return Err(StoreFault::Fault(FaultCause::UnconfinedRead { scope }).into());
        }

        let scopes = self.working.scopes();
        let Some(readable) = scopes.readable(tree) else {
            self.moment.stand_absent(&ScopeKey::tree(tree), scopes);
            return Err(Refusal::new(RefusalCode::NotFound).into());
        };
        Ok(ReadScope::new(readable.tree().clone()))
    }

    async fn find_id_states(
        &mut self,
        scope: &ReadScope<Self>,
        type_decl: &TypeDecl,
        ids: &[RecordId],
    ) -> Result<BTreeMap<RecordId, IdState>, RuleError> {
        let mut states = BTreeMap::new();
        for stored in self.find_stored(scope, type_decl.id(), ids).await? {
            states.insert(stored.id().clone(), IdState::new(&stored));
        }

        let fresh: BTreeSet<&RecordId> = ids.iter().filter(|id| !states.contains_key(id)).collect();
        let fresh: Vec<RecordKey> =
            fresh.into_iter().map(|id| RecordKey::new(type_decl.id(), id.clone())).collect();
        if fresh.is_empty() {
            return Ok(states);
        }

        let (holders, held_elsewhere) = match type_decl.identity().space() {
            IdSpace::Global => {
                self.transaction.rows().lock_ids(&fresh).await?;
                let holders = self.transaction.rows().find_holders(&fresh).await?;
                let elsewhere = self.elsewhere;
                (holders, elsewhere.held(&fresh, self).await?)
            }
            IdSpace::Scope => (Vec::new(), Vec::new()),
        };
        let governed: Vec<ScopeKey> = if type_decl.governs() {
            fresh.iter().filter_map(RecordKey::governed_tree).collect()
        } else {
            Vec::new()
        };
        let trees = if governed.is_empty() {
            Vec::new()
        } else {
            self.transaction.scopes().find(&governed).await?
        };

        for key in fresh {
            let in_another_scope =
                holders.iter().any(|holder| *holder.key() == key && holder.scope() != scope.key());
            let tree = key.governed_tree();
            let governed = trees.iter().find(|head| Some(head.key()) == tree.as_ref());
            let held_elsewhere = in_another_scope || held_elsewhere.contains(&key);
            let address = RowAddress::new(scope.key().clone(), key);
            let state = IdState::fresh(&address, held_elsewhere, governed);
            states.insert(address.key().id().clone(), state);
        }
        Ok(states)
    }
}

// The caller's own scopes are his alone to write, and his account's lock, held from this transaction's BEGIN, orders
// every write of them: what it finds stands to the commit, so it is judged by the caller's ownership as read and owes
// no closing read.
impl<W: WriteTransaction, E: Elsewhere<W::ProductStorage>> Discovery<W::ProductStorage>
    for LockedView<'_, W, E>
{
    async fn find_own_rows(
        &mut self,
        type_decl: &TypeDecl,
    ) -> Result<BTreeMap<RowAddress, Row>, RuleError> {
        let caller = self.working.caller();
        let found = match type_decl.scope() {
            ScopeKind::Product(product) => {
                let product = self.registry.product(product).name().clone();
                let account = caller.clone();
                let scope = ScopeKey::named(&ScopePlace::Product { account, product });
                self.transaction.rows().find_by_type(&scope, type_decl.id()).await?
            }
            ScopeKind::Overlay => {
                self.transaction.rows().find_in_overlays(caller, type_decl.id()).await?
            }
            ScopeKind::Tree => {
                let type_name = type_decl.name().into();
                let fault = StoreFault::Fault(FaultCause::TreeTypeDiscovered { type_name });
                return Err(fault.into());
            }
        };
        let stored = found.read_by(Reader::new(Some(caller)));

        Ok(StoredRow::rows(&stored)?)
    }

    async fn find_own_tree_rows(
        &mut self,
        type_decl: &TypeDecl,
        ids: &BTreeMap<TreeId, BTreeSet<RecordId>>,
    ) -> Result<BTreeMap<RowAddress, Row>, RuleError> {
        match type_decl.scope() {
            ScopeKind::Tree => {}
            ScopeKind::Product(_) | ScopeKind::Overlay => {
                let type_name = type_decl.name().into();
                let fault = StoreFault::Fault(FaultCause::TreelessTypeDiscovered { type_name });
                return Err(fault.into());
            }
        }

        let mut addresses = Vec::new();
        for (tree, tree_ids) in ids {
            let keys = tree_ids.iter().map(|id| RecordKey::new(type_decl.id(), id.clone()));
            addresses.extend(keys.map(|key| RowAddress::new(ScopeKey::tree(tree), key)));
        }
        if addresses.is_empty() {
            return Ok(BTreeMap::new());
        }

        let found = self.transaction.rows().find(&addresses).await?;
        let stored = found.owned_by(Reader::new(Some(self.working.caller())));

        Ok(StoredRow::rows(&stored)?)
    }

    async fn find_own_by_ref(
        &mut self,
        own_trees: &[TreeId],
        field: &FieldDecl,
        ids: &[RecordId],
    ) -> Result<BTreeMap<RowAddress, Row>, RuleError> {
        let type_decl = self.findable_type(field)?;
        match type_decl.scope() {
            ScopeKind::Overlay => {}
            ScopeKind::Product(_) | ScopeKind::Tree => {
                let fault = FaultCause::OverlaylessTypeDiscovered {
                    type_name: type_decl.name().into(),
                    field: field.name().into(),
                };
                return Err(StoreFault::Fault(fault).into());
            }
        }
        if own_trees.is_empty() || ids.is_empty() {
            return Ok(BTreeMap::new());
        }

        let caller = self.working.caller();
        let found =
            self.transaction.rows().find_by_ref_in_overlays(caller, own_trees, field, ids).await?;
        let stored = found.owned_by(Reader::new(Some(caller)));

        Ok(StoredRow::rows(&stored)?)
    }

    async fn find_own_trees(&mut self, trees: &[TreeId]) -> Result<Vec<ScopeHead>, RuleError> {
        if trees.is_empty() {
            return Ok(Vec::new());
        }

        let keys: Vec<ScopeKey> = trees.iter().map(ScopeKey::tree).collect();
        let found = self.transaction.scopes().find(&keys).await?;

        let caller = self.working.caller();
        Ok(found.into_iter().filter(|head| head.owner() == caller).collect())
    }
}
