use std::collections::BTreeSet;
use std::fs;

use sync_conformance::errors::HostError;
use sync_conformance::probe::{PROBE_REGISTRY, load_probe_registry};
use sync_conformance::replica::client_steps::{StepCall, StepHost, starting_actor};
use sync_conformance::replica::door_host::{DoorCall, DoorHost};
use sync_conformance::replica::memory_host::MemoryHost;
use sync_core::id::GestureId;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_replica::clock::ClockReading;
use sync_replica::door::Door;
use sync_replica::errors::{FrameFault, Malformed, MalformedReason, Refusal};
use sync_replica::replica::Replica;

use crate::corpus_devices::CorpusDevices;

// What the corpus pins of a commit no test here repeats. These hold what no claimed vector reaches: the id a host mints, a hold under a clock the server corrected, the bound of what a store holds, a tree whose board is deleted, the five holders of a gesture id, and the gate.

// John Doe's replica of the probe, whose clock knows the server's 100 ahead. One card is confirmed, the corpus's own row with the digest that sums it. The entry that renamed it is sent, third in the replica's order, and behind it a board is made and deleted again, both ready. It holds its product's own scope as known gone, which only a tree or an overlay is refused by.
fn device() -> Json {
    let device = br#"{"active":"rp_00000000000000000000000000000001","replicas":[{
        "meta":{"replica":"rp_00000000000000000000000000000001","state":"bound","account":"John Doe","nextN":2,
                "hlc":{"ms":2500,"counter":0},"hlcHigh":"2500:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:",
                "serverOffsetMs":100,"offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false},
        "confirmed":{"self/probe":[{"t":"card","id":"card0001","life":["alive","1000:0:r_aaaaaaaaaaaa"],
                                    "born":"1000:0:r_aaaaaaaaaaaa","f":{"title":["Plan","1000:0:r_aaaaaaaaaaaa"]},
                                    "seq":1,"rc":1000,"ru":1000}]},
        "cursors":{"self/probe":{"cursor":"eyJlIjoiZXAtMSIsIm0iOiJsaXZlIiwicyI6MX0","booted":true,
                                 "digest":"2dfcefc26756aea94dccb354cbe7b83167fa945cd2b4e73fe94d053dfb8db4b2"}},
        "known":{"self/probe":"gone"},
        "outbox":[{"localId":"g_sent/0","gestureId":"g_sent","lineage":"John Doe","scope":"self/probe","state":"sent",
                   "commitOrder":3,"releaseAt":0,"stamp":"2000:0:r_aaaaaaaaaaaa","n":1,
                   "digest":"f78f862c5df6ec76e9328e10234217637fb76293a1ad610b85bbbc69e30bdddf",
                   "intent":{"scope":"self/probe","gestureId":"g_sent","n":1,
                             "d":[{"t":"card","id":"card0001","born":"1000:0:r_aaaaaaaaaaaa",
                                   "f":{"title":["Big task","2000:0:r_aaaaaaaaaaaa"]}}]}},
                  {"localId":"g_board/0","gestureId":"g_board","lineage":"John Doe","scope":"self/probe","state":"ready",
                   "commitOrder":4,"releaseAt":0,"stamp":"2400:0:r_aaaaaaaaaaaa",
                   "intent":{"scope":"self/probe","gestureId":"g_board",
                             "d":[{"t":"board","id":"b_00000001","born":"2400:0:r_aaaaaaaaaaaa",
                                   "life":["alive","2400:0:r_aaaaaaaaaaaa"]}]}},
                  {"localId":"g_closed/0","gestureId":"g_closed","lineage":"John Doe","scope":"self/probe","state":"ready",
                   "commitOrder":5,"releaseAt":0,"stamp":"2500:0:r_aaaaaaaaaaaa",
                   "intent":{"scope":"self/probe","gestureId":"g_closed",
                             "d":[{"t":"board","id":"b_00000001","born":"2400:0:r_aaaaaaaaaaaa",
                                   "life":["dead","2500:0:r_aaaaaaaaaaaa"]}]}}]}]}"#;
    Json::parse(device).unwrap()
}

// A commit of the corpus's step, asked by the host's first tab at 5000 on the device's clock, with the gesture ids minted for it.
fn asked(host: &dyn StepHost, step: &str, minted: &[&str]) -> StepCall {
    let binding = host.query(&StepCall::binding()).unwrap();
    let binding = Json::parse(binding.as_str().as_bytes()).unwrap();
    let step = Json::parse(step.as_bytes()).unwrap();
    let minted: Vec<GestureId> = minted.iter().map(|id| GestureId::new(id)).collect();

    let moment = ClockReading::new(5000, 1000, "first boot");
    StepCall::commit(&step, &binding, starting_actor(), moment, &minted)
}

// A commit that gives the card a title, under its opts.
fn retitled(host: &dyn StepHost, title: &Json, opts: &str, minted: &[&str]) -> StepCall {
    let step = format!(
        r#"{{"op":"commit","scope":"self/probe","opts":{opts},
            "changes":[{{"op":"update","t":"card","id":"card0001","f":{{"title":{}}}}}]}}"#,
        Canonical::new(title).as_str()
    );
    asked(host, &step, minted)
}

// The newest entry of the queue a host's store holds, in the corpus's form.
fn last_entry(host: &dyn StepHost) -> String {
    let device = host.query(&StepCall::device()).unwrap();
    let device = Json::parse(device.as_str().as_bytes()).unwrap();
    let replicas = device.get("replicas").and_then(Json::as_array).unwrap();

    let outbox = replicas[0].get("outbox").and_then(Json::as_array).unwrap();
    Canonical::new(outbox.last().unwrap()).into_string()
}

#[test]
fn a_commit_asks_for_its_gesture_id_once_every_row_is_in_and_takes_the_one_its_host_mints() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();
    let mut by_calls = MemoryHost::new(&replica);
    let mut through_the_door = DoorHost::new(&door);
    let hosts: [&mut dyn StepHost; 2] = [&mut by_calls, &mut through_the_door];
    let small = Json::String("Small task".into());
    let late = Json::String("Late task".into());

    let mut handed_two = Vec::new();
    for host in hosts {
        host.request(&StepCall::seed_device(&device())).unwrap();

        // A host that minted none is asked for one, and for nothing else: the rows are in by then.
        let lacked = host.request(&retitled(host, &small, "{}", &[])).unwrap_err();
        assert_eq!(
            lacked,
            HostError::LacksIds {
                call: "commit",
                kinds: vec!["gesture".into()],
            }
        );
        let two = retitled(host, &small, "{}", &["g_first", "g_second"]);
        handed_two.push(host.request(&two).unwrap_err());

        // The entry follows the last the replica committed, in whatever state that one is, and is stamped at the server's present as the replica knows it.
        let committed = host.request(&retitled(host, &small, "{}", &["g_first"])).unwrap();
        assert_eq!(
            committed.as_str(),
            r#"{"localIds":["g_first/0"],"retired":[],"stamp":"5100:0:r_aaaaaaaaaaaa"}"#
        );
        assert_eq!(
            last_entry(host),
            concat!(
                r#"{"commitOrder":6,"gestureId":"g_first","intent":{"d":[{"born":"1000:0:r_aaaaaaaaaaaa","#,
                r#""f":{"title":["Small task","5100:0:r_aaaaaaaaaaaa"]},"id":"card0001","t":"card"}],"gestureId":"g_first","#,
                r#""scope":"self/probe"},"lineage":"John Doe","localId":"g_first/0","releaseAt":0,"scope":"self/probe","#,
                r#""stamp":"5100:0:r_aaaaaaaaaaaa","state":"ready"}"#
            )
        );

        // The id its product gave names the gesture, and the one its host minted beside it is spent.
        let given = retitled(host, &late, r#"{"gestureId":"g_given"}"#, &["g_second"]);
        assert_eq!(
            host.request(&given).unwrap().as_str(),
            r#"{"localIds":["g_given/0"],"retired":[],"stamp":"5100:1:r_aaaaaaaaaaaa"}"#
        );
    }

    // A commit names one gesture, so two ids are one too many, at their own place.
    let one_at_most = "one gesture id at most: a commit names one gesture";
    assert_eq!(
        handed_two,
        [
            HostError::Arguments(FrameFault::shape("args.gestureIds", one_at_most)),
            HostError::DoorUnreadable {
                frame: 0,
                fault: "shape".into(),
                place: Some("args.gestureIds".into()),
            },
        ]
    );
    // Two loads: what the gesture names, then the rows and the other halves those named. The decision is the third evaluation.
    assert_eq!(by_calls.most_rounds().get("commit"), Some(&2));
    assert_eq!(through_the_door.most_rounds().get("commit"), Some(&2));
}

#[test]
fn a_held_gesture_is_stamped_at_the_servers_present_and_released_by_the_devices_clock() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device())).unwrap();
    let late = Json::String("Late task".into());

    let held = host.request(&retitled(&host, &late, r#"{"hold":true}"#, &["g_first"])).unwrap();

    // The replica knows the server's clock 100 ahead of the device's 5000. The stamp bears it. The deadline does not: it is nine seconds on by the clock the device's timer reads.
    assert_eq!(
        held.as_str(),
        r#"{"localIds":["g_first/0"],"retired":[],"stamp":"5100:0:r_aaaaaaaaaaaa"}"#
    );
    assert_eq!(
        last_entry(&host),
        concat!(
            r#"{"commitOrder":6,"gestureId":"g_first","intent":{"d":[{"born":"1000:0:r_aaaaaaaaaaaa","#,
            r#""f":{"title":["Late task","5100:0:r_aaaaaaaaaaaa"]},"id":"card0001","t":"card"}],"gestureId":"g_first","#,
            r#""scope":"self/probe"},"lineage":"John Doe","localId":"g_first/0","releaseAt":14000,"scope":"self/probe","#,
            r#""stamp":"5100:0:r_aaaaaaaaaaaa","state":"held"}"#
        )
    );
}

#[test]
fn a_gesture_no_store_takes_is_malformed_and_one_at_the_bound_of_depth_is_written() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device())).unwrap();
    let nested = |levels: usize| {
        let innermost = Json::String("Deep task".into());
        (0..levels).fold(innermost, |inner, _| Json::Array(Box::new([inner])))
    };
    let small = Json::String("Small task".into());

    // A value lies six containers down in the entry that writes it: the writing, its intent, the deltas, the delta, its registers and the register.
    let too_deep = host.request(&retitled(&host, &nested(123), "{}", &["g_first"])).unwrap_err();
    // U+0000 in the id of a record the gesture only guards is in the entry all the same.
    let guard = r#"{"guard":[{"t":"card","id":"card\u0000001","field":"title"}]}"#;
    let nul = host.request(&retitled(&host, &small, guard, &["g_first"])).unwrap_err();
    let at_the_bound = host.request(&retitled(&host, &nested(122), "{}", &["g_first"])).unwrap();

    assert_eq!(
        [too_deep, nul],
        [
            HostError::Refused(Refusal::Malformed(Malformed::new(MalformedReason::TooDeep))),
            HostError::Refused(Refusal::Malformed(Malformed::new(MalformedReason::Nul))),
        ]
    );
    assert_eq!(
        at_the_bound.as_str(),
        r#"{"localIds":["g_first/0"],"retired":[],"stamp":"5100:0:r_aaaaaaaaaaaa"}"#
    );
}

#[test]
fn a_tree_whose_board_is_deleted_in_what_is_stored_refuses_a_commit_and_nothing_is_written() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device())).unwrap();
    let before = host.query(&StepCall::device()).unwrap();

    // The board's delete is ready, so what is stored holds the board dead, and its tree with it. The refusal is the commit's answer, and takes no gesture id.
    let tagged = r#"{"op":"commit","scope":"tree/b_00000001",
                     "changes":[{"op":"create","t":"tag","id":"urgent","f":{"label":"Urgent"}}]}"#;
    let refused = host.request(&asked(&host, tagged, &[])).unwrap();

    assert_eq!(refused.as_str(), r#"{"refused":"scope-dead"}"#);
    assert_eq!(host.query(&StepCall::device()).unwrap(), before);
}

// The corpus holds a commit under an id an entry of its own replica carries. The law's rule is wider: an id names one gesture on the device, in whichever of five tables it is carried and in whichever replica.
#[test]
fn over_every_corpus_device_a_commit_under_an_id_the_device_carries_is_refused_as_taken() {
    let taken = HostError::Refused(Refusal::Malformed(Malformed::new(
        MalformedReason::GestureTaken,
    )));
    let moment = ClockReading::new(5000, 1000, "first boot");
    let mut holders = BTreeSet::new();

    let corpora = CorpusDevices::all();
    for corpus in &corpora {
        let product = corpus.registry().products()[0].name().as_str();

        for device in corpus.devices() {
            // A store with no replica that writes, or whose replicas do not decode, takes no commit at all.
            let mut host = device.seeded(corpus.replica());
            let Ok(binding) = host.query(&StepCall::binding()) else {
                continue;
            };
            let binding = Json::parse(binding.as_str().as_bytes()).unwrap();
            if binding == Json::Null {
                continue;
            }

            let mut carried = Vec::new();
            for (_, replica) in device.replicas() {
                let records =
                    |part: &str| replica.get(part).and_then(Json::as_array).unwrap_or_default();
                let said = |record: &Json, member: &str| {
                    record.get(member).and_then(Json::as_str).map(String::from)
                };

                carried.extend(
                    records("outbox")
                        .iter()
                        .filter_map(|entry| Some(("an entry", said(entry, "gestureId")?))),
                );
                carried.extend(records("notices").iter().filter_map(|notice| {
                    let local_id = said(notice, "id")?.strip_prefix("notice:")?.to_string();
                    Some(("a notice", local_id.rsplit_once('/')?.0.to_string()))
                }));
                carried.extend(
                    records("journal")
                        .iter()
                        .filter_map(|act| Some(("an act", said(act, "actId")?))),
                );
                for request in records("inverses") {
                    carried.extend(said(request, "requestId").map(|id| ("a request", id)));
                    carried.extend(said(request, "inverseActId").map(|id| ("a request", id)));
                }
                carried.extend(records("cancellations").iter().filter_map(|cancellation| {
                    Some(("a cancellation", said(cancellation, "inverseActId")?))
                }));
            }

            // A gesture that changes nothing is still a gesture under its id.
            for (holder, id) in carried {
                let step = format!(
                    r#"{{"op":"commit","scope":"self/{product}","changes":[],"opts":{{"gestureId":{}}}}}"#,
                    Canonical::new(&Json::String(id.into())).as_str()
                );
                let step = Json::parse(step.as_bytes()).unwrap();
                let call = StepCall::commit(&step, &binding, starting_actor(), moment.clone(), &[]);

                assert_eq!(
                    host.request(&call).unwrap_err(),
                    taken,
                    "{}",
                    device.place()
                );
                holders.insert(holder);
            }
        }
    }

    assert_eq!(
        holders.into_iter().collect::<Vec<&str>>(),
        [
            "a cancellation",
            "a notice",
            "a request",
            "an act",
            "an entry"
        ]
    );
}

#[test]
fn a_commit_passes_the_gate_of_the_binding_it_was_planned_under_and_says_what_its_host_left_out() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();
    let mut by_calls = MemoryHost::new(&replica);
    by_calls.request(&StepCall::seed_device(&device())).unwrap();
    let mut through_the_door = DoorHost::new(&door);
    through_the_door.request(&StepCall::seed_device(&device())).unwrap();

    // Planned while the replica was nobody's, and under no binding at all: John Doe signed in since.
    let crossing = |binding: &str, given: &str| {
        let args = format!(
            r#"{{"binding":{binding},"scope":"self/probe","changes":[{{"op":"delete","t":"card","id":"card0001"}}]{given}}}"#
        );
        DoorCall::request("commit", Json::parse(args.as_bytes()).unwrap())
    };
    let given =
        r#","moment":{"boot":"first boot","mono":1000,"wall":5000},"gestureIds":["g_first"]"#;
    let started = br#"{"actor":"r_aaaaaaaaaaaa","open":{"held":[],"peers":[]}}"#;
    let mut refused = Vec::new();
    for planned in [
        r#"{"handle":"rp_00000000000000000000000000000001"}"#,
        "null",
    ] {
        let call = crossing(planned, given).with_instance(starting_actor(), started);
        refused.push(through_the_door.decide(call).err());
    }
    let replica_changed = HostError::DoorRefused {
        code: "replica-changed".into(),
        reason: None,
        change: None,
    };
    assert_eq!(
        refused,
        [Some(replica_changed.clone()), Some(replica_changed)]
    );

    // What a commit reads of its host is each said: the instance, the clocks and the ids, which may be none but not left out.
    let own = r#"{"account":"John Doe","handle":"rp_00000000000000000000000000000001"}"#;
    let unreadable = |call: DoorCall| {
        let outcome = door.decide(&call.frames());
        String::from_utf8(outcome.frames().unwrap()[0].to_vec()).unwrap()
    };
    let faulted = |place: &str| {
        format!(r#"{{"fault":"shape","frame":0,"outcome":"unreadable","place":"{place}"}}"#)
    };
    let clocks = r#","moment":{"boot":"first boot","mono":1000,"wall":5000}"#;
    assert_eq!(unreadable(crossing(own, given)), faulted("args.instance"));
    assert_eq!(
        unreadable(crossing(own, r#","gestureIds":[]"#).with_instance(starting_actor(), started)),
        faulted("args.moment")
    );
    assert_eq!(
        unreadable(crossing(own, clocks).with_instance(starting_actor(), started)),
        faulted("args.gestureIds")
    );
    let no_list = format!(r#"{clocks},"gestureIds":"g_first""#);
    assert_eq!(
        unreadable(crossing(own, &no_list).with_instance(starting_actor(), started)),
        faulted("args.gestureIds")
    );

    // Nothing was written by any of them.
    let before = Canonical::new(&device());
    assert_eq!(by_calls.query(&StepCall::device()).unwrap(), before);
    assert_eq!(through_the_door.query(&StepCall::device()).unwrap(), before);
}
