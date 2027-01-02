use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::slice;

use sync_conformance::errors::HostError;
use sync_conformance::probe::{PROBE_REGISTRY, load_probe_registry};
use sync_conformance::replica::byte_store::ByteRecord;
use sync_conformance::replica::client_steps::{StepCall, StepHost};
use sync_conformance::replica::door_host::DoorHost;
use sync_conformance::replica::memory_host::MemoryHost;
use sync_core::id::{RecordId, ReplicaId, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};
use sync_replica::call::Query;
use sync_replica::door::Door;
use sync_replica::errors::FrameFault;
use sync_replica::given::Given;
use sync_replica::model::outbox_entry::{LocalId, OutboxEntry};
use sync_replica::outcome::Reading;
use sync_replica::replica::Replica;
use sync_replica::store::key::{Handle, SearchKey, Table};
use sync_replica::store::selection::KeySet;
use sync_replica::store::slice::Slice;

use crate::corpus_devices::CorpusDevices;

// What a product's function reads of the queue: the unsent gestures that write a record, which a save made signed out replaces, and the commands a scope's queue holds. No vector asks either, so each is held to a walk of the raw device's queue over every device of the corpora, and the rest is by hand: what counts as a write, a gesture of several entries, the rounds, and what a replica an account holds answers.

// A record's name as a call says it; none of a delta that names no record.
fn name(record: &Json) -> Option<Json> {
    let type_name = record.get("t")?.clone();
    let id = record.get("id")?.clone();
    Some(Json::Array(Box::new([type_name, id])))
}

// The names of the probe's records as a call says them.
fn names(named: &[(&str, &str)]) -> Vec<Json> {
    let named = named.iter().map(|(type_name, id)| format!(r#"["{type_name}","{id}"]"#));
    named.map(|name| Json::parse(name.as_bytes()).unwrap()).collect()
}

// John Doe's replica of the probe with this queue: nobody's while no account is named, and bound to the account otherwise.
fn device(account: Option<&str>, outbox: &[String]) -> Json {
    let state = match account {
        Some(account) => format!(r#""state":"bound","account":"{account}","serverEpoch":"ep-1""#),
        None => r#""state":"anon","serverEpoch":null"#.to_string(),
    };
    let device = format!(
        r#"{{"active":"rp_00000000000000000000000000000001","replicas":[{{
            "meta":{{"replica":"rp_00000000000000000000000000000001",{state},"nextN":1,
                    "hlc":{{"ms":0,"counter":0}},"hlcHigh":"0:0:","admittedHigh":"0:0:","serverOffsetMs":0,
                    "offsetSamples":[],"ackThrough":0,"authPaused":false}},
            "outbox":[{}]}}]}}"#,
        outbox.join(",")
    );
    Json::parse(device.as_bytes()).unwrap()
}

// One entry of a queue: its local id, the scope it writes, how it stands, and what its intent and the entry beside it hold.
fn entry(
    local_id: &str,
    scope: &str,
    order: u64,
    standing: &str,
    intent: &str,
    beside: &str,
) -> String {
    let gesture = local_id.split('/').next().unwrap();
    format!(
        r#"{{"localId":"{local_id}","gestureId":"{gesture}","scope":"{scope}","commitOrder":{order},"releaseAt":9000,
            {standing},"stamp":"5000:{order}:r_aaaaaaaaaaaa"{beside},
            "intent":{{"scope":"{scope}","gestureId":"{gesture}"{intent}}}}}"#
    )
}

// What an intent writes of a card's title, as one of its deltas.
fn card(id: &str, title: &str) -> String {
    format!(r#"{{"t":"card","id":"{id}","f":{{"title":["{title}","5000:0:r_aaaaaaaaaaaa"]}}}}"#)
}

// A tag of a tree as a gesture writes it.
fn tag() -> &'static str {
    r#"{"t":"tag","id":"ash","born":"5000:0:r_aaaaaaaaaaaa","life":["alive","5000:0:r_aaaaaaaaaaaa"],"f":{"label":["Ash","5000:0:r_aaaaaaaaaaaa"]}}"#
}

// The queue the proofs by hand read. Six gestures write in the probe's own scope and one in a tree, as a store of nobody's lawfully holds them. Two more are there for what the readers tell apart: an entry under a number, and one of another tree.
fn queue(lineage: &str) -> Vec<String> {
    let held = format!(r#""state":"held","lineage":"{lineage}""#);
    let ready = format!(r#""state":"ready","lineage":"{lineage}""#);
    let sent = format!(r#""state":"sent","lineage":"{lineage}","n":1"#);
    let own = "self/probe";
    let writes = |deltas: &[String]| format!(r#","d":[{}]"#, deltas.join(","));
    let run = r#"{"t":"run","id":"run00001","born":"5000:0:r_aaaaaaaaaaaa","life":["alive","5000:0:r_aaaaaaaaaaaa"],"f":{"startedAt":[5000,"5000:0:r_aaaaaaaaaaaa"]}}"#;

    vec![
        // A hold that writes the first card.
        entry(
            "g_first/0",
            own,
            1,
            &held,
            &writes(&[card("card0001", "Big task")]),
            "",
        ),
        // A gesture of two entries, of which one writes the first card and the other does not.
        entry(
            "g_second/0",
            own,
            2,
            &ready,
            &writes(&[card("card0001", "Bigger task")]),
            "",
        ),
        entry(
            "g_second/1",
            own,
            3,
            &ready,
            &writes(&[card("card0002", "Small task")]),
            "",
        ),
        // A gesture whose two entries both write it.
        entry(
            "g_third/0",
            own,
            4,
            &ready,
            &writes(&[card("card0001", "Old task")]),
            "",
        ),
        entry(
            "g_third/1",
            own,
            5,
            &ready,
            &writes(&[card("card0001", "Original task")]),
            "",
        ),
        // A gesture that writes the third card and only guards the first.
        entry(
            "g_guard/0",
            own,
            6,
            &ready,
            &format!(
                r#"{},"guard":[{{"t":"card","id":"card0001","field":"title","stamp":"5000:0:r_aaaaaaaaaaaa"}}]"#,
                writes(&[card("card0003", "Third task")])
            ),
            "",
        ),
        // A command that predicts a run in its own scope and writes none.
        entry(
            "g_start/0",
            own,
            7,
            &ready,
            r#","cmd":{"name":"probe.start","args":{"id":"run00001","startedAt":5000,"join":false}}"#,
            &format!(r#","predict":[{run}]"#),
        ),
        // A command of the probe's own scope beside a write of a fourth card, which predicts the first card there and the tag in the tree.
        entry(
            "g_capture/0",
            own,
            8,
            &ready,
            &format!(
                r#"{},"cmd":{{"name":"probe.capture","args":{{}}}}"#,
                writes(&[card("card0004", "Captured task")])
            ),
            &format!(
                r#","predictions":[{{"scope":"{own}","d":[{}]}},{{"scope":"tree/b_00000001","d":[{}]}}]"#,
                card("card0001", "Predicted task"),
                tag()
            ),
        ),
        // A gesture that writes the tag in the tree.
        entry(
            "g_tree/0",
            "tree/b_00000001",
            9,
            &ready,
            &writes(&[tag().to_string()]),
            "",
        ),
        // An entry that was sent: it writes the first card and carries a command, and no supersede may take it.
        entry(
            "g_sent/0",
            own,
            10,
            &sent,
            &format!(
                r#"{},"cmd":{{"name":"probe.start","args":{{"id":"run00002","startedAt":6000,"join":false}}}}"#,
                writes(&[card("card0001", "Sent task")])
            ),
            "",
        ),
        // A gesture of another tree that writes a tag of the same id there, and predicts the first tree's.
        entry(
            "g_other/0",
            "tree/b_00000002",
            11,
            &ready,
            &writes(&[tag().to_string()]),
            &format!(
                r#","predictions":[{{"scope":"tree/b_00000001","d":[{}]}}]"#,
                tag()
            ),
        ),
    ]
}

// What each round of one query lacked over a host's store, by its table and by how it asked.
fn rounds(replica: &Replica, host: &MemoryHost<'_>, call: &StepCall) -> Vec<Vec<String>> {
    let given = Given::new(None, None, None, None);
    let query = Query::decode(replica.registry(), call.name(), call.args(), given).unwrap();
    let mut loaded = Slice::default();
    let mut lacked = Vec::new();

    loop {
        let lacks = match replica.read(&query, &loaded) {
            Reading::Answered(_) => return lacked,
            Reading::Lacks(lacks) => lacks,
            Reading::Refused(refusal) => panic!("{refusal}"),
            Reading::ActRefused(refusal) => panic!("{refusal:?}"),
            Reading::Forgets(unread) => panic!("{}", unread.canonical().as_str()),
            Reading::Corrupt(error) => panic!("{error}"),
        };
        let asked = lacks.rows().iter().map(|selection| match selection.key_set() {
            KeySet::Keys(keys) => {
                let tables: BTreeSet<&str> = keys.iter().map(|key| key.table().name()).collect();
                let tables: Vec<&str> = tables.into_iter().collect();
                format!("{} by key of {}", keys.len(), tables.join(" and "))
            }
            KeySet::KeyRange { table, .. } => format!("a range of {}", table.name()),
            KeySet::SearchRange { table, .. } => format!("a search of {}", table.name()),
        });
        lacked.push(asked.collect::<Vec<String>>());

        let answered = lacks.rows().iter().map(|selection| host.store().load(selection));
        loaded = loaded.with(answered.collect::<Result<_, _>>().unwrap());
    }
}

// Both readers are held to the web engine's reading of the same queue, written here over the raw device: the entries of the scope as they were committed; of a replica nobody signed in to, the gestures of those never sent whose own deltas write a record asked; and each entry that carries a command, with whether a supersede may take it and whether the server took it. Every record the scope's listed entries write or predict in their own scope is asked alone and all of them together. Through the door it is the same bytes.
#[test]
fn over_every_corpus_device_the_unsent_writes_and_the_queued_commands_are_what_a_walk_of_its_queue_finds()
 {
    let mut asked = 0;
    let mut unsent = 0;
    let mut commands = 0;
    let mut stopped: BTreeSet<(&str, &str)> = BTreeSet::new();

    let corpora = CorpusDevices::all();
    for corpus in &corpora {
        let registry = corpus.registry();

        for device in corpus.devices() {
            let by_calls = device.seeded(corpus.replica());
            let mut through_the_door = DoorHost::new(corpus.door());
            through_the_door.request(&StepCall::seed_device(device.device())).unwrap();

            // The active replica's queue as the raw device lists it, which says what is asked.
            let active = device.device().get("active").and_then(Json::as_str);
            let active = active.map(|active| Handle::new(&ReplicaId::new(active).unwrap()));
            let listed = device.replicas();
            let listed = listed.iter().find(|(handle, _)| Some(handle) == active.as_ref());
            let listed = listed.and_then(|(_, replica)| replica.get("outbox")?.as_array());
            let listed = listed.unwrap_or_default();

            // And as committed, less the entries a seeded store keeps unread, which says what is answered: no key of the queue finds those.
            let replicas = device.read_replicas(registry);
            let active = replicas.iter().find(|(handle, _)| Some(handle) == active.as_ref());
            let active = active.map(|(_, replica)| replica);
            let state = active.and_then(|replica| replica.get("meta")?.get("state")?.as_str());
            let anonymous = state == Some("anon");
            let outbox = active.and_then(|replica| replica.get("outbox")?.as_array());
            let mut entries: Vec<&Json> = outbox.unwrap_or_default().iter().collect();
            entries.sort_by_key(|entry| {
                let order = entry.get("commitOrder").and_then(Json::as_number);
                order.and_then(|order| order.safe_count())
            });

            let text = |entry: &Json, member: &str| -> Option<String> {
                entry.get(member).and_then(Json::as_str).map(str::to_owned)
            };
            let is_unsent = |entry: &Json| {
                let state = text(entry, "state");
                let waits = state.as_deref() == Some("held") || state.as_deref() == Some("ready");
                waits && entry.get("n").is_none()
            };
            let written = |entry: &Json| -> Vec<Canonical> {
                let deltas = entry.get("intent").and_then(|intent| intent.get("d"));
                let deltas = deltas.and_then(Json::as_array).unwrap_or_default().iter();
                deltas.filter_map(name).map(|name| Canonical::new(&name)).collect()
            };

            for scope in device.named_scopes() {
                let scope_text = scope.to_string();
                let writes_scope = |entry: &&Json| {
                    entry.get("scope").and_then(Json::as_str) == Some(scope_text.as_str())
                };
                let of_scope: Vec<&Json> = entries.iter().copied().filter(writes_scope).collect();
                let place = format!("{} · {scope}", device.place());

                // One query through both hosts: its answer, or none where a replica's record that does not decode ends it.
                let mut read = |call: &StepCall| -> Option<Canonical> {
                    asked += 1;
                    match (by_calls.query(call), through_the_door.query(call)) {
                        (Ok(answer), Ok(answered)) => {
                            assert_eq!(answered, answer, "{place}");
                            Some(answer)
                        }
                        (Err(HostError::Corrupt(error)), Err(HostError::DoorCorrupt { table })) => {
                            assert_eq!(table, error.table().name(), "{place}");
                            stopped.insert((error.table().name(), device.place()));
                            None
                        }
                        (answer, answered) => {
                            panic!("{place}: the calls answer {answer:?} and the door {answered:?}")
                        }
                    }
                };

                // The gestures a walk finds for the names asked, oldest first and each once.
                let writers = |named: &BTreeSet<Canonical>| -> Canonical {
                    let mut gestures: Vec<String> = Vec::new();
                    for entry in &of_scope {
                        let writes = written(entry).iter().any(|name| named.contains(name));
                        let gesture = text(entry, "gestureId").unwrap();
                        if anonymous && is_unsent(entry) && writes && !gestures.contains(&gesture) {
                            gestures.push(gesture);
                        }
                    }
                    let gestures =
                        gestures.iter().map(|gesture| Json::String(gesture.as_str().into()));
                    Canonical::new(&Json::Array(gestures.collect()))
                };

                // Every record an entry the device lists for the scope writes, or predicts there by its command. One the store keeps unread is among them, and its record is asked of a queue that does not find it.
                let mut named: BTreeMap<Canonical, Json> = BTreeMap::new();
                for entry in listed.iter().filter(writes_scope) {
                    let own = entry.get("intent").and_then(|intent| intent.get("d"));
                    let predicted = entry.get("predict");
                    let deltas = [own, predicted].into_iter().flatten().filter_map(Json::as_array);
                    for name in deltas.flatten().filter_map(name) {
                        named.insert(Canonical::new(&name), name);
                    }
                }

                let together: Vec<Json> = named.values().cloned().collect();
                let all: BTreeSet<Canonical> = named.keys().cloned().collect();
                if let Some(answer) = read(&StepCall::unsent_writes(&scope, &together)) {
                    assert_eq!(answer, writers(&all), "{place}");
                    let gestures = Json::parse(answer.as_str().as_bytes()).unwrap();
                    unsent += gestures.as_array().unwrap().len();
                }
                for (canonical, name) in &named {
                    let alone = BTreeSet::from([canonical.clone()]);
                    let asked_alone = StepCall::unsent_writes(&scope, slice::from_ref(name));
                    let Some(answer) = read(&asked_alone) else {
                        continue;
                    };
                    assert_eq!(answer, writers(&alone), "{place} · {}", canonical.as_str());
                }

                let queued = of_scope.iter().filter_map(|entry| {
                    let command = entry.get("intent")?.get("cmd")?;
                    let queued = ObjectBuilder::new()
                        .str("gestureId", &text(entry, "gestureId")?)
                        .json("command", command.clone())
                        .bool("canSupersede", anonymous && is_unsent(entry))
                        .bool(
                            "isAdmitted",
                            text(entry, "state").as_deref() == Some("acked"),
                        );
                    Some(queued.object())
                });
                let queued: Vec<Json> = queued.collect();
                if let Some(answer) = read(&StepCall::queued_commands(&scope)) {
                    commands += queued.len();
                    assert_eq!(
                        answer,
                        Canonical::new(&Json::Array(queued.into())),
                        "{place}"
                    );
                }
            }
        }
    }

    // A replica's meta that does not decode stops every reading of its store, as it stops the engine.
    let a_meta_that_does_not_decode = "sync/refusal/undecodable.json · a replica's meta that does not decode stops the engine too";
    let at_its_end = format!("{a_meta_that_does_not_decode} · expect");
    let at_its_start = format!("{a_meta_that_does_not_decode} · input");
    let stopped: Vec<(&str, &str)> = stopped.into_iter().collect();
    assert_eq!(
        stopped,
        [
            ("ReplicaMeta", at_its_end.as_str()),
            ("ReplicaMeta", at_its_start.as_str())
        ]
    );

    // A walk of the raw corpus written apart counts the same: 186 gestures answered where every record of a scope is asked together, and 268 commands.
    assert_eq!((asked, unsent, commands), (4217, 186, 268));
}

// Signed out, a save is told every gesture that wrote its record and was never sent, a held one among them, oldest first. A gesture is replaced whole, so one of two entries is answered where either writes the record, and once where both do. What only guards the record, predicts it by a command or predicts it from another scope wrote nothing a save replaces, and neither did an entry that was sent. Several records are answered together, as one list. A command the queue holds is its scope's alone, and may be superseded while nobody is signed in and it was never sent.
#[test]
fn signed_out_a_record_is_answered_the_gestures_whose_own_deltas_write_it_oldest_first_and_each_once()
 {
    let replica = Replica::new(load_probe_registry().unwrap());
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();
    let device = device(None, &queue("anon"));
    let own = ScopeRef::new("self/probe").unwrap();
    let tree = ScopeRef::new("tree/b_00000001").unwrap();

    let mut by_calls = MemoryHost::new(&replica);
    let mut through_the_door = DoorHost::new(&door);
    by_calls.request(&StepCall::seed_device(&device)).unwrap();
    through_the_door.request(&StepCall::seed_device(&device)).unwrap();

    let read = |call: StepCall| {
        let answer = by_calls.query(&call).unwrap();
        assert_eq!(through_the_door.query(&call).unwrap(), answer);
        answer.into_string()
    };
    let cards = [
        ("card", "card0001"),
        ("card", "card0002"),
        ("card", "card0003"),
    ];

    let writers = [
        read(StepCall::unsent_writes(&own, &names(&cards[..1]))),
        read(StepCall::unsent_writes(&own, &names(&cards))),
        read(StepCall::unsent_writes(
            &own,
            &names(&[("run", "run00001")]),
        )),
        read(StepCall::unsent_writes(&own, &names(&[("tag", "ash")]))),
        read(StepCall::unsent_writes(&tree, &names(&[("tag", "ash")]))),
        read(StepCall::unsent_writes(&own, &[])),
    ];
    assert_eq!(
        writers,
        [
            r#"["g_first","g_second","g_third"]"#,
            r#"["g_first","g_second","g_third","g_guard"]"#,
            "[]",
            "[]",
            r#"["g_tree"]"#,
            "[]",
        ]
    );

    let queued = [
        read(StepCall::queued_commands(&own)),
        read(StepCall::queued_commands(&tree)),
    ];
    let start = r#"{"args":{"id":"run00001","join":false,"startedAt":5000},"name":"probe.start"}"#;
    let capture = r#"{"args":{},"name":"probe.capture"}"#;
    let again = r#"{"args":{"id":"run00002","join":false,"startedAt":6000},"name":"probe.start"}"#;
    assert_eq!(
        queued,
        [
            format!(
                r#"[{{"canSupersede":true,"command":{start},"gestureId":"g_start","isAdmitted":false}},{{"canSupersede":true,"command":{capture},"gestureId":"g_capture","isAdmitted":false}},{{"canSupersede":false,"command":{again},"gestureId":"g_sent","isAdmitted":false}}]"#
            ),
            "[]".to_string(),
        ]
    );

    // What is pending is every record an entry draws in the scope asked, by a write, a prediction or from another scope, whether it was sent or not.
    let pending = [
        read(StepCall::pending_records(&own)),
        read(StepCall::pending_records(&tree)),
    ];
    assert_eq!(
        pending,
        [
            r#"[["card","card0001"],["card","card0002"],["card","card0003"],["card","card0004"],["run","run00001"]]"#,
            r#"[["tag","ash"]]"#,
        ]
    );

    // A record is asked in three rounds: the replicas, the entries that draw it in its scope, then the other half of each of the six: the one that only names it is not among them. A scope's commands are asked as its whole view asks its queue: all nine entries that write it. So is what is pending, and no row is.
    let first_card = StepCall::unsent_writes(&own, &names(&cards[..1]));
    assert_eq!(
        rounds(&replica, &by_calls, &first_card),
        [
            vec!["a range of ReplicaMeta"],
            vec!["a search of OutboxEntry"],
            vec!["6 by key of OutboxEntry"],
        ]
    );
    assert_eq!(
        rounds(&replica, &by_calls, &StepCall::queued_commands(&own)),
        [
            vec!["a range of ReplicaMeta"],
            vec!["a search of OutboxEntry"],
            vec!["9 by key of OutboxEntry"],
        ]
    );
    assert_eq!(
        rounds(&replica, &by_calls, &StepCall::pending_records(&own)),
        rounds(&replica, &by_calls, &StepCall::queued_commands(&own)),
    );
}

// An older app keeps what a newer one queued under a type it does not know: no view draws that, so nothing is said to be pending under it.
#[test]
fn what_is_queued_under_a_type_the_registry_does_not_declare_is_not_pending() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let ready = r#""state":"ready","lineage":"anon""#;
    let ghost =
        r#"{"t":"ghost","id":"ghost001","f":{"title":["Old ghost","5000:0:r_aaaaaaaaaaaa"]}}"#;
    let deltas = format!(r#","d":[{},{ghost}]"#, card("card0001", "Big task"));
    let device = device(
        None,
        &[entry("g_save/0", "self/probe", 1, ready, &deltas, "")],
    );

    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device)).unwrap();
    let own = ScopeRef::new("self/probe").unwrap();
    let pending = host.query(&StepCall::pending_records(&own)).unwrap();
    assert_eq!(pending.into_string(), r#"[["card","card0001"]]"#);
}

// Once an account holds the replica nothing of its queue was never sent for good: it goes to the server, so a save replaces nothing, and is told so after the replicas alone, whatever the queue holds. A command says whether the server took it, and none may be superseded.
#[test]
fn signed_in_no_write_is_unsent_which_one_round_tells_and_a_command_says_whether_the_server_took_it()
 {
    let replica = Replica::new(load_probe_registry().unwrap());
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();
    let ready = r#""state":"ready","lineage":"John Doe""#;
    let acked = r#""state":"acked","lineage":"John Doe","n":1,"resultSeq":10,"resultEpoch":"ep-1""#;
    let start =
        r#","cmd":{"name":"probe.start","args":{"id":"run00001","startedAt":5000,"join":false}}"#;
    let again =
        r#","cmd":{"name":"probe.start","args":{"id":"run00002","startedAt":6000,"join":false}}"#;
    let outbox = [
        entry("g_took/0", "self/probe", 1, acked, start, ""),
        entry(
            "g_save/0",
            "self/probe",
            2,
            ready,
            &format!(r#","d":[{}]"#, card("card0001", "Big task")),
            "",
        ),
        entry("g_waits/0", "self/probe", 3, ready, again, ""),
    ];
    let device = device(Some("John Doe"), &outbox);
    let own = ScopeRef::new("self/probe").unwrap();

    let mut by_calls = MemoryHost::new(&replica);
    let mut through_the_door = DoorHost::new(&door);
    by_calls.request(&StepCall::seed_device(&device)).unwrap();
    through_the_door.request(&StepCall::seed_device(&device)).unwrap();

    let first_card = StepCall::unsent_writes(&own, &names(&[("card", "card0001")]));
    let commands = StepCall::queued_commands(&own);
    let read = [
        by_calls.query(&first_card).unwrap(),
        through_the_door.query(&first_card).unwrap(),
        by_calls.query(&commands).unwrap(),
        through_the_door.query(&commands).unwrap(),
    ];
    let start = r#"{"args":{"id":"run00001","join":false,"startedAt":5000},"name":"probe.start"}"#;
    let again = r#"{"args":{"id":"run00002","join":false,"startedAt":6000},"name":"probe.start"}"#;
    let queued = format!(
        r#"[{{"canSupersede":false,"command":{start},"gestureId":"g_took","isAdmitted":true}},{{"canSupersede":false,"command":{again},"gestureId":"g_waits","isAdmitted":false}}]"#
    );
    assert_eq!(
        read.map(Canonical::into_string),
        ["[]".to_string(), "[]".to_string(), queued.clone(), queued]
    );

    assert_eq!(
        rounds(&replica, &by_calls, &first_card),
        [vec!["a range of ReplicaMeta"]]
    );
}

// An entry of the queue that does not decode ends the reading that meets it, as it ends a view of its scope: its record is found by the record it draws, and nothing is answered past it. A name said twice is no list of names.
#[test]
fn an_entry_that_does_not_decode_ends_the_reading_that_meets_it_and_a_name_said_twice_is_a_fault_of_the_call()
 {
    let replica = Replica::new(load_probe_registry().unwrap());
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();
    let device = device(None, &queue("anon"));
    let own = ScopeRef::new("self/probe").unwrap();
    let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());

    let by_calls = MemoryHost::new(&replica);
    let mut through_the_door = DoorHost::new(&door);
    through_the_door.request(&StepCall::seed_device(&device)).unwrap();

    // The writing of the gesture that wrote the second card, torn in place: its key and what finds it stand.
    let [_, writing] = OutboxEntry::keys(&handle, &LocalId::parse("g_second/1").unwrap());
    let second_card = RecordId::new(&Json::String("card0002".into())).unwrap();
    let drawn = SearchKey::drawn(&handle, "card", &second_card, &own);
    let torn = ByteRecord::new(
        writing.bytes().to_vec(),
        br#"{"intent":"#.to_vec(),
        vec![drawn.bytes(Table::OutboxEntry)],
    );
    through_the_door.hold(Table::OutboxEntry, torn);

    let ended = [
        through_the_door.query(&StepCall::unsent_writes(
            &own,
            &names(&[("card", "card0002")]),
        )),
        through_the_door.query(&StepCall::unsent_writes(
            &own,
            &names(&[("card", "card0003")]),
        )),
    ];
    assert_eq!(
        ended,
        [
            Err(HostError::DoorCorrupt {
                table: "OutboxEntry".into(),
            }),
            Ok(Canonical::new(&Json::parse(br#"["g_guard"]"#).unwrap())),
        ]
    );

    let twice = names(&[("card", "card0001"), ("card", "card0001")]);
    let said_twice = [
        by_calls.query(&StepCall::unsent_writes(&own, &twice)),
        through_the_door.query(&StepCall::unsent_writes(&own, &twice)),
    ];
    assert_eq!(
        said_twice,
        [
            Err(HostError::Arguments(FrameFault::shape(
                "args.names",
                "each a type and an id, each once"
            ))),
            Err(HostError::DoorUnreadable {
                frame: 0,
                fault: "shape".into(),
                place: Some("args.names".into()),
            }),
        ]
    );
}
