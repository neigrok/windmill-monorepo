use std::collections::BTreeSet;

use domain::ids::AccountId as DomainAccount;
use domain::repositories::BlockRepository;
use sync_core::digest::RegistryFingerprint;
use sync_core::id::{AccountId, RecordKey};
use sync_server::errors::StoreFault;
use sync_server::ports::product::{Elsewhere, HiddenOwners, Locked, ResolvedPart};

// Whose public roadmaps the sync does not show an account: those of the owners it blocked. No id is held outside a scope.
pub struct BlockedOwners<B> {
    blocks: B,
}

impl<B> BlockedOwners<B> {
    pub fn new(blocks: B) -> Self {
        Self { blocks }
    }
}

impl<B> ResolvedPart for BlockedOwners<B> {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        None
    }
}

impl<T, B> Elsewhere<T> for BlockedOwners<B>
where
    T: Send,
    B: BlockRepository<T, Fault = StoreFault>,
{
    async fn held<L: Locked<T>>(
        &self,
        _keys: &[RecordKey],
        _locked: &mut L,
    ) -> Result<Vec<RecordKey>, StoreFault> {
        Ok(Vec::new())
    }

    async fn find_hidden_owners(
        &self,
        account: &AccountId,
        owners: &BTreeSet<AccountId>,
        storage: &mut T,
    ) -> Result<HiddenOwners, StoreFault> {
        let reader = DomainAccount::new(account.as_str());
        let named = owners.iter().map(|owner| DomainAccount::new(owner.as_str())).collect();
        let blocked = self.blocks.find_blocked(storage, &reader, &named).await?;

        let hidden =
            owners.iter().filter(|owner| blocked.contains(&DomainAccount::new(owner.as_str())));
        Ok(HiddenOwners::new(hidden.cloned().collect()))
    }
}
