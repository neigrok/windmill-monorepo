use std::collections::{BTreeMap, BTreeSet};
use std::slice;

use sync_core::id::{AccountId, RecordId, RecordKey, ScopeKey, ScopePlace, TypeId};
use sync_core::row::Row;

use crate::access::Reader;
use crate::admission::working::Working;
use crate::errors::{FaultCause, StoreFault};
use crate::ports::product::{IdState, Locked};
use crate::ports::store::{
    RowAddress, RowRepository, ScopeHead, ScopeRepository, Stored, StoredRow, WriteTransaction,
};

// The admission's locks as a rule or command reads them: transaction, staged rows, declared scopes.
pub struct LockedView<'a, W> {
    transaction: &'a mut W,
    working: &'a Working,
    caller: &'a AccountId,
    declared: &'a BTreeSet<ScopeKey>,
}

impl<'a, W: WriteTransaction> LockedView<'a, W> {
    pub fn new(
        transaction: &'a mut W,
        working: &'a Working,
        caller: &'a AccountId,
        declared: &'a BTreeSet<ScopeKey>,
    ) -> Self {
        Self {
            transaction,
            working,
            caller,
            declared,
        }
    }

    // INV-7(e): a product reads the origin, the declared and locked scopes and readable trees alone.
    pub async fn confine(&mut self, scope: &ScopeKey) -> Result<(), StoreFault> {
        let held = self.declared(scope) || self.working.head(scope).is_some();
        let tree = match scope.place() {
            ScopePlace::Tree(_) => true,
            ScopePlace::Product { .. } | ScopePlace::Overlay { .. } => false,
        };
        if held || (tree && self.is_readable(scope).await?) {
            return Ok(());
        }

        let scope = Box::new(scope.clone());
        Err(StoreFault::Fault(FaultCause::UnconfinedRead { scope }))
    }

    // Rows an engine rule reads in the locked scopes, such as step 10's parents, in one call.
    pub async fn lock_rows(
        &mut self,
        addresses: &[RowAddress],
    ) -> Result<Vec<StoredRow>, StoreFault> {
        let scopes: BTreeSet<&ScopeKey> = addresses.iter().map(RowAddress::scope).collect();
        for scope in scopes {
            self.confine(scope).await?;
        }

        self.transaction.rows().lock(addresses).await
    }
}

impl<W: WriteTransaction> Locked<W> for LockedView<'_, W> {
    fn storage(&mut self) -> &mut W {
        self.transaction
    }

    fn declared(&self, scope: &ScopeKey) -> bool {
        scope == self.working.intent().scope() || self.declared.contains(scope)
    }

    // D-4's read: an owner reads its scope; a reader reads an open alive tree and its own overlay of it.
    async fn is_readable(&mut self, scope: &ScopeKey) -> Result<bool, StoreFault> {
        let tree = match scope.place() {
            ScopePlace::Product { account, .. } => return Ok(account == *self.caller),
            ScopePlace::Overlay { account, tree } if account == *self.caller => tree,
            ScopePlace::Overlay { .. } => return Ok(false),
            ScopePlace::Tree(tree) => tree,
        };

        let key = ScopeKey::tree(&tree);
        let heads = self.transaction.scopes().find(slice::from_ref(&key)).await?;
        let reader = Reader::new(Some(self.caller));
        Ok(heads.iter().any(|head| reader.reads(head)))
    }

    async fn find_scopes(&mut self, keys: &[ScopeKey]) -> Result<Vec<ScopeHead>, StoreFault> {
        for key in keys {
            self.confine(key).await?;
        }

        let unlocked: Vec<ScopeKey> =
            keys.iter().filter(|key| self.working.head(key).is_none()).cloned().collect();
        let mut heads = self.transaction.scopes().find(&unlocked).await?;
        heads.extend(keys.iter().filter_map(|key| self.working.head(key).cloned()));
        heads.sort_by(|a, b| a.key().cmp(b.key()));
        Ok(heads)
    }

    async fn find_children(
        &mut self,
        parents: &[RowAddress],
        child_type: TypeId,
    ) -> Result<BTreeMap<RowAddress, Row>, StoreFault> {
        if parents.is_empty() {
            return Ok(BTreeMap::new());
        }
        let scopes: BTreeSet<&ScopeKey> = parents.iter().map(RowAddress::scope).collect();
        for scope in scopes {
            self.confine(scope).await?;
        }

        let stored = self.transaction.rows().find_children(parents, child_type).await?;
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
        scope: &ScopeKey,
        type_id: TypeId,
        ids: &[RecordId],
    ) -> Result<Vec<Stored>, StoreFault> {
        self.confine(scope).await?;
        let addresses: Vec<RowAddress> = ids
            .iter()
            .map(|id| RowAddress::new(scope.clone(), RecordKey::new(type_id, id.clone())))
            .collect();
        let unstaged: Vec<RowAddress> = addresses
            .iter()
            .filter(|address| self.working.records().get(address).is_none())
            .cloned()
            .collect();
        let locked = self.transaction.rows().lock(&unstaged).await?;

        let mut stored = Vec::new();
        for address in &addresses {
            if let Some(record) = self.working.records().get(address) {
                stored.push(Stored::Row(self.working.staged_row(record)));
                continue;
            }
            let row = locked.iter().find(|row| row.address() == address);
            if let Some(row) = row {
                stored.push(row.stored()?);
            }
        }
        Ok(stored)
    }

    async fn find_id_states(
        &mut self,
        scope: &ScopeKey,
        type_id: TypeId,
        ids: &[RecordId],
    ) -> Result<BTreeMap<RecordId, IdState>, StoreFault> {
        self.confine(scope).await?;
        let keys: Vec<RecordKey> =
            ids.iter().map(|id| RecordKey::new(type_id, id.clone())).collect();
        self.transaction.rows().lock_ids(&keys).await?;
        let holders = self.transaction.rows().find_holders(&keys).await?;
        let stored = self.find_stored(scope, type_id, ids).await?;

        let mut states = BTreeMap::new();
        for id in ids {
            let held = stored.iter().find(|stored| match stored {
                Stored::Row(row) => row.id() == id,
                Stored::Spent(spent) => spent.id() == id,
            });
            let elsewhere =
                holders.iter().any(|holder| holder.key().id() == id && holder.scope() != scope);
            let state = match (held, elsewhere) {
                (Some(stored), _) => IdState::new(stored),
                (None, true) => IdState::Foreign,
                (None, false) => IdState::None,
            };
            states.insert(id.clone(), state);
        }
        Ok(states)
    }

    async fn lock_ids(&mut self, type_id: TypeId, ids: &[RecordId]) -> Result<(), StoreFault> {
        let keys: Vec<RecordKey> =
            ids.iter().map(|id| RecordKey::new(type_id, id.clone())).collect();
        self.transaction.rows().lock_ids(&keys).await
    }
}
