use std::net::Ipv4Addr;
use std::sync::Arc;

use sync_core::clock::EpochMs;
use sync_core::id::{AccountId, ScopeKey, TreeId};
use sync_core::json::Json;
use sync_core::limits::ByteCount;
use sync_core::seq::Seq;
use sync_memory::clock::MemoryClock;
use sync_probe::binding::ProbeBinding;
use sync_server::actions::open_live::{OpenLive, Upgrade};
use sync_server::client::ClientAddress;
use sync_server::envelope::Received;
use sync_server::live::hub::{LiveHub, LiveLimits};
use sync_server::live::outbox::{CloseReason, Outbox};
use sync_server::ports::product::NothingElsewhere;
use sync_server::ports::publisher::{Frame, Publisher};
use sync_server::ports::store::{Batch, Epoch, ScopeHead, Store, WriteTransaction};

use crate::recorded::{HidingOne, Log};
use crate::{body, johns_phone, recorded_store};

fn sent(outbox: &mut Outbox) -> Vec<String> {
    let mut frames = Vec::new();
    while let Ok(Some(frame)) = outbox.take() {
        frames.push(frame.as_str().to_string());
    }
    frames
}

#[test]
fn a_live_socket_answers_what_a_pull_would_refuse_from_one_snapshot_and_ignores_what_is_no_frame() {
    let registry = Arc::clone(ProbeBinding::new().unwrap().registry());
    let log = Arc::new(Log::default());
    let state = r#"{"epoch": "Epoch one", "clock": {"ms": 0, "counter": 0},
        "accounts": {"Jane Doe": {"name": "Jane Doe"}, "John Doe": {"name": "John Doe"}},
        "scopes": {
          "tree:b_00000001": {"kind": "tree", "owner": "Jane Doe", "state": "alive", "seq": 1, "counters": {},
            "digest": "00000000000000000000000000000000000000000000000000000000000000aa",
            "governedBy": "acct:Jane Doe/probe#board#b_00000001"},
          "tree:b_00000002": {"kind": "tree", "owner": "Jane Doe", "state": "alive", "seq": 1, "counters": {},
            "digest": "00000000000000000000000000000000000000000000000000000000000000bb",
            "governedBy": "acct:Jane Doe/probe#board#b_00000002"},
          "tree:b_00000003": {"kind": "tree", "owner": "John Doe", "state": "dead", "deadAt": 5000, "seq": 1, "counters": {},
            "digest": "00000000000000000000000000000000000000000000000000000000000000cc",
            "governedBy": "acct:John Doe/probe#board#b_00000003"}},
        "rows": {"tree:b_00000001": [{"t": "meta", "id": "meta", "f": {"visibility": ["public", "1000:0:srv"]},
            "seq": 1, "rc": 1000, "ru": 1000}]}}"#;
    let store = recorded_store(state, &registry, &log).unwrap();
    let credentials = johns_phone().unwrap();
    let now = EpochMs::new(1_000_000).unwrap();
    let hub = Arc::new(LiveHub::new(Arc::new(MemoryClock::new(now))));

    let headers = [("Authorization", b"Bearer john-phone".as_slice())];
    let received = Received::new(Some("6"), &headers, &[]);
    let nearby = ClientAddress::new(Ipv4Addr::new(192, 0, 2, 10).into());
    let open_live = OpenLive::new(&store, &credentials, &hub);
    let opened = log.record_run(open_live.run(&received, nearby, now));
    let Ok(Upgrade::Open(mut inbox, subscriber, mut outbox)) = opened else {
        panic!("John's phone is signed in");
    };

    let texts = [
        r#"{"op":"sub","scopes":["self/probe"]}"#,
        r#"{"op":"sub","scopes":["self/overlay/b_00000001","tree/b_00000001","tree/b_00000002","tree/b_00000003","tree/b_00000004","self/absent"]}"#,
        r#"{"op":"sub","scopes":["tree/b_00000001"]}"#,
        r#"{"op":"unsub","scopes":["tree/b_00000001","self/absent"]}"#,
        r#"{"op":"later"}"#,
        r#"{"op":"ping"}"#,
        "John Doe's note",
    ];
    let (frames, follows) = log.record_run(async {
        for text in texts {
            inbox.receive(text.as_bytes());
        }

        inbox.receive_binary();

        let reads = async { (sent(&mut outbox), hub.metrics().subscriptions()) };
        tokio::select! {
            biased;
            () = subscriber.run(&store, &NothingElsewhere) => panic!("the socket is open"),
            read = reads => read,
        }
    });

    assert_eq!(
        frames,
        [
            r#"{"op":"pong"}"#,
            r#"{"as":"John Doe","op":"not-found","scope":"tree/b_00000002"}"#,
            r#"{"as":"John Doe","op":"gone","scope":"tree/b_00000003"}"#,
            r#"{"as":"John Doe","op":"not-found","scope":"tree/b_00000004"}"#,
            r#"{"as":"John Doe","op":"not-found","scope":"self/absent"}"#,
        ]
    );
    assert_eq!(follows, 2);
    assert_eq!((inbox.received(), inbox.ignored()), (8, 3));
    assert_eq!(
        log.events(),
        [
            "open",
            "find_account_state",
            "close",
            "INFO a live socket's first message that is no frame is ignored error=the frame's op is none of sub, unsub and ping",
            "open",
            "find_scopes",
            "close",
        ]
    );
}

#[test]
fn a_socket_ends_once_its_accounts_access_changes_and_the_next_one_hears_nothing_of_a_hidden_owners_tree()
 {
    let registry = Arc::clone(ProbeBinding::new().unwrap().registry());
    let log = Arc::new(Log::default());
    let state = r#"{"epoch": "Epoch one", "clock": {"ms": 0, "counter": 0},
        "accounts": {"Jane Doe": {"name": "Jane Doe"}, "John Doe": {"name": "John Doe"}},
        "scopes": {"tree:b_00000001": {"kind": "tree", "owner": "Jane Doe", "state": "alive", "seq": 1, "counters": {},
            "digest": "00000000000000000000000000000000000000000000000000000000000000aa",
            "governedBy": "acct:Jane Doe/probe#board#b_00000001"}},
        "rows": {"tree:b_00000001": [{"t": "meta", "id": "meta", "f": {"visibility": ["public", "1000:0:srv"]},
            "seq": 1, "rc": 1000, "ru": 1000}]}}"#;
    let store = recorded_store(state, &registry, &log).unwrap();
    let credentials = johns_phone().unwrap();
    let now = EpochMs::new(1_000_000).unwrap();
    let hub = Arc::new(LiveHub::new(Arc::new(MemoryClock::new(now))));

    let john = AccountId::new("John Doe").unwrap();
    let jane = AccountId::new("Jane Doe").unwrap();
    let janes = ScopeKey::parse("acct:Jane Doe/probe").unwrap();
    let tree = TreeId::new("b_00000001").unwrap();
    let tree = ScopeHead::tree(tree, jane.clone(), janes, registry.governor().unwrap());
    let tree = tree.unwrap().with_open(true);
    let change = |seq: u64| Frame::Change {
        head: tree.clone().with_seq(Seq::new(seq).unwrap()),
        epoch: Epoch::new("Epoch one").unwrap(),
        rows: None,
    };

    let nobody = AccountId::new("Jim Doe").unwrap();
    let mut heard = Vec::new();
    for (seq, hidden) in [(2, nobody), (3, jane)] {
        let headers = [("Authorization", b"Bearer john-phone".as_slice())];
        let received = Received::new(Some("6"), &headers, &[]);
        let nearby = ClientAddress::new(Ipv4Addr::new(192, 0, 2, 10).into());
        let open_live = OpenLive::new(&store, &credentials, &hub);
        let opened = log.record_run(open_live.run(&received, nearby, now));
        let Ok(Upgrade::Open(mut inbox, subscriber, mut outbox)) = opened else {
            panic!("John's phone is signed in");
        };

        let hiding = HidingOne::new(john.clone(), hidden, Arc::clone(&log));
        inbox.receive(br#"{"op":"sub","scopes":["tree/b_00000001","self/overlay/b_00000001"]}"#);
        let subscriber = log.record_run(subscriber.carry_out_next(&store, &hiding));
        hub.publish(&[change(seq)]);
        heard.push((sent(&mut outbox), hub.metrics().subscriptions()));

        hub.change_access(&john);
        assert_eq!(outbox.take(), Err(CloseReason::AccessChanged));
        drop(subscriber);
    }

    let digest = "0".repeat(64);
    let not_found =
        |scope: &str| format!(r#"{{"as":"John Doe","op":"not-found","scope":"{scope}"}}"#);
    assert_eq!(
        heard,
        [
            (
                vec![format!(
                    r#"{{"as":"John Doe","digest":"{digest}","epoch":"Epoch one","op":"change","scope":"tree/b_00000001","seq":2}}"#
                )],
                2
            ),
            (
                vec![
                    not_found("tree/b_00000001"),
                    not_found("self/overlay/b_00000001")
                ],
                0
            ),
        ]
    );
}

#[test]
fn an_upgrade_is_refused_to_an_ended_session_and_past_the_sockets_its_client_or_the_process_holds()
{
    let registry = Arc::clone(ProbeBinding::new().unwrap().registry());
    let log = Arc::new(Log::default());
    let state = r#"{"epoch": "Epoch one", "clock": {"ms": 0, "counter": 0}, "accounts": {}}"#;
    let store = recorded_store(state, &registry, &log).unwrap();
    let credentials = johns_phone().unwrap();
    let now = EpochMs::new(1_000_000).unwrap();
    let hub = LiveHub::new(Arc::new(MemoryClock::new(now)));
    let limits = LiveLimits::new().with_sockets(2).with_client_sockets(1, 2);
    let hub = Arc::new(hub.with_limits(limits));

    let mut open = Vec::new();
    let mut refused = Vec::new();
    for (bearer, address) in [
        ("Bearer an-ended-one", [192, 0, 2, 10]),
        ("Bearer john-phone", [192, 0, 2, 10]),
        ("Bearer john-phone", [192, 0, 2, 20]),
        ("", [192, 0, 2, 10]),
        ("", [192, 0, 2, 20]),
    ] {
        let headers = [("Authorization", bearer.as_bytes())];
        let sent = if bearer.is_empty() {
            &[][..]
        } else {
            &headers[..]
        };
        let received = Received::new(Some("6"), sent, &[]);
        let address = ClientAddress::new(Ipv4Addr::from(address).into());
        let open_live = OpenLive::new(&store, &credentials, &hub);
        match log.record_run(open_live.run(&received, address, now)).unwrap() {
            Upgrade::Open(inbox, subscriber, outbox) => open.push((inbox, subscriber, outbox)),
            Upgrade::Refused(answer) => {
                refused.push((answer.status().get(), body(&answer).unwrap()));
            }
        }
    }

    assert_eq!(open.len(), 2);
    let ended =
        br#"{"as": null, "epoch": "Epoch one", "error": "unauthenticated", "serverTime": 1000000}"#;
    let johns =
        br#"{"as": "John Doe", "epoch": "Epoch one", "error": "unavailable", "retryAfterMs": 1000,
        "serverTime": 1000000}"#;
    let anonymous =
        br#"{"as": null, "epoch": "Epoch one", "error": "unavailable", "retryAfterMs": 1000,
        "serverTime": 1000000}"#;
    assert_eq!(
        refused,
        [
            (401, Json::parse(ended).unwrap()),
            (503, Json::parse(johns).unwrap()),
            (503, Json::parse(anonymous).unwrap())
        ]
    );
    assert_eq!(
        log.events(),
        [
            "open",
            "find_epoch",
            "close",
            "open",
            "find_account_state",
            "close",
            "WARN a client has no place for one more live socket refusal=its client holds 1 live sockets, as many as one may sockets=1",
            "open",
            "find_epoch",
            "close",
            "ERROR live sockets have no place for one more refusal=the process holds 2 live sockets, as many as it may sockets=2",
            "open",
            "find_epoch",
            "close",
        ]
    );
}

// John follows three scopes, and a stranger one more than there is room for: John loses his socket, not the stranger his.
#[test]
fn past_what_all_sockets_may_follow_the_client_that_follows_the_most_loses_its_socket() {
    let registry = Arc::clone(ProbeBinding::new().unwrap().registry());
    let log = Arc::new(Log::default());
    let state = r#"{"epoch": "Epoch one", "clock": {"ms": 0, "counter": 0},
        "accounts": {"John Doe": {"name": "John Doe"}},
        "scopes": {
          "tree:b_00000001": {"kind": "tree", "owner": "John Doe", "state": "alive", "seq": 1, "counters": {},
            "digest": "00000000000000000000000000000000000000000000000000000000000000aa",
            "governedBy": "acct:John Doe/probe#board#b_00000001"}},
        "rows": {"tree:b_00000001": [{"t": "meta", "id": "meta", "f": {"visibility": ["public", "1000:0:srv"]},
            "seq": 1, "rc": 1000, "ru": 1000}]}}"#;
    let store = recorded_store(state, &registry, &log).unwrap();
    let credentials = johns_phone().unwrap();
    let now = EpochMs::new(1_000_000).unwrap();
    let hub = LiveHub::new(Arc::new(MemoryClock::new(now)));
    let hub =
        Arc::new(hub.with_limits(LiveLimits::new().with_followed_bytes(ByteCount::new(1_500))));

    let phone = [("Authorization", b"Bearer john-phone".as_slice())];
    let johns = ["self/probe", "tree/b_00000001", "self/overlay/b_00000001"];
    let mut ends = Vec::new();
    let mut open = Vec::new();
    for (headers, scopes) in [
        (&phone[..], &johns[..]),
        (&[][..], &["tree/b_00000001"][..]),
    ] {
        let received = Received::new(Some("6"), headers, &[]);
        let nearby = ClientAddress::new(Ipv4Addr::new(192, 0, 2, 10).into());
        let open_live = OpenLive::new(&store, &credentials, &hub);
        let opened = log.record_run(open_live.run(&received, nearby, now));
        let Ok(Upgrade::Open(mut inbox, subscriber, outbox)) = opened else {
            panic!("John is signed in, and anyone is served anonymous");
        };

        inbox.receive(format!(r#"{{"op":"sub","scopes":{scopes:?}}}"#).as_bytes());
        let subscriber = log.record_run(subscriber.carry_out_next(&store, &NothingElsewhere));
        ends.push(hub.metrics().subscriptions());
        open.push((inbox, subscriber, outbox));
    }

    let closed: Vec<Option<CloseReason>> =
        open.iter_mut().map(|(_, _, outbox)| outbox.take().err()).collect();
    let too_much = CloseReason::TooMuchFollowed {
        held: 1_890,
        max: 1_500,
    };
    assert_eq!(ends, [3, 1]);
    assert_eq!(closed, [Some(too_much), None]);
    assert_eq!(
        log.events(),
        [
            "open",
            "find_account_state",
            "close",
            "open",
            "find_scopes",
            "close",
            "ERROR live sockets hold more than they may together reason=what all sockets follow took 1890 bytes, more than 1500, and its client's the most sockets=2",
            "open",
            "find_scopes",
            "close",
        ]
    );
}

#[test]
fn a_socket_whose_sub_the_store_does_not_answer_closes_for_its_client_to_ask_again() {
    let registry = Arc::clone(ProbeBinding::new().unwrap().registry());
    let log = Arc::new(Log::default());
    let state = r#"{"epoch": "Epoch one", "clock": {"ms": 0, "counter": 0}, "accounts": {}}"#;
    let store = recorded_store(state, &registry, &log).unwrap().with_lost_read(1);
    let credentials = johns_phone().unwrap();
    let now = EpochMs::new(1_000_000).unwrap();
    let hub = Arc::new(LiveHub::new(Arc::new(MemoryClock::new(now))));

    let received = Received::new(Some("6"), &[], &[]);
    let nearby = ClientAddress::new(Ipv4Addr::new(192, 0, 2, 10).into());
    let open_live = OpenLive::new(&store, &credentials, &hub);
    let opened = log.record_run(open_live.run(&received, nearby, now));
    let Ok(Upgrade::Open(mut inbox, subscriber, mut outbox)) = opened else {
        panic!("anyone is served anonymous");
    };
    inbox.receive(br#"{"op":"sub","scopes":["self/probe","tree/b_00000001"]}"#);
    log.record_run(subscriber.run(&store, &NothingElsewhere));

    assert_eq!(outbox.take(), Err(CloseReason::Unavailable));
    assert_eq!(
        log.events(),
        [
            "open",
            "WARN a live socket closes: the trees its sub names were not read fault=transient connection failure (recorded: the connection is gone)",
        ]
    );
}

// The erasure reached the store before the upgrade read it, so it is refused as sessionless and its socket let go.
#[test]
fn an_upgrade_of_an_erased_account_is_refused_and_keeps_no_socket() {
    let registry = Arc::clone(ProbeBinding::new().unwrap().registry());
    let log = Arc::new(Log::default());
    let state = r#"{"epoch": "Epoch one", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#;
    let store = recorded_store(state, &registry, &log).unwrap();
    let credentials = johns_phone().unwrap();
    let now = EpochMs::new(1_000_000).unwrap();
    let hub = Arc::new(LiveHub::new(Arc::new(MemoryClock::new(now))));

    let mut erasure = Batch::new();
    erasure.erase_account(AccountId::new("John Doe").unwrap());
    log.record_run(async { store.maintain().await?.commit(erasure).await }).unwrap();

    let headers = [("Authorization", b"Bearer john-phone".as_slice())];
    let received = Received::new(Some("6"), &headers, &[]);
    let nearby = ClientAddress::new(Ipv4Addr::new(192, 0, 2, 10).into());
    let open_live = OpenLive::new(&store, &credentials, &hub);
    let upgraded = log.record_run(open_live.run(&received, nearby, now));
    let Ok(Upgrade::Refused(answer)) = upgraded else {
        panic!("John is erased");
    };

    let refused =
        br#"{"as": null, "epoch": "Epoch one", "error": "unauthenticated", "serverTime": 1000000}"#;
    assert_eq!(
        (answer.status().get(), body(&answer).unwrap()),
        (401, Json::parse(refused).unwrap())
    );
    assert_eq!(hub.metrics().sockets(), 0);
    assert_eq!(
        log.events(),
        [
            "write",
            "open",
            "find_account_state",
            "close",
            "INFO an upgrade is refused: its account is erased",
            "open",
            "find_epoch",
            "close"
        ]
    );
}
