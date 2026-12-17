use std::collections::{BTreeMap, BTreeSet};

use sync_core::declarations::identity::IdSpace;
use sync_core::declarations::types::TypeDecl;
use sync_core::id::{RecordId, RecordKey, ScopeKey, TreeId, TypeId};
use sync_core::row::Row;

use crate::admission::effects::Targets;
use crate::admission::moment::Moment;
use crate::admission::rows::KnownRows;
use crate::admission::working::Working;
use crate::errors::{FaultCause, RuleError, StoreFault};
use crate::ports::product::{Elsewhere, IdState, Locked, ReadScope};
use crate::ports::store::{
    RowAddress, RowRepository, ScopeHead, ScopeRepository, Stored, StoredRow, WriteTransaction,
};
use crate::refusal::{Refusal, RefusalCode};

// What an admission knows as a builder, rule or command reads it: its transaction and working set, the targets step 8
// cleared, none before it, and the moment its reads of scopes no lock holds stand beside. A product may read such a
// scope in several statements, so each read keeps the head it stood beside for the closing read.
pub struct LockedView<'a, W, E> {
    transaction: &'a mut W,
    elsewhere: &'a E,
    working: &'a Working,
    targets: &'a Targets,
    moment: &'a mut Moment,
}

impl<'a, W: WriteTransaction, E: Elsewhere<W>> LockedView<'a, W, E> {
    pub fn new(
        transaction: &'a mut W,
        elsewhere: &'a E,
        working: &'a Working,
        targets: &'a Targets,
        moment: &'a mut Moment,
    ) -> Self {
        Self {
            transaction,
            elsewhere,
            working,
            targets,
            moment,
        }
    }
}

impl<W: WriteTransaction, E: Elsewhere<W>> Locked<W> for LockedView<'_, W, E> {
    fn storage(&mut self) -> &mut W {
        self.transaction
    }

    fn own_scope(&self) -> ReadScope<Self> {
        ReadScope::new(self.working.intent().scope().clone())
    }

    fn declared(&self, scope: &ScopeKey) -> Result<ReadScope<Self>, StoreFault> {
        if scope == self.working.intent().scope() || self.targets.declares(scope) {
            return Ok(ReadScope::new(scope.clone()));
        }

        let scope = Box::new(scope.clone());
        Err(StoreFault::Fault(FaultCause::UnconfinedRead { scope }))
    }

    // Step 3 or step 8 judged every tree the intent names, so what is known of it is the answer. One found absent
    // stands so while the closing read finds it absent too: its owner may make it meanwhile.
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

        let mut children = BTreeMap::new();
        for row in &stored {
            if let Some(child) = row.row()? {
                children.insert(row.address().clone(), child);
            }
        }
        Ok(children)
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
                stored.push(Stored::Row(self.working.staged_row(record)));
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
}
