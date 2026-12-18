use std::sync::Arc;

use sync_core::clock::EpochMs;
use sync_core::id::{AccountId, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_memory::store::MemoryWrite;
use sync_probe::memory::MemoryProbeTables;
use sync_server::errors::{AdapterReport, FaultCause, RuleError, StoreFault};
use sync_server::ports::call::{Built, CallAdmits, FixedIntent, InOrder, Initial, IntentBuilder};
use sync_server::ports::product::Locked;
use sync_server::ports::publisher::{Frame, Publisher};

use crate::recorded::{FailedWrite, RecordedProbe};

// John Doe's calls of one tool under one request, their every line recorded.
struct Johns {
    probe: RecordedProbe,
}

impl Johns {
    fn new(probe: RecordedProbe) -> Self {
        Self { probe }
    }

    // John calls the tool at `now`, its arguments the card it adds.
    fn add_card<A: CallAdmits<MemoryWrite<MemoryProbeTables>>>(
        &self,
        now: u64,
        card: &Json,
        admits: &A,
    ) -> String {
        let john = AccountId::new("John Doe").unwrap();
        self.probe.wall().set(EpochMs::new(now).unwrap());

        let engine = self.probe.engine();
        let called = engine.call(&john, Some("Original request"), "add_card", card, admits);
        let answer = self.probe.log().record_run(called).unwrap();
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

// A builder that panics before it says what it opens.
#[derive(Clone)]
struct Panicking;

impl<T> IntentBuilder<T> for Panicking {
    fn initial(&self) -> Initial<'_> {
        panic!("a board is past the end of the plan")
    }

    async fn build<L: Locked<T>>(
        &self,
        _server_now: EpochMs,
        _locked: &mut L,
    ) -> Result<Built, RuleError> {
        unreachable!("a builder builds in the scope it opened")
    }
}

// A publisher whose subscribers are gone.
struct PanickingPublisher;

impl Publisher for PanickingPublisher {
    fn publish(&self, frames: &[Frame]) {
        panic!("{} frames have no subscriber", frames.len())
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
    let johns = Johns::new(RecordedProbe::new(None));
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
        johns.probe.log().events(),
        [
            "open",
            "find_epoch",
            "close",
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
    let johns = Johns::new(RecordedProbe::new(None));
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
        johns.probe.log().events(),
        [
            "open",
            "find_epoch",
            "close",
            "write",
            "ERROR an admit of a server-origin call faulted fault=fault: probe: a column is missing",
            "write",
            "write",
            "INFO a call is answered by its request tool=add_card k=1 code=internal stored=true",
        ]
    );
}

#[test]
fn a_call_whose_builder_panics_before_it_opens_a_scope_ends_as_one_whose_read_faults() {
    let johns = Johns::new(RecordedProbe::new(None));

    let answer = johns.add_card(1_000_000, &Json::Null, &InOrder::new(Panicking));

    assert_eq!(answer, r#"{"code":"internal","s":"refused"}"#);
    assert_eq!(
        johns.probe.log().events(),
        [
            "ERROR an admit of a server-origin call faulted fault=fault: a panic: a board is past the end of the plan",
            "open",
            "find_epoch",
            "close",
            "write",
        ]
    );
}

#[test]
fn a_call_whose_publisher_or_last_transaction_fails_is_logged_and_answers_the_write_that_stands() {
    let silent = Johns::new(RecordedProbe::publishing_to(
        Arc::new(PanickingPublisher),
        None,
    ));
    let lost = Johns::new(RecordedProbe::new(Some(FailedWrite::Lost(2))));
    let panicked = Johns::new(RecordedProbe::new(Some(FailedWrite::Panicked(2))));
    let big_task = Json::parse(
        br#"{"scope": "self/probe", "d": [{"t": "card", "id": "card0001", "born": null,
            "life": ["alive", null], "f": {"title": ["Big task", null]}}]}"#,
    )
    .unwrap();

    let admits = InOrder::new(FixedIntent::new(&big_task));
    let answers =
        [&silent, &lost, &panicked].map(|johns| johns.add_card(1_000_000, &big_task, &admits));

    assert_eq!(answers, [r#"{"s":"ok","seq":1}"#; 3]);
    assert_eq!(
        silent.probe.log().events(),
        [
            "open",
            "find_epoch",
            "close",
            "write",
            "ERROR an admission stands, its frames not all published panic=a panic: 1 frames have no subscriber",
            "write",
        ]
    );
    assert_eq!(
        lost.probe.log().events(),
        [
            "open",
            "find_epoch",
            "close",
            "write",
            "write",
            "ERROR a call's last transaction failed; its result stands tool=add_card code=ok fault=transient connection failure (recorded: the connection is gone)",
        ]
    );
    assert_eq!(
        panicked.probe.log().events(),
        [
            "open",
            "find_epoch",
            "close",
            "write",
            "write",
            "ERROR a call's last transaction failed; its result stands tool=add_card code=ok fault=fault: a panic: write 2 is past the end of the pool",
        ]
    );
}
