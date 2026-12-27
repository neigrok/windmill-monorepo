use std::fs;

use sync_conformance::errors::HostError;
use sync_conformance::probe::{PROBE_REGISTRY, load_probe_registry};
use sync_conformance::replica::byte_store::ByteRecord;
use sync_conformance::replica::client_steps::{StepCall, StepHost, starting_actor};
use sync_conformance::replica::door_host::DoorHost;
use sync_conformance::replica::memory_host::MemoryHost;
use sync_core::declarations::registry::Registry;
use sync_core::id::{GestureId, ReplicaId, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::limits::ByteCount;
use sync_replica::clock::ClockReading;
use sync_replica::decisions::commit::CommitLimits;
use sync_replica::door::Door;
use sync_replica::errors::{Malformed, MalformedReason, Refusal};
use sync_replica::model::confirmed_row::ConfirmedRow;
use sync_replica::model::cursor_rec::Tally;
use sync_replica::model::notice::Notice;
use sync_replica::replica::Replica;
use sync_replica::store::key::{Handle, Range, RowSet, SearchKey, Table};

// What the corpus pins of the texts, the device rows and the size of a gesture no test here repeats. These hold what no claimed vector reaches: a text through each op that edits one, the place a notice takes among its replica's, where the bound of size meets the bound of depth, what a gesture too large leaves unwritten and reads, the device rows of a gesture in a tree, and the bound of depth on a device row.

// A commit of the corpus's step, asked by the host's first tab at 5000 on the device's clock, with the gesture ids minted for it.
fn asked(host: &dyn StepHost, step: &str, minted: &[&str]) -> StepCall {
    let binding = host.query(&StepCall::binding()).unwrap();
    let binding = Json::parse(binding.as_str().as_bytes()).unwrap();
    let step = Json::parse(step.as_bytes()).unwrap();
    let minted: Vec<GestureId> = minted.iter().map(|id| GestureId::new(id)).collect();

    let moment = ClockReading::new(5000, 1000, "first boot");
    StepCall::commit(&step, &binding, starting_actor(), moment, &minted, &[])
}

// John Doe's replica of the probe, whose clock is the server's, with the parts of a replica a test gives it.
fn device(parts: &str) -> Json {
    let device = format!(
        r#"{{"active":"rp_00000000000000000000000000000001","replicas":[{{
            "meta":{{"replica":"rp_00000000000000000000000000000001","state":"bound","account":"John Doe","nextN":1,
                    "hlc":{{"ms":0,"counter":0}},"hlcHigh":"0:0:","admittedHigh":"0:0:","serverOffsetMs":0,
                    "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false}}{parts}}}]}}"#
    );
    Json::parse(device.as_bytes()).unwrap()
}

// One part of the first replica of the device a host's store holds, in the corpus's form; null where the replica holds none.
fn held(host: &dyn StepHost, part: &str) -> String {
    let device = host.query(&StepCall::device()).unwrap();
    let device = Json::parse(device.as_str().as_bytes()).unwrap();
    let replicas = device.get("replicas").and_then(Json::as_array).unwrap();

    let held = replicas[0].get(part).unwrap_or(&Json::Null);
    Canonical::new(held).into_string()
}

// A title nested in so many lists, one inside the other.
fn nested(levels: usize) -> String {
    let innermost = Json::String("Deep task".into());
    let nested = (0..levels).fold(innermost, |inner, _| Json::Array(Box::new([inner])));
    Canonical::new(&nested).into_string()
}

// The probe declares a text on a record without a life alone, which is written and never created, updated or put. Here a card holds notes and a day a story, so each op that edits a text meets one.
#[test]
fn a_text_is_based_on_the_confirmed_rev_where_it_was_edited_from_that_text_through_every_op() {
    let probe = fs::read_to_string(PROBE_REGISTRY).unwrap();
    let body = r#""body": { "kind": "lww""#;
    let score = r#""score": { "kind": "lww""#;
    let notes = r#""notes": { "kind": "text", "writer": "client", "unit": "bytes", "max": 40 }, "#;
    let story = r#""story": { "kind": "text", "writer": "client", "unit": "bytes", "max": 40 }, "#;
    let with_texts = probe.replacen(body, &format!("{notes}{body}"), 1).replacen(
        score,
        &format!("{story}{score}"),
        1,
    );
    let registry = Registry::load(&Json::parse(with_texts.as_bytes()).unwrap()).unwrap();

    // A card whose notes stand at rev 1 and a day whose story stands at rev 2, under the digest that sums them.
    let rows = [
        r#"{"t":"card","id":"card0001","born":"1000:0:r_aaaaaaaaaaaa","life":["alive","1000:0:r_aaaaaaaaaaaa"],"x":{"notes":{"text":"First draft","rev":1,"merged":false}},"seq":1,"rc":1000,"ru":1000}"#,
        r#"{"t":"day","id":"2025-01-30","life":["alive","1000:0:r_aaaaaaaaaaaa"],"x":{"story":{"text":"Rain","rev":2,"merged":false}},"seq":2,"rc":1000,"ru":1000}"#,
    ];
    let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
    let row_set = RowSet::new(handle, ScopeRef::new("self/probe").unwrap(), 0);
    let mut tally = Tally::new(0);
    for row in rows {
        let row = Json::parse(row.as_bytes()).unwrap();
        let row = ConfirmedRow::new(row_set.clone(), &registry, &row).unwrap();
        tally = tally.confirmed(None, Some(&row));
    }
    let confirmed = format!(
        r#","confirmed":{{"self/probe":[{}]}},"cursors":{{"self/probe":{{"cursor":null,"digest":"{}","booted":true}}}}"#,
        rows.join(","),
        tally.digest()
    );

    // An update from the confirmed text, one from the text that update left drawn, and one its product says was edited from the confirmed text though another is drawn. A create and a put that makes a record present edit from no text. A put of the text that is drawn writes nothing, and a delete of a keyed record carries its text with its life. Then two records in one gesture, a text its product says it was edited from, which is a write where another is drawn, and a put of the text a dead day still holds, which makes the day present over no text and so writes it.
    let gestures = [
        r#"[{"op":"update","t":"card","id":"card0001","x":{"notes":"Second draft"}}]"#,
        r#"[{"op":"update","t":"card","id":"card0001","x":{"notes":"Third draft"}}]"#,
        r#"[{"op":"update","t":"card","id":"card0001","x":{"notes":{"text":"Fourth draft","from":"First draft"}}}]"#,
        r#"[{"op":"create","t":"card","id":"card0002","f":{"title":"Small task"},"x":{"notes":"Notes"}}]"#,
        r#"[{"op":"put","t":"day","id":"2025-01-31","x":{"story":"Sunny"}}]"#,
        r#"[{"op":"put","t":"day","id":"2025-01-30","x":{"story":"Rain"}}]"#,
        r#"[{"op":"delete","t":"day","id":"2025-01-30","x":{"story":"Snow"}}]"#,
        r#"[{"op":"update","t":"card","id":"card0002","x":{"notes":"More notes"}},
            {"op":"put","t":"day","id":"2025-01-31","x":{"story":"Cloudy"}}]"#,
        r#"[{"op":"update","t":"card","id":"card0002","x":{"notes":{"text":"Notes","from":"Notes"}}}]"#,
        r#"[{"op":"put","t":"day","id":"2025-01-30","x":{"story":"Snow"}}]"#,
    ];

    let replica = Replica::new(registry);
    let door = Door::new(with_texts.as_bytes()).unwrap();
    let mut by_calls = MemoryHost::new(&replica);
    let mut through_the_door = DoorHost::new(&door);
    let hosts: [&mut dyn StepHost; 2] = [&mut by_calls, &mut through_the_door];

    for host in hosts {
        host.request(&StepCall::seed_device(&device(&confirmed))).unwrap();

        let mut answers = Vec::new();
        for (changes, minted) in gestures.iter().zip(1..) {
            let step = format!(r#"{{"op":"commit","scope":"self/probe","changes":{changes}}}"#);
            let minted = format!("g_{minted}");
            let answer = host.request(&asked(host, &step, &[&minted])).unwrap();
            answers.push(answer.into_string());
        }

        // The sixth gesture wrote nothing and took its stamp all the same.
        assert_eq!(
            answers[5],
            r#"{"localIds":[],"retired":[],"stamp":"5000:5:r_aaaaaaaaaaaa"}"#
        );

        // Each entry's deltas, and beside them the texts they were edited from, which an entry keeps for its own deltas alone.
        let outbox = Json::parse(held(host, "outbox").as_bytes()).unwrap();
        let entries = outbox.as_array().unwrap().iter().map(|entry| {
            let local_id = entry.get("localId").and_then(Json::as_str).unwrap();
            let deltas = entry.get("intent").and_then(|intent| intent.get("d")).unwrap();
            let base_texts = entry.get("baseTexts").unwrap_or(&Json::Null);
            format!(
                "{local_id} · {} · {}",
                Canonical::new(deltas).as_str(),
                Canonical::new(base_texts).as_str()
            )
        });
        let entries: Vec<String> = entries.collect();
        assert_eq!(
            entries,
            [
                concat!(
                    r#"g_1/0 · [{"born":"1000:0:r_aaaaaaaaaaaa","id":"card0001","t":"card","#,
                    r#""x":{"notes":{"base":{"rev":1},"text":"Second draft"}}}] · "#,
                    r#"{"[\"card\",\"card0001\",\"notes\"]":"First draft"}"#
                ),
                concat!(
                    r#"g_2/0 · [{"born":"1000:0:r_aaaaaaaaaaaa","id":"card0001","t":"card","#,
                    r#""x":{"notes":{"base":{"text":"Second draft"},"text":"Third draft"}}}] · "#,
                    r#"{"[\"card\",\"card0001\",\"notes\"]":"Second draft"}"#
                ),
                concat!(
                    r#"g_3/0 · [{"born":"1000:0:r_aaaaaaaaaaaa","id":"card0001","t":"card","#,
                    r#""x":{"notes":{"base":{"rev":1},"text":"Fourth draft"}}}] · "#,
                    r#"{"[\"card\",\"card0001\",\"notes\"]":"First draft"}"#
                ),
                concat!(
                    r#"g_4/0 · [{"born":"5000:3:r_aaaaaaaaaaaa","f":{"title":["Small task","5000:3:r_aaaaaaaaaaaa"]},"#,
                    r#""id":"card0002","life":["alive","5000:3:r_aaaaaaaaaaaa"],"t":"card","#,
                    r#""x":{"notes":{"base":{"text":""},"text":"Notes"}}}] · "#,
                    r#"{"[\"card\",\"card0002\",\"notes\"]":""}"#
                ),
                concat!(
                    r#"g_5/0 · [{"id":"2025-01-31","life":["alive","5000:4:r_aaaaaaaaaaaa"],"t":"day","#,
                    r#""x":{"story":{"base":{"text":""},"text":"Sunny"}}}] · "#,
                    r#"{"[\"day\",\"2025-01-31\",\"story\"]":""}"#
                ),
                concat!(
                    r#"g_7/0 · [{"id":"2025-01-30","life":["dead","5000:6:r_aaaaaaaaaaaa"],"t":"day","#,
                    r#""x":{"story":{"base":{"rev":2},"text":"Snow"}}}] · "#,
                    r#"{"[\"day\",\"2025-01-30\",\"story\"]":"Rain"}"#
                ),
                concat!(
                    r#"g_8/0 · [{"born":"5000:3:r_aaaaaaaaaaaa","id":"card0002","t":"card","#,
                    r#""x":{"notes":{"base":{"text":"Notes"},"text":"More notes"}}}] · "#,
                    r#"{"[\"card\",\"card0002\",\"notes\"]":"Notes"}"#
                ),
                concat!(
                    r#"g_8/1 · [{"id":"2025-01-31","life":["alive","5000:4:r_aaaaaaaaaaaa"],"t":"day","#,
                    r#""x":{"story":{"base":{"text":"Sunny"},"text":"Cloudy"}}}] · "#,
                    r#"{"[\"day\",\"2025-01-31\",\"story\"]":"Sunny"}"#
                ),
                concat!(
                    r#"g_9/0 · [{"born":"5000:3:r_aaaaaaaaaaaa","id":"card0002","t":"card","#,
                    r#""x":{"notes":{"base":{"text":"Notes"},"text":"Notes"}}}] · "#,
                    r#"{"[\"card\",\"card0002\",\"notes\"]":"Notes"}"#
                ),
                concat!(
                    r#"g_10/0 · [{"id":"2025-01-30","life":["alive","5000:9:r_aaaaaaaaaaaa"],"t":"day","#,
                    r#""x":{"story":{"base":{"text":""},"text":"Snow"}}}] · "#,
                    r#"{"[\"day\",\"2025-01-30\",\"story\"]":""}"#
                ),
            ]
        );
    }
}

// The law keeps a replica's notices in the order they were written, by a position a store holds beside each. A notice its product dismissed keeps its place, and a replica's positions are its own.
#[test]
fn a_notice_follows_the_last_of_its_replica_dismissed_or_not_and_counts_no_other_replicas() {
    let limits = CommitLimits::new().with_push_max_bytes(ByteCount::new(150));
    let replica = Replica::new(load_probe_registry().unwrap()).with_limits(limits);
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap().with_limits(limits);

    // John Doe's replica holds two notices, the last one dismissed, and knows the server's clock to run two seconds ahead of its device's. Jane Doe's lies dormant beside it and holds four.
    let notice = |gesture: &str, dismissed: &str| {
        format!(
            r#"{{"id":"notice:{gesture}/0","scope":"self/probe","code":"too-large","at":1000{dismissed},
                "content":{{"d":[{{"t":"card","id":"card0009","born":"1000:0:r_aaaaaaaaaaaa",
                                  "f":{{"title":["Old task","1000:0:r_aaaaaaaaaaaa"]}}}}]}}}}"#
        )
    };
    let johns = [
        notice("g_old", ""),
        notice("g_seen", r#","dismissed":true"#),
    ];
    let janes = ["g_jane_1", "g_jane_2", "g_jane_3", "g_jane_4"].map(|gesture| notice(gesture, ""));
    let two_replicas = format!(
        r#"{{"active":"rp_00000000000000000000000000000001","replicas":[
            {{"meta":{{"replica":"rp_00000000000000000000000000000001","state":"bound","account":"John Doe","nextN":1,
                      "hlc":{{"ms":0,"counter":0}},"hlcHigh":"0:0:","admittedHigh":"0:0:","serverOffsetMs":2000,
                      "offsetSamples":[{{"offset":2000,"rtt":0}}],"serverEpoch":"ep-1","ackThrough":0,
                      "authPaused":false}},
              "notices":[{}]}},
            {{"meta":{{"replica":"rp_00000000000000000000000000000002","state":"dormant","account":"Jane Doe","nextN":1,
                      "hlc":{{"ms":0,"counter":0}},"hlcHigh":"0:0:","admittedHigh":"0:0:","serverOffsetMs":0,
                      "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false}},
              "notices":[{}]}}]}}"#,
        johns.join(","),
        janes.join(",")
    );
    let two_replicas = Json::parse(two_replicas.as_bytes()).unwrap();
    let created = r#"{"op":"commit","scope":"self/probe",
                      "changes":[{"op":"create","t":"card","id":"card0001","f":{"title":"Big task"}}]}"#;

    let mut by_calls = MemoryHost::new(&replica);
    let mut through_the_door = DoorHost::new(&door);
    let hosts: [&mut dyn StepHost; 2] = [&mut by_calls, &mut through_the_door];
    for host in hosts {
        host.request(&StepCall::seed_device(&two_replicas)).unwrap();

        let refused = host.request(&asked(host, created, &["g_big"])).unwrap();

        // The new notice is John's third, after the one he dismissed. What it holds is stamped at the server's time as the replica knows it, and the notice is dated by the device's own clock.
        assert_eq!(refused.as_str(), r#"{"refused":"too-large"}"#);
        assert_eq!(
            held(host, "notices"),
            concat!(
                r#"[{"at":1000,"code":"too-large","content":{"d":[{"born":"1000:0:r_aaaaaaaaaaaa","#,
                r#""f":{"title":["Old task","1000:0:r_aaaaaaaaaaaa"]},"id":"card0009","t":"card"}]},"#,
                r#""id":"notice:g_old/0","scope":"self/probe"},"#,
                r#"{"at":1000,"code":"too-large","content":{"d":[{"born":"1000:0:r_aaaaaaaaaaaa","#,
                r#""f":{"title":["Old task","1000:0:r_aaaaaaaaaaaa"]},"id":"card0009","t":"card"}]},"#,
                r#""dismissed":true,"id":"notice:g_seen/0","scope":"self/probe"},"#,
                r#"{"at":5000,"code":"too-large","content":{"d":[{"born":"7000:0:r_aaaaaaaaaaaa","#,
                r#""f":{"title":["Big task","7000:0:r_aaaaaaaaaaaa"]},"id":"card0001","#,
                r#""life":["alive","7000:0:r_aaaaaaaaaaaa"],"t":"card"}]},"#,
                r#""id":"notice:g_big/0","scope":"self/probe"}]"#
            )
        );
    }

    // The positions a store's index holds: John's new notice stands at 2, after his two, and not at 4, after Jane's.
    let positions = |replica: &str| {
        let handle = Handle::new(&ReplicaId::new(replica).unwrap());
        let of_the_replica = Range::new(SearchKey::positions(&handle).parts().to_vec());
        let met = by_calls.store().met(Table::Notice, &of_the_replica);
        let positions = met.iter().map(|(met_at, _)| Notice::met_position(met_at).unwrap());
        positions.collect::<Vec<u64>>()
    };
    assert_eq!(positions("rp_00000000000000000000000000000001"), [0, 1, 2]);
    assert_eq!(
        positions("rp_00000000000000000000000000000002"),
        [0, 1, 2, 3]
    );
}

// A notice whose body no build reads hides itself alone. So the place after it is read of the index, where its position stands, and never of its body: after each of three notices no entity wrote, the next one of their replica follows.
#[test]
fn a_gesture_too_large_is_noticed_after_a_last_notice_whose_body_does_not_decode() {
    let limits = CommitLimits::new().with_push_max_bytes(ByteCount::new(150));
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap().with_limits(limits);
    let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
    let created = r#"{"op":"commit","scope":"self/probe",
                      "changes":[{"op":"create","t":"card","id":"card0001","f":{"title":"Big task"}}]}"#;

    // Bytes that are no JSON, a position that is no count, and a member no notice has.
    let law = r#"{"at":1000,"code":"too-large","id":"notice:g_old/0","scope":"self/probe"}"#;
    let undecoded = [
        "no notice".to_string(),
        format!(r#"{{"notice":{law},"position":"last"}}"#),
        format!(r#"{{"more":true,"notice":{law},"position":4}}"#),
    ];

    let noticed = undecoded.map(|body| {
        let mut host = DoorHost::new(&door);
        host.request(&StepCall::seed_device(&device(""))).unwrap();
        let old = ByteRecord::new(
            Notice::key(&handle, "notice:g_old/0").bytes(),
            body.into_bytes(),
            vec![SearchKey::position(&handle, 4).bytes(Table::Notice)],
        );
        host.hold(Table::Notice, old);

        let refused = host.request(&asked(&host, created, &["g_big"])).unwrap();

        let records = host.store().records();
        let notices = records.iter().filter(|(table, _)| *table == Table::Notice.name());
        let met_at = notices.flat_map(|(_, record)| record.search_keys());
        let met_at = met_at.map(|bytes| SearchKey::read(Table::Notice, bytes).unwrap());
        let mut positions: Vec<u64> =
            met_at.filter_map(|met_at| Notice::met_position(&met_at).ok()).collect();
        positions.sort_unstable();
        (refused.into_string(), positions)
    });

    let after_the_old = (r#"{"refused":"too-large"}"#.to_string(), vec![4, 5]);
    assert_eq!(
        noticed,
        [after_the_old.clone(), after_the_old.clone(), after_the_old]
    );
}

// Where the bound of size meets the bound of depth. The delta's bound is judged first and holds a delta wherever it comes to lie, so a gesture too large is kept in its notice at the deepest value a commit takes, and one list deeper it is too deep before it is sized.
#[test]
fn a_gesture_too_large_at_the_bound_of_depth_is_kept_in_its_notice_and_past_it_is_too_deep() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let bounded = replica.with_limits(CommitLimits::new().with_push_max_bytes(ByteCount::new(150)));
    let mut too_large = MemoryHost::new(&bounded);
    too_large.request(&StepCall::seed_device(&device(""))).unwrap();
    let created = |levels: usize| {
        format!(
            r#"{{"op":"commit","scope":"self/probe",
                "changes":[{{"op":"create","t":"card","id":"card0001","f":{{"title":{}}}}}]}}"#,
            nested(levels)
        )
    };

    // A title in 120 lists is the deepest a commit takes. In 121 its delta is too deep, which is said at its change and takes no id.
    let too_deep = too_large.request(&asked(&too_large, &created(121), &[])).unwrap_err();
    let noticed = too_large.request(&asked(&too_large, &created(120), &["g_first"])).unwrap();

    assert_eq!(
        too_deep,
        HostError::Refused(Refusal::Malformed(Malformed::at(
            MalformedReason::TooDeep,
            0
        )))
    );
    assert_eq!(noticed.as_str(), r#"{"refused":"too-large"}"#);
}

#[test]
fn a_gesture_too_large_writes_its_notice_alone_and_reads_its_replicas_last_notice_in_a_load_of_its_own()
 {
    let limits = CommitLimits::new().with_push_max_bytes(ByteCount::new(150));
    let fitting_replica = Replica::new(load_probe_registry().unwrap());
    let fitting_door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();
    let bounded_replica = fitting_replica.with_limits(limits);
    let bounded_door = fitting_door.with_limits(limits);

    // The corpus's own card, with the digest that sums it, and a rack on the device.
    let card_and_rack = device(
        r#","confirmed":{"self/probe":[{"t":"card","id":"card0001","life":["alive","1000:0:r_aaaaaaaaaaaa"],
                                        "born":"1000:0:r_aaaaaaaaaaaa","f":{"title":["Plan","1000:0:r_aaaaaaaaaaaa"]},
                                        "seq":1,"rc":1000,"ru":1000}]},
            "cursors":{"self/probe":{"cursor":"eyJlIjoiZXAtMSIsIm0iOiJsaXZlIiwicyI6MX0","booted":true,
                                     "digest":"2dfcefc26756aea94dccb354cbe7b83167fa945cd2b4e73fe94d053dfb8db4b2"}},
            "device":{"probe":{"picture:cardAAAA0002":{"width":50},"rack":{"plates":[20]}}}"#,
    );
    let retitled = r#"{"op":"commit","scope":"self/probe",
                       "opts":{"local":{"rack":null,"picture:cardAAAA0002":null,
                                        "picture:cardAAAA0001":{"width":100}}},
                       "changes":[{"op":"update","t":"card","id":"card0001","f":{"title":"Big task"}}]}"#;

    let mut fitting_by_calls = MemoryHost::new(&fitting_replica);
    let mut fitting_through_the_door = DoorHost::new(&fitting_door);
    let fitting: [&mut dyn StepHost; 2] = [&mut fitting_by_calls, &mut fitting_through_the_door];
    for host in fitting {
        host.request(&StepCall::seed_device(&card_and_rack)).unwrap();

        // A gesture that fits deletes the rack and the old picture, each row it names without a value, and writes the new picture.
        let committed = host.request(&asked(host, retitled, &["g_first"])).unwrap();
        assert_eq!(
            committed.as_str(),
            r#"{"localIds":["g_first/0"],"retired":[],"stamp":"5000:0:r_aaaaaaaaaaaa"}"#
        );
        assert_eq!(
            held(host, "device"),
            r#"{"probe":{"picture:cardAAAA0001":{"width":100}}}"#
        );
    }

    let mut bounded_by_calls = MemoryHost::new(&bounded_replica);
    let mut bounded_through_the_door = DoorHost::new(&bounded_door);
    let bounded: [&mut dyn StepHost; 2] = [&mut bounded_by_calls, &mut bounded_through_the_door];
    for host in bounded {
        host.request(&StepCall::seed_device(&card_and_rack)).unwrap();
        let meta = held(host, "meta");

        // The same gesture, too large, leaves the device's rows, the queue and the clock as they were.
        let refused = host.request(&asked(host, retitled, &["g_first"])).unwrap();
        assert_eq!(refused.as_str(), r#"{"refused":"too-large"}"#);
        assert_eq!(
            held(host, "device"),
            r#"{"probe":{"picture:cardAAAA0002":{"width":50},"rack":{"plates":[20]}}}"#
        );
        assert_eq!(held(host, "outbox"), "null");
        assert_eq!(held(host, "meta"), meta);
    }

    // A gesture that fits takes two loads: what it names, then the rows and the other halves those named. One too large takes a third, for the last notice of its replica, which it asks for once it knows that it writes one.
    let rounds = [
        fitting_by_calls.most_rounds().get("commit"),
        fitting_through_the_door.most_rounds().get("commit"),
        bounded_by_calls.most_rounds().get("commit"),
        bounded_through_the_door.most_rounds().get("commit"),
    ];
    assert_eq!(rounds, [Some(&2), Some(&2), Some(&3), Some(&3)]);
}

// A gesture that is not one intent is pushed record by record, so each of its intents is measured alone and the widest decides, wherever it stands among them.
#[test]
fn a_gesture_of_several_intents_is_too_large_where_one_of_them_would_not_fit_a_push_alone() {
    // A thousand bytes hold the push of a card's title and not that of a body of a thousand letters.
    let limits = CommitLimits::new().with_push_max_bytes(ByteCount::new(1000));
    let replica = Replica::new(load_probe_registry().unwrap()).with_limits(limits);
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap().with_limits(limits);

    let titled = r#"{"op":"commit","scope":"self/probe",
                     "changes":[{"op":"create","t":"card","id":"card0001","f":{"title":"Small task"}}]}"#;
    let long_between_two_titled = format!(
        r#"{{"op":"commit","scope":"self/probe",
            "changes":[{{"op":"create","t":"card","id":"card0002","f":{{"title":"Small task"}}}},
                       {{"op":"create","t":"card","id":"card0003","f":{{"body":"{}"}}}},
                       {{"op":"update","t":"card","id":"card0001","f":{{"title":"Big task"}}}}]}}"#,
        "a".repeat(1000)
    );

    let mut by_calls = MemoryHost::new(&replica);
    let mut through_the_door = DoorHost::new(&door);
    let hosts: [&mut dyn StepHost; 2] = [&mut by_calls, &mut through_the_door];
    for host in hosts {
        host.request(&StepCall::seed_device(&device(""))).unwrap();

        let committed = host.request(&asked(host, titled, &["g_first"])).unwrap();
        let refused = host.request(&asked(host, &long_between_two_titled, &["g_second"])).unwrap();

        // The first gesture fits. The second is refused whole for its second intent of three, which neither its first nor its last would tell, and its notice holds every record.
        assert_eq!(
            committed.as_str(),
            r#"{"localIds":["g_first/0"],"retired":[],"stamp":"5000:0:r_aaaaaaaaaaaa"}"#
        );
        assert_eq!(refused.as_str(), r#"{"refused":"too-large"}"#);

        let notices = Json::parse(held(host, "notices").as_bytes()).unwrap();
        let notices = notices.as_array().unwrap();
        let deltas = notices[0].get("content").and_then(|content| content.get("d"));
        let noticed = deltas.and_then(Json::as_array).unwrap().iter().map(|delta| delta.get("id"));
        let noticed: Vec<Option<&str>> = noticed.map(|id| id.and_then(Json::as_str)).collect();
        assert_eq!(notices.len(), 1);
        assert_eq!(
            noticed,
            [Some("card0002"), Some("card0003"), Some("card0001")]
        );

        let queued = Json::parse(held(host, "outbox").as_bytes()).unwrap();
        let queued = queued.as_array().unwrap().iter().map(|entry| entry.get("localId"));
        let queued: Vec<Option<&str>> = queued.map(|id| id.and_then(Json::as_str)).collect();
        assert_eq!(queued, [Some("g_first/0")]);
    }
}

// An intent is pushed under its replica's account, whose bytes its push holds. A replica nobody signed in to is pushed once somebody has, under an account its commit cannot know: it is measured under the longest an account may be, 64 bytes.
#[test]
fn an_intent_is_measured_under_its_replicas_account_and_under_the_longest_where_nobody_signed_in() {
    let device = |whose: &str, epoch: &str| {
        let device = format!(
            r#"{{"active":"rp_00000000000000000000000000000001","replicas":[{{
                "meta":{{"replica":"rp_00000000000000000000000000000001",{whose},"nextN":1,
                        "hlc":{{"ms":0,"counter":0}},"hlcHigh":"0:0:","admittedHigh":"0:0:","serverOffsetMs":0,
                        "offsetSamples":[],"serverEpoch":{epoch},"ackThrough":0,"authPaused":false}}}}]}}"#
        );
        Json::parse(device.as_bytes()).unwrap()
    };
    let signed_in = device(r#""state":"bound","account":"J""#, r#""ep-1""#);
    let nobodys = device(r#""state":"anon""#, "null");

    // The push that carries the card alone at its widest, under an account of one letter: its number and the acknowledgement beside it at the last safe count.
    let widest = concat!(
        r#"{"account":"J","ackThrough":9007199254740991,"intents":[{"d":[{"born":"5000:0:r_aaaaaaaaaaaa","#,
        r#""f":{"title":["Big task","5000:0:r_aaaaaaaaaaaa"]},"id":"card0001","#,
        r#""life":["alive","5000:0:r_aaaaaaaaaaaa"],"t":"card"}],"gestureId":"g_first","#,
        r#""n":9007199254740991,"scope":"self/probe"}],"replica":"rp_00000000000000000000000000000001"}"#
    );
    let created = r#"{"op":"commit","scope":"self/probe",
                      "changes":[{"op":"create","t":"card","id":"card0001","f":{"title":"Big task"}}]}"#;
    let answered = |device: &Json, bytes: usize| {
        let limits = CommitLimits::new().with_push_max_bytes(ByteCount::new(bytes));
        let replica = Replica::new(load_probe_registry().unwrap()).with_limits(limits);
        let mut host = MemoryHost::new(&replica);
        host.request(&StepCall::seed_device(device)).unwrap();

        host.request(&asked(&host, created, &["g_first"])).unwrap().into_string()
    };

    // A bound of that push's bytes holds it and one byte fewer does not. Nobody's replica needs the 63 bytes more that the longest account takes.
    let committed = r#"{"localIds":["g_first/0"],"retired":[],"stamp":"5000:0:r_aaaaaaaaaaaa"}"#;
    let refused = r#"{"refused":"too-large"}"#;
    assert_eq!(
        [
            answered(&signed_in, widest.len()),
            answered(&signed_in, widest.len() - 1),
            answered(&nobodys, widest.len() + 63),
            answered(&nobodys, widest.len() + 62),
        ],
        [committed, refused, committed, refused]
    );
}

// A device row is its product's. A tree is no product's own scope: its rows are those of the product whose record governs it.
#[test]
fn a_gesture_in_a_tree_writes_the_device_rows_of_the_product_that_governs_the_tree() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();
    let racked = r#"{"op":"commit","scope":"tree/b_00000001","changes":[],
                     "opts":{"local":{"rack":{"plates":[20]}}}}"#;

    let mut by_calls = MemoryHost::new(&replica);
    let mut through_the_door = DoorHost::new(&door);
    let hosts: [&mut dyn StepHost; 2] = [&mut by_calls, &mut through_the_door];
    for host in hosts {
        host.request(&StepCall::seed_device(&device(""))).unwrap();

        let committed = host.request(&asked(host, racked, &["g_first"])).unwrap();

        assert_eq!(
            committed.as_str(),
            r#"{"localIds":[],"retired":[],"stamp":"5000:0:r_aaaaaaaaaaaa"}"#
        );
        assert_eq!(
            held(host, "device"),
            r#"{"probe":{"rack":{"plates":[20]}}}"#
        );
    }
}

// A device row is a body its store holds, bounded as an entry is. Its body is its value, so it nests as deep as that value does.
#[test]
fn a_device_row_nested_past_what_a_store_holds_is_too_deep_and_one_at_the_bound_is_written() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device(""))).unwrap();
    let racked = |levels: usize| {
        format!(
            r#"{{"op":"commit","scope":"self/probe","changes":[],"opts":{{"local":{{"rack":{}}}}}}}"#,
            nested(levels)
        )
    };

    let pictured_and_racked = format!(
        r#"{{"op":"commit","scope":"self/probe","changes":[],
            "opts":{{"local":{{"picture:cardAAAA0001":{{"width":100}},"rack":{}}}}}}}"#,
        nested(129)
    );

    // The row too deep is handed no id and is asked for none: a gesture that is refused takes none. Every row is held to the bound, one that follows a row within it too.
    let too_deep = host.request(&asked(&host, &racked(129), &[])).unwrap_err();
    let too_deep_after_another =
        host.request(&asked(&host, &pictured_and_racked, &[])).unwrap_err();
    let at_the_bound = host.request(&asked(&host, &racked(128), &["g_first"])).unwrap();

    let refused = HostError::Refused(Refusal::Malformed(Malformed::new(MalformedReason::TooDeep)));
    assert_eq!(
        [too_deep, too_deep_after_another],
        [refused.clone(), refused]
    );
    assert_eq!(
        at_the_bound.as_str(),
        r#"{"localIds":[],"retired":[],"stamp":"5000:0:r_aaaaaaaaaaaa"}"#
    );
}

// A decision names what it moved in what the active replica shows, and nothing a record holds. The runner holds every claimed step to its change, which a change that named too much would pass, so these are a commit's changes whole, the same by the calls and through the door: the entries it queued, each record they draw under its scope and each device row the gesture named; nothing where a gesture wrote nothing; and the scope of the notice a gesture too large left.
#[test]
fn a_commit_tells_what_it_wrote_by_name_and_a_gesture_too_large_the_scope_of_its_notice() {
    let written = r#"{"op":"commit","scope":"self/probe",
        "opts":{"local":{"rack":{"plates":[20]},"picture:cardAAAA0001":null}},
        "changes":[{"op":"create","t":"card","id":"card0001","f":{"title":"Big task"}},
                   {"op":"put","t":"day","id":"2025-01-31","f":{"score":5}}]}"#;
    let again = r#"{"op":"commit","scope":"self/probe",
        "changes":[{"op":"update","t":"card","id":"card0001","f":{"title":"Big task"}}]}"#;

    let replica = Replica::new(load_probe_registry().unwrap());
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();
    let mut by_calls = MemoryHost::new(&replica);
    let mut through_the_door = DoorHost::new(&door);
    let hosts: [&mut dyn StepHost; 2] = [&mut by_calls, &mut through_the_door];
    for host in hosts {
        host.request(&StepCall::seed_device(&device(""))).unwrap();

        host.request(&asked(host, written, &["g_first"])).unwrap();
        let nothing = host.request(&asked(host, again, &["g_second"])).unwrap();

        // The gesture of two records is two entries, and the row it deleted is named though none stood there. The second gesture took its stamp and wrote nothing that is shown.
        let told: Vec<&str> = host.changes().iter().map(Canonical::as_str).collect();
        assert_eq!(
            nothing.as_str(),
            r#"{"localIds":[],"retired":[],"stamp":"5000:1:r_aaaaaaaaaaaa"}"#
        );
        assert_eq!(
            told,
            [concat!(
                r#"{"ended":[],"entries":["g_first/0","g_first/1"],"notices":[],"#,
                r#""rows":[{"keys":["picture:cardAAAA0001","rack"],"product":"probe"}],"#,
                r#""scopes":[{"records":[{"id":"card0001","t":"card"},{"id":"2025-01-31","t":"day"}],"scope":"self/probe"}]}"#,
            )]
        );
    }

    let created = r#"{"op":"commit","scope":"self/probe",
        "changes":[{"op":"create","t":"card","id":"card0001","f":{"title":"Big task"}}]}"#;

    let limits = CommitLimits::new().with_push_max_bytes(ByteCount::new(150));
    let bounded_replica = Replica::new(load_probe_registry().unwrap()).with_limits(limits);
    let bounded_door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap().with_limits(limits);
    let mut by_calls = MemoryHost::new(&bounded_replica);
    let mut through_the_door = DoorHost::new(&bounded_door);
    let hosts: [&mut dyn StepHost; 2] = [&mut by_calls, &mut through_the_door];
    for host in hosts {
        host.request(&StepCall::seed_device(&device(""))).unwrap();

        let refused = host.request(&asked(host, created, &["g_big"])).unwrap();

        let told: Vec<&str> = host.changes().iter().map(Canonical::as_str).collect();
        assert_eq!(refused.as_str(), r#"{"refused":"too-large"}"#);
        assert_eq!(
            told,
            [r#"{"ended":[],"entries":[],"notices":["self/probe"],"rows":[],"scopes":[]}"#]
        );
    }
}
