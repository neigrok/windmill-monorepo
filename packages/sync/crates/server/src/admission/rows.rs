use sync_core::declarations::fields::FieldDecl;
use sync_core::id::{RecordId, ScopeKey, TypeId};

use crate::admission::scopes::KnownScopes;
use crate::errors::StoreFault;
use crate::ports::store::{FoundRows, RowAddress, RowRepository, StoredRow, WriteTransaction};

// The stored rows of the scopes an admission's caller reads, as it knows them; none is asked for in any other. A row
// is locked in a scope of his own that a lock holds still, and only read elsewhere, beside its scope's head: the owner
// of a tree that is seen and not held may have closed it since.
pub struct KnownRows<'a, W> {
    transaction: &'a mut W,
    scopes: &'a KnownScopes,
}

impl<'a, W: WriteTransaction> KnownRows<'a, W> {
    pub fn new(transaction: &'a mut W, scopes: &'a KnownScopes) -> Self {
        Self {
            transaction,
            scopes,
        }
    }

    // The rows at these addresses, present, dead or spent: those locked, and those only read.
    pub async fn find(
        self,
        addresses: &[RowAddress],
    ) -> Result<(Vec<StoredRow>, FoundRows), StoreFault> {
        let readable = addresses.iter().filter(|row| self.scopes.reads(row.scope()));
        let (held, seen): (Vec<RowAddress>, Vec<RowAddress>) =
            readable.cloned().partition(|row| self.scopes.holds_own(row.scope()));

        let locked = if held.is_empty() {
            Vec::new()
        } else {
            self.transaction.rows().lock(&held).await?
        };
        let found = if seen.is_empty() {
            FoundRows::default()
        } else {
            self.transaction.rows().find(&seen).await?
        };
        Ok((locked, found))
    }

    // The child type's rows whose parent field names one of these parents.
    pub async fn find_children(
        self,
        parents: &[RowAddress],
        child_type: TypeId,
    ) -> Result<FoundRows, StoreFault> {
        let parents = parents.iter().filter(|row| self.scopes.reads(row.scope()));
        let parents: Vec<RowAddress> = parents.cloned().collect();
        if parents.is_empty() {
            return Ok(FoundRows::default());
        }

        self.transaction.rows().find_children(&parents, child_type).await
    }

    // Every alive row of one scope, by type and id.
    pub async fn find_alive(self, scope: &ScopeKey) -> Result<FoundRows, StoreFault> {
        if !self.scopes.reads(scope) {
            return Ok(FoundRows::default());
        }

        self.transaction.rows().find_alive(scope).await
    }

    // The alive rows of the field's type in one scope whose field names one of the ids.
    pub async fn find_by_ref(
        self,
        scope: &ScopeKey,
        field: &FieldDecl,
        ids: &[RecordId],
    ) -> Result<FoundRows, StoreFault> {
        if !self.scopes.reads(scope) || ids.is_empty() {
            return Ok(FoundRows::default());
        }

        self.transaction.rows().find_by_ref(scope, field, ids).await
    }

    // Every row of one type in one scope, dead ones included, by id.
    pub async fn find_by_type(
        self,
        scope: &ScopeKey,
        type_id: TypeId,
    ) -> Result<FoundRows, StoreFault> {
        if !self.scopes.reads(scope) {
            return Ok(FoundRows::default());
        }

        self.transaction.rows().find_by_type(scope, type_id).await
    }
}
