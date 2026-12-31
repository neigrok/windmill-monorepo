use std::collections::BTreeSet;
use std::fs;

use sync_conformance::errors::HostError;
use sync_conformance::probe::{PROBE_REGISTRY, load_probe_registry};
use sync_conformance::replica::client_steps::{StepCall, StepHost, starting_actor};
use sync_conformance::replica::door_host::DoorHost;
use sync_conformance::replica::memory_host::MemoryHost;
use sync_core::declarations::registry::Registry;
use sync_core::id::{GestureId, ReplicaId, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::order_key::OrderKey;
use sync_replica::call::{Call, Request};
use sync_replica::clock::ClockReading;
use sync_replica::door::Door;
use sync_replica::errors::{Malformed, MalformedReason, Refusal};
use sync_replica::given::Given;
use sync_replica::model::confirmed_row::ConfirmedRow;
use sync_replica::model::cursor_rec::Tally;
use sync_replica::outcome::Decision;
use sync_replica::replica::Replica;
use sync_replica::store::body::Body;
use sync_replica::store::key::{Handle, KeyPart, RowSet, Table};
use sync_replica::store::slice::Slice;

// What the corpus pins of the ids, the places and the caps a gesture leaves to its scope no test here repeats. These hold what no claimed vector reaches: how few rows a label loads and that labels of one beginning load them once, what a host that draws too many bytes or too few hears, an id taken by a spent id, by a queued create and by a held one, the member a drop comes before where the list's rows do not stand where they are confirmed, the count a cap is held against and what grows it, a fold that keeps a text, a third change of one record, and which of two faults is said. One line they do not hold: no type of the probe declares two order fields, so a drop that read a member's place of another field than its anchor's would pass them.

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

// The rows a scope holds confirmed, as a part of the device, under the digest that sums them.
fn confirmed(registry: &Registry, scope: &str, rows: &[String]) -> String {
    let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
    let row_set = RowSet::new(handle, ScopeRef::new(scope).unwrap(), 0);
    let mut tally = Tally::new(0);
    for row in rows {
        let row = Json::parse(row.as_bytes()).unwrap();
        let row = ConfirmedRow::new(row_set.clone(), registry, &row).unwrap();
        tally = tally.confirmed(None, Some(&row));
    }

    format!(
        r#","confirmed":{{"{scope}":[{}]}},"cursors":{{"{scope}":{{"cursor":null,"digest":"{}","booted":true}}}}"#,
        rows.join(","),
        tally.digest()
    )
}

// A card of the probe as a row confirms it, at a place in the list of cards.
fn card(id: &str, ord: &str) -> String {
    format!(
        r#"{{"t":"card","id":"{id}","life":["alive","1000:0:r_aaaaaaaaaaaa"],"born":"1000:0:r_aaaaaaaaaaaa","f":{{"ord":["{ord}","1000:0:r_aaaaaaaaaaaa"]}},"seq":1,"rc":1000,"ru":1000}}"#
    )
}

// A commit of the corpus's step, asked by the host's first tab at 5000 on the device's clock, with the gesture ids minted and the random bytes drawn for it.
fn asked(host: &dyn StepHost, step: &str, minted: &[&str], drawn: &[u8]) -> StepCall {
    let binding = host.query(&StepCall::binding()).unwrap();
    let binding = Json::parse(binding.as_str().as_bytes()).unwrap();
    let step = Json::parse(step.as_bytes()).unwrap();
    let minted: Vec<GestureId> = minted.iter().map(|id| GestureId::new(id)).collect();

    let moment = ClockReading::new(5000, 1000, "first boot");
    StepCall::commit(&step, &binding, starting_actor(), moment, &minted, drawn)
}

// The deltas the last entry of the host's first replica writes: each record's id with the place it writes in the list of cards, where it writes one.
fn last_written(host: &dyn StepHost) -> Vec<(String, Option<String>)> {
    let device = host.query(&StepCall::device()).unwrap();
    let device = Json::parse(device.as_str().as_bytes()).unwrap();
    let replicas = device.get("replicas").and_then(Json::as_array).unwrap();
    let outbox = replicas[0].get("outbox").and_then(Json::as_array).unwrap();
    let deltas = outbox.last().and_then(|entry| entry.get("intent")?.get("d")?.as_array());

    let written = deltas.unwrap().iter().map(|delta| {
        let id = delta.get("id").and_then(Json::as_str).unwrap().to_string();
        let ord =
            delta.get("f").and_then(|fields| fields.get("ord")?.as_array()?.first()?.as_str());
        (id, ord.map(str::to_string))
    });
    written.collect()
}

// A tap on Add Step in a tree of many steps is the commonest act there is. The ids its label can derive begin as the label's stem does, so the rows and the spent ids that begin so are all it reads of its type.
#[test]
fn a_create_by_label_loads_the_rows_and_the_spent_ids_that_begin_as_its_label_does() {
    let registry = load_probe_registry().unwrap();
    let tag = |id: &str, life: &str| {
        format!(
            r#"{{"t":"tag","id":"{id}","life":["{life}","1000:0:r_aaaaaaaaaaaa"],"born":"1000:0:r_aaaaaaaaaaaa","f":{{"label":["Big task","1000:0:r_aaaaaaaaaaaa"]}},"seq":1,"rc":1000,"ru":1000}}"#
        )
    };
    let pines = (1..=200).map(|n| tag(&format!("pine-{n:03}"), "alive"));
    let oaks = [
        tag("oak", "alive"),
        tag("oak-2", "dead"),
        tag("oaken", "alive"),
    ];
    let rows: Vec<String> = pines.chain(oaks).collect();
    let spent = concat!(
        r#","spentIds":{"tree/b_00000001":[{"t":"tag","id":"oak-3","born":"800:0:r_aaaaaaaaaaaa"},"#,
        r#"{"t":"tag","id":"pine-201","born":"800:0:r_aaaaaaaaaaaa"}]}"#,
    );
    let parts = format!("{}{spent}", confirmed(&registry, "tree/b_00000001", &rows));

    let replica = Replica::new(registry);
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device(&parts))).unwrap();

    let created = r#"{"op":"commit","scope":"tree/b_00000001","changes":[{"op":"create","t":"tag","label":"Oak"}]}"#;
    let by_label = asked(&host, created, &["g_first"], &[]);
    let given = Given::new(
        Some(host.tab(starting_actor())),
        by_label.moment().cloned(),
        by_label.gesture_ids().map(<[GestureId]>::to_vec),
        by_label.draws().map(<[u8]>::to_vec),
    );
    let request = Request::decode(replica.registry(), by_label.name(), by_label.args(), given);
    let call = Call::new(request.unwrap());

    // Every body the store hands the decision, over all its loads, by the table it is of and the id its key ends with.
    let mut rows_loaded = BTreeSet::new();
    let mut spent_loaded = BTreeSet::new();
    let mut loaded = Slice::default();
    loop {
        match replica.decide(&call, loaded) {
            Decision::Lacks(lacks, read) => {
                let answered: Vec<_> =
                    lacks.rows().iter().map(|row| host.store().load(row).unwrap()).collect();
                for body in answered.iter().flat_map(|answered| answered.bodies()) {
                    let id = body.key().parts().last().map(KeyPart::name).unwrap();
                    if body.key().table() == Table::ConfirmedRow {
                        rows_loaded.insert(id.clone());
                    }
                    if body.key().table() == Table::SpentId {
                        spent_loaded.insert(id);
                    }
                }
                loaded = read.with(answered);
            }
            Decision::Decided(_) => break,
            Decision::Refused(_) | Decision::Forgets(_) | Decision::Corrupt(_) => {
                panic!("the gesture is one its store takes")
            }
        }
    }
    host.request(&by_label).unwrap();

    // Three rows of 203 and one spent id of two. The id is the first of the label's that none of them holds, the dead tag's row among them.
    assert_eq!(
        rows_loaded.into_iter().collect::<Vec<String>>(),
        [r#""oak""#, r#""oak-2""#, r#""oaken""#]
    );
    assert_eq!(
        spent_loaded.into_iter().collect::<Vec<String>>(),
        [r#""oak-3""#]
    );
    assert_eq!(last_written(&host), [("oak-4".to_string(), None)]);

    // The ids that begin so are asked for with the records the gesture names, so the label costs no load of its own.
    assert_eq!(host.most_rounds().get("commit"), Some(&2));
}

// A gesture of several labels reads one range of rows for each stem, and each label is held to the rows of its own. Two stems of which one begins as the other read ranges that overlap: the row both bring is one record.
#[test]
fn each_label_of_a_gesture_takes_the_first_id_that_no_row_of_its_own_stem_holds() {
    let registry = load_probe_registry().unwrap();
    let tag = |id: &str| {
        format!(
            r#"{{"t":"tag","id":"{id}","life":["alive","1000:0:r_aaaaaaaaaaaa"],"born":"1000:0:r_aaaaaaaaaaaa","f":{{"label":["Big task","1000:0:r_aaaaaaaaaaaa"]}},"seq":1,"rc":1000,"ru":1000}}"#
        )
    };
    let rows = [tag("oak"), tag("pine"), tag("pine-2"), tag("pine-x")];
    let parts = confirmed(&registry, "tree/b_00000001", &rows);

    let replica = Replica::new(registry);
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device(&parts))).unwrap();

    let created = concat!(
        r#"{"op":"commit","scope":"tree/b_00000001","opts":{"atomic":true},"changes":["#,
        r#"{"op":"create","t":"tag","label":"Pine"},{"op":"create","t":"tag","label":"Oak"},"#,
        r#"{"op":"create","t":"tag","label":"Pine x"}]}"#,
    );
    let by_labels = asked(&host, created, &["g_first"], &[]);
    host.request(&by_labels).unwrap();

    let ids: Vec<String> = last_written(&host).into_iter().map(|(id, _)| id).collect();
    assert_eq!(ids, ["pine-3", "oak-2", "pine-x-2"]);
}

// A title with no Latin letter or digit derives its id from its type's fallback. So in a tree whose titles are Russian, Bengali or Chinese every label shares one beginning, and what begins so is every id the fallback gave. A gesture of many such labels reads that range once: the store hands each row and each spent id that begins so once, in the loads one label takes.
#[test]
fn labels_that_share_a_beginning_read_its_rows_and_its_spent_ids_once() {
    let registry = load_probe_registry().unwrap();
    let tag = |id: &str| {
        format!(
            r#"{{"t":"tag","id":"{id}","life":["alive","1000:0:r_aaaaaaaaaaaa"],"born":"1000:0:r_aaaaaaaaaaaa","f":{{"label":["Big task","1000:0:r_aaaaaaaaaaaa"]}},"seq":1,"rc":1000,"ru":1000}}"#
        )
    };
    // Forty tags the fallback named and one a label named, and five spent ids of the fallback's.
    let numbered = (2..=40).map(|n| tag(&format!("tag-{n}")));
    let rows: Vec<String> = [tag("oak"), tag("tag")].into_iter().chain(numbered).collect();
    let spent =
        (41..=45).map(|n| format!(r#"{{"t":"tag","id":"tag-{n}","born":"800:0:r_aaaaaaaaaaaa"}}"#));
    let spent = format!(
        r#","spentIds":{{"tree/b_00000001":[{}]}}"#,
        spent.collect::<Vec<String>>().join(",")
    );
    let parts = format!("{}{spent}", confirmed(&registry, "tree/b_00000001", &rows));

    let replica = Replica::new(registry);
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device(&parts))).unwrap();

    let titles = ["Шаг", "Ещё шаг", "ধাপ", "আরেক ধাপ", "步骤", "下一步"];
    let creates = titles.map(|title| format!(r#"{{"op":"create","t":"tag","label":"{title}"}}"#));
    let pasted = format!(
        r#"{{"op":"commit","scope":"tree/b_00000001","opts":{{"atomic":true}},"changes":[{}]}}"#,
        creates.join(",")
    );
    let by_labels = asked(&host, &pasted, &["g_first"], &[]);
    let given = Given::new(
        Some(host.tab(starting_actor())),
        by_labels.moment().cloned(),
        by_labels.gesture_ids().map(<[GestureId]>::to_vec),
        by_labels.draws().map(<[u8]>::to_vec),
    );
    let request = Request::decode(
        replica.registry(),
        by_labels.name(),
        by_labels.args(),
        given,
    );
    let call = Call::new(request.unwrap());

    // How many bodies of each table the store hands the decision, over all its loads: a body handed twice counts twice.
    let mut rows_handed = 0;
    let mut spent_handed = 0;
    let mut loaded = Slice::default();
    loop {
        match replica.decide(&call, loaded) {
            Decision::Lacks(lacks, read) => {
                let answered: Vec<_> =
                    lacks.rows().iter().map(|row| host.store().load(row).unwrap()).collect();
                let handed = || answered.iter().flat_map(|answered| answered.bodies());
                rows_handed +=
                    handed().filter(|body| body.key().table() == Table::ConfirmedRow).count();
                spent_handed +=
                    handed().filter(|body| body.key().table() == Table::SpentId).count();
                loaded = read.with(answered);
            }
            Decision::Decided(_) => break,
            Decision::Refused(_) | Decision::Forgets(_) | Decision::Corrupt(_) => {
                panic!("the gesture is one its store takes")
            }
        }
    }
    host.request(&by_labels).unwrap();

    // Forty rows of forty-one and the five spent ids, once each, whatever the six labels are. Each label takes the first number that is free after the one before it.
    assert_eq!((rows_handed, spent_handed), (40, 5));
    let ids: Vec<String> = last_written(&host).into_iter().map(|(id, _)| id).collect();
    assert_eq!(
        ids,
        ["tag-46", "tag-47", "tag-48", "tag-49", "tag-50", "tag-51"]
    );
    assert_eq!(host.most_rounds().get("commit"), Some(&2));
}

// A commit's loads follow what it reads and never how much. Two bring the records it names. An id it mints is found free in a load of its own once those are in, so a gesture that names nothing has it in its second. A drop below a record asks for the places past that record, and where a member stands there, for what is queued for that member.
#[test]
fn a_commit_loads_once_more_for_an_id_it_mints_and_for_each_step_to_the_member_past_its_anchor() {
    let registry = load_probe_registry().unwrap();
    let rows = [card("card0001", "a0"), card("card0002", "a1")];
    let parts = confirmed(&registry, "self/probe", &rows);
    let replica = Replica::new(registry);
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();

    let created = |said: &str| {
        format!(
            r#"{{"op":"commit","scope":"self/probe","changes":[{{"op":"create","t":"card"{said}}}]}}"#
        )
    };
    let named = r#","id":"card0003""#;
    let below_the_last = r#","anchor":{"field":"ord","below":"card0002"}"#;
    let below_the_first = r#","anchor":{"field":"ord","below":"card0001"}"#;
    let kinds = [
        created(named),
        created(""),
        created(&format!("{named}{below_the_last}")),
        created(&format!("{named}{below_the_first}")),
        created(below_the_first),
    ];

    let loads = kinds.map(|kind| {
        let mut by_calls = MemoryHost::new(&replica);
        let mut through_the_door = DoorHost::new(&door);
        let hosts: [&mut dyn StepHost; 2] = [&mut by_calls, &mut through_the_door];
        for host in hosts {
            host.request(&StepCall::seed_device(&device(&parts))).unwrap();
            host.request(&asked(host, &kind, &["g_first"], &[36; 16])).unwrap();
        }

        [
            by_calls.most_rounds().get("commit").copied(),
            through_the_door.most_rounds().get("commit").copied(),
        ]
    });

    // A named card, a minted one, a named one below the last card, below the first, and a minted one below the first.
    assert_eq!(
        loads,
        [
            [Some(2), Some(2)],
            [Some(2), Some(2)],
            [Some(3), Some(3)],
            [Some(4), Some(4)],
            [Some(5), Some(5)],
        ]
    );
}

// A host draws its bytes before it knows how many a gesture takes. One that draws more than are read is not at fault. One that draws fewer hears how many are wanted in all, each time it comes with too few, and its call ends each time.
#[test]
fn a_host_that_draws_more_bytes_than_a_mint_reads_is_heard_and_one_that_draws_fewer_is_asked_again()
{
    let replica = Replica::new(load_probe_registry().unwrap());
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();
    let mut by_calls = MemoryHost::new(&replica);
    let mut through_the_door = DoorHost::new(&door);
    let hosts: [&mut dyn StepHost; 2] = [&mut by_calls, &mut through_the_door];

    let a_card = r#"{"op":"commit","scope":"self/probe","changes":[{"op":"create","t":"card"}]}"#;
    let a_run = r#"{"op":"commit","scope":"self/probe","changes":[{"op":"create","t":"run"}]}"#;
    for host in hosts {
        host.request(&StepCall::seed_device(&device(""))).unwrap();

        // An id of the probe is 16 of 62 symbols, of which the 37th is `a`: the first 16 of 100 bytes are read.
        host.request(&asked(host, a_card, &["g_first"], &[36; 100])).unwrap();
        assert_eq!(last_written(host), [("aaaaaaaaaaaaaaaa".to_string(), None)]);

        // Of 256 bytes 8 choose no symbol of 62, so 16 symbols ask 66: twice the 17 they take on average, and 32. With the bytes it was given that is what the call wants in all.
        let with_none = host.request(&asked(host, a_run, &["g_second"], &[])).unwrap_err();
        let with_five = host.request(&asked(host, a_run, &["g_second"], &[37; 5])).unwrap_err();
        assert_eq!(
            [with_none, with_five],
            [
                HostError::LacksDraws {
                    call: "commit",
                    draws: 66,
                },
                HostError::LacksDraws {
                    call: "commit",
                    draws: 71,
                },
            ]
        );

        // Sixteen bytes that each choose a symbol are enough, though fewer than it asked for.
        host.request(&asked(host, a_run, &["g_second"], &[37; 16])).unwrap();
        assert_eq!(last_written(host), [("bbbbbbbbbbbbbbbb".to_string(), None)]);
    }
}

// The corpus holds a minted id that a record of the views takes. A spent id takes one too, and so does a create that is queued, and each is minted again of the bytes that follow.
#[test]
fn a_minted_id_that_a_spent_id_or_a_queued_create_holds_is_minted_again() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&replica);
    let spent = r#","spentIds":{"self/probe":[{"t":"run","id":"aaaaaaaaaaaaaaaa","born":"800:0:r_aaaaaaaaaaaa"}]}"#;
    host.request(&StepCall::seed_device(&device(spent))).unwrap();

    let queued = r#"{"op":"commit","scope":"self/probe","changes":[{"op":"create","t":"run","id":"bbbbbbbbbbbbbbbb"}]}"#;
    host.request(&asked(&host, queued, &["g_first"], &[])).unwrap();

    let minted = r#"{"op":"commit","scope":"self/probe","changes":[{"op":"create","t":"run"}]}"#;
    let drawn = [[36; 16], [37; 16], [38; 16]].concat();
    host.request(&asked(&host, minted, &["g_second"], &drawn)).unwrap();

    assert_eq!(
        last_written(&host),
        [("cccccccccccccccc".to_string(), None)]
    );
}

// A create that is held is no part of what is stored, and its id is taken all the same: an id is free where nothing is drawn under it. A label passes over an id that a held create alone holds, and bytes that mint such an id are minted again.
#[test]
fn an_id_that_a_held_create_alone_holds_is_passed_over_by_a_label_and_minted_again() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device(""))).unwrap();
    let held = |scope: &str, type_name: &str, id: &str| {
        format!(
            r#"{{"op":"commit","scope":"{scope}","opts":{{"hold":true}},"changes":[{{"op":"create","t":"{type_name}","id":"{id}"}}]}}"#
        )
    };

    let held_tag = held("tree/b_00000001", "tag", "oak");
    host.request(&asked(&host, &held_tag, &["g_first"], &[])).unwrap();
    let by_label = r#"{"op":"commit","scope":"tree/b_00000001","changes":[{"op":"create","t":"tag","label":"Oak"}]}"#;
    host.request(&asked(&host, by_label, &["g_second"], &[])).unwrap();
    let labelled = last_written(&host);

    let held_run = held("self/probe", "run", "aaaaaaaaaaaaaaaa");
    host.request(&asked(&host, &held_run, &["g_third"], &[])).unwrap();
    let by_bytes = r#"{"op":"commit","scope":"self/probe","changes":[{"op":"create","t":"run"}]}"#;
    let drawn = [[36; 16], [37; 16]].concat();
    host.request(&asked(&host, by_bytes, &["g_fourth"], &drawn)).unwrap();
    let minted = last_written(&host);

    assert_eq!(labelled, [("oak-2".to_string(), None)]);
    assert_eq!(minted, [("bbbbbbbbbbbbbbbb".to_string(), None)]);
}

// A list's rows do not all stand where they are confirmed: a queued move took one elsewhere, a queued delete took others out, and a delete that is held took none out of what is stored. A record is dropped before the first member that stands past its anchor in what is stored, however many rows lie between, and though only the queue holds that member there. And a record whose delete is held is one to drop below still, at the place it is stored at.
#[test]
fn a_record_is_dropped_before_the_first_member_that_stands_past_its_anchor_in_what_is_stored() {
    let registry = load_probe_registry().unwrap();
    let places = [
        ("card0001", "a0"),
        ("card0002", "a01"),
        ("card0003", "a02"),
        ("card0004", "a03"),
        ("card0005", "a04"),
        ("card0006", "a05"),
        ("card0007", "a07"),
        ("card0008", "a08"),
        ("card0009", "a1"),
        ("card0010", "a2"),
    ];
    let rows: Vec<String> = places.iter().map(|(id, ord)| card(id, ord)).collect();
    let parts = confirmed(&registry, "self/probe", &rows);

    let replica = Replica::new(registry);
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device(&parts))).unwrap();
    let commit = |changes: &str, opts: &str| {
        format!(r#"{{"op":"commit","scope":"self/probe","changes":[{changes}],"opts":{opts}}}"#)
    };
    let moved = |id: &str, below: &str| {
        let anchor = format!(r#"{{"field":"ord","below":"{below}"}}"#);
        let change = format!(r#"{{"op":"move","t":"card","id":"{id}","anchor":{anchor}}}"#);
        commit(&change, "{}")
    };
    let deleted = |id: &str| format!(r#"{{"op":"delete","t":"card","id":"{id}"}}"#);

    // The second card goes to the end, the third, fourth and fifth are deleted, and the seventh is deleted under a hold.
    let to_the_end = asked(&host, &moved("card0002", "card0010"), &["g_first"], &[]);
    host.request(&to_the_end).unwrap();
    let three_gone = ["card0003", "card0004", "card0005"].map(deleted).join(",");
    let three_gone = asked(&host, &commit(&three_gone, "{}"), &["g_second"], &[]);
    host.request(&three_gone).unwrap();
    let held = commit(&deleted("card0007"), r#"{"hold":true}"#);
    host.request(&asked(&host, &held, &["g_third"], &[])).unwrap();

    // Below the first card the four rows that follow it stand nowhere near: the first that stands is the sixth, in a second round of rows.
    let below_the_first = asked(&host, &moved("card0010", "card0001"), &["g_fourth"], &[]);
    host.request(&below_the_first).unwrap();
    let below_the_first = last_written(&host);

    // Below the sixth card the seventh still stands in what is stored, where its delete is held, though no screen draws it.
    let below_the_sixth = asked(&host, &moved("card0009", "card0006"), &["g_fifth"], &[]);
    host.request(&below_the_sixth).unwrap();
    let below_the_sixth = last_written(&host);

    // The second card is placed after the eighth by its key. No row past the eighth stands there by now, so the queue alone tells that the second follows it.
    let placed = r#"{"op":"update","t":"card","id":"card0002","f":{"ord":"a09"}}"#;
    host.request(&asked(&host, &commit(placed, "{}"), &["g_sixth"], &[])).unwrap();
    let below_the_eighth = asked(&host, &moved("card0006", "card0008"), &["g_seventh"], &[]);
    host.request(&below_the_eighth).unwrap();
    let below_the_eighth = last_written(&host);

    // The first card is dropped below the seventh, which no screen draws while its delete is held: the seventh stands in what is stored, and the first follows it there, before the eighth.
    let below_the_seventh = asked(&host, &moved("card0001", "card0007"), &["g_eighth"], &[]);
    host.request(&below_the_seventh).unwrap();
    let below_the_seventh = last_written(&host);

    let key = |text: &str| OrderKey::new(text).unwrap();
    let between = |lower: &str, upper: &str| {
        let dropped = OrderKey::between(Some(&key(lower)), Some(&key(upper))).unwrap();
        Some(dropped.as_str().to_string())
    };
    assert_eq!(
        [
            below_the_first,
            below_the_sixth,
            below_the_eighth,
            below_the_seventh
        ],
        [
            [("card0010".to_string(), between("a0", "a05"))],
            [("card0009".to_string(), between("a05", "a07"))],
            [("card0006".to_string(), between("a08", "a09"))],
            [("card0001".to_string(), between("a07", "a08"))],
        ]
    );
}

// Three members a drop must not take for the one it comes before: the record itself where it follows its anchor, a member that a queued write set at the anchor's own key, and the member past the place its anchor is stored at where a held move draws the anchor elsewhere.
#[test]
fn a_drop_passes_over_itself_and_a_member_at_its_anchors_key_and_follows_its_anchor_as_drawn() {
    let registry = load_probe_registry().unwrap();
    let places = [
        ("card0001", "a0"),
        ("card0002", "a0G"),
        ("card0003", "a1"),
        ("card0004", "a6"),
    ];
    let rows: Vec<String> = places.iter().map(|(id, ord)| card(id, ord)).collect();
    let parts = confirmed(&registry, "self/probe", &rows);
    let replica = Replica::new(registry);

    let commit = |change: &str, opts: &str| {
        format!(r#"{{"op":"commit","scope":"self/probe","changes":[{change}],"opts":{opts}}}"#)
    };
    let moved = |id: &str, below: &str, opts: &str| {
        let anchor = format!(r#"{{"field":"ord","below":"{below}"}}"#);
        let change = format!(r#"{{"op":"move","t":"card","id":"{id}","anchor":{anchor}}}"#);
        commit(&change, opts)
    };

    // The second card follows the first, and is dropped below it: the third is the member it comes before, and not itself.
    let mut where_it_stands = MemoryHost::new(&replica);
    where_it_stands.request(&StepCall::seed_device(&device(&parts))).unwrap();
    let below_the_first = moved("card0002", "card0001", "{}");
    let dropped = asked(&where_it_stands, &below_the_first, &["g_first"], &[]);
    where_it_stands.request(&dropped).unwrap();

    // The second card is set at the first one's own key, and the fourth is dropped below the first: the second is not past the first, and the third is.
    let mut at_one_key = MemoryHost::new(&replica);
    at_one_key.request(&StepCall::seed_device(&device(&parts))).unwrap();
    let tied = commit(
        r#"{"op":"update","t":"card","id":"card0002","f":{"ord":"a0"}}"#,
        "{}",
    );
    let set = asked(&at_one_key, &tied, &["g_first"], &[]);
    at_one_key.request(&set).unwrap();
    let below_the_first = moved("card0004", "card0001", "{}");
    let dropped = asked(&at_one_key, &below_the_first, &["g_second"], &[]);
    at_one_key.request(&dropped).unwrap();

    // The first card is moved below the third under a hold, so it is drawn there and stored where it was. The second is dropped below it as it is drawn, before the fourth.
    let mut held_elsewhere = MemoryHost::new(&replica);
    held_elsewhere.request(&StepCall::seed_device(&device(&parts))).unwrap();
    let held = moved("card0001", "card0003", r#"{"hold":true}"#);
    let held = asked(&held_elsewhere, &held, &["g_first"], &[]);
    held_elsewhere.request(&held).unwrap();
    let below_the_first = moved("card0002", "card0001", "{}");
    let dropped = asked(&held_elsewhere, &below_the_first, &["g_second"], &[]);
    held_elsewhere.request(&dropped).unwrap();

    let key = |text: &str| OrderKey::new(text).unwrap();
    let between = |lower: &OrderKey, upper: &str| {
        let dropped = OrderKey::between(Some(lower), Some(&key(upper))).unwrap();
        Some(dropped.as_str().to_string())
    };
    let first = key("a0");
    let drawn_below_the_third = OrderKey::between(Some(&key("a1")), Some(&key("a6"))).unwrap();
    assert_eq!(
        [
            last_written(&where_it_stands),
            last_written(&at_one_key),
            last_written(&held_elsewhere),
        ],
        [
            [("card0002".to_string(), between(&first, "a1"))],
            [("card0004".to_string(), between(&first, "a1"))],
            [(
                "card0002".to_string(),
                between(&drawn_below_the_third, "a6")
            )],
        ]
    );
}

// A cap is held against what is stored, which no decision counts: the scope's cursor counts the confirmed rows, and what is queued sets that right. A queued create takes a slot, a queued delete frees one before the server has it, and a delete that is held frees none. A gesture that is refused takes no id, and of two types past their caps the one it writes first is said. The probe caps its cards alone: here a run is capped too, at one.
#[test]
fn a_cap_is_held_against_the_cursors_count_set_right_by_what_is_queued() {
    let probe = fs::read_to_string(PROBE_REGISTRY).unwrap();
    let one_run = probe.replacen(r#""type": "run","#, r#""type": "run", "cap": 1,"#, 1);
    let registry = Registry::load(&Json::parse(one_run.as_bytes()).unwrap()).unwrap();
    let rows = [card("card0001", "a0"), card("card0002", "a1")];
    let parts = confirmed(&registry, "self/probe", &rows);

    let replica = Replica::new(registry);
    let door = Door::new(one_run.as_bytes()).unwrap();
    let mut by_calls = MemoryHost::new(&replica);
    let mut through_the_door = DoorHost::new(&door);
    let hosts: [&mut dyn StepHost; 2] = [&mut by_calls, &mut through_the_door];

    let commit = |changes: &str, opts: &str| {
        format!(r#"{{"op":"commit","scope":"self/probe","changes":[{changes}],"opts":{opts}}}"#)
    };
    let created =
        |type_name: &str, id: &str| format!(r#"{{"op":"create","t":"{type_name}","id":"{id}"}}"#);
    let deleted = |id: &str| format!(r#"{{"op":"delete","t":"card","id":"{id}"}}"#);
    for host in hosts {
        host.request(&StepCall::seed_device(&device(&parts))).unwrap();

        // Two cards are confirmed and three is the cap: beside a board that is queued, which is no card, a third fits, and a fourth does not while the third is queued. It is refused before its host mints it an id.
        let a_board = commit(&created("board", "b_00000001"), "{}");
        host.request(&asked(host, &a_board, &["g_board"], &[])).unwrap();
        let third = commit(&created("card", "card0003"), "{}");
        let third = host.request(&asked(host, &third, &["g_first"], &[])).unwrap();
        let fourth = commit(&created("card", "card0004"), "{}");
        let while_three = host.request(&asked(host, &fourth, &[], &[])).unwrap();

        // A delete that is queued frees its slot, and one that is held frees none.
        let freed = commit(&deleted("card0001"), "{}");
        host.request(&asked(host, &freed, &["g_second"], &[])).unwrap();
        let after_a_delete = host.request(&asked(host, &fourth, &["g_third"], &[])).unwrap();
        let held = commit(&deleted("card0002"), r#"{"hold":true}"#);
        host.request(&asked(host, &held, &["g_fourth"], &[])).unwrap();
        let fifth = commit(&created("card", "card0005"), "{}");
        let after_a_held_delete = host.request(&asked(host, &fifth, &[], &[])).unwrap();

        // Two runs are one too many and a fifth card is too: the type the gesture writes first is the one said.
        let two_runs = [created("run", "run00001"), created("run", "run00002")].join(",");
        let a_card = created("card", "card0005");
        let runs_first = commit(&format!("{two_runs},{a_card}"), "{}");
        let runs_first = host.request(&asked(host, &runs_first, &[], &[])).unwrap();
        let card_first = commit(&format!("{a_card},{two_runs}"), "{}");
        let card_first = host.request(&asked(host, &card_first, &[], &[])).unwrap();

        let answers = [
            third,
            while_three,
            after_a_delete,
            after_a_held_delete,
            runs_first,
            card_first,
        ];
        assert_eq!(
            answers.map(|answer| answer.into_string()),
            [
                r#"{"localIds":["g_first/0"],"retired":[],"stamp":"5000:1:r_aaaaaaaaaaaa"}"#,
                r#"{"detail":{"cap":3,"type":"card"},"refused":"cap"}"#,
                r#"{"localIds":["g_third/0"],"retired":[],"stamp":"5000:3:r_aaaaaaaaaaaa"}"#,
                r#"{"detail":{"cap":3,"type":"card"},"refused":"cap"}"#,
                r#"{"detail":{"cap":1,"type":"run"},"refused":"cap"}"#,
                r#"{"detail":{"cap":3,"type":"card"},"refused":"cap"}"#,
            ]
        );
    }
}

// Far under a cap the queue's index says enough: beside forty cards that are queued one more is a card of a hundred at most, and of the forty entries none is read whole. The one standing handed is the last, whose order the gesture's follows.
#[test]
fn a_commit_far_under_its_cap_reads_no_entry_that_is_queued() {
    let probe = fs::read_to_string(PROBE_REGISTRY).unwrap();
    let a_hundred = probe.replacen(r#""cap": 3,"#, r#""cap": 100,"#, 1);
    let registry = Registry::load(&Json::parse(a_hundred.as_bytes()).unwrap()).unwrap();
    let parts = confirmed(&registry, "self/probe", &[]);
    let replica = Replica::new(registry);
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device(&parts))).unwrap();

    let created = |n: usize| {
        format!(
            r#"{{"op":"commit","scope":"self/probe","changes":[{{"op":"create","t":"card","id":"card{n:04}"}}]}}"#
        )
    };
    for n in 1..=40 {
        host.request(&asked(&host, &created(n), &[&format!("g_{n}")], &[])).unwrap();
    }

    let one_more = asked(&host, &created(41), &["g_41"], &[]);
    let given = Given::new(
        Some(host.tab(starting_actor())),
        one_more.moment().cloned(),
        one_more.gesture_ids().map(<[GestureId]>::to_vec),
        one_more.draws().map(<[u8]>::to_vec),
    );
    let request = Request::decode(replica.registry(), one_more.name(), one_more.args(), given);
    let call = Call::new(request.unwrap());

    let mut standings = Vec::new();
    let mut loaded = Slice::default();
    while let Decision::Lacks(lacks, read) = replica.decide(&call, loaded) {
        let answered: Vec<_> =
            lacks.rows().iter().map(|row| host.store().load(row).unwrap()).collect();
        let handed = answered.iter().flat_map(|answered| answered.bodies()).map(Body::key);
        let halves = handed.filter(|key| key.table() == Table::OutboxEntry);
        standings.extend(
            halves
                .filter(|key| key.parts().last() == Some(&KeyPart::text("standing")))
                .map(|key| key.text(1, "a local id").unwrap().into_owned()),
        );
        loaded = read.with(answered);
    }

    assert_eq!(standings, ["g_40/0"]);
}

// The corpus grows a capped type by a create alone. A put that leaves a record present, a revive and a write of a record without a life bring a record to show as well, and each is held to its type's cap. Here a day, a tag and a mark are capped too, at one.
#[test]
fn a_cap_holds_a_record_that_a_put_a_revive_or_a_write_brings_to_show() {
    let probe = fs::read_to_string(PROBE_REGISTRY).unwrap();
    let of_a_day = r#""idPattern": "^[0-9]{4}-[0-9]{2}-[0-9]{2}$","#;
    let of_a_tag = r#""derive": { "fallback": "tag" },"#;
    let of_a_mark = r#""key": { "ref": "tag" },"#;
    let capped = probe
        .replacen(of_a_day, &format!(r#"{of_a_day} "cap": 1,"#), 1)
        .replacen(of_a_tag, &format!(r#"{of_a_tag} "cap": 1,"#), 1)
        .replacen(of_a_mark, &format!(r#"{of_a_mark} "cap": 1,"#), 1);
    let registry = Registry::load(&Json::parse(capped.as_bytes()).unwrap()).unwrap();

    // One tag is alive and one is dead, which its row keeps.
    let tag = |id: &str, life: &str| {
        format!(
            r#"{{"t":"tag","id":"{id}","life":["{life}","1000:0:r_aaaaaaaaaaaa"],"born":"1000:0:r_aaaaaaaaaaaa","f":{{"label":["Big task","1000:0:r_aaaaaaaaaaaa"]}},"seq":1,"rc":1000,"ru":1000}}"#
        )
    };
    let rows = [tag("ash", "alive"), tag("oak", "dead")];
    let parts = confirmed(&registry, "tree/b_00000001", &rows);

    let replica = Replica::new(registry);
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device(&parts))).unwrap();
    let commit = |scope: &str, change: &str| {
        format!(r#"{{"op":"commit","scope":"{scope}","changes":[{change}]}}"#)
    };

    // A day is put and a mark is written while none stands, and each fits.
    let a_day = r#"{"op":"put","t":"day","id":"2025-01-30","f":{"score":10}}"#;
    let a_day = commit("self/probe", a_day);
    host.request(&asked(&host, &a_day, &["g_first"], &[])).unwrap();
    let a_mark = r#"{"op":"write","t":"mark","id":"ash","f":{"done":true}}"#;
    let a_mark = commit("self/overlay/b_00000001", a_mark);
    host.request(&asked(&host, &a_mark, &["g_second"], &[])).unwrap();

    // A second of each does not, and neither does the dead tag brought back beside the one alive.
    let second_day = r#"{"op":"put","t":"day","id":"2025-01-31","f":{"score":10}}"#;
    let second_day = commit("self/probe", second_day);
    let second_day = host.request(&asked(&host, &second_day, &[], &[])).unwrap();
    let second_mark = r#"{"op":"write","t":"mark","id":"oak","f":{"done":true}}"#;
    let second_mark = commit("self/overlay/b_00000001", second_mark);
    let second_mark = host.request(&asked(&host, &second_mark, &[], &[])).unwrap();
    let revived = commit("tree/b_00000001", r#"{"op":"revive","t":"tag","id":"oak"}"#);
    let revived = host.request(&asked(&host, &revived, &[], &[])).unwrap();

    let refused = [second_day, second_mark, revived];
    assert_eq!(
        refused.map(|answer| answer.into_string()),
        [
            r#"{"detail":{"cap":1,"type":"day"},"refused":"cap"}"#,
            r#"{"detail":{"cap":1,"type":"mark"},"refused":"cap"}"#,
            r#"{"detail":{"cap":1,"type":"tag"},"refused":"cap"}"#,
        ]
    );
}

// The cursor counts the rows a view shows, so a dead row was never counted. Where the queue revives one, the record counts once: it is not taken off the cursor's count as a row that was counted. Here tags are capped at two.
#[test]
fn a_dead_row_that_the_queue_revives_counts_once_against_its_types_cap() {
    let probe = fs::read_to_string(PROBE_REGISTRY).unwrap();
    let of_a_tag = r#""derive": { "fallback": "tag" },"#;
    let capped = probe.replacen(of_a_tag, &format!(r#"{of_a_tag} "cap": 2,"#), 1);
    let registry = Registry::load(&Json::parse(capped.as_bytes()).unwrap()).unwrap();

    let tag = |id: &str, life: &str| {
        format!(
            r#"{{"t":"tag","id":"{id}","life":["{life}","1000:0:r_aaaaaaaaaaaa"],"born":"1000:0:r_aaaaaaaaaaaa","f":{{"label":["Big task","1000:0:r_aaaaaaaaaaaa"]}},"seq":1,"rc":1000,"ru":1000}}"#
        )
    };
    let rows = [tag("ash", "alive"), tag("oak", "dead")];
    let parts = confirmed(&registry, "tree/b_00000001", &rows);

    let replica = Replica::new(registry);
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device(&parts))).unwrap();
    let commit = |change: &str| {
        format!(r#"{{"op":"commit","scope":"tree/b_00000001","changes":[{change}]}}"#)
    };

    // The dead tag is brought back beside the one alive, which fills the cap, and a third has no slot.
    let revived = commit(r#"{"op":"revive","t":"tag","id":"oak"}"#);
    let revived = host.request(&asked(&host, &revived, &["g_first"], &[])).unwrap();
    let third = commit(r#"{"op":"create","t":"tag","id":"elm"}"#);
    let third = host.request(&asked(&host, &third, &[], &[])).unwrap();

    assert_eq!(
        [revived, third].map(|answer| answer.into_string()),
        [
            r#"{"localIds":["g_first/0"],"retired":[],"stamp":"5000:0:r_aaaaaaaaaaaa"}"#,
            r#"{"detail":{"cap":2,"type":"tag"},"refused":"cap"}"#,
        ]
    );
}

// A gesture grows a capped type by the records it brings to show less those it takes from showing, each judged by what is stored. One queued entry that creates two records took two slots. A swap at the cap grows nothing, and neither does a gesture that hides more than it shows. A day whose delete is held still shows in what is stored, so putting it again grows nothing, though nothing is drawn of it. Here days are capped at one.
#[test]
fn a_gesture_grows_a_capped_type_by_what_it_shows_less_what_it_hides_in_what_is_stored() {
    let probe = fs::read_to_string(PROBE_REGISTRY).unwrap();
    let of_a_day = r#""idPattern": "^[0-9]{4}-[0-9]{2}-[0-9]{2}$","#;
    let capped = probe.replacen(of_a_day, &format!(r#"{of_a_day} "cap": 1,"#), 1);
    let registry = Registry::load(&Json::parse(capped.as_bytes()).unwrap()).unwrap();

    let a_day = r#"{"t":"day","id":"2025-01-30","life":["alive","1000:0:r_aaaaaaaaaaaa"],"f":{"score":[10,"1000:0:r_aaaaaaaaaaaa"]},"seq":1,"rc":1000,"ru":1000}"#;
    let rows = [card("card0001", "a0"), a_day.to_string()];
    let parts = confirmed(&registry, "self/probe", &rows);

    let replica = Replica::new(registry);
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device(&parts))).unwrap();
    let commit = |changes: &[String], opts: &str| {
        format!(
            r#"{{"op":"commit","scope":"self/probe","changes":[{}],"opts":{opts}}}"#,
            changes.join(",")
        )
    };
    let created = |id: &str| format!(r#"{{"op":"create","t":"card","id":"{id}"}}"#);
    let deleted = |id: &str| format!(r#"{{"op":"delete","t":"card","id":"{id}"}}"#);

    // One card is confirmed and three is the cap. One entry creates two more, and a fourth card has no slot.
    let two_more = commit(
        &[created("card0002"), created("card0003")],
        r#"{"atomic":true}"#,
    );
    let two_more = host.request(&asked(&host, &two_more, &["g_first"], &[])).unwrap();
    let fourth = commit(&[created("card0004")], "{}");
    let fourth = host.request(&asked(&host, &fourth, &[], &[])).unwrap();

    // At the cap one is swapped for another, and then two for one.
    let swapped = commit(&[deleted("card0001"), created("card0004")], "{}");
    let swapped = host.request(&asked(&host, &swapped, &["g_second"], &[])).unwrap();
    let two_for_one = [
        deleted("card0002"),
        deleted("card0003"),
        created("card0005"),
    ];
    let two_for_one = commit(&two_for_one, "{}");
    let two_for_one = host.request(&asked(&host, &two_for_one, &["g_third"], &[])).unwrap();

    // Two cards stand, so one for two fits: it grows the type by one.
    let one_for_two = [
        deleted("card0004"),
        created("card0006"),
        created("card0007"),
    ];
    let one_for_two = commit(&one_for_two, "{}");
    let one_for_two = host.request(&asked(&host, &one_for_two, &["g_fourth"], &[])).unwrap();

    // The one day is deleted under a hold and put again, and a second day has no slot: the held delete freed none.
    let day_deleted = r#"{"op":"delete","t":"day","id":"2025-01-30"}"#.to_string();
    let day_deleted = commit(&[day_deleted], r#"{"hold":true}"#);
    let day_deleted = host.request(&asked(&host, &day_deleted, &["g_fifth"], &[])).unwrap();
    let put_again = r#"{"op":"put","t":"day","id":"2025-01-30","f":{"score":5}}"#.to_string();
    let put_again = commit(&[put_again], "{}");
    let put_again = host.request(&asked(&host, &put_again, &["g_sixth"], &[])).unwrap();
    let second_day = r#"{"op":"put","t":"day","id":"2025-01-31","f":{"score":5}}"#.to_string();
    let second_day = commit(&[second_day], "{}");
    let second_day = host.request(&asked(&host, &second_day, &[], &[])).unwrap();

    let answers = [
        two_more,
        fourth,
        swapped,
        two_for_one,
        one_for_two,
        day_deleted,
        put_again,
        second_day,
    ];
    assert_eq!(
        answers.map(|answer| answer.into_string()),
        [
            r#"{"localIds":["g_first/0"],"retired":[],"stamp":"5000:0:r_aaaaaaaaaaaa"}"#,
            r#"{"detail":{"cap":3,"type":"card"},"refused":"cap"}"#,
            r#"{"localIds":["g_second/0","g_second/1"],"retired":[],"stamp":"5000:1:r_aaaaaaaaaaaa"}"#,
            r#"{"localIds":["g_third/0","g_third/1","g_third/2"],"retired":[],"stamp":"5000:2:r_aaaaaaaaaaaa"}"#,
            r#"{"localIds":["g_fourth/0","g_fourth/1","g_fourth/2"],"retired":[],"stamp":"5000:3:r_aaaaaaaaaaaa"}"#,
            r#"{"localIds":["g_fifth/0"],"retired":[],"stamp":"5000:4:r_aaaaaaaaaaaa"}"#,
            r#"{"localIds":["g_sixth/0"],"retired":[],"stamp":"5000:5:r_aaaaaaaaaaaa"}"#,
            r#"{"detail":{"cap":1,"type":"day"},"refused":"cap"}"#,
        ]
    );
}

// The corpus folds a move and a rename of one record into one delta. A third change of that record is one too many, though any two of the three would be one change.
#[test]
fn a_third_change_of_a_record_that_a_move_and_an_update_changed_is_one_too_many() {
    let registry = load_probe_registry().unwrap();
    let rows = [card("card0001", "a0"), card("card0002", "a1")];
    let parts = confirmed(&registry, "self/probe", &rows);

    let replica = Replica::new(registry);
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device(&parts))).unwrap();

    let moved =
        r#"{"op":"move","t":"card","id":"card0001","anchor":{"field":"ord","below":"card0002"}}"#;
    let retitled = r#"{"op":"update","t":"card","id":"card0001","f":{"title":"Big task"}}"#;
    let rewritten = r#"{"op":"update","t":"card","id":"card0001","f":{"body":"Small task"}}"#;
    let three = format!(
        r#"{{"op":"commit","scope":"self/probe","changes":[{moved},{retitled},{rewritten}]}}"#
    );
    let refused = host.request(&asked(&host, &three, &["g_first"], &[])).unwrap_err();

    let twice = Malformed::at(MalformedReason::Twice, 2);
    assert_eq!(refused, HostError::Refused(Refusal::Malformed(twice)));
}

// The corpus folds a move with an update that writes a value. An update that edits a text folds as well, and its text stands in the one delta beside the place. The probe's cards hold no text: here they hold notes.
#[test]
fn a_move_and_an_update_that_edits_a_text_fold_into_one_delta_that_keeps_the_text() {
    let probe = fs::read_to_string(PROBE_REGISTRY).unwrap();
    let ord = r#""ord": { "kind": "lww", "writer": "client", "domain": { "type": "fracKey" } },"#;
    let notes = r#""notes": { "kind": "text", "writer": "client", "unit": "bytes", "max": 40 },"#;
    let with_notes = probe.replacen(ord, &format!("{ord} {notes}"), 1);
    let registry = Registry::load(&Json::parse(with_notes.as_bytes()).unwrap()).unwrap();
    let rows = [card("card0001", "a0"), card("card0002", "a1")];
    let parts = confirmed(&registry, "self/probe", &rows);

    let replica = Replica::new(registry);
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device(&parts))).unwrap();

    let moved =
        r#"{"op":"move","t":"card","id":"card0001","anchor":{"field":"ord","below":"card0002"}}"#;
    let edited = r#"{"op":"update","t":"card","id":"card0001","x":{"notes":{"text":"Small task","from":"Big task"}}}"#;
    let both = format!(r#"{{"op":"commit","scope":"self/probe","changes":[{moved},{edited}]}}"#);
    host.request(&asked(&host, &both, &["g_first"], &[])).unwrap();

    let device = host.query(&StepCall::device()).unwrap();
    let device = Json::parse(device.as_str().as_bytes()).unwrap();
    let replicas = device.get("replicas").and_then(Json::as_array).unwrap();
    let outbox = replicas[0].get("outbox").and_then(Json::as_array).unwrap();
    let written = outbox.iter().map(|entry| entry.get("intent").and_then(|intent| intent.get("d")));
    let written: Vec<String> =
        written.map(|deltas| Canonical::new(deltas.unwrap()).into_string()).collect();

    assert_eq!(
        written,
        [concat!(
            r#"[{"born":"1000:0:r_aaaaaaaaaaaa","f":{"ord":["a2","5000:0:r_aaaaaaaaaaaa"]},"id":"card0001","t":"card","#,
            r#""x":{"notes":{"base":{"text":"Big task"},"text":"Small task"}}}]"#,
        )]
    );
}

// The reference goes change by change, and a commit here chooses every id, then every place, and then diffs. Whether a gesture is refused is the same; which of two faults is said is not, so it is held. The probe's ids are of any length and its tree orders no list: here a tag's id is of three characters at most, and tags are ordered.
#[test]
fn a_gesture_with_two_faults_says_an_id_before_a_place_and_a_place_before_what_its_diff_finds() {
    let probe = fs::read_to_string(PROBE_REGISTRY).unwrap();
    let any_length = r#""idPattern": "^[a-z0-9_-]{1,64}$""#;
    let three_at_most = r#""idDomain": { "type": "string", "unit": "chars", "min": 1, "max": 3 }"#;
    let label = r#""label": { "kind": "lww", "writer": "client", "unit": "chars", "max": 24, "domain": { "type": "string" } }"#;
    let ord = r#""ord": { "kind": "lww", "writer": "client", "domain": { "type": "fracKey" } }"#;
    let ordered = probe
        .replacen(any_length, three_at_most, 1)
        .replacen(r#""length": 12 }"#, r#""length": 3 }"#, 1)
        .replacen(label, &format!("{ord}, {label}"), 1);
    let registry = Registry::load(&Json::parse(ordered.as_bytes()).unwrap()).unwrap();

    let replica = Replica::new(registry);
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device(""))).unwrap();
    let commit = |changes: &str| {
        format!(r#"{{"op":"commit","scope":"tree/b_00000001","changes":[{changes}]}}"#)
    };
    let below_no_tag =
        r#"{"op":"create","t":"tag","id":"elm","anchor":{"field":"ord","below":"ash"}}"#;

    // A tag dropped below one that is nowhere, and then ten of one label, of which the tenth has no room for its number.
    let ten_oaks = [r#"{"op":"create","t":"tag","label":"Oak"}"#; 10].join(",");
    let no_place_and_no_id = commit(&format!("{below_no_tag},{ten_oaks}"));
    let id_first = host.request(&asked(&host, &no_place_and_no_id, &["g_first"], &[]));

    // A tag that is nowhere renamed, and then one dropped below it.
    let renamed = r#"{"op":"update","t":"tag","id":"ash","f":{"label":"Big task"}}"#;
    let absent_and_no_place = commit(&format!("{renamed},{below_no_tag}"));
    let place_first = host.request(&asked(&host, &absent_and_no_place, &["g_first"], &[]));

    let malformed = |reason: MalformedReason, change: usize| {
        HostError::Refused(Refusal::Malformed(Malformed::at(reason, change)))
    };
    assert_eq!(
        [id_first.unwrap_err(), place_first.unwrap_err()],
        [
            malformed(MalformedReason::Id, 10),
            malformed(MalformedReason::Anchor, 1),
        ]
    );
}
