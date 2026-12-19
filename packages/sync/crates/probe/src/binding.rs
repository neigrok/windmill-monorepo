use std::sync::Arc;

use sync_core::declarations::registry::Registry;
use sync_core::json::Json;
use sync_server::ports::product::{Binding, RevisionsKept};

use crate::commands::dispatch::{ProbeCommands, ProbeInverses};
use crate::elsewhere::ProbeElsewhere;
use crate::errors::ProbeError;
use crate::projection::ProbeProjection;
use crate::rules::ProbeRules;

// The probe product bound to the engine, under the corpus's probe registry.
pub struct ProbeBinding {
    binding: Binding<ProbeRules, ProbeCommands, ProbeInverses, ProbeElsewhere, ProbeProjection>,
}

impl ProbeBinding {
    pub const REGISTRY: &[u8] = include_bytes!("../../../../api-contract/sync/probe.registry.json");
    pub const REVISIONS_KEPT: RevisionsKept = RevisionsKept::Latest(1);

    pub fn new() -> Result<Self, ProbeError> {
        let document = Json::parse(Self::REGISTRY).map_err(ProbeError::NotJson)?;
        let registry = Registry::load(&document).map_err(ProbeError::Refused)?;
        let rules = ProbeRules::new(&registry)?;
        let commands = ProbeCommands::new(&registry)?;
        let inverses = ProbeInverses::new(&registry)?;
        let projection = ProbeProjection::new(&registry)?;

        let binding = Binding::new(
            Arc::new(registry),
            rules,
            commands,
            inverses,
            ProbeElsewhere::new(),
            projection,
            Self::REVISIONS_KEPT,
        )
        .map_err(ProbeError::Binding)?;
        Ok(Self { binding })
    }

    pub fn binding(
        &self,
    ) -> &Binding<ProbeRules, ProbeCommands, ProbeInverses, ProbeElsewhere, ProbeProjection> {
        &self.binding
    }

    pub fn registry(&self) -> &Arc<Registry> {
        self.binding.registry()
    }

    pub fn into_binding(
        self,
    ) -> Binding<ProbeRules, ProbeCommands, ProbeInverses, ProbeElsewhere, ProbeProjection> {
        self.binding
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::pin;
    use std::slice;
    use std::sync::Arc;
    use std::task::{Context, Poll, Waker};

    use sync_core::clock::{EpochMs, ServerClock};
    use sync_core::id::{AccountId, ProductName};
    use sync_core::seq::Seq;
    use sync_memory::clock::{MemoryClock, MemoryEntropy};
    use sync_memory::gates::MemoryKeyHash;
    use sync_memory::publisher::MemoryPublisher;
    use sync_memory::store::MemoryStore;
    use sync_memory::tables::{AccountTable, Tables};
    use sync_server::admission::gates::Gates;
    use sync_server::admission::result::{Admitted, IntentResult};
    use sync_server::engine::{Engine, EngineClock, ServedStore};
    use sync_server::ports::call::{FixedIntent, InOrder};
    use sync_server::ports::store::{Epoch, ReadTransaction, ScopeHead, Store};
    use sync_server::runtimes::InlineRuntime;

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

    #[test]
    fn an_admission_runs_the_probe_over_the_memory_store_in_a_send_future_and_commits() {
        let tables = Tables::new(
            Epoch::new("ep-1").unwrap(),
            AccountTable::default(),
            MemoryProbeTables::default(),
        );
        let binding = ProbeBinding::new().unwrap().into_binding();
        let wall = Arc::new(MemoryClock::new(EpochMs::new(1000).unwrap()));
        let store = MemoryStore::new(Arc::clone(binding.registry()), tables).unwrap();
        let engine = Engine::new(
            ServedStore::new(store, Epoch::new("ep-1").unwrap()),
            binding,
            EngineClock::new(ServerClock::new(1, 0).unwrap(), wall),
            Gates::new(Arc::new(MemoryKeyHash::new())),
            Arc::new(MemoryEntropy::new()),
            Arc::new(MemoryPublisher::new()),
            InlineRuntime::new(),
        );
        let engine = engine.unwrap();

        let john = AccountId::new("John Doe").unwrap();
        let intent = Json::parse(
            br#"{"scope": "self/probe", "d": [{"t": "card", "id": "card0001", "born": null,
                "life": ["alive", null], "f": {"title": ["Big task", null]}}]}"#,
        )
        .unwrap();
        let admits = InOrder::new(FixedIntent::new(&intent));
        let call = engine.call(&john, None, "add_card", &intent, &admits);
        let admitted = finished(require_send(call));

        let scope = ScopeHead::product(john.clone(), ProductName::new("probe").unwrap());
        let mut read = finished(engine.store().read()).unwrap();
        let heads = finished(read.find_scopes(slice::from_ref(scope.key()))).unwrap();
        let seqs: Vec<u64> = heads.iter().map(|head| head.seq().get()).collect();

        let ok = IntentResult::Ok {
            seq: Seq::new(1).unwrap(),
            write: None,
            detail: None,
        };
        assert_eq!(admitted, Ok(Admitted::Answered(ok)));
        assert_eq!(seqs, [1]);
        assert_eq!(engine.clock().current(), ServerClock::new(1000, 0).unwrap());
    }
}
