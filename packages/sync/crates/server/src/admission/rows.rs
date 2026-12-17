use sync_core::id::{ScopeKey, TypeId};

use crate::admission::moment::Moment;
use crate::admission::scopes::KnownScopes;
use crate::errors::StoreFault;
use crate::ports::store::{FoundRows, RowAddress, RowRepository, StoredRow, WriteTransaction};

// The stored rows of the scopes an admission's caller reads, as it knows them; none is asked for in any other. A row
// is locked in a scope of his own that a lock holds still, and only read elsewhere, beside its scope's head, which
// the moment keeps: the owner of a tree that is seen and not held may write it, close it or kill it meanwhile.
pub struct KnownRows<'a, W> {
    transaction: &'a mut W,
    scopes: &'a KnownScopes,
    moment: &'a mut Moment,
}

impl<'a, W: WriteTransaction> KnownRows<'a, W> {
    pub fn new(transaction: &'a mut W, scopes: &'a KnownScopes, moment: &'a mut Moment) -> Self {
        Self {
            transaction,
            scopes,
            moment,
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
        self.moment.stand_beside(&found, self.scopes);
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

        let found = self.transaction.rows().find_children(&parents, child_type).await?;
        self.moment.stand_beside(&found, self.scopes);
        Ok(found)
    }

    // Every alive row of one scope, by type and id.
    pub async fn find_alive(self, scope: &ScopeKey) -> Result<FoundRows, StoreFault> {
        if !self.scopes.reads(scope) {
            return Ok(FoundRows::default());
        }

        let found = self.transaction.rows().find_alive(scope).await?;
        self.moment.stand_beside(&found, self.scopes);
        Ok(found)
    }
}
