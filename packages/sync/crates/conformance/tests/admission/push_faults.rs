use std::collections::BTreeSet;
use std::sync::Arc;

use sync_core::clock::EpochMs;
use sync_core::digest::RegistryFingerprint;
use sync_core::id::{AccountId, RecordKey};
use sync_core::json::Json;
use sync_probe::binding::ProbeBinding;
use sync_probe::commands::dispatch::{ProbeCommands, ProbeInverses};
use sync_probe::projection::ProbeProjection;
use sync_probe::rules::ProbeRules;
use sync_server::errors::StoreFault;
use sync_server::ports::product::{Binding, Elsewhere, HiddenOwners, Locked, Origin, ResolvedPart};
use sync_server::runtimes::InlineRuntime;

use crate::pushes::{PhonePush, added_card, bookkeeping, push, scored_day};
use crate::watched::{Injected, Watch};
use crate::{ProbeEngine, finished};

// A phone's answers when the k-th store call of its three-intent push fails, then on resend; both end as unfailed.
fn sent_through_failures(failure: fn(usize) -> Injected) -> Vec<String> {
    let started = || {
        let watch = Arc::new(Watch::default());
        let engine = ProbeEngine::new(
            r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#,
            EpochMs::new(1_000_000).unwrap(),
            &watch,
            ProbeBinding::new().unwrap().into_binding(),
            InlineRuntime::new(),
        )
        .unwrap();
        finished(push(&engine, &PhonePush::new(1, 1..=1, added_card).body()));
        watch.clear();
        (engine, watch)
    };
    let three_more = PhonePush::new(1, 2..=4, added_card).acknowledging(1).body();

    let (unfailed, watch) = started();
    finished(push(&unfailed, &three_more));
    let calls = watch.calls();
    let left = bookkeeping(&unfailed.dumped().unwrap());

    let mut told: Vec<(Vec<&str>, String)> = Vec::new();
    for (k, call) in (1..).zip(calls) {
        let (engine, watch) = started();
        watch.inject(Some(failure(k)));
        let first = finished(push(&engine, &three_more));
        watch.inject(None);
        let again = finished(push(&engine, &three_more));
        assert_eq!(
            bookkeeping(&engine.dumped().unwrap()),
            left,
            "after call {k}, {call}"
        );

        let sent = format!("{first}, then {again}");
        match told.last_mut() {
            Some((calls, same)) if *same == sent => calls.push(call),
            Some(_) | None => told.push((vec![call], sent)),
        }
    }
    told.into_iter().map(|(calls, sent)| format!("{}: {sent}", calls.join(" "))).collect()
}

#[test]
fn a_transient_failure_at_any_store_call_of_a_push_answers_what_stands_and_costs_one_more_push() {
    let sent = sent_through_failures(Injected::TransientNth);

    assert_eq!(
        sent,
        [
            "write replicas.bind commit: 503 unavailable, then 200 lastN 4: 2 ok 2, 3 ok 3, 4 cap",
            "write replicas.bind scopes.lock rows.lock rows.lock_ids rows.find_holders product.write commit: 200 lastN 1: ; retry 2 in 1000, then 200 lastN 4: 2 ok 2, 3 ok 3, 4 cap",
            "write replicas.bind scopes.lock rows.lock rows.lock_ids rows.find_holders product.write commit: 200 lastN 2: 2 ok 2; retry 3 in 1000, then 200 lastN 4: 2 ok 2, 3 ok 3, 4 cap",
            "write replicas.bind scopes.lock rows.lock rows.lock_ids rows.find_holders: 200 lastN 3: 2 ok 2, 3 ok 3; retry 4 in 1000, then 200 lastN 4: 2 ok 2, 3 ok 3, 4 cap",
            "rollback: 200 lastN 4: 2 ok 2, 3 ok 3, 4 cap, then 200 lastN 4: 2 ok 2, 3 ok 3, 4 cap",
            "write replicas.bind commit: 200 lastN 3: 2 ok 2, 3 ok 3; retry 4 in 1000, then 200 lastN 4: 2 ok 2, 3 ok 3, 4 cap",
            "write commit: 200 lastN 4: 2 ok 2, 3 ok 3, 4 cap, then 200 lastN 4: 2 ok 2, 3 ok 3, 4 cap",
        ]
    );
}

#[test]
fn a_fault_at_any_store_call_of_a_push_is_counted_for_its_intent_and_costs_one_more_push() {
    let sent = sent_through_failures(Injected::FaultNth);

    assert_eq!(
        sent,
        [
            "write replicas.bind commit: 503 unavailable, then 200 lastN 4: 2 ok 2, 3 ok 3, 4 cap",
            "write replicas.bind scopes.lock rows.lock rows.lock_ids rows.find_holders product.write commit: 200 lastN 1: ; retry 2 in 0, then 200 lastN 4: 2 ok 2, 3 ok 3, 4 cap",
            "write replicas.bind scopes.lock rows.lock rows.lock_ids rows.find_holders product.write commit: 200 lastN 2: 2 ok 2; retry 3 in 0, then 200 lastN 4: 2 ok 2, 3 ok 3, 4 cap",
            "write replicas.bind scopes.lock rows.lock rows.lock_ids rows.find_holders: 200 lastN 3: 2 ok 2, 3 ok 3; retry 4 in 0, then 200 lastN 4: 2 ok 2, 3 ok 3, 4 cap",
            "rollback: 200 lastN 4: 2 ok 2, 3 ok 3, 4 cap, then 200 lastN 4: 2 ok 2, 3 ok 3, 4 cap",
            "write replicas.bind commit: 200 lastN 3: 2 ok 2, 3 ok 3; retry 4 in 0, then 200 lastN 4: 2 ok 2, 3 ok 3, 4 cap",
            "write commit: 200 lastN 4: 2 ok 2, 3 ok 3, 4 cap, then 200 lastN 4: 2 ok 2, 3 ok 3, 4 cap",
        ]
    );
}

// A product that looks for ids it holds elsewhere past the end of its index.
struct Panicking;

impl ResolvedPart for Panicking {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        None
    }
}

impl<T: Send> Elsewhere<T> for Panicking {
    async fn held<L: Locked<T>>(
        &self,
        _keys: &[RecordKey],
        _locked: &mut L,
    ) -> Result<Vec<RecordKey>, StoreFault> {
        panic!("an id is past the end of the index");
    }

    async fn find_hidden_owners(
        &self,
        _account: &AccountId,
        _owners: &BTreeSet<AccountId>,
        _storage: &mut T,
    ) -> Result<HiddenOwners, StoreFault> {
        Ok(HiddenOwners::default())
    }
}

#[test]
fn an_intent_its_product_panics_at_is_refused_at_the_third_push_and_lets_the_next_one_go() {
    let probe = ProbeBinding::new().unwrap();
    let registry = Arc::clone(probe.registry());
    let binding = Binding::new(
        Arc::clone(&registry),
        ProbeRules::new(&registry).unwrap(),
        ProbeCommands::new(&registry).unwrap(),
        ProbeInverses::new(&registry).unwrap(),
        Panicking,
        ProbeProjection::new(&registry).unwrap(),
        ProbeBinding::REVISIONS_KEPT,
    )
    .unwrap();
    let engine = ProbeEngine::new(
        r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#,
        EpochMs::new(1_000_000).unwrap(),
        &Arc::new(Watch::default()),
        binding,
        InlineRuntime::new(),
    )
    .unwrap();
    let card_then_day = r#"{"replica": "rp_0000000000000000000000000000000a", "account": "John Doe", "ackThrough": 0,
        "intents": [
            {"n": 1, "scope": "self/probe", "d": [{"t": "card", "id": "card0001", "born": "5000:0:r_aaaaaaaaaaaa",
                "life": ["alive", "5000:0:r_aaaaaaaaaaaa"], "f": {"title": ["Big task", "5000:0:r_aaaaaaaaaaaa"]}}]},
            {"n": 2, "scope": "self/probe", "d": [{"t": "day", "id": "2000-01-01",
                "life": ["alive", "6000:0:r_aaaaaaaaaaaa"], "f": {"score": [5, "6000:0:r_aaaaaaaaaaaa"]}}]}]}"#;

    let answers = [1, 2, 3].map(|_| finished(push(&engine, card_then_day)));
    let john = AccountId::new("John Doe").unwrap();
    let card = Json::parse(
        br#"{"scope": "self/probe", "d": [{"t": "card", "id": "card0002", "born": null,
            "life": ["alive", null], "f": {"title": ["Small task", null]}}]}"#,
    )
    .unwrap();
    let called = finished(engine.admit(&john, &Origin::Server { request: None }, &card)).unwrap();

    assert_eq!(
        answers,
        [
            "200 lastN 0: ; retry 1 in 0",
            "200 lastN 0: ; retry 1 in 0",
            "200 lastN 2: 1 internal, 2 ok 1",
        ]
    );
    assert_eq!(called.code(), "internal");
}

// The first push waits to count its fault while the others come up to the gates behind it.
#[tokio::test]
async fn a_poison_intent_is_attempted_three_times_however_many_pushes_of_it_overlap() {
    let watch = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#,
        EpochMs::new(1_000_000).unwrap(),
        &watch,
        ProbeBinding::new().unwrap().into_binding(),
        InlineRuntime::new(),
    );
    let engine = Arc::new(engine.unwrap());
    watch.inject(Some(Injected::Panic("rows.lock")));

    let before_its_count = Arc::new(tokio::sync::Mutex::new(()));
    let held = Arc::clone(&before_its_count).lock_owned().await;
    watch.pause_after(2, "write", before_its_count);
    let overlapping = [(); 5].map(|()| {
        let engine = Arc::clone(&engine);
        let body = PhonePush::new(1, 1..=1, scored_day).body();
        tokio::spawn(async move { push(&engine, &body).await })
    });
    watch.reach_pause().await;
    drop(held);

    let mut answers = Vec::new();
    for pushed in overlapping {
        answers.push(pushed.await.unwrap());
    }
    let attempts = watch.calls().iter().filter(|call| **call == "rows.lock").count();
    assert_eq!(
        answers,
        [
            "200 lastN 0: ; retry 1 in 0",
            "200 lastN 0: ; retry 1 in 0",
            "200 lastN 1: 1 internal",
            "200 lastN 1: 1 internal",
            "200 lastN 1: 1 internal",
        ]
    );
    assert_eq!(attempts, 3);
}

// The refusal waits to be stored while another phone's day reaches the scope on one thread, as far as it can go.
#[tokio::test]
async fn a_refusal_is_stored_before_another_phone_enters_its_scope() {
    let watch = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#,
        EpochMs::new(1_000_000).unwrap(),
        &watch,
        ProbeBinding::new().unwrap().into_binding(),
        InlineRuntime::new(),
    );
    let engine = Arc::new(engine.unwrap());
    let sends = |body: String| {
        let engine = Arc::clone(&engine);
        tokio::spawn(async move { push(&engine, &body).await })
    };
    let run = |_: u64, _: u64| {
        r#"{"t": "run", "id": "run00001", "born": "5000:0:r_aaaaaaaaaaaa", "life": ["alive", "5000:0:r_aaaaaaaaaaaa"],
            "f": {"startedAt": [1000, "5000:0:r_aaaaaaaaaaaa"]}}"#
            .to_string()
    };

    let before_it_is_stored = Arc::new(tokio::sync::Mutex::new(()));
    let held = Arc::clone(&before_it_is_stored).lock_owned().await;
    watch.pause_after(2, "write", before_it_is_stored);
    let refused = sends(PhonePush::new(1, 1..=1, run).body());
    watch.reach_pause().await;

    watch.clear();
    let admitted = sends(PhonePush::new(2, 1..=1, scored_day).body());
    for _ in 0..100 {
        tokio::task::yield_now().await;
    }
    let calls_before_it_is_stored = watch.calls();
    drop(held);

    let answers = [refused.await.unwrap(), admitted.await.unwrap()];
    assert_eq!(answers, ["200 lastN 1: 1 invalid", "200 lastN 1: 1 ok 1"]);
    assert_eq!(
        calls_before_it_is_stored,
        ["write", "replicas.bind", "commit"]
    );
}

#[test]
fn a_gap_leaves_the_unused_binding_an_earlier_push_made() {
    let engine = ProbeEngine::new(
        r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#,
        EpochMs::new(1_000_000).unwrap(),
        &Arc::new(Watch::default()),
        ProbeBinding::new().unwrap().into_binding(),
        InlineRuntime::new(),
    )
    .unwrap();
    let no_intents = r#"{"replica": "rp_00000000000000000000000000000001", "account": "John Doe", "ackThrough": 0, "intents": []}"#;

    let bound = finished(push(&engine, no_intents));
    let gapped = finished(push(&engine, &PhonePush::new(1, 2..=2, scored_day).body()));

    assert_eq!([bound, gapped], ["200 lastN 0: ", "409 gap"]);
    assert_eq!(bookkeeping(&engine.dumped().unwrap()), ["1 lastN 0: "]);
}
