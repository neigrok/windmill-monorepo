use std::sync::Arc;
use std::time::{Duration, Instant};

use sync_core::clock::{EpochMs, ServerClock};
use sync_core::id::{AccountId, AccountName, ReplicaId};
use sync_core::json::Json;
use sync_core::seq::NameOrder;
use sync_memory::clock::{MemoryClock, MemoryEntropy};
use sync_memory::publisher::MemoryPublisher;
use sync_memory::store::MemoryStore;
use sync_memory::tables::{AccountTable, Tables};
use sync_probe::binding::ProbeBinding;
use sync_probe::commands::dispatch::{ProbeCommands, ProbeInverses};
use sync_probe::memory::MemoryProbeTables;
use sync_probe::projection::ProbeProjection;
use sync_probe::rules::ProbeRules;
use sync_server::admission::gates::{Gates, RandomKeyHash};
use sync_server::admission::result::{Admitted, IntentResult};
use sync_server::engine::{Engine, EngineClock, ServedStore};
use sync_server::ports::clock::Clock;
use sync_server::ports::product::NothingElsewhere;
use sync_server::ports::store::{Account, Epoch};
use sync_server::runtimes::InlineRuntime;

use crate::errors::LatencyError;
use crate::latency::phone::Phone;
use crate::latency::scenario::Scenario;

// John Doe's phone's intents admitted over the memory store: the decisions, the in-memory commit and its publication.
pub struct DecisionStages {
    engine: Engine<
        MemoryStore<MemoryProbeTables>,
        ProbeRules,
        ProbeCommands,
        ProbeInverses,
        NothingElsewhere,
        ProbeProjection,
        InlineRuntime,
    >,
    wall: Arc<MemoryClock>,
    john: AccountId,
    replica: ReplicaId,
    phone: Phone,
}

impl DecisionStages {
    pub fn new() -> Result<Self, LatencyError> {
        let binding = ProbeBinding::new()?.into_binding();
        let john = AccountId::new("John Doe")?;

        let mut accounts = AccountTable::default();
        accounts.insert(Account::new(
            john.clone(),
            AccountName::new("John Doe")?,
            NameOrder::ZERO,
        ));
        let epoch = Epoch::new("Epoch one")?;
        let tables = Tables::new(epoch.clone(), accounts, MemoryProbeTables::default());
        let store = MemoryStore::new(Arc::clone(binding.registry()), tables)?;

        let wall = Arc::new(MemoryClock::new(EpochMs::ZERO));
        let engine = Engine::new(
            ServedStore::new(store, epoch),
            binding,
            EngineClock::new(ServerClock::new(0, 0)?, Arc::clone(&wall) as Arc<dyn Clock>),
            Gates::new(Arc::new(RandomKeyHash::new())),
            Arc::new(MemoryEntropy::new()),
            Arc::new(MemoryPublisher::new()),
            InlineRuntime::new(),
        )?;

        Ok(Self {
            engine,
            wall,
            john,
            replica: ReplicaId::new(Phone::REPLICA)?,
            phone: Phone::new(),
        })
    }
}

impl Scenario for DecisionStages {
    const KEY: &str = "decision-stages";
    const NAME: &str = "decision stages of an intent of 16 deltas, over the memory store";
    const BUDGET: Duration = Duration::from_micros(100);
    const RUNS: usize = 1_000;

    async fn time_once(&mut self) -> Result<Duration, LatencyError> {
        let n = self.phone.send();
        let server_now = self.phone.sent_at();
        let intent = Json::parse(self.phone.intent().as_bytes())?;
        self.wall.set(server_now);

        let started = Instant::now();
        let admitted = self.engine.admit(&self.john, &self.replica, n, &intent, server_now).await;
        let elapsed = started.elapsed();

        match admitted {
            Ok(Admitted::Answered(IntentResult::Ok { .. })) => Ok(elapsed),
            Ok(Admitted::Answered(IntentResult::Refused(refusal))) => {
                Err(LatencyError::Unexpected {
                    scenario: Self::NAME,
                    answer: format!("refused {refusal:?}"),
                })
            }
            Ok(Admitted::Stored(stored)) => Err(LatencyError::Unexpected {
                scenario: Self::NAME,
                answer: format!("the stored {stored:?}"),
            }),
            Err(error) => Err(LatencyError::Unexpected {
                scenario: Self::NAME,
                answer: error.to_string(),
            }),
        }
    }

    async fn close(self) -> Result<(), LatencyError> {
        Ok(())
    }
}
