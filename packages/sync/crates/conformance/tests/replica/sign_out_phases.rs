use sync_conformance::errors::HostError;
use sync_conformance::probe::load_probe_registry;
use sync_conformance::replica::client_steps::{StepCall, StepHost};
use sync_conformance::replica::memory_host::MemoryHost;
use sync_core::id::ReplicaId;
use sync_core::json::Json;
use sync_replica::clock::ClockReading;
use sync_replica::errors::Refusal;
use sync_replica::replica::Replica;
use sync_replica::store::key::Table;

// The corpus runs a sign-out's phases one after another. These hold where they meet: what a page began and another finds, over a store the sender has not emptied.

fn json(text: &str) -> Json {
    Json::parse(text.as_bytes()).unwrap()
}

// John Doe's replica beside nobody's, with one entry in a state, and what the store says of itself.
fn johns_store<'r>(registry: &'r Replica, state: &str, meta: &str) -> MemoryHost<'r> {
    let digest =
        r#""n":1,"digest":"f78f862c5df6ec76e9328e10234217637fb76293a1ad610b85bbbc69e30bdddf","#;
    let answered = r#""resultSeq":3,"resultEpoch":"ep-1","#;
    let (numbered, in_intent) = match state {
        "sent" => (digest.to_owned(), r#""n":1,"#),
        "acked" => (format!("{digest}{answered}"), r#""n":1,"#),
        _ => (String::new(), ""),
    };
    let johns = format!(
        r#"{{"meta":{{"replica":"rp_000000000000000000000000000000b1","state":"bound","account":"John Doe","nextN":2,
                     "hlc":{{"ms":1000,"counter":0}},"hlcHigh":"1000:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,
                     "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false}},
             "outbox":[{{"localId":"g1/0","gestureId":"g1","scope":"self/probe","state":"{state}","commitOrder":1,"lineage":"John Doe",
                         "releaseAt":9000,"stamp":"1000:0:r_aaaaaaaaaaaa",{numbered}
                         "intent":{{"scope":"self/probe","gestureId":"g1",{in_intent}
                                   "d":[{{"t":"card","id":"card0001","f":{{"title":["Big task","1000:0:r_aaaaaaaaaaaa"]}}}}]}}}}]}}"#
    );
    let nobodys = r#"{"meta":{"replica":"rp_000000000000000000000000000000a1","state":"anon","nextN":1,
                     "hlc":{"ms":0,"counter":0},"hlcHigh":"0:0:","admittedHigh":"0:0:","serverOffsetMs":0,
                     "offsetSamples":[],"serverEpoch":null,"ackThrough":0,"authPaused":false}}"#;
    let device = format!(
        r#"{{"active":"rp_000000000000000000000000000000b1","meta":{{{meta}}},"replicas":[{nobodys},{johns}]}}"#
    );

    let mut host = MemoryHost::new(registry);
    host.request(&StepCall::seed_device(&json(&device))).unwrap();
    host
}

fn at(now: u64) -> ClockReading {
    ClockReading::new(now, now, "first boot")
}

fn asked(host: &mut MemoryHost<'_>, call: &StepCall) -> String {
    host.request(call).unwrap().into_string()
}

// What the store says of itself, as its own record holds it.
fn device_record(host: &MemoryHost<'_>) -> String {
    let bodies = host.store().bodies().into_iter();
    let records = bodies.filter(|body| body.key().table() == Table::DeviceMeta);
    records.map(|body| String::from_utf8(body.bytes().to_vec()).unwrap()).collect()
}

// What was held is there to flush, an entry the server was sent is waited for, and one it took is not. The deadline ends the flush whatever is left, and so does the question, or what it counts could be sent behind the person's back.
#[test]
fn a_flush_waits_for_what_is_ready_or_sent_and_no_longer_than_its_deadline() {
    let registry = Replica::new(load_probe_registry().unwrap());
    let phases = |state: &str| {
        let mut host = johns_store(&registry, state, "");
        let begin = json(r#"{"op":"beginSignOut","holder":"first tab"}"#);
        asked(&mut host, &StepCall::begin_sign_out(&begin, at(1000)));
        let phases = [5999, 6000, 1000].map(|now| {
            let flush = StepCall::flush_sign_out(at(now));
            asked(&mut host, &flush)
        });
        phases.join(" ")
    };

    let waited = r#""flush" "decision" "decision""#;
    assert_eq!(["held", "ready", "sent"].map(phases), [waited; 3]);
    assert_eq!(phases("acked"), r#""decision" "decision" "decision""#);

    let mut asking = johns_store(&registry, "ready", "");
    let begin = json(r#"{"op":"beginSignOut","holder":"first tab"}"#);
    asked(&mut asking, &StepCall::begin_sign_out(&begin, at(1000)));
    let question = json(r#"{"op":"signOut","holder":"first tab"}"#);
    let counts = asked(&mut asking, &StepCall::sign_out(&question, &[]));
    assert_eq!(
        counts,
        r#"{"complete":false,"counted":["g1/0"],"ready":1,"sent":0,"unsent":1}"#
    );
    assert_eq!(
        device_record(&asking),
        r#"{"keyForm":2,"keyedFor":6,"signOut":{"holder":"first tab","phase":"decision"}}"#
    );

    let mut none_open = johns_store(&registry, "ready", "");
    let phase = asked(&mut none_open, &StepCall::flush_sign_out(at(5000)));
    assert_eq!(phase, "null");
}

// Whoever finds the store later tells the holder's sign-out from another's by its name: one page ends that of a page that is gone, and the page that comes back finds its own ended and may begin again.
#[test]
fn a_sign_out_whose_holder_is_gone_is_ended_by_its_name_alone_and_another_page_then_begins_its_own()
{
    let registry = Replica::new(load_probe_registry().unwrap());
    let left = r#""signOut":{"holder":"first tab","phase":"flush","deadline":6000}"#;
    let mut host = johns_store(&registry, "ready", left);

    let begin = StepCall::begin_sign_out(
        &json(r#"{"op":"beginSignOut","holder":"next tab"}"#),
        at(5000),
    );
    let finish = |holder: &str| {
        let finish = format!(r#"{{"op":"signOut","holder":"{holder}","choice":"keep"}}"#);
        StepCall::sign_out(&json(&finish), &[])
    };
    let cancel = |holder: &str| {
        StepCall::cancel_sign_out(&json(&format!(
            r#"{{"op":"cancelSignOut","holder":"{holder}"}}"#
        )))
    };

    let refused = [host.request(&begin), host.request(&finish("next tab"))];
    let cancelled = ["next tab", "first tab", "first tab"].map(|holder| {
        let cancel = cancel(holder);
        asked(&mut host, &cancel)
    });
    let ended = host.request(&finish("first tab"));
    let begun = host.request(&begin).unwrap();

    let still_open = Err(HostError::Refused(Refusal::SignOutOpen));
    assert_eq!(refused, [still_open.clone(), still_open]);
    assert_eq!(cancelled, ["false", "true", "false"]);
    assert_eq!(ended, Err(HostError::Refused(Refusal::SignOutEnded)));
    assert_eq!(begun.as_str(), "null");
    assert_eq!(
        device_record(&host),
        r#"{"keyForm":2,"keyedFor":6,"signOut":{"deadline":10000,"holder":"next tab","phase":"flush"}}"#
    );
}

// A finish that leaves nothing to clear says nothing of what an earlier one left, and a host that clears an earlier one's leaves the later one's owed.
#[test]
fn a_cleanup_stays_owed_until_its_own_token_clears_it() {
    let registry = Replica::new(load_probe_registry().unwrap());
    let owed = r#""cleanupOwed":{"account":"Jane Roe","token":"cleanup-1"}"#;
    let leaves = |cleanup: &str| {
        let mut host = johns_store(&registry, "ready", owed);
        let leave = format!(r#"{{"op":"signOut","choice":"discard"{cleanup}}}"#);
        host.request(&StepCall::sign_out(&json(&leave), &[])).unwrap();
        let after = device_record(&host);

        let clear = StepCall::clear_cleanup(&json(r#"{"op":"clearCleanup","token":"cleanup-1"}"#));
        (after, asked(&mut host, &clear))
    };

    assert_eq!(
        [leaves(""), leaves(r#","cleanup":"cleanup-2""#)],
        [
            (format!(r#"{{{owed},"keyForm":2,"keyedFor":6}}"#), "true".into()),
            (
                r#"{"cleanupOwed":{"account":"John Doe","token":"cleanup-2"},"keyForm":2,"keyedFor":6}"#.into(),
                "false".into()
            ),
        ]
    );
}

// A page asks its person about one session's sign-out while another page signs out and in again. What the first was told is of nobody's work now: it changes nothing, before the store is asked whether an account is signed in at all.
#[test]
fn a_sign_out_of_a_session_the_store_knows_no_longer_changes_nothing_whoever_is_signed_in() {
    let registry = Replica::new(load_probe_registry().unwrap());
    let next = r#""session":{"id":"next session","account":"John Doe","pushedReplica":null,"state":"held"}"#;
    let mut host = johns_store(&registry, "held", next);
    let minted = [ReplicaId::new("rp_000000000000000000000000000000a2").unwrap()];
    let before = host.store().bodies();

    let leave = |known: &str| {
        let leave = format!(r#"{{"op":"signOut","choice":"keep","knownSession":{known}}}"#);
        StepCall::sign_out(&json(&leave), &minted)
    };
    let overtaken = [r#""first session""#, "null"].map(|known| {
        let leave = leave(known);
        asked(&mut host, &leave)
    });
    let unchanged = host.store().bodies() == before;
    let left = asked(&mut host, &leave(r#""next session""#));
    let gone = [r#""first session""#, r#""next session""#].map(|known| {
        let leave = leave(known);
        host.request(&leave).map(|answer| answer.into_string())
    });

    assert_eq!(overtaken, [r#"{"complete":false}"#; 2]);
    assert!(unchanged);
    assert_eq!(
        left,
        r#"{"complete":true,"counted":["g1/0"],"ready":1,"sent":0,"unsent":1}"#
    );
    assert_eq!(
        gone,
        [
            Ok(r#"{"complete":false}"#.into()),
            Err(HostError::Refused(Refusal::SignedOut)),
        ]
    );
    assert_eq!(
        device_record(&host),
        r#"{"keyForm":2,"keyedFor":6,"session":{"account":"John Doe","id":"next session","pushedReplica":null,"state":"owed"}}"#
    );
}
