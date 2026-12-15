use std::future::{Future, ready};

use sync_core::clock::EpochMs;
use sync_core::id::ReplicaId;
use sync_core::limits::ByteCount;
use sync_memory::session_replicas::MemorySessionReplicas;
use sync_server::actions::push::{Push, PushLimits};
use sync_server::envelope::Received;
use sync_server::errors::{AdapterReport, SessionReplicaFault};
use sync_server::ports::principal::{SessionId, SessionReplicas};

use crate::johns_phone;
use crate::recorded::{FailedWrite, RecordedProbe};

// Sessions that keep no replica.
struct LostSessions;

impl SessionReplicas for LostSessions {
    async fn record(
        &self,
        _session: &SessionId,
        _replica: &ReplicaId,
    ) -> Result<(), SessionReplicaFault> {
        let report = AdapterReport::new("recorded", "the sessions are gone");
        Err(SessionReplicaFault::Adapter(report))
    }
}

// Sessions that panic over any but Jane's, before there is a future to wait for.
struct JanesSessions;

impl SessionReplicas for JanesSessions {
    fn record(
        &self,
        session: &SessionId,
        _replica: &ReplicaId,
    ) -> impl Future<Output = Result<(), SessionReplicaFault>> + Send {
        assert!(
            session.as_str() == "s_jane",
            "{} is not Jane's",
            session.as_str()
        );
        ready(Ok(()))
    }
}

// A push of John's phone at 1 000 000 ms, answered as `<status> <body>`.
fn pushed<V: SessionReplicas>(probe: &RecordedProbe, session_replicas: &V, body: &str) -> String {
    let credentials = johns_phone().unwrap();
    let push = Push::new(
        probe.engine(),
        &credentials,
        session_replicas,
        PushLimits::new(),
    );

    let headers = [("Authorization", b"Bearer john-phone".as_slice())];
    let received = Received::new(Some("6"), &headers, body.as_bytes());
    let answer = push.run(&received, EpochMs::new(1_000_000).unwrap());
    let answer = probe.log().record_run(answer).unwrap();
    format!("{} {}", answer.status().get(), answer.body().as_str())
}

// John's push of two cards, the first one's result acknowledged already.
fn two_cards() -> &'static str {
    r#"{"replica": "rp_0000000000000000000000000000000a", "account": "John Doe", "ackThrough": 1, "intents": [
        {"n": 1, "scope": "self/probe", "d": [{"t": "card", "id": "card0001", "born": "5000:0:r_aaaaaaaaaaaa",
            "life": ["alive", "5000:0:r_aaaaaaaaaaaa"], "f": {"title": ["Big task", "5000:0:r_aaaaaaaaaaaa"]}}]},
        {"n": 2, "scope": "self/probe", "d": [{"t": "card", "id": "card0002", "born": "6000:0:r_aaaaaaaaaaaa",
            "life": ["alive", "6000:0:r_aaaaaaaaaaaa"], "f": {"title": ["Small task", "6000:0:r_aaaaaaaaaaaa"]}}]}]}"#
}

#[test]
fn a_push_checks_its_envelope_in_order_and_writes_nothing_until_it_names_the_account_served() {
    let sent = |account: &str, intents: &str| {
        format!(
            r#"{{"replica":"rp_0000000000000000000000000000000a","account":"{account}","ackThrough":0,"intents":{intents}}}"#
        )
    };
    let janes = sent("Jane Doe", "[]");
    let shapeless_and_long = sent("Jane Doe", &"7".repeat(100));
    let shapeless = sent("Jane Doe", r#"[{"n":1},{"n":0}]"#);
    let too_many = sent("Jane Doe", r#"[{"n":1},{"n":2}]"#);

    let probe = RecordedProbe::new(None);
    let credentials = johns_phone().unwrap();
    let session_replicas = MemorySessionReplicas::new();
    let max_bytes = ByteCount::new(too_many.len());
    let limits = PushLimits::new().with_max_bytes(max_bytes).with_max_intents(1);
    let push = Push::new(probe.engine(), &credentials, &session_replicas, limits);

    let john = [("Authorization", b"Bearer john-phone".as_slice())];
    let stranger = [("Authorization", b"Bearer jane-phone".as_slice())];
    let requests = [
        Received::new(None, &stranger, shapeless_and_long.as_bytes()),
        Received::new(Some("1"), &stranger, shapeless_and_long.as_bytes()),
        Received::new(Some("6"), &stranger, shapeless_and_long.as_bytes()),
        Received::new(Some("6"), &[], shapeless_and_long.as_bytes()),
        Received::new(Some("6"), &john, shapeless_and_long.as_bytes()),
        Received::new(Some("6"), &john, shapeless.as_bytes()),
        Received::new(Some("6"), &john, too_many.as_bytes()),
        Received::new(Some("6"), &john, janes.as_bytes()),
    ];
    let answers = requests.map(|received| {
        let answer = push.run(&received, EpochMs::new(1_000_000).unwrap());
        let answer = probe.log().record_run(answer).unwrap();
        format!("{} {}", answer.status().get(), answer.body().as_str())
    });

    assert_eq!(
        answers,
        [
            r#"400 {"epoch":"Epoch one","error":"malformed","serverTime":1000000}"#,
            r#"426 {"epoch":"Epoch one","error":"upgrade-required","serverTime":1000000}"#,
            r#"401 {"as":null,"epoch":"Epoch one","error":"unauthenticated","serverTime":1000000}"#,
            r#"401 {"as":null,"epoch":"Epoch one","error":"unauthenticated","serverTime":1000000}"#,
            r#"413 {"as":"John Doe","epoch":"Epoch one","error":"request-too-large","serverTime":1000000}"#,
            r#"400 {"as":"John Doe","epoch":"Epoch one","error":"malformed","serverTime":1000000}"#,
            r#"413 {"as":"John Doe","epoch":"Epoch one","error":"request-too-large","serverTime":1000000}"#,
            r#"409 {"as":"John Doe","epoch":"Epoch one","error":"account-mismatch","serverTime":1000000}"#,
        ]
    );
    let reads = ["open", "find_epoch", "close"];
    let mut events = probe.log().events();
    events.retain(|event| !reads.contains(&event.as_str()));
    assert_eq!(
        events,
        [
            "INFO a push body is refused error=intents[1] is not an object whose n is a safe integer from 1 on",
            "INFO a push body is refused error=the push sends 2 intents, more than 1",
            "WARN a push is refused: it names another account than it is served as",
        ]
    );
}

#[test]
fn a_push_binds_admits_each_intent_prunes_what_is_acknowledged_and_keeps_its_sessions_replica() {
    let probe = RecordedProbe::new(None);
    let session_replicas = MemorySessionReplicas::new();

    let answer = pushed(&probe, &session_replicas, two_cards());

    assert_eq!(
        answer,
        r#"200 {"as":"John Doe","epoch":"Epoch one","lastN":2,"results":[{"n":1,"s":"ok","seq":1},{"n":2,"s":"ok","seq":2}],"serverTime":1000000}"#
    );
    assert_eq!(
        session_replicas.replica(&SessionId::new("s_john")),
        Some(ReplicaId::new("rp_0000000000000000000000000000000a").unwrap())
    );
    assert_eq!(
        probe.log().events(),
        [
            "open",
            "find_epoch",
            "close",
            "write",
            "write",
            "write",
            "write"
        ]
    );
}

#[test]
fn a_prune_and_a_session_that_fail_or_panic_after_the_intents_are_logged_and_change_no_answer() {
    let unfailed = RecordedProbe::new(None);
    let unfailed = pushed(&unfailed, &MemorySessionReplicas::new(), two_cards());

    let lost = RecordedProbe::new(Some(FailedWrite::Lost(4)));
    let after_the_losses = pushed(&lost, &LostSessions, two_cards());
    let panicked = RecordedProbe::new(Some(FailedWrite::Panicked(4)));
    let after_the_panics = pushed(&panicked, &JanesSessions, two_cards());

    assert_eq!(after_the_losses, unfailed);
    assert_eq!(after_the_panics, unfailed);
    assert_eq!(
        lost.log().events(),
        [
            "open",
            "find_epoch",
            "close",
            "write",
            "write",
            "write",
            "write",
            "WARN a push's acknowledged results stay: pruning them failed fault=transient connection failure (recorded: the connection is gone)",
            "WARN a push's session does not name its replica fault=the session did not keep its replica (recorded: the sessions are gone)",
        ]
    );
    assert_eq!(
        panicked.log().events(),
        [
            "open",
            "find_epoch",
            "close",
            "write",
            "write",
            "write",
            "write",
            "WARN a push's acknowledged results stay: pruning them failed fault=fault: a panic: write 4 is past the end of the pool",
            "WARN a push's session does not name its replica fault=the session did not keep its replica (a panic: s_john is not Jane's)",
        ]
    );
}

#[test]
fn a_push_that_cannot_bind_its_replica_is_unavailable_whether_the_failure_may_pass_or_not() {
    let lost = RecordedProbe::new(Some(FailedWrite::Lost(1)));
    let faulted = RecordedProbe::new(Some(FailedWrite::Faulted(1)));

    let answers =
        [&lost, &faulted].map(|probe| pushed(probe, &MemorySessionReplicas::new(), two_cards()));

    assert_eq!(
        answers,
        [r#"503 {"as":"John Doe","epoch":"Epoch one","error":"unavailable","retryAfterMs":1000,"serverTime":1000000}"#;
            2]
    );
    assert_eq!(
        lost.log().events(),
        [
            "open",
            "find_epoch",
            "close",
            "write",
            "WARN a push took no intent: binding its replica failed fault=transient connection failure (recorded: the connection is gone)",
        ]
    );
    assert_eq!(
        faulted.log().events(),
        [
            "open",
            "find_epoch",
            "close",
            "write",
            "ERROR a push took no intent: binding its replica failed fault=fault: recorded: the disk is full",
        ]
    );
}

#[test]
fn a_conflict_whose_binding_cannot_be_taken_back_is_still_answered() {
    let gap = r#"{"replica": "rp_0000000000000000000000000000000a", "account": "John Doe", "ackThrough": 0,
        "intents": [{"n": 2, "scope": "self/probe", "d": []}]}"#;
    let lost = RecordedProbe::new(Some(FailedWrite::Lost(3)));
    let panicked = RecordedProbe::new(Some(FailedWrite::Panicked(3)));
    let session_replicas = MemorySessionReplicas::new();

    let answers = [&lost, &panicked].map(|probe| pushed(probe, &session_replicas, gap));

    assert_eq!(
        answers,
        [r#"409 {"as":"John Doe","epoch":"Epoch one","error":"gap","serverTime":1000000}"#; 2]
    );
    assert_eq!(session_replicas.replica(&SessionId::new("s_john")), None);
    assert_eq!(
        lost.log().events(),
        [
            "open",
            "find_epoch",
            "close",
            "write",
            "write",
            "WARN a push stopped at an intent n=2 error=the replica rp_0000000000000000000000000000000a sent intent 2 after its last admitted intent 0",
            "write",
            "WARN a refused push's binding stays: taking it back failed fault=transient connection failure (recorded: the connection is gone)",
        ]
    );
    assert_eq!(
        panicked.log().events().last().unwrap(),
        "WARN a refused push's binding stays: taking it back failed fault=fault: a panic: write 3 is past the end of the pool"
    );
}

#[test]
fn an_intent_that_faults_or_panics_is_logged_with_its_cause_and_is_sent_again_at_once() {
    let faulted = RecordedProbe::new(Some(FailedWrite::Faulted(2)));
    let panicked = RecordedProbe::new(Some(FailedWrite::Panicked(2)));

    let answers = [&faulted, &panicked]
        .map(|probe| pushed(probe, &MemorySessionReplicas::new(), two_cards()));

    assert_eq!(
        answers,
        [r#"200 {"as":"John Doe","epoch":"Epoch one","lastN":0,"results":[],"retry":{"n":1,"retryAfterMs":0},"serverTime":1000000}"#;
            2]
    );
    assert_eq!(
        faulted.log().events(),
        [
            "open",
            "find_epoch",
            "close",
            "write",
            "write",
            "ERROR an admission of a replica's intent faulted fault=fault: recorded: the disk is full",
            "write",
            "WARN a push stopped at an intent n=1 error=the admission faulted, 1 time(s) so far: fault: recorded: the disk is full",
        ]
    );
    assert_eq!(
        panicked.log().events(),
        [
            "open",
            "find_epoch",
            "close",
            "write",
            "write",
            "ERROR an admission of a replica's intent faulted fault=fault: a panic: write 2 is past the end of the pool",
            "write",
            "WARN a push stopped at an intent n=1 error=the admission faulted, 1 time(s) so far: fault: a panic: write 2 is past the end of the pool",
        ]
    );
}

#[test]
fn a_push_out_of_time_still_admits_one_intent_after_those_it_answers_again() {
    let probe = RecordedProbe::new(None);
    let session_replicas = MemorySessionReplicas::new();
    let three_cards = r#"{"replica": "rp_0000000000000000000000000000000a", "account": "John Doe", "ackThrough": 0, "intents": [
        {"n": 1, "scope": "self/probe", "d": [{"t": "card", "id": "card0001", "born": "5000:0:r_aaaaaaaaaaaa",
            "life": ["alive", "5000:0:r_aaaaaaaaaaaa"], "f": {"title": ["Big task", "5000:0:r_aaaaaaaaaaaa"]}}]},
        {"n": 2, "scope": "self/probe", "d": [{"t": "card", "id": "card0002", "born": "6000:0:r_aaaaaaaaaaaa",
            "life": ["alive", "6000:0:r_aaaaaaaaaaaa"], "f": {"title": ["Small task", "6000:0:r_aaaaaaaaaaaa"]}}]},
        {"n": 3, "scope": "self/probe", "d": [{"t": "card", "id": "card0003", "born": "7000:0:r_aaaaaaaaaaaa",
            "life": ["alive", "7000:0:r_aaaaaaaaaaaa"], "f": {"title": ["Other task", "7000:0:r_aaaaaaaaaaaa"]}}]}]}"#;

    probe.wall().set(EpochMs::new(1_000_050).unwrap());
    let answers = [(); 3].map(|()| pushed(&probe, &session_replicas, three_cards));

    assert_eq!(
        answers,
        [
            r#"200 {"as":"John Doe","epoch":"Epoch one","lastN":1,"results":[{"n":1,"s":"ok","seq":1}],"retry":{"n":2,"retryAfterMs":0},"serverTime":1000000}"#,
            r#"200 {"as":"John Doe","epoch":"Epoch one","lastN":2,"results":[{"n":1,"s":"ok","seq":1},{"n":2,"s":"ok","seq":2}],"retry":{"n":3,"retryAfterMs":0},"serverTime":1000000}"#,
            r#"200 {"as":"John Doe","epoch":"Epoch one","lastN":3,"results":[{"n":1,"s":"ok","seq":1},{"n":2,"s":"ok","seq":2},{"n":3,"s":"ok","seq":3}],"serverTime":1000000}"#,
        ]
    );
}

#[test]
fn a_push_that_cannot_read_whether_the_intent_it_leaves_is_next_answers_its_results_and_a_wait() {
    let probe = RecordedProbe::new(Some(FailedWrite::Lost(3)));

    probe.wall().set(EpochMs::new(1_000_050).unwrap());
    let answer = pushed(&probe, &MemorySessionReplicas::new(), two_cards());

    assert_eq!(
        answer,
        r#"200 {"as":"John Doe","epoch":"Epoch one","lastN":1,"results":[{"n":1,"s":"ok","seq":1}],"retry":{"n":2,"retryAfterMs":1000},"serverTime":1000000}"#
    );
    assert_eq!(
        probe.log().events(),
        [
            "open",
            "find_epoch",
            "close",
            "write",
            "write",
            "write",
            "WARN a push did not read whether an intent it left is next n=2 fault=transient connection failure (recorded: the connection is gone)",
            "write",
        ]
    );
}
