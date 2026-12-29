use sync_core::digest::RegistryFingerprint;
use sync_core::id::{AccountId, ScopeKey};
use sync_server::errors::StoreFault;
use sync_server::ports::product::{Committed, Projection, ResolvedPart};

// A service without the tables it keeps beside the rails: what is synced is whole.
#[derive(Clone, Copy, Debug)]
pub struct NoTables;

impl ResolvedPart for NoTables {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        None
    }
}

impl<H: Send> Projection<H> for NoTables {
    type Writes = ();

    fn project(&self, _: &Committed) {}

    async fn write(&self, (): (), _: &mut H) -> Result<(), StoreFault> {
        Ok(())
    }

    async fn scopes_purged(&self, _: &[ScopeKey], _: &mut H) -> Result<(), StoreFault> {
        Ok(())
    }

    async fn account_erased(&self, _: &AccountId, _: &mut H) -> Result<(), StoreFault> {
        Ok(())
    }
}
