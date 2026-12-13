use std::sync::Arc;

use sync_core::declarations::registry::Registry;
use sync_core::json::Json;
use sync_server::errors::RuleError;
use sync_server::ports::product::Binding;
use sync_server::refusal::{Refusal, RefusalCode};

use crate::commands::ProbeCommands;
use crate::elsewhere::ProbeElsewhere;
use crate::errors::ProbeError;
use crate::projection::ProbeProjection;
use crate::rules::ProbeRules;

// The probe product bound to the engine, under the corpus's probe registry.
pub struct ProbeBinding {
    binding: Binding<ProbeRules, ProbeCommands, ProbeElsewhere, ProbeProjection>,
}

impl ProbeBinding {
    pub const REGISTRY: &[u8] = include_bytes!("../../../../api-contract/sync/probe.registry.json");

    pub fn new() -> Result<Self, ProbeError> {
        let document = Json::parse(Self::REGISTRY).map_err(ProbeError::NotJson)?;
        let registry = Registry::load(&document).map_err(ProbeError::Refused)?;
        let commands = ProbeCommands::new(&registry).map_err(ProbeError::Binding)?;

        let binding = Binding::new(
            Arc::new(registry),
            ProbeRules::new(),
            commands,
            ProbeElsewhere::new(),
            ProbeProjection::new(),
        );
        Ok(Self { binding })
    }

    pub fn binding(&self) -> &Binding<ProbeRules, ProbeCommands, ProbeElsewhere, ProbeProjection> {
        &self.binding
    }

    pub fn registry(&self) -> &Arc<Registry> {
        self.binding.registry()
    }

    // What a probe rule or command answers until admission brings it: refused internal, naming it.
    pub fn pending(part: &str) -> RuleError {
        let detail = Json::String(format!("the probe's {part} arrive with admission").into());
        RuleError::Refused(Refusal::new(RefusalCode::Internal).with_detail(detail))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::future::Future;
    use std::pin::pin;
    use std::slice;
    use std::task::{Context, Poll, Waker};

    use sync_core::clock::EpochMs;
    use sync_core::id::{AccountId, ProductName, RecordId, RecordKey, ScopeKey, TypeId};
    use sync_core::row::Row;
    use sync_memory::store::MemoryStore;
    use sync_memory::tables::{AccountTable, Tables};
    use sync_server::errors::StoreFault;
    use sync_server::ports::product::{
        Commands, Committed, Effects, Elsewhere, IdState, IntentView, Locked, Origin, Projection,
        Rules,
    };
    use sync_server::ports::store::{
        Batch, Epoch, LockMode, ReadTransaction, RowAddress, RowRepository, ScopeHead, ScopeLocks,
        ScopeRepository, Store, Stored, StoredRow, WriteTransaction,
    };

    use super::*;
    use crate::memory::MemoryProbeTables;

    fn finished<F: Future>(future: F) -> F::Output {
        let mut context = Context::from_waker(Waker::noop());
        match pin!(future).poll(&mut context) {
            Poll::Ready(output) => output,
            Poll::Pending => unreachable!("a memory store future is ready when made"),
        }
    }

    // A future the engine's runtime can spawn onto another thread.
    fn require_send<F: Future + Send>(future: F) -> F {
        future
    }

    // Admission's view of its transaction, reduced to the port calls a product's reads make.
    struct Admitting<'t, W> {
        transaction: &'t mut W,
        declared: BTreeSet<ScopeKey>,
    }

    impl<W: WriteTransaction> Locked<W> for Admitting<'_, W> {
        fn storage(&mut self) -> &mut W {
            self.transaction
        }

        fn declared(&self, scope: &ScopeKey) -> bool {
            self.declared.contains(scope)
        }

        async fn is_readable(&mut self, scope: &ScopeKey) -> Result<bool, StoreFault> {
            let heads = self.transaction.scopes().find(slice::from_ref(scope)).await?;
            Ok(!heads.is_empty())
        }

        async fn find_scopes(&mut self, keys: &[ScopeKey]) -> Result<Vec<ScopeHead>, StoreFault> {
            self.transaction.scopes().find(keys).await
        }

        async fn find_rows(
            &mut self,
            scope: &ScopeKey,
            type_id: TypeId,
        ) -> Result<Vec<Row>, StoreFault> {
            let stored = self.transaction.rows().find_by_type(scope, type_id).await?;
            let rows: Vec<Option<Row>> =
                stored.iter().map(StoredRow::row).collect::<Result<_, _>>()?;
            Ok(rows.into_iter().flatten().collect())
        }

        async fn find_stored(
            &mut self,
            scope: &ScopeKey,
            type_id: TypeId,
            ids: &[RecordId],
        ) -> Result<Vec<Stored>, StoreFault> {
            let addresses: Vec<RowAddress> = ids
                .iter()
                .map(|id| RowAddress::new(scope.clone(), RecordKey::new(type_id, id.clone())))
                .collect();
            let locked = self.transaction.rows().lock(&addresses).await?;
            locked.iter().map(StoredRow::stored).collect()
        }

        async fn find_id_states(
            &mut self,
            scope: &ScopeKey,
            type_id: TypeId,
            ids: &[RecordId],
        ) -> Result<BTreeMap<RecordId, IdState>, StoreFault> {
            self.transaction.rows().lock_ids(type_id, ids).await?;
            let holders = self.transaction.rows().find_holders(type_id, ids).await?;
            let elsewhere = holders.iter().filter(|holder| holder.scope() != scope);
            let foreign = elsewhere.map(|holder| (holder.key().id().clone(), IdState::Foreign));
            Ok(foreign.collect())
        }

        async fn lock_ids(&mut self, type_id: TypeId, ids: &[RecordId]) -> Result<(), StoreFault> {
            self.transaction.rows().lock_ids(type_id, ids).await
        }
    }

    // An admission's port calls in step order, generic over the store as the engine is.
    async fn admit<S, R, C, E, P>(
        store: &S,
        binding: &Binding<R, C, E, P>,
        intent: IntentView<'_>,
        head: ScopeHead,
    ) -> Result<Effects, RuleError>
    where
        S: Store,
        R: Rules<S::Write>,
        C: Commands<S::Write>,
        E: Elsewhere<S::Write>,
        P: Projection<S::Write>,
    {
        let mut transaction = store.write().await?;
        let mut locks = ScopeLocks::new();
        locks.create(head, LockMode::NoKeyUpdate);
        transaction.scopes().lock(&locks).await?;

        let mut admitting = Admitting {
            transaction: &mut transaction,
            declared: BTreeSet::new(),
        };
        let declared = binding.rules().declare(&intent, &mut admitting).await?;

        let mut admitting = Admitting {
            transaction: &mut transaction,
            declared: declared.scopes().clone(),
        };
        let Some(card) = binding.registry().type_id("card") else {
            unreachable!("the probe declares cards");
        };
        binding.elsewhere().held(card, &[], &mut admitting).await?;
        let checked = binding.rules().check(&intent, &[], &mut admitting).await;

        let origin = intent.origin().clone();
        let committed = Committed::new(
            origin,
            intent.server_now(),
            Vec::new(),
            BTreeSet::new(),
            BTreeSet::new(),
        );
        let writes = binding.projection().project(&committed);
        binding.projection().write(writes, &mut transaction).await?;
        transaction.commit(Batch::new()).await?;

        checked
    }

    #[test]
    fn an_admission_runs_the_probe_over_the_memory_store_in_a_send_future_and_commits() {
        let tables = Tables::new(
            Epoch::new("ep-1"),
            AccountTable::default(),
            MemoryProbeTables::default(),
        );
        let store = MemoryStore::new(tables);
        let binding = ProbeBinding::new().unwrap();

        let john = AccountId::new("John Doe").unwrap();
        let head = ScopeHead::product(john.clone(), ProductName::new("probe").unwrap());
        let scope = head.key().clone();
        let origin = Origin::Server { request: None };
        let epoch = Epoch::new("ep-1");
        let server_now = EpochMs::new(1000).unwrap();
        let intent = IntentView::new(&scope, &john, &origin, server_now, &epoch, &[], &[]);

        let admission = require_send(admit(&store, binding.binding(), intent, head.clone()));
        let admitted = finished(admission);

        let mut read = finished(store.read()).unwrap();
        let heads = finished(read.find_scopes(slice::from_ref(&scope))).unwrap();

        assert_eq!(admitted, Err(ProbeBinding::pending("rules")));
        assert_eq!(heads, [head]);
    }
}
