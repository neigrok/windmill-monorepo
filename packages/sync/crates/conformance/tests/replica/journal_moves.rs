use std::fs;

use sync_conformance::probe::{PROBE_REGISTRY, load_probe_registry};
use sync_conformance::replica::client_steps::{StepCall, StepHost};
use sync_conformance::replica::memory_host::MemoryHost;
use sync_core::declarations::registry::Registry;
use sync_core::json::Json;
use sync_replica::replica::Replica;

// What a change of account does to what a person can still take back. No vector that runs moves a journal, so what these expect was read off the reference over the same devices.

fn json(text: &str) -> Json {
    Json::parse(text.as_bytes()).unwrap()
}

fn replica(id: &str, state: &str, account: Option<&str>, parts: &str) -> String {
    let account = account.map(|account| format!(r#""account":"{account}","#)).unwrap_or_default();
    format!(
        r#"{{"meta":{{"replica":"rp_000000000000000000000000000000{id}","state":"{state}",{account}"nextN":1,
                     "hlc":{{"ms":2000,"counter":0}},"hlcHigh":"2000:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,
                     "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false}},{parts}}}"#
    )
}

fn list(items: &[&str], written: fn(&str) -> String) -> String {
    let written: Vec<String> = items.iter().map(|item| written(item)).collect();
    written.join(",")
}

fn title(card: &str) -> String {
    format!(
        r#"{{"scope":"self/probe","t":"card","id":"{card}","slot":{{"kind":"field","name":"title"}}}}"#
    )
}

// An entry of the probe that writes these cards' titles as a gesture that can be taken back.
fn entry(id: &str, order: u64, lineage: &str, cards: &[&str]) -> String {
    let titles = list(cards, |card| {
        format!(
            r#"{{"t":"card","id":"{card}","f":{{"title":["New title","2000:0:r_aaaaaaaaaaaa"]}}}}"#
        )
    });
    format!(
        r#"{{"localId":"{id}/0","gestureId":"{id}","scope":"self/probe","state":"ready","commitOrder":{order},
             "lineage":"{lineage}","releaseAt":0,"stamp":"2000:0:r_aaaaaaaaaaaa",
             "intent":{{"scope":"self/probe","gestureId":"{id}","d":[{titles}],"cmd":{{"name":"probe.capture","args":{{}}}}}}}}"#
    )
}

// The entry that puts these cards' titles back once its request binds, as a view draws it until then.
fn restore(id: &str, order: u64, lineage: &str, cards: &[&str]) -> String {
    let titles = list(cards, |card| {
        format!(
            r#"{{"t":"card","id":"{card}","f":{{"title":["Old title","2000:0:r_aaaaaaaaaaaa"]}}}}"#
        )
    });
    format!(
        r#"{{"localId":"{id}/0","gestureId":"{id}","scope":"self/probe","state":"ready","commitOrder":{order},
             "lineage":"{lineage}","releaseAt":0,"stamp":"2000:0:r_aaaaaaaaaaaa",
             "intent":{{"scope":"self/probe","gestureId":"{id}","cmd":{{"name":"probe.restore","args":null}}}},
             "predictions":[{{"scope":"self/probe","d":[{titles}]}}]}}"#
    )
}

fn act(id: &str, cards: &[&str]) -> String {
    let targets = list(cards, |card| format!(r#"{{"target":{}}}"#, title(card)));
    let recipe =
        format!(r#"{{"kind":"fields","restoreCommand":"probe.restore","targets":[{targets}]}}"#);
    let recipes = if cards.is_empty() {
        String::new()
    } else {
        recipe
    };
    let preimages = list(cards, |card| {
        format!(
            r#"{{"target":{},"value":"Old title","rowSeq":null,"epoch":null}}"#,
            title(card)
        )
    });
    let written = list(cards, |card| {
        format!(r#"{{"target":{},"value":"New title"}}"#, title(card))
    });
    format!(
        r#"{{"version":1,"actId":"{id}","retained":true,"sourceEntries":[{{"localId":"{id}/0","originScope":"self/probe",
             "recipes":[{recipes}],
             "preimages":[{preimages}],"written":[{written}],"attempts":[]}}]}}"#
    )
}

// An act of the account's that the server took, by its receipt: it wrote this card's title.
fn accepted_act(id: &str, card: &str) -> String {
    format!(
        r#"{{"version":1,"actId":"{id}","retained":true,"sourceEntries":[{{"localId":"{id}/0","originScope":"self/probe",
             "recipes":[],"preimages":[],"written":[],
             "attempts":[{{"epoch":"ep-1","n":1,"outcome":"ok","acceptedEffects":[{{"scope":"self/probe","beforeSeq":2,"seq":3,
                 "rows":[{{"t":"card","id":"{card}","beforeRowSeq":2,"rowSeq":3,
                           "slots":[{{"slot":{{"kind":"field","name":"title"}},
                                      "version":{{"kind":"stamp","stamp":"1000:0:r_aaaaaaaaaaaa"}}}}]}}]}}]}}]}}]}}"#
    )
}

// A request to take an act back that waits for its sources, with what it gave up so far.
fn request(cards: &[&str], more: &str) -> String {
    let operations = list(cards, |card| {
        format!(
            r#"{{"kind":"field","target":{},"before":"Old title"}}"#,
            title(card)
        )
    });
    format!(
        r#"{{"version":1,"requestId":"r1","sourceActId":"g1","inverseActId":"g2","state":"waiting","requestedAt":2000,
             "localChanged":true,"slots":[{{"localId":"g2/0","commitOrder":2,"originScope":"self/probe",
             "recipe":{{"kind":"restore","command":"probe.restore","operations":[{operations}]}},"state":"waiting"{more}}}]}}"#
    )
}

fn device_after(registry: &Replica, device: &str, sign_in: &str) -> (Json, Vec<String>) {
    let mut host = MemoryHost::new(registry);
    host.request(&StepCall::seed_device(&json(device))).unwrap();
    host.request(&StepCall::sign_in(&json(sign_in), &[])).unwrap();

    let reported = host.telemetry().iter().map(|word| word.as_str().into()).collect();
    (
        json(host.query(&StepCall::device()).unwrap().as_str()),
        reported,
    )
}

// The work made signed out never read what the account wrote here before it. So what it could put back there would undo the account's own words: an act gives up each such title, one that waits in the queue and one the server took alike, and the request that waits counts it skipped and draws what is left.
#[test]
fn an_act_that_joins_the_account_gives_up_what_the_account_wrote_before_it() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let cards = ["card0001", "card0002", "card0003"];
    let nobodys = replica(
        "a1",
        "anon",
        None,
        &format!(
            r#""outbox":[{},{}],"journal":[{},{}],"inverses":[{}]"#,
            entry("g1", 1, "anon", &cards),
            restore("g2", 2, "anon", &cards),
            act("g1", &cards),
            act("g5", &["card0001"]),
            request(&cards, "")
        ),
    );
    let janes_entry = entry("g3", 1, "Jane Roe", &["card0001"]);
    let janes_act = accepted_act("g4", "card0002");
    let janes = replica(
        "c1",
        "dormant",
        Some("Jane Roe"),
        &format!(r#""outbox":[{janes_entry}],"journal":[{janes_act}]"#),
    );

    let (after, reported) = device_after(
        &probe,
        &format!(
            r#"{{"active":"rp_000000000000000000000000000000a1","replicas":[{nobodys},{janes}]}}"#
        ),
        r#"{"op":"signIn","account":"Jane Roe","holdsRecords":{}}"#,
    );

    let joined = replica(
        "c1",
        "bound",
        Some("Jane Roe"),
        &format!(
            r#""outbox":[{janes_entry},{},{}],"journal":[{},{janes_act},{}],"inverses":[{}]"#,
            entry("g1", 2, "Jane Roe", &cards),
            restore("g2", 3, "Jane Roe", &["card0003"]),
            act("g1", &["card0003"]),
            act("g5", &[]),
            request(
                &["card0003"],
                r#","skipped":[{"code":"history-changed"},{"code":"history-changed"}]"#
            )
        ),
    );
    let joined =
        format!(r#"{{"active":"rp_000000000000000000000000000000c1","replicas":[{joined}]}}"#);
    assert_eq!(after, json(&joined));
    assert_eq!(reported, [] as [&str; 0]);
}

// The probe beside a second product, the diary, with one type and one kind of device row of its own.
fn two_products() -> Replica {
    let probe = fs::read_to_string(PROBE_REGISTRY).unwrap();
    let diary = r#""products": {"diary": {"surfaces": ["web"], "device": {"draft": {"keyPattern": "^draft$", "value": {"type": "json"}}}},"#;
    let page = r#""types": [{"type": "page", "scope": "product:diary", "identity": "keyed", "idPattern": "^[0-9]{4}-[0-9]{2}-[0-9]{2}$",
                   "life": true, "deadRows": "spent", "origins": ["replica", "server"],
                   "fields": {"line": {"kind": "lww", "writer": "client", "domain": {"type": "string"}, "unit": "chars", "max": 40}}},"#;
    let both = probe.replace(r#""products": {"#, diary).replace(r#""types": ["#, page);
    Replica::new(Registry::load(&json(&both)).unwrap())
}

// A Discard takes what the discarded product could still put back, for a title kept to undo with is a title kept; the other product's stays, in nobody's replica bound as it stands.
#[test]
fn a_discard_leaves_nothing_of_its_product_in_the_journal_and_all_of_the_others() {
    let both = two_products();

    let page_entry = |lineage: &str| {
        format!(
            r#"{{"localId":"g5/0","gestureId":"g5","scope":"self/diary","state":"ready","commitOrder":3,"lineage":"{lineage}",
                 "releaseAt":0,"stamp":"2000:0:r_aaaaaaaaaaaa",
                 "intent":{{"scope":"self/diary","gestureId":"g5",
                           "d":[{{"t":"page","id":"2025-01-31","f":{{"line":["Dear diary","2000:0:r_aaaaaaaaaaaa"]}}}}]}}}}"#
        )
    };
    let page_act = r#"{"version":1,"actId":"g5","retained":true,"sourceEntries":[{"localId":"g5/0","originScope":"self/diary",
                       "recipes":[],"preimages":[],"written":[],"attempts":[]}]}"#;
    let cards = ["card0001", "card0002"];
    let nobodys = replica(
        "a1",
        "anon",
        None,
        &format!(
            r#""outbox":[{},{},{}],"journal":[{},{page_act}],"inverses":[{}]"#,
            entry("g1", 1, "anon", &cards),
            restore("g2", 2, "anon", &cards),
            page_entry("anon"),
            act("g1", &cards),
            request(&cards, "")
        ),
    );

    let (after, reported) = device_after(
        &both,
        &format!(r#"{{"active":"rp_000000000000000000000000000000a1","replicas":[{nobodys}]}}"#),
        r#"{"op":"signIn","account":"Jane Roe","holdsRecords":{"diary":true,"probe":true},
            "decisions":{"diary":"add","probe":"discard"}}"#,
    );

    let bound = replica(
        "a1",
        "bound",
        Some("Jane Roe"),
        &format!(
            r#""outbox":[{}],"journal":[{page_act}]"#,
            page_entry("Jane Roe")
        ),
    );
    let bound =
        format!(r#"{{"active":"rp_000000000000000000000000000000a1","replicas":[{bound}]}}"#);
    assert_eq!(after, json(&bound));
    assert_eq!(reported, [] as [&str; 0]);
}

// An act and its cancellation may be of two products, and each loses the discarded one's part alone. A request that waited on it settles, which lets go of the act it was for; and one that says a cancellation was undone goes with the cancellation.
#[test]
fn a_record_of_two_products_loses_the_part_of_the_one_discarded() {
    let source = |id: &str, product: &str| {
        format!(
            r#"{{"localId":"{id}/0","originScope":"self/{product}","recipes":[],"preimages":[],"written":[],"attempts":[]}}"#
        )
    };
    let act = |id: &str, retained: bool, rest: &str| {
        format!(r#"{{"version":1,"actId":"{id}","retained":{retained},"sourceEntries":[{rest}}}"#)
    };
    let unit = |id: &str, scope: &str, record: &str, field: &str| {
        format!(
            r#"{{"kind":"field","ownerLocalId":"{id}/0",
                 "target":{{"scope":"{scope}",{record},"slot":{{"kind":"field","name":"{field}"}}}},"redoValue":"New","restoredValue":"Old",
                 "restored":{{"kind":"accepted","epoch":"ep-1","version":{{"kind":"stamp","stamp":"1000:0:r_aaaaaaaaaaaa"}}}}}}"#
        )
    };
    let cancellation = |id: &str, sources: &str, units: &str, local: &str| {
        format!(
            r#"{{"version":1,"inverseActId":"{id}","cancelledActId":"g1","sourceEntries":[{sources}],"units":[{units}]{local}}}"#
        )
    };
    let undone = |id: &str, cancellation: &str| {
        format!(
            r#"{{"version":1,"requestId":"{id}","sourceActId":"g1","inverseActId":"{cancellation}","state":"settled","requestedAt":2000,
                 "slots":[],"result":{{"kind":"cancelled","requestId":"{id}","inverseActId":"{cancellation}","changed":true}}}}"#
        )
    };
    let shared_request = |state: &str, slot: &str| {
        format!(
            r#"{{"version":1,"requestId":"r1","sourceActId":"g3","inverseActId":"g4","requestedAt":2000,"localChanged":true,"state":{state},
                 "slots":[{{"localId":"g4/0","commitOrder":1,"originScope":"self/probe",{slot}}},
                          {{"localId":"g5/0","commitOrder":1,"originScope":"self/diary","state":"settled",
                            "recipe":{{"kind":"withdrawn","command":"probe.restore"}},"outcomes":[{{"index":0,"s":"applied"}}]}}]}}"#
        )
    };
    let entry = |id: &str, order: u64, product: &str, lineage: &str, delta: &str| {
        format!(
            r#"{{"localId":"{id}/0","gestureId":"{id}","scope":"self/{product}","state":"ready","commitOrder":{order},"lineage":"{lineage}",
                 "releaseAt":0,"stamp":"2000:0:r_aaaaaaaaaaaa",
                 "intent":{{"scope":"self/{product}","gestureId":"{id}","d":[{delta}]}}}}"#
        )
    };

    let draft = r#"{"product":"diary","key":"draft","before":null,"written":1}"#;
    let rack = r#"{"product":"probe","key":"rack","before":null,"written":1}"#;
    let on_probe = r#"{"localId":"g1/0","originScope":"self/probe"}"#;
    let on_diary = r#"{"localId":"g2/0","originScope":"self/diary"}"#;
    let title_unit = unit("g1", "self/probe", r#""t":"card","id":"card0001""#, "title");
    let line_unit = unit(
        "g2",
        "self/diary",
        r#""t":"page","id":"2025-01-31""#,
        "line",
    );
    let page =
        r#"{"t":"page","id":"2025-01-31","f":{"line":["Dear diary","2000:0:r_aaaaaaaaaaaa"]}}"#;
    let card = r#"{"t":"card","id":"card0001","f":{"title":["Big task","2000:0:r_aaaaaaaaaaaa"]}}"#;

    let waiting_slot = format!(
        r#""state":"waiting","recipe":{{"kind":"restore","command":"probe.restore",
           "operations":[{{"kind":"field","target":{},"before":"Old title"}}]}}"#,
        title("card0001")
    );
    let settled = r#""settled","result":{"kind":"settled","requestId":"r1","inverseActId":"g4","changed":false,"appliedCount":1,"skippedCount":1}"#;
    let settled_slot = r#""state":"settled","recipe":{"kind":"withdrawn","command":"probe.restore"},"outcomes":[{"index":0,"s":"skipped","code":"discarded"}]"#;
    // One that settled before the sign-in was told of then, and is not told of again.
    let settled_before = shared_request(settled, settled_slot);
    let settled_before =
        &settled_before.replace("r1", "r4").replace("g4", "g9").replace("g5", "g10");

    let nobodys = replica(
        "a1",
        "anon",
        None,
        &format!(
            r#""outbox":[{},{}],"journal":[{},{}],"inverses":[{},{},{},{}],"cancellations":[{},{}]"#,
            entry("g4", 1, "probe", "anon", card),
            entry("g6", 2, "diary", "anon", page),
            act(
                "g1",
                true,
                &format!(
                    r#"{},{}],"local":[{draft},{rack}]"#,
                    source("g1", "probe"),
                    source("g2", "diary")
                )
            ),
            act("g3", false, &format!("{}]", source("g3", "diary"))),
            shared_request(r#""waiting""#, &waiting_slot),
            undone("r2", "g7"),
            undone("r3", "g8"),
            settled_before,
            cancellation(
                "g7",
                &format!("{on_probe},{on_diary}"),
                &format!("{title_unit},{line_unit}"),
                &format!(r#","local":[{draft},{rack}]"#)
            ),
            cancellation("g8", on_probe, &title_unit, ""),
        ),
    );

    let (after, reported) = device_after(
        &two_products(),
        &format!(r#"{{"active":"rp_000000000000000000000000000000a1","replicas":[{nobodys}]}}"#),
        r#"{"op":"signIn","account":"Jane Roe","holdsRecords":{"diary":true,"probe":true},
            "decisions":{"diary":"add","probe":"discard"}}"#,
    );

    let bound = replica(
        "a1",
        "bound",
        Some("Jane Roe"),
        &format!(
            r#""outbox":[{}],"journal":[{}],"inverses":[{},{},{}],"cancellations":[{}]"#,
            entry("g6", 2, "diary", "Jane Roe", page),
            act(
                "g1",
                true,
                &format!(r#"{}],"local":[{draft}]"#, source("g2", "diary"))
            ),
            shared_request(settled, settled_slot),
            undone("r2", "g7"),
            settled_before,
            cancellation(
                "g7",
                on_diary,
                &line_unit,
                &format!(r#","local":[{draft}]"#)
            ),
        ),
    );
    let bound =
        format!(r#"{{"active":"rp_000000000000000000000000000000a1","replicas":[{bound}]}}"#);
    assert_eq!(after, json(&bound));
    assert_eq!(
        reported,
        [r#"{"applied":1,"event":"sync-inverse","outcome":"settled","skipped":1}"#]
    );
}
