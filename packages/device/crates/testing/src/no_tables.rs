use gym_service::log_tables::{WorkoutRow, WorkoutTable};
use gym_service::receipts::{Receipt, ReceiptKind, ReceiptTable};
use product_gym::ids::WorkoutId;
use product_gym::reads::history::PageCursor;
use product_gym::workout::Span;
use sync_core::digest::RegistryFingerprint;
use sync_core::id::{AccountId, ScopeKey};
use sync_server::errors::StoreFault;
use sync_server::ports::product::{Committed, Projection, ResolvedPart};

// A service without the tables it keeps beside the rails: what is synced is whole, and what a service reads of its own tables is read as if nothing stood there.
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

impl<H: Send> WorkoutTable<H> for NoTables {
    async fn find_open(&self, _: &mut H, _: &AccountId) -> Result<Vec<WorkoutId>, StoreFault> {
        Ok(vec![])
    }

    async fn find_first_crossed(
        &self,
        _: &mut H,
        _: &AccountId,
        _: Span,
        _: &WorkoutId,
    ) -> Result<Option<WorkoutId>, StoreFault> {
        Ok(None)
    }

    async fn find_page(
        &self,
        _: &mut H,
        _: &AccountId,
        _: Option<&PageCursor>,
        _: usize,
    ) -> Result<Vec<WorkoutId>, StoreFault> {
        Ok(vec![])
    }

    async fn find_finished(
        &self,
        _: &mut H,
        _: &AccountId,
        _: &[WorkoutId],
    ) -> Result<Vec<WorkoutId>, StoreFault> {
        Ok(vec![])
    }

    async fn find_all(&self, _: &mut H, _: &AccountId) -> Result<Vec<WorkoutRow>, StoreFault> {
        Ok(vec![])
    }

    async fn put(&self, _: &mut H, _: &AccountId, _: &[WorkoutRow]) -> Result<(), StoreFault> {
        Ok(())
    }

    async fn remove(&self, _: &mut H, _: &AccountId, _: &[WorkoutId]) -> Result<(), StoreFault> {
        Ok(())
    }

    async fn erase(&self, _: &mut H, _: &AccountId) -> Result<(), StoreFault> {
        Ok(())
    }
}

impl<H: Send> ReceiptTable<H> for NoTables {
    async fn find(
        &self,
        _: &mut H,
        _: &AccountId,
        _: ReceiptKind,
        _: &str,
    ) -> Result<Option<Receipt>, StoreFault> {
        Ok(None)
    }

    async fn add(&self, _: &mut H, _: &AccountId, _: &[Receipt]) -> Result<(), StoreFault> {
        Ok(())
    }

    async fn erase(&self, _: &mut H, _: &AccountId) -> Result<(), StoreFault> {
        Ok(())
    }
}
