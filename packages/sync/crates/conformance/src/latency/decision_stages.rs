use std::collections::BTreeMap;
use std::hash::{BuildHasher, RandomState};
use std::hint::black_box;
use std::sync::Arc;
use std::time::{Duration, Instant};

use sync_core::clock::{EpochMs, ServerClock};
use sync_core::id::{AccountId, AccountName, ReplicaId};
use sync_core::json::Json;
use sync_memory::clock::{MemoryClock, MemoryEntropy};
use sync_memory::publisher::MemoryPublisher;
use sync_memory::store::MemoryStore;
use sync_memory::tables::{AccountTable, Tables};
use sync_probe::binding::ProbeBinding;
use sync_probe::commands::dispatch::{ProbeCommands, ProbeInverses};
use sync_probe::elsewhere::ProbeElsewhere;
use sync_probe::memory::MemoryProbeTables;
use sync_probe::projection::ProbeProjection;
use sync_probe::rules::ProbeRules;
use sync_server::admission::gates::{Gates, RandomKeyHash};
use sync_server::admission::result::{Admitted, IntentResult};
use sync_server::engine::{Engine, EngineClock};
use sync_server::ports::clock::Clock;
use sync_server::ports::store::{Account, Epoch};
use sync_server::runtimes::InlineRuntime;

use crate::errors::LatencyError;
use crate::latency::phone::Phone;
use crate::latency::scenario::{Pins, Scenario};

// John Doe's phone's intents admitted by the probe's engine over the memory store, which answers every
// store call at once: what is timed is admission's decisions alone.
pub struct DecisionStages {
    engine: Engine<
        MemoryStore<MemoryProbeTables>,
        ProbeRules,
        ProbeCommands,
        ProbeInverses,
        ProbeElsewhere,
        ProbeProjection,
        InlineRuntime,
    >,
    wall: Arc<MemoryClock>,
    john: AccountId,
    replica: ReplicaId,
    phone: Phone,
    hashes: RandomState,
}

impl DecisionStages {
    pub fn new() -> Result<Self, LatencyError> {
        let binding = ProbeBinding::new()?.into_binding();
        let john = AccountId::new("John Doe")?;

        let mut accounts = AccountTable::default();
        accounts.insert(Account::new(john.clone(), AccountName::new("John Doe")?));
        let tables = Tables::new(
            Epoch::new("Epoch one"),
            accounts,
            MemoryProbeTables::default(),
        );
        let store = MemoryStore::new(Arc::clone(binding.registry()), tables);

        let wall = Arc::new(MemoryClock::new(EpochMs::ZERO));
        let engine = Engine::new(
            store,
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
            hashes: RandomState::new(),
        })
    }
}

impl Scenario for DecisionStages {
    const NAME: &str = "decision stages of an intent of 16 deltas, over the memory store";
    const BUDGET: Duration = Duration::from_micros(100);
    #[cfg(target_os = "macos")]
    const PINS: Pins = Pins::new(Duration::from_micros(125), Duration::from_micros(32));
    #[cfg(not(target_os = "macos"))]
    const PINS: Pins = Pins::new(Duration::from_micros(140), Duration::from_micros(32));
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

    // Admission's kind of work by hand: members written into texts and read back, kept in sorted maps, and
    // hashed.
    async fn time_reference(&mut self) -> Result<Duration, LatencyError> {
        let started = Instant::now();

        let mut members = BTreeMap::new();
        for day in 1..=Phone::DELTAS * 8 {
            let key = format!(r#"{{"t": "day", "id": "2000-01-{day:03}"}}"#);
            let value = format!(
                r#"[{}, "{}:0:r_aaaaaaaaaaaa"]"#,
                day as f64 * 0.25,
                1_000_000 + day
            );
            members.insert(key, value);
        }

        let mut text = String::new();
        for (key, value) in &members {
            text.push_str(key);
            text.push_str(value);
        }
        let read: f64 =
            text.split(['[', ',']).filter_map(|part| part.trim().parse::<f64>().ok()).sum();
        black_box((read, self.hashes.hash_one(&text)));

        Ok(started.elapsed())
    }
}
