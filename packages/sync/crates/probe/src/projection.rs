use sync_core::clock::EpochMs;
use sync_core::declarations::registry::Registry;
use sync_core::digest::RegistryFingerprint;
use sync_core::id::{AccountId, ScopeKey};
use sync_core::jcs::Canonical;
use sync_core::row::Row;
use sync_server::errors::StoreFault;
use sync_server::ports::product::{Change, Committed, Projection, ResolvedPart};

use crate::errors::ProbeError;
use crate::fields::ProbeField;
use crate::tables::{Finding, ProbeTables, ProbeWrite};

// The probe's one read model: what its commands find an alive record by, true to the rows at commit.
pub struct ProbeProjection {
    started_at: ProbeField,
    ended_at: ProbeField,
    owner: ProbeField,
    label: ProbeField,
}

impl ProbeProjection {
    pub fn new(registry: &Registry) -> Result<Self, ProbeError> {
        Ok(Self {
            started_at: ProbeField::new(registry, "run", "startedAt")?,
            ended_at: ProbeField::new(registry, "run", "endedAt")?,
            owner: ProbeField::new(registry, "board", "parent")?,
            label: ProbeField::new(registry, "tag", "label")?,
        })
    }

    // An alive run without an end, or an alive board or tag by the value its field holds.
    pub fn finding(&self, row: &Row) -> Option<Finding> {
        let registry = self.owner.type_decl().registry_fingerprint();
        let row_registry = row.type_decl().registry_fingerprint();
        // The engine hands the projection rows its batches checked; a caller holding two registries stops here.
        if row_registry != registry {
            panic!(
                "a {} row of the registry {row_registry} read by the projection of {registry}: its caller holds \
                 two registries",
                row.type_decl().name()
            );
        }

        let record = row.record();
        if !record.is_alive() {
            return None;
        }

        let type_id = row.type_decl().id();
        if type_id == self.ended_at.type_decl().id() {
            let started_at = self.started_at.value(record).and_then(EpochMs::parse);
            let open = self.ended_at.value(record).is_none();
            return open.then_some(Finding::OpenRun { started_at });
        }

        let mut found_by = [&self.owner, &self.label].into_iter();
        let field = found_by.find(|field| field.type_decl().id() == type_id)?;
        field.value(record).map(Canonical::new).map(Finding::Value)
    }

    // A write for each record these changes leave found otherwise than before.
    pub fn findings(&self, changes: &[Change]) -> Vec<ProbeWrite> {
        let mut writes = Vec::new();
        for change in changes {
            let before = change.before().and_then(|row| self.finding(row));
            let finding = self.finding(change.after());
            if before == finding {
                continue;
            }

            writes.push(ProbeWrite::Finding {
                scope: change.scope().clone(),
                type_name: change.after().type_decl().name().into(),
                id: change.after().id().clone(),
                finding,
            });
        }
        writes
    }
}

impl ResolvedPart for ProbeProjection {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        Some(self.owner.type_decl().registry_fingerprint())
    }
}

impl<T: ProbeTables> Projection<T> for ProbeProjection {
    type Writes = Vec<ProbeWrite>;

    fn project(&self, committed: &Committed) -> Vec<ProbeWrite> {
        self.findings(committed.changes())
    }

    async fn write(&self, writes: Vec<ProbeWrite>, storage: &mut T) -> Result<(), StoreFault> {
        storage.write(&writes).await
    }

    // Beside the findings, what the commands kept of their calls in these scopes.
    async fn scopes_purged(&self, scopes: &[ScopeKey], storage: &mut T) -> Result<(), StoreFault> {
        storage.purge(scopes).await
    }

    // The probe keeps an account's data only under its scopes' keys, the boards listing its trees among them.
    async fn account_erased(&self, account: &AccountId, storage: &mut T) -> Result<(), StoreFault> {
        storage.forget(account).await
    }
}
