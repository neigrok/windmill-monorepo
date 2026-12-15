use std::sync::Arc;

use sync_core::clock::{EpochMs, ServerClock};
use sync_core::id::{AccountId, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_memory::clock::{MemoryClock, MemoryEntropy};
use sync_memory::gates::MemoryKeyHash;
use sync_memory::publisher::MemoryPublisher;
use sync_memory::store::{MemoryStore, MemoryWrite};
use sync_probe::binding::ProbeBinding;
use sync_probe::commands::dispatch::ProbeCommands;
use sync_probe::elsewhere::ProbeElsewhere;
use sync_probe::memory::MemoryProbeTables;
use sync_probe::projection::ProbeProjection;
use sync_probe::rules::ProbeRules;
use sync_server::admission::gates::Gates;
use sync_server::engine::{Engine, EngineClock};
use sync_server::errors::{AdapterReport, FaultCause, RuleError, StoreFault};
use sync_server::ports::call::{Built, CallAdmits, FixedIntent, InOrder, Initial, IntentBuilder};
use sync_server::ports::clock::Clock;
use sync_server::ports::product::Locked;
use sync_server::runtimes::InlineRuntime;

use crate::recorded::{Log, RecordedStore};
use crate::recorded_store;

// John Doe's calls of one tool under one request, over the memory store, their every line recorded.
struct Johns {
    engine: Engine<
        RecordedStore<MemoryStore<MemoryProbeTables>>,
        ProbeRules,
        ProbeCommands,
        ProbeElsewhere,
        ProbeProjection,
        InlineRuntime,
    >,
    wall: Arc<MemoryClock>,
    log: Arc<Log>,
}

impl Johns {
    fn new(lost_write: Option<usize>) -> Self {
        let binding = ProbeBinding::new().unwrap().into_binding();
        let log = Arc::new(Log::default());
        let state = r#"{"epoch": "Epoch one", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#;
        let store = recorded_store(state, binding.registry(), &log).unwrap();
        let store = match lost_write {
            Some(k) => store.with_lost_write(k),
            None => store,
        };
        let wall = Arc::new(MemoryClock::new(EpochMs::new(1_000_000).unwrap()));

        let engine = Engine::new(
            store,
            binding,
            EngineClock::new(
                ServerClock::new(0, 0).unwrap(),
                Arc::clone(&wall) as Arc<dyn Clock>,
            ),
            Gates::new(Arc::new(MemoryKeyHash::new())),
            Arc::new(MemoryEntropy::new()),
            Arc::new(MemoryPublisher::new()),
            InlineRuntime::new(),
        );
        Self {
            engine: engine.unwrap(),
            wall,
            log,
        }
    }

    // John calls the tool at `now`, its arguments the card it adds.
    fn add_card<A: CallAdmits<MemoryWrite<MemoryProbeTables>>>(
        &self,
        now: u64,
        card: &Json,
        admits: &A,
    ) -> String {
        let john = AccountId::new("John Doe").unwrap();
        self.wall.set(EpochMs::new(now).unwrap());

        let called = self.engine.call(&john, Some("Original request"), "add_card", card, admits);
        let answer = self.log.record_run(called).unwrap();
        Canonical::new(&answer.to_json()).as_str().to_string()
    }
}

// A call that adds its card, then is slow: before it writes its result, John sends it again at each time.
struct Slow<'c> {
    johns: &'c Johns,
    card: &'c Json,
    sent_again: &'c [u64],
}

impl<'c> CallAdmits<MemoryWrite<MemoryProbeTables>> for Slow<'c> {
    type Builder = FixedIntent<'c>;

    fn first(&self) -> Self::Builder {
        FixedIntent::new(self.card)
    }

    fn next(&self, _results: &[Json]) -> Option<Self::Builder> {
        let admits = InOrder::new(FixedIntent::new(self.card));
        for now in self.sent_again {
            self.johns.add_card(*now, self.card, &admits);
        }
        None
    }
}

// A builder whose read of the store faults.
#[derive(Clone)]
struct Faulty {
    scope: ScopeRef,
}

impl<T> IntentBuilder<T> for Faulty {
    fn initial(&self) -> Initial<'_> {
        Initial::Scope {
            scope: &self.scope,
            trees: &[],
        }
    }

    async fn build<L: Locked<T>>(
        &self,
        _server_now: EpochMs,
        _locked: &mut L,
    ) -> Result<Built, RuleError> {
        let report = AdapterReport::new("probe", "a column is missing");
        Err(RuleError::Store(StoreFault::Fault(FaultCause::Adapter(
            report,
        ))))
    }
}

#[test]
fn a_call_its_request_answers_is_logged_with_that_answer_and_whether_it_was_stored() {
    let johns = Johns::new(None);
    let card = |title: &str| {
        let intent = format!(
            r#"{{"scope": "self/probe", "d": [{{"t": "card", "id": "card0001", "born": null,
                "life": ["alive", null], "f": {{"title": ["{title}", null]}}}}]}}"#
        );
        Json::parse(intent.as_bytes()).unwrap()
    };
    let [big_task, small_task] = [card("Big task"), card("Small task")];

    let slow = Slow {
        johns: &johns,
        card: &big_task,
        sent_again: &[1_000_001, 1_060_000],
    };
    let answer = johns.add_card(1_000_000, &big_task, &slow);
    let other = InOrder::new(FixedIntent::new(&small_task));
    let reused = johns.add_card(1_060_001, &small_task, &other);

    assert_eq!(answer, r#"{"s":"ok","seq":1}"#);
    assert_eq!(reused, r#"{"code":"request-conflict","s":"refused"}"#);
    assert_eq!(
        johns.log.events(),
        [
            "write",
            "write",
            "INFO a call is answered by its request tool=add_card k=1 code=request-running stored=false",
            "write",
            "write",
            "write",
            "INFO a call's result is not written: its request takes none any more tool=add_card code=ok stored=true",
            "write",
            "INFO a call is answered by its request tool=add_card k=1 code=request-conflict stored=false",
        ]
    );
}

#[test]
fn a_call_its_own_fault_ends_is_logged_with_the_fault_and_only_its_repeat_with_the_request() {
    let johns = Johns::new(None);
    let faulty = InOrder::new(Faulty {
        scope: ScopeRef::new("self/probe").unwrap(),
    });

    let faulted = johns.add_card(1_000_000, &Json::Null, &faulty);
    let repeated = johns.add_card(1_000_001, &Json::Null, &faulty);

    assert_eq!(
        [faulted, repeated],
        [r#"{"code":"internal","s":"refused"}"#; 2]
    );
    assert_eq!(
        johns.log.events(),
        [
            "write",
            "ERROR an admit of a server-origin call faulted fault=fault: probe: a column is missing",
            "write",
            "write",
            "INFO a call is answered by its request tool=add_card k=1 code=internal stored=true",
        ]
    );
}

#[test]
fn a_call_whose_last_transaction_fails_is_logged_with_its_fault_and_the_answer_that_stands() {
    let johns = Johns::new(Some(2));
    let big_task = Json::parse(
        br#"{"scope": "self/probe", "d": [{"t": "card", "id": "card0001", "born": null,
            "life": ["alive", null], "f": {"title": ["Big task", null]}}]}"#,
    )
    .unwrap();

    let admits = InOrder::new(FixedIntent::new(&big_task));
    let answer = johns.add_card(1_000_000, &big_task, &admits);

    assert_eq!(answer, r#"{"s":"ok","seq":1}"#);
    assert_eq!(
        johns.log.events(),
        [
            "write",
            "write",
            "ERROR a call's last transaction failed; its result stands tool=add_card code=ok fault=transient connection failure (recorded: the connection is gone)",
        ]
    );
}
