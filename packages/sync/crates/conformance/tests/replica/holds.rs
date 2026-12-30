use sync_conformance::errors::HostError;
use sync_conformance::probe::{PROBE_REGISTRY, load_probe_registry};
use sync_conformance::replica::client_steps::{StepCall, StepHost, starting_actor};
use sync_conformance::replica::door_host::DoorHost;
use sync_conformance::replica::memory_host::MemoryHost;
use sync_core::id::{GestureId, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_replica::call::Query;
use sync_replica::clock::ClockReading;
use sync_replica::door::Door;
use sync_replica::errors::{BodyError, BodyFault};
use sync_replica::outcome::Answer;
use sync_replica::queries::due::{DueQuery, Silence};
use sync_replica::replica::Replica;
use sync_replica::store::key::Table;

// What the corpus pins of a hold that ends and of a gesture taken back no test here repeats. These hold what no claimed vector reaches: a hold in a replica that is not the active one, what a scope offers an Undo of, the inverse requests whose slots an Undo ends with what the journal then keeps, a fold that meets an entry that was sent, a gesture id that two replicas hold, the commands a fold ends, a held command, what depends on a dependent, which record counts as created, a put that carries a life, and the device rows an Undo puts back.

// A held entry of the probe as a device carries it: a card created by a gesture of one entry, under its replica's account and at its place in that replica's order.
fn held_create(
    gesture: &str,
    account: &str,
    card: &str,
    stamp: &str,
    release_at: u64,
    order: u64,
) -> String {
    format!(
        r#"{{"localId":"{gesture}/0","gestureId":"{gesture}","lineage":"{account}","scope":"self/probe","state":"held","commitOrder":{order},"releaseAt":{release_at},"stamp":"{stamp}","intent":{{"scope":"self/probe","d":[{{"t":"card","id":"{card}","born":"{stamp}","life":["alive","{stamp}"],"f":{{"title":["Big task","{stamp}"]}}}}],"gestureId":"{gesture}"}}}}"#
    )
}

// Each entry of the device a host holds, by its local id and its state, replica after replica.
fn entry_states(host: &dyn StepHost) -> Vec<(String, String)> {
    let device = host.query(&StepCall::device()).unwrap();
    let device = Json::parse(device.as_str().as_bytes()).unwrap();
    let replicas = device.get("replicas").and_then(Json::as_array).unwrap();
    let outboxes = replicas.iter().filter_map(|replica| replica.get("outbox")?.as_array());

    let text =
        |entry: &Json, member: &str| entry.get(member).and_then(Json::as_str).unwrap().to_string();
    outboxes.flatten().map(|entry| (text(entry, "localId"), text(entry, "state"))).collect()
}

// A commit of the corpus's step, asked by the host's first tab at a reading of the device's clock.
fn asked(host: &dyn StepHost, step: &str, now: u64) -> StepCall {
    let binding = host.query(&StepCall::binding()).unwrap();
    let binding = Json::parse(binding.as_str().as_bytes()).unwrap();
    let step = Json::parse(step.as_bytes()).unwrap();
    let minted: [GestureId; 0] = [];

    let moment = ClockReading::new(now, now, "first boot");
    StepCall::commit(&step, &binding, starting_actor(), moment, &minted, &[])
}

// What the store waits for and owes as its first tab asks: the first hold's end, of whichever replica, and whether the replica that may send holds anything unanswered.
fn due(host: &dyn StepHost, app_version: &str) -> String {
    host.query(&StepCall::due(app_version)).unwrap().into_string()
}

// A hold's deadline does not wait for its replica to be the active one: the timer and the leaving of the app end holds in every replica of the store. A release by an entry's id and an Undo are acts of whoever uses the app, in the replica that is drawn, and find nothing in another. What moves in another replica is in no change.
#[test]
fn a_hold_ends_by_the_clock_or_on_leaving_in_every_replica_and_by_hand_in_the_active_one() {
    let mine = held_create(
        "mine",
        "John Doe",
        "card0001",
        "3000:0:r_aaaaaaaaaaaa",
        14000,
        1,
    );
    let hers = held_create(
        "hers",
        "Jane Doe",
        "card0002",
        "2000:0:r_aaaaaaaaaaaa",
        9000,
        1,
    );
    let hers_later = held_create(
        "later",
        "Jane Doe",
        "card0003",
        "2500:0:r_aaaaaaaaaaaa",
        20000,
        2,
    );
    let device = format!(
        r#"{{"active":"rp_00000000000000000000000000000001","replicas":[
            {{"meta":{{"replica":"rp_00000000000000000000000000000001","state":"bound","account":"John Doe","nextN":1,
                    "hlc":{{"ms":3000,"counter":0}},"hlcHigh":"3000:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,
                    "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false}},"outbox":[{mine}]}},
            {{"meta":{{"replica":"rp_00000000000000000000000000000002","state":"dormant","account":"Jane Doe","nextN":1,
                    "hlc":{{"ms":2500,"counter":0}},"hlcHigh":"2500:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,
                    "offsetSamples":[],"serverEpoch":null,"ackThrough":0,"authPaused":false}},"outbox":[{hers},{hers_later}]}}]}}"#
    );
    let device = Json::parse(device.as_bytes()).unwrap();

    let replica = Replica::new(load_probe_registry().unwrap());
    let door = Door::new(&std::fs::read(PROBE_REGISTRY).unwrap()).unwrap();
    let mut by_calls = MemoryHost::new(&replica);
    let mut through_the_door = DoorHost::new(&door);
    let hosts: [&mut dyn StepHost; 2] = [&mut by_calls, &mut through_the_door];

    for host in hosts {
        host.request(&StepCall::seed_device(&device)).unwrap();

        // By hand nothing of the other replica ends, and nothing is told.
        let released_by_id = host.request(&StepCall::release("hers/0")).unwrap();
        let undone = host.request(&StepCall::undo("hers")).unwrap();
        let after_the_hand = entry_states(host);
        let due_after_the_hand = due(host, "1.0.0");
        let told_by_the_hand = host.changes().len();

        // The timer fires at the first deadline of the other replica, by the device's clock and before the active one's: that hold ends, and nothing is told.
        let first_deadline = ClockReading::new(9000, 500, "first boot");
        host.request(&StepCall::release_due(first_deadline)).unwrap();
        let after_the_timer = entry_states(host);
        let due_after_the_timer = due(host, "1.0.0");
        let told_by_the_timer = host.changes().len();

        // The app is left, and every hold that still stands ends, the other replica's too: the change names the active replica's entry alone.
        host.request(&StepCall::release_all()).unwrap();
        let after_leaving = entry_states(host);
        let due_after_leaving = due(host, "1.0.0");
        let told: Vec<String> =
            host.changes().iter().map(|change| change.as_str().to_string()).collect();

        let held = |local_id: &str| (local_id.to_string(), "held".to_string());
        let ready = |local_id: &str| (local_id.to_string(), "ready".to_string());
        assert_eq!(
            [released_by_id, undone].map(Canonical::into_string),
            ["false", "false"]
        );
        assert_eq!(
            after_the_hand,
            [held("mine/0"), held("hers/0"), held("later/0")]
        );
        assert_eq!(
            after_the_timer,
            [held("mine/0"), ready("hers/0"), held("later/0")]
        );
        assert_eq!(
            after_leaving,
            [ready("mine/0"), ready("hers/0"), ready("later/0")]
        );
        assert_eq!(
            [due_after_the_hand, due_after_the_timer, due_after_leaving],
            [
                r#"{"asksFor":{"account":"John Doe","handle":"rp_00000000000000000000000000000001"},"firstHold":9000,"owes":true}"#,
                r#"{"asksFor":{"account":"John Doe","handle":"rp_00000000000000000000000000000001"},"firstHold":14000,"owes":true}"#,
                r#"{"asksFor":{"account":"John Doe","handle":"rp_00000000000000000000000000000001"},"owes":true}"#,
            ]
        );
        assert_eq!((told_by_the_hand, told_by_the_timer), (0, 0));
        assert_eq!(
            told,
            [r#"{"ended":[],"entries":["mine/0"],"notices":[],"rows":[],"scopes":[]}"#]
        );
    }
}

// Held, ready and sent work is owed by the replica that sends and by no other: an accepted entry waits for a pull, and what a person made signed out, left dormant or cannot send as anybody waits for a sign-in. A store that asks for nothing says why: the refused build first, since signing in again would not help it. Signed out it is silent for that alone.
#[test]
fn a_store_owes_what_the_replica_that_may_send_has_no_answer_for_and_says_why_none_may() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let entry = |state: &str, sent: &str| {
        let entry = held_create(
            "mine",
            "John Doe",
            "card0001",
            "3000:0:r_aaaaaaaaaaaa",
            9000,
            1,
        );
        let state = format!(r#""state":"{state}"{sent}"#);
        entry.replace(r#""state":"held""#, &state)
    };
    let owes = |state: &str, paused: bool, refused: &str, entry: &str| {
        let device = format!(
            r#"{{"meta":{{{refused}}},"active":"rp_00000000000000000000000000000001","replicas":[
                {{"meta":{{"replica":"rp_00000000000000000000000000000001",{state},"nextN":2,
                        "hlc":{{"ms":3000,"counter":0}},"hlcHigh":"3000:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,
                        "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":{paused}}},"outbox":[{entry}]}}]}}"#
        );
        let mut host = MemoryHost::new(&replica);
        let device = Json::parse(device.as_bytes()).unwrap();
        host.request(&StepCall::seed_device(&device)).unwrap();
        let Answer::Due(due) = host.read(&Query::Due(DueQuery::new("2.0.0"))).unwrap() else {
            unreachable!("another question's answer")
        };
        (due.asks_for().is_some(), due.owes(), due.silence())
    };
    let bound = r#""state":"bound","account":"John Doe""#;

    let ready = entry("ready", "");
    let sent = entry("sent", r#","n":1"#);
    let acked = entry("acked", r#","n":1,"resultSeq":4,"resultEpoch":"ep-1""#);
    let nobodys = ready.replace(r#""lineage":"John Doe""#, r#""lineage":"anon""#);

    let schema = replica.registry().version();
    let refused =
        |version: &str| format!(r#""upgradeStop":{{"appVersion":"{version}","schema":{schema}}}"#);

    assert_eq!(
        [
            owes(bound, false, "", &ready),
            owes(bound, false, "", &sent),
            owes(bound, false, "", &acked),
            owes(bound, false, "", ""),
            owes(bound, false, &refused("1.0.0"), &ready),
        ],
        [
            (true, true, None),
            (true, true, None),
            (true, false, None),
            (true, false, None),
            (true, true, None)
        ]
    );
    assert_eq!(
        [
            owes(bound, true, "", &ready),
            owes(bound, false, &refused("2.0.0"), &ready),
            owes(bound, true, &refused("2.0.0"), &ready),
            owes(r#""state":"anon""#, false, "", &nobodys),
            owes(r#""state":"anon""#, false, &refused("2.0.0"), &nobodys),
            owes(r#""state":"anon""#, true, "", &nobodys),
            owes(r#""state":"anon""#, true, &refused("2.0.0"), &nobodys),
        ],
        [
            (false, false, Some(Silence::CredentialFails)),
            (false, false, Some(Silence::BuildRefused)),
            (false, false, Some(Silence::BuildRefused)),
            (false, false, None),
            (false, false, Some(Silence::ReaderRefused)),
            (false, false, None),
            (false, false, Some(Silence::ReaderRefused))
        ]
    );
}

// An Undo is offered of a gesture while every entry of it is held, in each scope an entry of it draws in, with the records it drew there and the deadline of its first entry. A gesture one entry of which was released is offered nowhere.
#[test]
fn a_scope_offers_an_undo_of_each_gesture_that_is_held_whole_and_draws_in_it() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&replica);
    let device = r#"{"active":"rp_00000000000000000000000000000001","replicas":[
        {"meta":{"replica":"rp_00000000000000000000000000000001","state":"bound","account":"John Doe","nextN":1,
                "hlc":{"ms":2000,"counter":0},"hlcHigh":"2000:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,
                "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false},
        "outbox":[
            {"localId":"runs/0","gestureId":"runs","lineage":"John Doe","scope":"self/probe","state":"held","commitOrder":1,"releaseAt":10000,
              "stamp":"1000:0:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"runs","d":[
                  {"t":"run","id":"run00001","born":"1000:0:r_aaaaaaaaaaaa","life":["alive","1000:0:r_aaaaaaaaaaaa"]}]}},
            {"localId":"runs/1","gestureId":"runs","lineage":"John Doe","scope":"self/probe","state":"ready","commitOrder":2,"releaseAt":10000,
              "stamp":"1000:0:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"runs","d":[
                  {"t":"run","id":"run00002","born":"1000:0:r_aaaaaaaaaaaa","life":["alive","1000:0:r_aaaaaaaaaaaa"]}]}},
            {"localId":"pair/0","gestureId":"pair","lineage":"John Doe","scope":"self/probe","state":"held","commitOrder":3,"releaseAt":11000,
              "stamp":"2000:0:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"pair","d":[
                  {"t":"run","id":"run00003","born":"2000:0:r_aaaaaaaaaaaa","life":["alive","2000:0:r_aaaaaaaaaaaa"]}]}},
            {"localId":"pair/1","gestureId":"pair","lineage":"John Doe","scope":"self/probe","state":"held","commitOrder":4,"releaseAt":12000,
              "stamp":"2000:0:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"pair","d":[
                  {"t":"run","id":"run00004","born":"2000:0:r_aaaaaaaaaaaa","life":["alive","2000:0:r_aaaaaaaaaaaa"]}]}}]}]}"#;
    host.request(&StepCall::seed_device(
        &Json::parse(device.as_bytes()).unwrap(),
    ))
    .unwrap();
    let held = |scope: &str, gesture: &str, changes: &str| {
        format!(
            r#"{{"op":"commit","scope":"{scope}","opts":{{"hold":true,"gestureId":"{gesture}"}},"changes":[{changes}]}}"#
        )
    };
    let card = |id: &str| format!(r#"{{"op":"create","t":"card","id":"{id}"}}"#);

    // The store holds two gestures of two runs in two entries each: no commit leaves a held gesture in two, and a store may hold one. An entry of the first was released. Both entries of the second are held, to two deadlines. Then two cards under one held gesture, and a tag in a tree.
    let two_cards = held(
        "self/probe",
        "cards",
        &[card("card0001"), card("card0002")].join(","),
    );
    host.request(&asked(&host, &two_cards, 5000)).unwrap();
    let a_tag = held(
        "tree/b_00000001",
        "tag",
        r#"{"op":"create","t":"tag","id":"oak"}"#,
    );
    host.request(&asked(&host, &a_tag, 6000)).unwrap();
    let product = ScopeRef::new("self/probe").unwrap();
    let tree = ScopeRef::new("tree/b_00000001").unwrap();
    let overlay = ScopeRef::new("self/overlay/b_00000001").unwrap();
    let offers = [product, tree, overlay]
        .map(|scope| host.query(&StepCall::undo_offers(&scope)).unwrap().into_string());
    let undone = host.request(&StepCall::undo("runs")).unwrap();
    let after = entry_states(&host);

    // The offers stand in the order their gestures were committed, each with the records of every entry of it and until the deadline of its first. A hold lasts nine seconds of the device's clock from its commit, as the corpus's holds do.
    assert_eq!(
        offers,
        [
            concat!(
                r#"[{"id":"pair","records":[{"id":"run00003","t":"run"},{"id":"run00004","t":"run"}],"releaseAt":11000},"#,
                r#"{"id":"cards","records":[{"id":"card0001","t":"card"},{"id":"card0002","t":"card"}],"releaseAt":14000}]"#,
            ),
            r#"[{"id":"tag","records":[{"id":"oak","t":"tag"}],"releaseAt":15000}]"#,
            "[]",
        ]
    );

    // What is not offered is not taken back: the gesture of two entries stays as it was, its held entry too.
    let state = |local_id: &str, state: &str| (local_id.to_string(), state.to_string());
    assert_eq!(undone.into_string(), "false");
    assert_eq!(
        after,
        [
            state("runs/0", "held"),
            state("runs/1", "ready"),
            state("pair/0", "held"),
            state("pair/1", "held"),
            state("cards/0", "held"),
            state("tag/0", "held")
        ]
    );
}

// A gesture id is one on a device, and the store keeps each replica's entries under its own handle. Where two replicas hold an entry under one id, the offer of an Undo and the Undo itself are of the active replica's entry alone.
#[test]
fn an_undo_and_its_offer_leave_what_another_replica_holds_under_the_same_gesture_id() {
    let mine = held_create(
        "both",
        "John Doe",
        "card0001",
        "3000:0:r_aaaaaaaaaaaa",
        14000,
        1,
    );
    let hers = held_create(
        "both",
        "Jane Doe",
        "card0002",
        "2000:0:r_aaaaaaaaaaaa",
        9000,
        1,
    );
    let device = format!(
        r#"{{"active":"rp_00000000000000000000000000000001","replicas":[
            {{"meta":{{"replica":"rp_00000000000000000000000000000001","state":"bound","account":"John Doe","nextN":1,
                    "hlc":{{"ms":3000,"counter":0}},"hlcHigh":"3000:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,
                    "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false}},"outbox":[{mine}]}},
            {{"meta":{{"replica":"rp_00000000000000000000000000000002","state":"dormant","account":"Jane Doe","nextN":1,
                    "hlc":{{"ms":2000,"counter":0}},"hlcHigh":"2000:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,
                    "offsetSamples":[],"serverEpoch":null,"ackThrough":0,"authPaused":false}},"outbox":[{hers}]}}]}}"#
    );
    let device = Json::parse(device.as_bytes()).unwrap();

    let replica = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device)).unwrap();

    let product = ScopeRef::new("self/probe").unwrap();
    let offers = host.query(&StepCall::undo_offers(&product)).unwrap();
    let undone = host.request(&StepCall::undo("both")).unwrap();
    let after = entry_states(&host);
    let told: Vec<&str> = host.changes().iter().map(Canonical::as_str).collect();

    assert_eq!(
        offers.into_string(),
        r#"[{"id":"both","records":[{"id":"card0001","t":"card"}],"releaseAt":14000}]"#
    );
    assert_eq!(undone.into_string(), "true");
    assert_eq!(after, [("both/0".to_string(), "held".to_string())]);
    assert_eq!(
        told,
        [concat!(
            r#"{"ended":[{"event":"undo","localId":"both/0","outcome":"undone"}],"#,
            r#""entries":[],"notices":[],"rows":[],"#,
            r#""scopes":[{"records":[{"id":"card0001","t":"card"}],"scope":"self/probe"}]}"#,
        )]
    );
}

// No vector takes a gesture back over a journal. An entry that an Undo ends may be the slot of an inverse request: that slot settles with every operation skipped as `undone`, and a request settles once its last slot has. A request that settled lets the journal go of what only it kept: an act stays while the stack retains it, while a request that has not settled inverts it, or while a cancellation that stays waits on one of its entries, and a cancellation stays while the stack retains it or such a request inverts its inverse act.
#[test]
fn an_undo_settles_the_slots_it_ends_and_the_journal_keeps_what_is_still_needed() {
    // A card whose create is held and is the one slot of the request `g5`, which was to restore two fields. An update of it and an update of another card are the two slots of `g4`, the first of which was to run a product's command: `g4` goes on waiting when that one ends.
    let title = |card: &str| {
        format!(
            r#"{{"scope":"self/probe","t":"card","id":"{card}","slot":{{"kind":"field","name":"title"}}}}"#
        )
    };
    let restore = |card: &str, befores: &[&str]| {
        let operations = befores.iter().map(|before| {
            format!(
                r#"{{"kind":"field","target":{},"before":"{before}","reference":{{"kind":"unbound"}}}}"#,
                title(card)
            )
        });
        format!(
            r#"{{"kind":"restore","command":"probe.restore","operations":[{}]}}"#,
            operations.collect::<Vec<String>>().join(",")
        )
    };
    let unbranch = concat!(
        r#"{"kind":"command","command":"probe.unbranch","input":{"parent":"b_00000001","child":"b_00000002","title":"Big board"},"#,
        r#""evidence":{"ownedFields":[{"scope":"tree/b_00000001","t":"meta","id":"meta","slot":{"kind":"field","name":"title"}}],"#,
        r#""unchangedCreatedRecords":[{"scope":"self/probe","t":"board","id":"b_00000002"}],"unchangedCreatedScopes":["tree/b_00000002"]}}"#,
    );
    let act = |act: &str, retained: bool, sources: &str| {
        format!(
            r#"{{"version":1,"actId":"{act}","retained":{retained},"sourceEntries":[{sources}]}}"#
        )
    };
    let source = |local_id: &str| {
        format!(
            r#"{{"localId":"{local_id}","originScope":"self/probe","recipes":[],"preimages":[],"written":[],"attempts":[]}}"#
        )
    };
    let cancellation = |inverse_act: &str, retained: &str, waits_on: &str| {
        format!(
            r#"{{"version":1,"inverseActId":"{inverse_act}","cancelledActId":"g2"{retained},"sourceEntries":[],"units":[
                {{"kind":"field","ownerLocalId":"g2/0","target":{},"redoValue":"Big task",
                  "restored":{{"kind":"pending","localId":"{waits_on}","target":{}}},"restoredValue":"Small task"}}]}}"#,
            title("card0001"),
            title("card0001")
        )
    };
    let device = format!(
        r#"{{"active":"rp_00000000000000000000000000000001","replicas":[
            {{"meta":{{"replica":"rp_00000000000000000000000000000001","state":"bound","account":"John Doe","nextN":1,
                    "hlc":{{"ms":5002,"counter":0}},"hlcHigh":"5002:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,
                    "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false}},
            "outbox":[
                {{"localId":"new/0","gestureId":"new","lineage":"John Doe","scope":"self/probe","state":"held","commitOrder":1,"releaseAt":14000,
                  "stamp":"5000:0:r_aaaaaaaaaaaa","inverseOf":"g5","intent":{{"scope":"self/probe","gestureId":"new","d":[
                      {{"t":"card","id":"card0009","born":"5000:0:r_aaaaaaaaaaaa","life":["alive","5000:0:r_aaaaaaaaaaaa"],
                        "f":{{"title":["Original title","5000:0:r_aaaaaaaaaaaa"]}}}}]}}}},
                {{"localId":"g3/0","gestureId":"g3","lineage":"John Doe","scope":"self/probe","state":"ready","commitOrder":2,"releaseAt":0,
                  "stamp":"5001:0:r_aaaaaaaaaaaa","inverseOf":"g4","intent":{{"scope":"self/probe","gestureId":"g3","d":[
                      {{"t":"card","id":"card0009","born":"5000:0:r_aaaaaaaaaaaa","f":{{"title":["Small task","5001:0:r_aaaaaaaaaaaa"]}}}}]}}}},
                {{"localId":"g3/1","gestureId":"g3","lineage":"John Doe","scope":"self/probe","state":"ready","commitOrder":3,"releaseAt":0,
                  "stamp":"5001:0:r_aaaaaaaaaaaa","inverseOf":"g4","intent":{{"scope":"self/probe","gestureId":"g3","d":[
                      {{"t":"card","id":"card0001","born":"1000:0:r_aaaaaaaaaaaa","f":{{"title":["Small task","5001:0:r_aaaaaaaaaaaa"]}}}}]}}}}],
            "journal":[{}],
            "inverses":[
                {{"version":1,"requestId":"g4","sourceActId":"g1","inverseActId":"g3","state":"waiting","requestedAt":3000,"localChanged":false,
                  "slots":[{{"localId":"g3/0","commitOrder":2,"originScope":"self/probe","state":"waiting","recipe":{}}},
                           {{"localId":"g3/1","commitOrder":3,"originScope":"self/probe","state":"waiting","recipe":{}}}]}},
                {{"version":1,"requestId":"g5","sourceActId":"g6","inverseActId":"new","state":"waiting","requestedAt":4000,"localChanged":false,
                  "slots":[{{"localId":"new/0","commitOrder":1,"originScope":"self/probe","state":"waiting","recipe":{}}}]}}],
            "cancellations":[{}]}}]}}"#,
        [
            // The stack let `g1` go, and the request that inverts it goes on waiting. The stack retains `g2`. `g6` was kept by the request that settles alone. An entry of `g7` is what a cancellation that stays waits on, and an entry of `g8` what only one that goes does.
            act("g1", false, ""),
            act("g2", true, ""),
            act("g6", false, ""),
            act("g7", false, &source("g7/0")),
            act("g8", false, &source("g8/0")),
        ]
        .join(","),
        unbranch,
        restore("card0001", &["Original title"]),
        restore("card0009", &["Original title", "Older title"]),
        [
            // The stack retains the first. It let the second go, and the third too, whose inverse act is `g1`: the request that goes on waiting inverts that act.
            cancellation("g10", "", "g7/0"),
            cancellation("g11", r#","retained":false"#, "g8/0"),
            cancellation("g1", r#","retained":false"#, "g2/0"),
        ]
        .join(","),
    );
    let device = Json::parse(device.as_bytes()).unwrap();

    let replica = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device)).unwrap();

    let undone = host.request(&StepCall::undo("new")).unwrap();

    let after = host.query(&StepCall::device()).unwrap();
    let after = Json::parse(after.as_str().as_bytes()).unwrap();
    let replicas = after.get("replicas").and_then(Json::as_array).unwrap();
    let listed = |part: &str, member: &str| -> Vec<String> {
        let records = replicas[0].get(part).and_then(Json::as_array).unwrap_or_default();
        let named = records.iter().map(|record| record.get(member).and_then(Json::as_str));
        named.map(|name| name.unwrap().to_string()).collect()
    };
    let inverses = replicas[0].get("inverses").map(|part| Canonical::new(part).into_string());
    let told: Vec<&str> = host.changes().iter().map(Canonical::as_str).collect();

    // The request of two slots keeps the one whose entry stands, with its values, and waits on: its slot that ended was to send one command, which is one operation skipped. The request of one slot had two operations to send and sent none: its result counts both skipped.
    let waiting_slot = concat!(
        r#"{"commitOrder":3,"localId":"g3/1","originScope":"self/probe","#,
        r#""recipe":{"command":"probe.restore","kind":"restore","operations":[{"before":"Original title","kind":"field","#,
        r#""reference":{"kind":"unbound"},"target":{"id":"card0001","scope":"self/probe","slot":{"kind":"field","name":"title"},"t":"card"}}]},"#,
        r#""state":"waiting"}"#,
    );
    let settled = format!(
        concat!(
            r#"[{{"inverseActId":"g3","localChanged":false,"requestId":"g4","requestedAt":3000,"#,
            r#""slots":[{{"commitOrder":2,"localId":"g3/0","originScope":"self/probe","#,
            r#""outcomes":[{{"code":"undone","index":0,"s":"skipped"}}],"#,
            r#""recipe":{{"command":"probe.unbranch","kind":"withdrawn"}},"state":"settled"}},{}],"#,
            r#""sourceActId":"g1","state":"waiting","version":1}},"#,
            r#"{{"inverseActId":"new","localChanged":false,"requestId":"g5","requestedAt":4000,"#,
            r#""result":{{"appliedCount":0,"changed":false,"inverseActId":"new","kind":"settled","requestId":"g5","skippedCount":2}},"#,
            r#""slots":[{{"commitOrder":1,"localId":"new/0","originScope":"self/probe","#,
            r#""outcomes":[{{"code":"undone","index":0,"s":"skipped"}},{{"code":"undone","index":1,"s":"skipped"}}],"#,
            r#""recipe":{{"command":"probe.restore","kind":"withdrawn"}},"state":"settled"}}],"#,
            r#""sourceActId":"g6","state":"settled","version":1}}]"#,
        ),
        waiting_slot
    );
    assert_eq!(undone.into_string(), "true");
    assert_eq!(listed("outbox", "localId"), ["g3/1"]);
    assert_eq!(inverses, Some(settled));
    let reported: Vec<&str> = host.telemetry().iter().map(Canonical::as_str).collect();
    assert_eq!(
        reported,
        [r#"{"applied":0,"event":"sync-inverse","outcome":"settled","skipped":2}"#]
    );
    assert_eq!(listed("journal", "actId"), ["g1", "g2", "g7"]);
    // The device lists a table by its keys, so the cancellation of `g1` stands before that of `g10`.
    assert_eq!(listed("cancellations", "inverseActId"), ["g1", "g10"]);
    assert_eq!(
        told,
        [concat!(
            r#"{"ended":[{"event":"undo","localId":"new/0","outcome":"undone"},"#,
            r#"{"event":"silent-fold","localId":"g3/0","outcome":"undone"}],"#,
            r#""entries":[],"notices":[],"rows":[],"#,
            r#""scopes":[{"records":[{"id":"card0009","t":"card"}],"scope":"self/probe"}]}"#,
        )]
    );
}

// The sender numbers no entry that depends on a held one, so a fold meets none that was sent. A queue that holds one is a store no build wrote: the Undo is stopped on it and writes nothing.
#[test]
fn an_undo_whose_fold_meets_an_entry_that_was_sent_stops_on_a_store_no_build_wrote() {
    let device = r#"{"active":"rp_00000000000000000000000000000001","replicas":[
        {"meta":{"replica":"rp_00000000000000000000000000000001","state":"bound","account":"John Doe","nextN":2,
                "hlc":{"ms":2000,"counter":0},"hlcHigh":"2000:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,
                "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false},
        "outbox":[
            {"localId":"made/0","gestureId":"made","lineage":"John Doe","scope":"self/probe","state":"held","commitOrder":1,"releaseAt":10000,
              "stamp":"1000:0:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"made","d":[
                  {"t":"card","id":"card0001","born":"1000:0:r_aaaaaaaaaaaa","life":["alive","1000:0:r_aaaaaaaaaaaa"]}]}},
            {"localId":"g_sent/0","gestureId":"g_sent","lineage":"John Doe","scope":"self/probe","state":"sent","commitOrder":2,"releaseAt":0,
              "stamp":"2000:0:r_aaaaaaaaaaaa","n":1,"digest":"f78f862c5df6ec76e9328e10234217637fb76293a1ad610b85bbbc69e30bdddf",
              "intent":{"scope":"self/probe","gestureId":"g_sent","n":1,"d":[
                  {"t":"card","id":"card0001","born":"1000:0:r_aaaaaaaaaaaa","f":{"title":["Big task","2000:0:r_aaaaaaaaaaaa"]}}]}}]}]}"#;
    let device = Json::parse(device.as_bytes()).unwrap();

    let replica = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device)).unwrap();

    let stopped = host.request(&StepCall::undo("made")).unwrap_err();

    let fault = BodyFault::NotA {
        member: "state",
        expected: "held or ready, in an entry that depends on one a fold ends",
    };
    assert_eq!(
        stopped,
        HostError::Corrupt(BodyError::new(Table::OutboxEntry, fault))
    );
    assert_eq!(
        entry_states(&host),
        [
            ("made/0".to_string(), "held".to_string()),
            ("g_sent/0".to_string(), "sent".to_string())
        ]
    );
    assert_eq!(host.changes().len(), 0);
}

// The corpus's two vectors of a command that inherits a life commit their commands, so they wait for the piece that commits one; their rule is the fold's and stands here over a seeded queue. A keyed record that a held delete hid is put again by what a later command predicts, which carries the death the delete wrote. An Undo of that death, whether its entry wrote it or its command predicted it, ends a command that inherits it, and an entry that wrote a delta of its own beside such a command keeps the delta alone.
#[test]
fn an_undo_of_a_death_written_or_predicted_ends_each_command_that_inherits_it() {
    let end = r#"{"name":"probe.end","args":{"runId":"run00001","endedAt":6000}}"#;
    let death = r#"{"t":"day","id":"2026-09-01","life":["dead","5000:0:r_aaaaaaaaaaaa"]}"#;
    let written = format!(
        r#"{{"localId":"death/0","gestureId":"death","lineage":"John Doe","scope":"self/probe","state":"held","commitOrder":1,"releaseAt":14000,
            "stamp":"5000:0:r_aaaaaaaaaaaa","intent":{{"scope":"self/probe","gestureId":"death","d":[{death}]}}}}"#
    );
    let predicted = format!(
        r#"{{"localId":"death/0","gestureId":"death","lineage":"John Doe","scope":"self/probe","state":"held","commitOrder":1,"releaseAt":14000,
            "stamp":"5000:0:r_aaaaaaaaaaaa","intent":{{"scope":"self/probe","gestureId":"death","cmd":{end}}},"predict":[{death}]}}"#
    );

    let replica = Replica::new(load_probe_registry().unwrap());
    let undone = |death: &str| {
        let device = format!(
            r#"{{"active":"rp_00000000000000000000000000000001","replicas":[
                {{"meta":{{"replica":"rp_00000000000000000000000000000001","state":"bound","account":"John Doe","nextN":1,
                        "hlc":{{"ms":5003,"counter":0}},"hlcHigh":"5003:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,
                        "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false}},
                "outbox":[
                    {death},
                    {{"localId":"beside/0","gestureId":"beside","lineage":"John Doe","scope":"self/probe","state":"ready","commitOrder":2,"releaseAt":0,
                      "stamp":"5001:0:r_aaaaaaaaaaaa","intent":{{"scope":"self/probe","gestureId":"beside","cmd":{end},"d":[
                          {{"t":"day","id":"2026-09-02","life":["alive","5001:0:r_aaaaaaaaaaaa"],"f":{{"score":[9,"5001:0:r_aaaaaaaaaaaa"]}}}}]}},
                      "predict":[{{"t":"day","id":"2026-09-01","life":["dead","5000:0:r_aaaaaaaaaaaa"],"f":{{"score":[2,"5001:0:r_aaaaaaaaaaaa"]}}}}]}},
                    {{"localId":"alone/0","gestureId":"alone","lineage":"John Doe","scope":"self/probe","state":"ready","commitOrder":3,"releaseAt":0,
                      "stamp":"5002:0:r_aaaaaaaaaaaa","intent":{{"scope":"self/probe","gestureId":"alone","cmd":{end}}},
                      "predict":[{{"t":"day","id":"2026-09-01","life":["dead","5000:0:r_aaaaaaaaaaaa"],"f":{{"score":[3,"5002:0:r_aaaaaaaaaaaa"]}}}}]}},
                    {{"localId":"scoped/0","gestureId":"scoped","lineage":"John Doe","scope":"self/probe","state":"ready","commitOrder":4,"releaseAt":0,
                      "stamp":"5003:0:r_aaaaaaaaaaaa","intent":{{"scope":"self/probe","gestureId":"scoped",
                          "cmd":{{"name":"probe.branch","args":{{"parent":"b_00000002","child":"b_00000003","title":"Big board"}}}}}},
                      "predictions":[{{"scope":"self/probe","d":[
                          {{"t":"day","id":"2026-09-01","life":["dead","5000:0:r_aaaaaaaaaaaa"],"f":{{"score":[4,"5003:0:r_aaaaaaaaaaaa"]}}}}]}}]}}]}}]}}"#
        );
        let device = Json::parse(device.as_bytes()).unwrap();
        let mut host = MemoryHost::new(&replica);
        host.request(&StepCall::seed_device(&device)).unwrap();

        let answer = host.request(&StepCall::undo("death")).unwrap().into_string();

        let after = host.query(&StepCall::device()).unwrap();
        let after = Json::parse(after.as_str().as_bytes()).unwrap();
        let replicas = after.get("replicas").and_then(Json::as_array).unwrap();
        let outbox = replicas[0].get("outbox").map(|outbox| Canonical::new(outbox).into_string());
        let told: Vec<String> =
            host.changes().iter().map(|change| change.as_str().to_string()).collect();
        (answer, outbox, told)
    };

    let after_written = undone(&written);
    let after_predicted = undone(&predicted);

    // The entry beside keeps its put of another day and nothing of its command; the two that were a command alone are gone, the one that predicted in its own scope and the one that predicted scope by scope.
    let left = concat!(
        r#"[{"commitOrder":2,"gestureId":"beside","intent":{"d":[{"f":{"score":[9,"5001:0:r_aaaaaaaaaaaa"]},"id":"2026-09-02","#,
        r#""life":["alive","5001:0:r_aaaaaaaaaaaa"],"t":"day"}],"gestureId":"beside","scope":"self/probe"},"lineage":"John Doe","#,
        r#""localId":"beside/0","releaseAt":0,"scope":"self/probe","stamp":"5001:0:r_aaaaaaaaaaaa","state":"ready"}]"#,
    );
    let change = concat!(
        r#"{"ended":[{"event":"undo","localId":"death/0","outcome":"undone"},"#,
        r#"{"event":"silent-fold","localId":"alone/0","outcome":"undone"},"#,
        r#"{"event":"silent-fold","localId":"scoped/0","outcome":"undone"}],"#,
        r#""entries":["beside/0"],"notices":[],"rows":[],"#,
        r#""scopes":[{"records":[{"id":"2026-09-01","t":"day"}],"scope":"self/probe"}]}"#,
    );
    let expected = (
        "true".to_string(),
        Some(left.to_string()),
        vec![change.to_string()],
    );
    assert_eq!(after_written, expected);
    assert_eq!(after_predicted, expected);
}

// No vector folds a command for another reason than a life it inherits. A command goes with the held create of a record its arguments refer to, with the held create of the board that governs the tree it runs in, and with that of a board under whose tree it predicted a record; and with the held create of a record that one it predicted scope by scope refers to; one that leans on nothing that went stays, and so does one that proposes to create the board that went, since a proposed creation names no record. What a command that goes predicted goes with it, so a delta of its own entry that refers to a record it predicted goes too, and the entry ends. A delta goes as a command does where the board that went governs its scope, the tree or the overlay.
#[test]
fn a_command_ends_with_a_held_create_it_refers_to_is_governed_by_or_predicts_under() {
    let device = r#"{"active":"rp_00000000000000000000000000000001","replicas":[
        {"meta":{"replica":"rp_00000000000000000000000000000001","state":"bound","account":"John Doe","nextN":1,
                "hlc":{"ms":5009,"counter":0},"hlcHigh":"5009:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,
                "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false},
        "outbox":[
            {"localId":"run/0","gestureId":"run","lineage":"John Doe","scope":"self/probe","state":"held","commitOrder":1,"releaseAt":14000,
              "stamp":"5000:0:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"run","d":[
                  {"t":"run","id":"run00001","born":"5000:0:r_aaaaaaaaaaaa","life":["alive","5000:0:r_aaaaaaaaaaaa"]}]}},
            {"localId":"end/0","gestureId":"end","lineage":"John Doe","scope":"self/probe","state":"ready","commitOrder":2,"releaseAt":0,
              "stamp":"5001:0:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"end",
                  "cmd":{"name":"probe.end","args":{"runId":"run00001","endedAt":6000}},"d":[
                  {"t":"lap","id":"lap00001","born":"5001:0:r_aaaaaaaaaaaa","life":["alive","5001:0:r_aaaaaaaaaaaa"],
                    "f":{"runId":["run00002","5001:0:r_aaaaaaaaaaaa"]}}]},
              "predict":[{"t":"run","id":"run00002","born":"5001:0:r_aaaaaaaaaaaa","life":["alive","5001:0:r_aaaaaaaaaaaa"]}]},
            {"localId":"board/0","gestureId":"board","lineage":"John Doe","scope":"self/probe","state":"held","commitOrder":3,"releaseAt":14002,
              "stamp":"5002:0:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"board","d":[
                  {"t":"board","id":"b_00000001","born":"5002:0:r_aaaaaaaaaaaa","life":["alive","5002:0:r_aaaaaaaaaaaa"]}]}},
            {"localId":"adopt/0","gestureId":"adopt","lineage":"John Doe","scope":"tree/b_00000001","state":"ready","commitOrder":4,"releaseAt":0,
              "stamp":"5003:0:r_aaaaaaaaaaaa","intent":{"scope":"tree/b_00000001","gestureId":"adopt",
                  "cmd":{"name":"probe.adopt","args":{"tag":"oak","label":"Oak"}}}},
            {"localId":"sprout/0","gestureId":"sprout","lineage":"John Doe","scope":"self/probe","state":"ready","commitOrder":5,"releaseAt":0,
              "stamp":"5004:0:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"sprout",
                  "cmd":{"name":"probe.sprout","args":{"board":"b_00000002","tag":"oak","child":"b_00000003"}}},
              "predictions":[{"scope":"tree/b_00000001","d":[
                  {"t":"tag","id":"oak","born":"5004:0:r_aaaaaaaaaaaa","life":["alive","5004:0:r_aaaaaaaaaaaa"]}]}]},
            {"localId":"tick/0","gestureId":"tick","lineage":"John Doe","scope":"self/probe","state":"ready","commitOrder":6,"releaseAt":0,
              "stamp":"5005:0:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"tick","cmd":{"name":"probe.tick","args":{}}}},
            {"localId":"seed/0","gestureId":"seed","lineage":"John Doe","scope":"self/probe","state":"ready","commitOrder":7,"releaseAt":0,
              "stamp":"5006:0:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"seed",
                  "cmd":{"name":"probe.sprout","args":{"board":"b_00000002","tag":"oak","child":"b_00000001"}}}},
            {"localId":"elm/0","gestureId":"elm","lineage":"John Doe","scope":"tree/b_00000001","state":"ready","commitOrder":8,"releaseAt":0,
              "stamp":"5007:0:r_aaaaaaaaaaaa","intent":{"scope":"tree/b_00000001","gestureId":"elm","d":[
                  {"t":"tag","id":"elm","born":"5007:0:r_aaaaaaaaaaaa","life":["alive","5007:0:r_aaaaaaaaaaaa"]}]}},
            {"localId":"done/0","gestureId":"done","lineage":"John Doe","scope":"self/overlay/b_00000001","state":"ready","commitOrder":9,"releaseAt":0,
              "stamp":"5008:0:r_aaaaaaaaaaaa","intent":{"scope":"self/overlay/b_00000001","gestureId":"done","d":[
                  {"t":"mark","id":"ash","f":{"done":[true,"5008:0:r_aaaaaaaaaaaa"]}}]}},
            {"localId":"branch/0","gestureId":"branch","lineage":"John Doe","scope":"self/probe","state":"ready","commitOrder":10,"releaseAt":0,
              "stamp":"5009:0:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"branch",
                  "cmd":{"name":"probe.branch","args":{"parent":"b_00000002","child":"b_00000003","title":"Big board"}}},
              "predictions":[{"scope":"self/probe","d":[
                  {"t":"lap","id":"lap00002","born":"5009:0:r_aaaaaaaaaaaa","life":["alive","5009:0:r_aaaaaaaaaaaa"],
                    "f":{"runId":["run00001","5009:0:r_aaaaaaaaaaaa"]}}]}]}]}]}"#;
    let device = Json::parse(device.as_bytes()).unwrap();

    let replica = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device)).unwrap();

    let run_undone = host.request(&StepCall::undo("run")).unwrap();
    let after_run = entry_states(&host);
    let board_undone = host.request(&StepCall::undo("board")).unwrap();
    let after_board = entry_states(&host);

    let state = |local_id: &str, state: &str| (local_id.to_string(), state.to_string());
    assert_eq!(run_undone.into_string(), "true");
    assert_eq!(
        after_run,
        [
            state("board/0", "held"),
            state("adopt/0", "ready"),
            state("sprout/0", "ready"),
            state("tick/0", "ready"),
            state("seed/0", "ready"),
            state("elm/0", "ready"),
            state("done/0", "ready")
        ]
    );
    assert_eq!(board_undone.into_string(), "true");
    assert_eq!(
        after_board,
        [state("tick/0", "ready"), state("seed/0", "ready")]
    );

    // Each record that went is named in the scope it was drawn in: the tag a command predicted under the board's tree and the one a delta created there, and the mark in the board's overlay.
    let told: Vec<&str> = host.changes().iter().map(Canonical::as_str).collect();
    assert_eq!(
        told,
        [
            concat!(
                r#"{"ended":[{"event":"undo","localId":"run/0","outcome":"undone"},"#,
                r#"{"event":"silent-fold","localId":"end/0","outcome":"undone"},"#,
                r#"{"event":"silent-fold","localId":"branch/0","outcome":"undone"}],"#,
                r#""entries":[],"notices":[],"rows":[],"#,
                r#""scopes":[{"records":[{"id":"lap00001","t":"lap"},{"id":"lap00002","t":"lap"},"#,
                r#"{"id":"run00001","t":"run"},{"id":"run00002","t":"run"}],"scope":"self/probe"}]}"#,
            ),
            concat!(
                r#"{"ended":[{"event":"undo","localId":"board/0","outcome":"undone"},"#,
                r#"{"event":"silent-fold","localId":"adopt/0","outcome":"undone"},"#,
                r#"{"event":"silent-fold","localId":"sprout/0","outcome":"undone"},"#,
                r#"{"event":"silent-fold","localId":"elm/0","outcome":"undone"},"#,
                r#"{"event":"silent-fold","localId":"done/0","outcome":"undone"}],"#,
                r#""entries":[],"notices":[],"rows":[],"#,
                r#""scopes":[{"records":[{"id":"b_00000001","t":"board"}],"scope":"self/probe"},"#,
                r#"{"records":[{"id":"elm","t":"tag"},{"id":"oak","t":"tag"}],"scope":"tree/b_00000001"},"#,
                r#"{"records":[{"id":"ash","t":"mark"}],"scope":"self/overlay/b_00000001"}]}"#,
            ),
        ]
    );
}

// No vector the runner runs holds a command: the piece that commits one brings those. A held command draws in each scope it predicted in, beside what its entry wrote in its own. Each of those scopes offers its Undo with the records it drew there, and the Undo names each record in the scope it was drawn in and ends what a record it predicted governs.
#[test]
fn a_held_command_is_offered_and_taken_back_in_each_scope_it_wrote_or_predicted_in() {
    let device = r#"{"active":"rp_00000000000000000000000000000001","replicas":[
        {"meta":{"replica":"rp_00000000000000000000000000000001","state":"bound","account":"John Doe","nextN":1,
                "hlc":{"ms":5001,"counter":0},"hlcHigh":"5001:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,
                "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false},
        "outbox":[
            {"localId":"grown/0","gestureId":"grown","lineage":"John Doe","scope":"self/probe","state":"held","commitOrder":1,"releaseAt":14000,
              "stamp":"5000:0:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"grown",
                  "cmd":{"name":"probe.branch","args":{"parent":"b_00000001","child":"b_00000002","title":"Big board"}},"d":[
                  {"t":"card","id":"card0009","born":"5000:0:r_aaaaaaaaaaaa","life":["alive","5000:0:r_aaaaaaaaaaaa"]}]},
              "predictions":[
                  {"scope":"self/probe","d":[{"t":"board","id":"b_00000002","born":"5000:0:r_aaaaaaaaaaaa","life":["alive","5000:0:r_aaaaaaaaaaaa"]}]},
                  {"scope":"tree/b_00000001","d":[{"t":"tag","id":"elm","born":"5000:0:r_aaaaaaaaaaaa","life":["alive","5000:0:r_aaaaaaaaaaaa"]}]},
                  {"scope":"self/overlay/b_00000001","d":[{"t":"mark","id":"ash","f":{"done":[true,"5000:0:r_aaaaaaaaaaaa"]}}]}]},
            {"localId":"leaf/0","gestureId":"leaf","lineage":"John Doe","scope":"tree/b_00000002","state":"ready","commitOrder":2,"releaseAt":0,
              "stamp":"5001:0:r_aaaaaaaaaaaa","intent":{"scope":"tree/b_00000002","gestureId":"leaf","d":[
                  {"t":"tag","id":"fir","born":"5001:0:r_aaaaaaaaaaaa","life":["alive","5001:0:r_aaaaaaaaaaaa"]}]}}]}]}"#;
    let device = Json::parse(device.as_bytes()).unwrap();

    let replica = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device)).unwrap();

    let scopes = [
        "self/probe",
        "tree/b_00000001",
        "self/overlay/b_00000001",
        "tree/b_00000002",
    ];
    let offers = scopes.map(|scope| {
        let scope = ScopeRef::new(scope).unwrap();
        host.query(&StepCall::undo_offers(&scope)).unwrap().into_string()
    });
    let undone = host.request(&StepCall::undo("grown")).unwrap();
    let after = entry_states(&host);
    let told: Vec<&str> = host.changes().iter().map(Canonical::as_str).collect();

    // Its own scope offers what the entry wrote and then what the command predicted there. The tree of the board it predicted offers nothing: the tag queued there is another gesture's, and was never held.
    assert_eq!(
        offers,
        [
            r#"[{"id":"grown","records":[{"id":"card0009","t":"card"},{"id":"b_00000002","t":"board"}],"releaseAt":14000}]"#,
            r#"[{"id":"grown","records":[{"id":"elm","t":"tag"}],"releaseAt":14000}]"#,
            r#"[{"id":"grown","records":[{"id":"ash","t":"mark"}],"releaseAt":14000}]"#,
            "[]",
        ]
    );

    // The tag in the tree of the board the command predicted goes with it: nothing is left queued.
    assert_eq!(undone.into_string(), "true");
    assert_eq!(after, Vec::<(String, String)>::new());
    assert_eq!(
        told,
        [concat!(
            r#"{"ended":[{"event":"undo","localId":"grown/0","outcome":"undone"},"#,
            r#"{"event":"silent-fold","localId":"leaf/0","outcome":"undone"}],"#,
            r#""entries":[],"notices":[],"rows":[],"#,
            r#""scopes":[{"records":[{"id":"b_00000002","t":"board"},{"id":"card0009","t":"card"}],"scope":"self/probe"},"#,
            r#"{"records":[{"id":"elm","t":"tag"}],"scope":"tree/b_00000001"},"#,
            r#"{"records":[{"id":"ash","t":"mark"}],"scope":"self/overlay/b_00000001"},"#,
            r#"{"records":[{"id":"fir","t":"tag"}],"scope":"tree/b_00000002"}]}"#,
        )]
    );
}

// No vector takes back a gesture whose act journaled device rows. Each row goes back to what it read before the act, or goes where it read nothing, only while it still reads what the act left there: a row written since is its writer's and stays.
#[test]
fn an_undo_puts_back_each_device_row_its_act_wrote_that_still_reads_as_the_act_left_it() {
    // The act put plates on the rack, took one picture, deleted another, and took a third that was taken again since.
    let device = r#"{"active":"rp_00000000000000000000000000000001","replicas":[
        {"meta":{"replica":"rp_00000000000000000000000000000001","state":"bound","account":"John Doe","nextN":1,
                "hlc":{"ms":5000,"counter":0},"hlcHigh":"5000:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,
                "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false},
        "outbox":[
            {"localId":"shelf/0","gestureId":"shelf","lineage":"John Doe","scope":"self/probe","state":"held","commitOrder":1,"releaseAt":14000,
              "stamp":"5000:0:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"shelf","d":[
                  {"t":"card","id":"card0009","born":"5000:0:r_aaaaaaaaaaaa","life":["alive","5000:0:r_aaaaaaaaaaaa"]}]}}],
        "journal":[
            {"version":1,"actId":"shelf","retained":true,"sourceEntries":[],"local":[
                {"product":"probe","key":"rack","before":{"plates":[20]},"written":{"plates":[20,10]}},
                {"product":"probe","key":"picture:cardAAAA0001","before":null,"written":{"width":100,"height":100}},
                {"product":"probe","key":"picture:cardAAAA0002","before":{"width":100,"height":100},"written":null},
                {"product":"probe","key":"picture:cardAAAA0003","before":null,"written":{"width":100,"height":100}}]}],
        "device":{"probe":{
            "rack":{"plates":[20,10]},
            "picture:cardAAAA0001":{"width":100,"height":100},
            "picture:cardAAAA0003":{"width":50,"height":50}}}}]}"#;
    let device = Json::parse(device.as_bytes()).unwrap();

    let replica = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device)).unwrap();

    let undone = host.request(&StepCall::undo("shelf")).unwrap();

    let after = host.query(&StepCall::device()).unwrap();
    let after = Json::parse(after.as_str().as_bytes()).unwrap();
    let replicas = after.get("replicas").and_then(Json::as_array).unwrap();
    let rows = replicas[0].get("device").map(|rows| Canonical::new(rows).into_string());
    let told: Vec<&str> = host.changes().iter().map(Canonical::as_str).collect();

    assert_eq!(undone.into_string(), "true");
    assert_eq!(
        rows.as_deref(),
        Some(concat!(
            r#"{"probe":{"picture:cardAAAA0002":{"height":100,"width":100},"#,
            r#""picture:cardAAAA0003":{"height":50,"width":50},"rack":{"plates":[20]}}}"#,
        ))
    );
    assert_eq!(
        told,
        [concat!(
            r#"{"ended":[{"event":"undo","localId":"shelf/0","outcome":"undone"}],"#,
            r#""entries":[],"notices":[],"#,
            r#""rows":[{"keys":["picture:cardAAAA0001","picture:cardAAAA0002","rack"],"product":"probe"}],"#,
            r#""scopes":[{"records":[{"id":"card0009","t":"card"}],"scope":"self/probe"}]}"#,
        )]
    );
}

// No vector the runner runs follows a dependent's own dependents, or takes back a revive. Dependence passes on through what a dependent creates: a lap of a run that goes is gone, and so is a later write of that lap, which is found only once the lap's entry was read. An entry that loses its deltas so and has a command that leans on nothing stays queued as that command alone, without the guards on the records its deltas wrote. A capture is no command of an entry's own, it is its deltas': an entry that carries one and loses its deltas has nothing left, and ends. Dependence does not pass through a record that stood before: a revive creates nothing, so a later write of the record it revived stays queued.
#[test]
fn an_undo_follows_what_a_dependent_creates_and_not_a_record_its_gesture_only_revived() {
    let device = r#"{"active":"rp_00000000000000000000000000000001","replicas":[
        {"meta":{"replica":"rp_00000000000000000000000000000001","state":"bound","account":"John Doe","nextN":1,
                "hlc":{"ms":5006,"counter":0},"hlcHigh":"5006:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,
                "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false},
        "outbox":[
            {"localId":"run/0","gestureId":"run","lineage":"John Doe","scope":"self/probe","state":"held","commitOrder":1,"releaseAt":14000,
              "stamp":"5000:0:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"run","d":[
                  {"t":"run","id":"run00001","born":"5000:0:r_aaaaaaaaaaaa","life":["alive","5000:0:r_aaaaaaaaaaaa"]}]}},
            {"localId":"lap/0","gestureId":"lap","lineage":"John Doe","scope":"self/probe","state":"ready","commitOrder":2,"releaseAt":0,
              "stamp":"5001:0:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"lap","d":[
                  {"t":"lap","id":"lap00001","born":"5001:0:r_aaaaaaaaaaaa","life":["alive","5001:0:r_aaaaaaaaaaaa"],
                    "f":{"runId":["run00001","5001:0:r_aaaaaaaaaaaa"]}}]}},
            {"localId":"heavier/0","gestureId":"heavier","lineage":"John Doe","scope":"self/probe","state":"ready","commitOrder":3,"releaseAt":0,
              "stamp":"5002:0:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"heavier","d":[
                  {"t":"lap","id":"lap00001","born":"5001:0:r_aaaaaaaaaaaa","f":{"weight":[100,"5002:0:r_aaaaaaaaaaaa"]}}]}},
            {"localId":"back/0","gestureId":"back","lineage":"John Doe","scope":"self/probe","state":"held","commitOrder":4,"releaseAt":14003,
              "stamp":"5003:0:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"back","d":[
                  {"t":"card","id":"card0001","born":"1000:0:r_aaaaaaaaaaaa","life":["alive","5003:0:r_aaaaaaaaaaaa"]}]}},
            {"localId":"renamed/0","gestureId":"renamed","lineage":"John Doe","scope":"self/probe","state":"ready","commitOrder":5,"releaseAt":0,
              "stamp":"5004:0:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"renamed","d":[
                  {"t":"card","id":"card0001","born":"1000:0:r_aaaaaaaaaaaa","f":{"title":["Small task","5004:0:r_aaaaaaaaaaaa"]}}]}},
            {"localId":"ticked/0","gestureId":"ticked","lineage":"John Doe","scope":"self/probe","state":"ready","commitOrder":6,"releaseAt":0,
              "stamp":"5005:0:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"ticked","cmd":{"name":"probe.tick","args":{}},
                  "d":[{"t":"lap","id":"lap00001","born":"5001:0:r_aaaaaaaaaaaa","f":{"weight":[120,"5005:0:r_aaaaaaaaaaaa"]}}],
                  "guard":[{"t":"lap","id":"lap00001","field":"weight","stamp":"5002:0:r_aaaaaaaaaaaa"}]}},
            {"localId":"captured/0","gestureId":"captured","lineage":"John Doe","scope":"self/probe","state":"ready","commitOrder":7,"releaseAt":0,
              "stamp":"5006:0:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"captured","cmd":{"name":"probe.capture","args":{}},
                  "d":[{"t":"lap","id":"lap00001","born":"5001:0:r_aaaaaaaaaaaa","f":{"weight":[130,"5006:0:r_aaaaaaaaaaaa"]}}]}}]}]}"#;
    let device = Json::parse(device.as_bytes()).unwrap();

    let replica = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device)).unwrap();

    let run_undone = host.request(&StepCall::undo("run")).unwrap();
    let after_run = entry_states(&host);
    let device_after_run = host.query(&StepCall::device()).unwrap();
    let revive_undone = host.request(&StepCall::undo("back")).unwrap();
    let after_revive = entry_states(&host);

    let state = |local_id: &str, state: &str| (local_id.to_string(), state.to_string());
    assert_eq!(run_undone.into_string(), "true");
    assert_eq!(
        after_run,
        [
            state("back/0", "held"),
            state("renamed/0", "ready"),
            state("ticked/0", "ready")
        ]
    );
    assert_eq!(revive_undone.into_string(), "true");
    assert_eq!(
        after_revive,
        [state("renamed/0", "ready"), state("ticked/0", "ready")]
    );

    // The entry that wrote the lap beside a command of its own is left as that command alone: its delta went, and the guard on the lap with it.
    let device_after_run = Json::parse(device_after_run.as_str().as_bytes()).unwrap();
    let replicas = device_after_run.get("replicas").and_then(Json::as_array).unwrap();
    let outbox = replicas[0].get("outbox").and_then(Json::as_array).unwrap();
    assert_eq!(
        Canonical::new(&outbox[2]).into_string(),
        concat!(
            r#"{"commitOrder":6,"gestureId":"ticked","intent":{"cmd":{"args":{},"name":"probe.tick"},"gestureId":"ticked","scope":"self/probe"},"#,
            r#""lineage":"John Doe","localId":"ticked/0","releaseAt":0,"scope":"self/probe","stamp":"5005:0:r_aaaaaaaaaaaa","state":"ready"}"#,
        )
    );

    let told: Vec<&str> = host.changes().iter().map(Canonical::as_str).collect();
    assert_eq!(
        told,
        [
            concat!(
                r#"{"ended":[{"event":"undo","localId":"run/0","outcome":"undone"},"#,
                r#"{"event":"silent-fold","localId":"lap/0","outcome":"undone"},"#,
                r#"{"event":"silent-fold","localId":"heavier/0","outcome":"undone"},"#,
                r#"{"event":"silent-fold","localId":"captured/0","outcome":"undone"}],"#,
                r#""entries":["ticked/0"],"notices":[],"rows":[],"#,
                r#""scopes":[{"records":[{"id":"lap00001","t":"lap"},{"id":"run00001","t":"run"}],"scope":"self/probe"}]}"#,
            ),
            concat!(
                r#"{"ended":[{"event":"undo","localId":"back/0","outcome":"undone"}],"#,
                r#""entries":[],"notices":[],"rows":[],"#,
                r#""scopes":[{"records":[{"id":"card0001","t":"card"}],"scope":"self/probe"}]}"#,
            ),
        ]
    );
}

// No vector holds a record that is born dead, or one born before the entry that writes it: no commit writes either, and the law's dependents are held to both. A record is created where it is born alive, so a lap of a run born dead stays when that run's entry goes. And it is created whatever its entry's stamp, so a lap of a run born before its entry goes with it, found by the record alone since the entry wrote no life of its own stamp.
#[test]
fn an_undo_counts_a_record_created_where_it_is_born_alive_and_at_whatever_stamp() {
    let device = r#"{"active":"rp_00000000000000000000000000000001","replicas":[
        {"meta":{"replica":"rp_00000000000000000000000000000001","state":"bound","account":"John Doe","nextN":1,
                "hlc":{"ms":5003,"counter":0},"hlcHigh":"5003:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,
                "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false},
        "outbox":[
            {"localId":"buried/0","gestureId":"buried","lineage":"John Doe","scope":"self/probe","state":"held","commitOrder":1,"releaseAt":14000,
              "stamp":"5000:0:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"buried","d":[
                  {"t":"run","id":"run00001","born":"5000:0:r_aaaaaaaaaaaa","life":["dead","5000:0:r_aaaaaaaaaaaa"]}]}},
            {"localId":"timed/0","gestureId":"timed","lineage":"John Doe","scope":"self/probe","state":"ready","commitOrder":2,"releaseAt":0,
              "stamp":"5001:0:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"timed","d":[
                  {"t":"lap","id":"lap00001","born":"5001:0:r_aaaaaaaaaaaa","life":["alive","5001:0:r_aaaaaaaaaaaa"],
                    "f":{"runId":["run00001","5001:0:r_aaaaaaaaaaaa"]}}]}},
            {"localId":"old/0","gestureId":"old","lineage":"John Doe","scope":"self/probe","state":"held","commitOrder":3,"releaseAt":14002,
              "stamp":"5002:0:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"old","d":[
                  {"t":"run","id":"run00002","born":"4000:0:r_aaaaaaaaaaaa","life":["alive","4000:0:r_aaaaaaaaaaaa"]}]}},
            {"localId":"paced/0","gestureId":"paced","lineage":"John Doe","scope":"self/probe","state":"ready","commitOrder":4,"releaseAt":0,
              "stamp":"5003:0:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"paced","d":[
                  {"t":"lap","id":"lap00002","born":"5003:0:r_aaaaaaaaaaaa","life":["alive","5003:0:r_aaaaaaaaaaaa"],
                    "f":{"runId":["run00002","5003:0:r_aaaaaaaaaaaa"]}}]}}]}]}"#;
    let device = Json::parse(device.as_bytes()).unwrap();

    let replica = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device)).unwrap();

    let buried_undone = host.request(&StepCall::undo("buried")).unwrap();
    let after_buried = entry_states(&host);
    let old_undone = host.request(&StepCall::undo("old")).unwrap();
    let after_old = entry_states(&host);
    let told: Vec<&str> = host.changes().iter().map(Canonical::as_str).collect();

    let state = |local_id: &str, state: &str| (local_id.to_string(), state.to_string());
    assert_eq!(buried_undone.into_string(), "true");
    assert_eq!(
        after_buried,
        [
            state("timed/0", "ready"),
            state("old/0", "held"),
            state("paced/0", "ready")
        ]
    );
    assert_eq!(old_undone.into_string(), "true");
    assert_eq!(after_old, [state("timed/0", "ready")]);

    assert_eq!(
        told,
        [
            concat!(
                r#"{"ended":[{"event":"undo","localId":"buried/0","outcome":"undone"}],"#,
                r#""entries":[],"notices":[],"rows":[],"#,
                r#""scopes":[{"records":[{"id":"run00001","t":"run"}],"scope":"self/probe"}]}"#,
            ),
            concat!(
                r#"{"ended":[{"event":"undo","localId":"old/0","outcome":"undone"},"#,
                r#"{"event":"silent-fold","localId":"paced/0","outcome":"undone"}],"#,
                r#""entries":[],"notices":[],"rows":[],"#,
                r#""scopes":[{"records":[{"id":"lap00002","t":"lap"},{"id":"run00002","t":"run"}],"scope":"self/probe"}]}"#,
            ),
        ]
    );
}

// No vector the runner runs folds a put for the life it carries. A put of a keyed record carries the life the record has, so a later put carries the life a held put wrote and goes with it, while a delete that follows writes a death of its own and stays. A life the gesture itself only carried is not one it wrote: a later put that carries it too leans on whoever wrote it, and stays.
#[test]
fn an_undo_ends_each_later_put_that_carries_a_life_its_gesture_wrote_and_none_it_only_carried() {
    let entry = |gesture: &str, state: &str, order: u64, ms: u64, delta: &str| {
        let release_at = if state == "held" { ms + 9000 } else { 0 };
        format!(
            r#"{{"localId":"{gesture}/0","gestureId":"{gesture}","lineage":"John Doe","scope":"self/probe","state":"{state}","commitOrder":{order},
                "releaseAt":{release_at},"stamp":"{ms}:0:r_aaaaaaaaaaaa","intent":{{"scope":"self/probe","gestureId":"{gesture}","d":[{delta}]}}}}"#
        )
    };
    let put = |day: &str, life_ms: u64, score: u64, ms: u64| {
        format!(
            r#"{{"t":"day","id":"{day}","life":["alive","{life_ms}:0:r_aaaaaaaaaaaa"],"f":{{"score":[{score},"{ms}:0:r_aaaaaaaaaaaa"]}}}}"#
        )
    };
    let outbox = [
        // One day is put, and put twice more, each time with the life the first put wrote: the put in the middle is held.
        entry(
            "written",
            "ready",
            1,
            5000,
            &put("2025-01-31", 5000, 1, 5000),
        ),
        entry(
            "carried",
            "held",
            2,
            5001,
            &put("2025-01-31", 5000, 2, 5001),
        ),
        entry("after", "ready", 3, 5002, &put("2025-01-31", 5000, 3, 5002)),
        // Another day is put, held, put again with that life, and then deleted.
        entry("scored", "held", 4, 5003, &put("2025-02-28", 5003, 4, 5003)),
        entry(
            "rescored",
            "ready",
            5,
            5004,
            &put("2025-02-28", 5003, 5, 5004),
        ),
        entry(
            "cleared",
            "ready",
            6,
            5005,
            r#"{"t":"day","id":"2025-02-28","life":["dead","5005:0:r_aaaaaaaaaaaa"]}"#,
        ),
    ];
    let device = format!(
        r#"{{"active":"rp_00000000000000000000000000000001","replicas":[
            {{"meta":{{"replica":"rp_00000000000000000000000000000001","state":"bound","account":"John Doe","nextN":1,
                    "hlc":{{"ms":5005,"counter":0}},"hlcHigh":"5005:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,
                    "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false}},"outbox":[{}]}}]}}"#,
        outbox.join(",")
    );
    let device = Json::parse(device.as_bytes()).unwrap();

    let replica = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device)).unwrap();

    let carried_undone = host.request(&StepCall::undo("carried")).unwrap();
    let after_carried = entry_states(&host);
    let scored_undone = host.request(&StepCall::undo("scored")).unwrap();
    let after_scored = entry_states(&host);

    let state = |local_id: &str, state: &str| (local_id.to_string(), state.to_string());
    assert_eq!(carried_undone.into_string(), "true");
    assert_eq!(
        after_carried,
        [
            state("written/0", "ready"),
            state("after/0", "ready"),
            state("scored/0", "held"),
            state("rescored/0", "ready"),
            state("cleared/0", "ready")
        ]
    );
    assert_eq!(scored_undone.into_string(), "true");
    assert_eq!(
        after_scored,
        [
            state("written/0", "ready"),
            state("after/0", "ready"),
            state("cleared/0", "ready")
        ]
    );

    let told: Vec<&str> = host.changes().iter().map(Canonical::as_str).collect();
    assert_eq!(
        told,
        [
            concat!(
                r#"{"ended":[{"event":"undo","localId":"carried/0","outcome":"undone"}],"#,
                r#""entries":[],"notices":[],"rows":[],"#,
                r#""scopes":[{"records":[{"id":"2025-01-31","t":"day"}],"scope":"self/probe"}]}"#,
            ),
            concat!(
                r#"{"ended":[{"event":"undo","localId":"scored/0","outcome":"undone"},"#,
                r#"{"event":"silent-fold","localId":"rescored/0","outcome":"undone"}],"#,
                r#""entries":[],"notices":[],"rows":[],"#,
                r#""scopes":[{"records":[{"id":"2025-02-28","t":"day"}],"scope":"self/probe"}]}"#,
            ),
        ]
    );
}
