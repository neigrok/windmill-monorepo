use sync_conformance::errors::HostError;
use sync_conformance::probe::load_probe_registry;
use sync_conformance::replica::client_steps::{StepCall, StepHost, starting_actor};
use sync_conformance::replica::memory_host::MemoryHost;
use sync_core::id::{GestureId, ReplicaId};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::limits::ByteCount;
use sync_core::stamp::Actor;
use sync_replica::call::Heard;
use sync_replica::clock::ClockReading;
use sync_replica::errors::Refusal;
use sync_replica::heard::sender::SenderWord;
use sync_replica::instance::actor::EngineActor;
use sync_replica::instance::sender::ServerAsk;
use sync_replica::limits::Limits;
use sync_replica::outcome::Decided;
use sync_replica::replica::Replica;

// What an answer does to the queue it comes to, case by case, where a step left out would lose a change, send one twice or keep the queue waiting for good.

fn json(text: &str) -> Json {
    Json::parse(text.as_bytes()).unwrap()
}

fn text(value: &Json) -> String {
    Canonical::new(value).into_string()
}

// John Doe's store under epoch `ep-1`: his replica with these entries, and what else a test gives it.
fn johns(entries: &[&str], rest: &str) -> Json {
    json(&format!(
        r#"{{"active":"rp_000000000000000000000000000000b1","replicas":[{{
             "meta":{{"replica":"rp_000000000000000000000000000000b1","state":"bound","account":"John Doe","nextN":1,
                     "hlc":{{"ms":1000,"counter":0}},"hlcHigh":"1000:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,
                     "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false}},
             "outbox":[{}]{rest}}}]}}"#,
        entries.join(",")
    ))
}

// An entry in a state, as it was committed, with what it writes and what else a test gives it.
fn entry(order: u64, state: &str, scope: &str, writes: &str, rest: &str) -> String {
    format!(
        r#"{{"localId":"g{order}/0","gestureId":"g{order}","lineage":"John Doe","scope":"{scope}","state":"{state}",
             "commitOrder":{order},"releaseAt":0,"stamp":"1000:0:r_aaaaaaaaaaaa",
             "intent":{{"scope":"{scope}","gestureId":"g{order}",{writes}}}{rest}}}"#
    )
}

fn new_card(order: u64) -> String {
    let writes = format!(
        r#""d":[{{"t":"card","id":"card{order:04}","born":"1000:0:r_aaaaaaaaaaaa","life":["alive","1000:0:r_aaaaaaaaaaaa"],
                  "f":{{"title":["Task {order}","1000:0:r_aaaaaaaaaaaa"]}}}}]"#
    );
    entry(order, "ready", "self/probe", &writes, "")
}

fn at(mono: u64) -> ClockReading {
    ClockReading::new(5000 + mono, mono, "first boot")
}

fn push(host: &mut MemoryHost<'_>, args: &str, mono: u64) -> Json {
    let call = StepCall::push(&json(args), starting_actor(), at(mono));
    let decided = host.decide_step(&call, None).unwrap();
    json(decided.answer().unwrap().canonical().as_str())
}

// Every turn of an answer, to a device whose sleeps are half of the longest they may be.
fn hear(host: &mut MemoryHost<'_>, status: u64, body: &str, mono: u64) -> Vec<Decided> {
    let step = json(&format!(
        r#"{{"response":{{"status":{status},"body":{body}}}}}"#
    ));
    let minted = [ReplicaId::new("rp_000000000000000000000000000000b2").unwrap()];
    let actors = [EngineActor::new(Actor::new("r_bbbbbbbbbbbb").unwrap()).unwrap()];
    let half = [128, 0, 0, 0, 0, 0, 0, 0];

    let mut turns = Vec::new();
    loop {
        let call =
            StepCall::push_response(&step, starting_actor(), at(mono), &minted, &actors, &half);
        turns.push(host.decide_step(&call, None).unwrap());
        if !turns.last().unwrap().next().again() {
            return turns;
        }
    }
}

fn answer(epoch: &str, last_n: u64, results: &[&str]) -> String {
    format!(
        r#"{{"as":"John Doe","epoch":"{epoch}","serverTime":5000,"lastN":{last_n},"results":[{}]}}"#,
        results.join(",")
    )
}

fn first_replica(host: &MemoryHost<'_>) -> Json {
    let device = json(host.query(&StepCall::device()).unwrap().as_str());
    device.get("replicas").unwrap().as_array().unwrap()[0].clone()
}

// Each entry of the queue by its gesture, with the state it is in.
fn queue(host: &MemoryHost<'_>) -> Vec<(String, String)> {
    let replica = first_replica(host);
    let entries = replica.get("outbox").and_then(Json::as_array).unwrap_or_default().iter();
    let member = |entry: &Json, name: &str| entry.get(name).unwrap().as_str().unwrap().to_string();
    entries.map(|entry| (member(entry, "gestureId"), member(entry, "state"))).collect()
}

// What an entry of the queue writes.
fn written(host: &MemoryHost<'_>, gesture: &str) -> String {
    let replica = first_replica(host);
    let mut entries = replica.get("outbox").unwrap().as_array().unwrap().iter();
    let entry = entries.find(|entry| entry.get("gestureId").unwrap().as_str() == Some(gesture));
    text(entry.unwrap().get("intent").unwrap().get("d").unwrap())
}

// The gestures a push carries, each by its number.
fn carried(body: &Json) -> Vec<(u64, String)> {
    let intents = body.get("intents").unwrap().as_array().unwrap().iter();
    let carried = intents.map(|intent| {
        let n = intent.get("n").unwrap().as_number().unwrap().safe_count().unwrap();
        (
            n,
            intent.get("gestureId").unwrap().as_str().unwrap().to_string(),
        )
    });
    carried.collect()
}

fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    let pairs = expected.iter();
    pairs.map(|(first, second)| (first.to_string(), second.to_string())).collect()
}

// The server took the first of John Doe's three pushed cards for one out of its turn, and told of no other. All three go again under numbers of their own, and a fourth after them: were two of them left with their old numbers, the fourth would take one of those, and the server would answer it with the other's result.
#[test]
fn what_was_sent_behind_a_refused_number_is_numbered_again_with_it() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    let cards: Vec<String> = (1..=4).map(new_card).collect();
    let cards: Vec<&str> = cards.iter().map(String::as_str).collect();
    host.request(&StepCall::seed_device(&johns(&cards, ""))).unwrap();
    push(&mut host, r#"{"limit":3}"#, 1);

    let refused = r#"{"n":1,"s":"refused","code":"out-of-turn"}"#;
    hear(&mut host, 200, &answer("ep-1", 0, &[refused]), 2);

    let again = push(&mut host, "{}", 3);
    assert_eq!(
        carried(&again),
        [(1, "g1"), (2, "g2"), (3, "g3"), (4, "g4")].map(|(n, gesture)| (n, gesture.to_string()))
    );
}

// A command joined the board John Doe made to one that was there, and predicted a tag in its tree that no receipt told of. What he wrote of that tag since carries a birth the server never gave, which it would refuse: it waits for the tree's pull, and what he wrote of another tag does not.
#[test]
fn what_carries_a_birth_that_was_only_guessed_is_not_sent_before_its_scope_is_pulled() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    let command = r#""n":1,"cmd":{"name":"probe.branch","args":{"parent":"b_00000001","child":"b_00000002","title":"Branch"}}"#;
    let joined = r#","n":1,"digest":"7a58e6bffafdd5527c11a456d1aaa5a10c82b60ba56a84f6504137e6e575704f","resultSeq":2,"resultEpoch":"ep-1",
        "writeTargets":[{"t":"board","from":"b_00000002","id":"b_00000003","born":"900:0:r_cccccccccccc"}],
        "predictions":[{"scope":"self/probe","d":[],"resultSeq":2},
                       {"scope":"tree/b_00000003","resultSeq":4,
                        "d":[{"t":"tag","id":"oak","born":"1000:0:r_aaaaaaaaaaaa","life":["alive","1000:0:r_aaaaaaaaaaaa"],"f":{"label":["Oak","1000:0:r_aaaaaaaaaaaa"]}}]}],
        "acceptedEffects":[{"scope":"self/probe","beforeSeq":1,"seq":2,"rows":[]},{"scope":"tree/b_00000003","beforeSeq":3,"seq":4,"rows":[]}]"#;
    let of_tag = |order: u64, tag: &str, born: &str| {
        let writes = format!(
            r#""d":[{{"t":"tag","id":"{tag}","born":"{born}","f":{{"label":["Task {order}","1000:0:r_aaaaaaaaaaaa"]}}}}]"#
        );
        entry(order, "ready", "tree/b_00000003", &writes, "")
    };
    let entries = [
        entry(1, "acked", "self/probe", command, joined),
        of_tag(2, "oak", "1000:0:r_aaaaaaaaaaaa"),
        of_tag(3, "elm", "800:0:r_cccccccccccc"),
    ];
    let entries: Vec<&str> = entries.iter().map(String::as_str).collect();
    host.request(&StepCall::seed_device(&johns(&entries, ""))).unwrap();

    let body = push(&mut host, "{}", 1);

    assert_eq!(carried(&body), [(1, "g3".to_string())]);
}

// The server's limit was a proxy's for a while. Once a push is taken the next one is as long as it may be again.
#[test]
fn a_push_is_as_long_as_before_once_a_halved_one_was_taken() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    let cards: Vec<String> = (1..=12).map(new_card).collect();
    let cards: Vec<&str> = cards.iter().map(String::as_str).collect();
    host.request(&StepCall::seed_device(&johns(&cards, ""))).unwrap();

    let mut carried_each = Vec::new();
    for status in [413, 413, 200, 200] {
        let body = push(&mut host, "{}", 1);
        let numbers: Vec<u64> = carried(&body).into_iter().map(|(n, _)| n).collect();
        let results = numbers.iter().map(|n| format!(r#"{{"n":{n},"s":"ok","seq":{n}}}"#));
        let results: Vec<String> = results.collect();
        let results: Vec<&str> = results.iter().map(String::as_str).collect();
        let last_n = *numbers.last().unwrap();
        carried_each.push(numbers.len());

        let body = if status == 200 {
            answer("ep-1", last_n, &results)
        } else {
            "{}".to_string()
        };
        hear(&mut host, status, &body, 1);
    }

    assert_eq!(carried_each, [12, 6, 3, 9]);
}

// The clock of John Doe's phone ran ahead. The server that says so of every push is not asked in a loop: each goes after a sleep, which nothing he taps cuts short.
#[test]
fn a_push_refused_for_a_clock_that_ran_ahead_goes_again_after_a_sleep() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    host.request(&StepCall::seed_device(&johns(&[&new_card(1)], ""))).unwrap();
    push(&mut host, "{}", 1);

    let skewed = r#"{"n":1,"s":"refused","code":"clock-skew"}"#;
    let turns = hear(&mut host, 200, &answer("ep-1", 0, &[skewed]), 100);

    assert_eq!(
        turns.last().unwrap().next().ask(),
        Some(ServerAsk::Push { at: 600 })
    );
    let kick = Heard::Sender(SenderWord::Kick { moment: at(200) });
    let kicked = probe.prepare(&kick, host.instance());
    assert_eq!(kicked.next().ask(), Some(ServerAsk::Push { at: 600 }));
}

// A command whose answer said no stamp left a birth in what came after it, from the days the clock was years ahead. It is lowered with the clock, or the server would refuse the entry for good, and the queue with it.
#[test]
fn a_birth_from_a_clock_that_ran_ahead_which_nothing_queued_wrote_is_lowered_with_the_clock() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    let writes = r#""d":[{"t":"card","id":"card0001","born":"900000:0:r_aaaaaaaaaaaa","f":{"title":["New title","1000:0:r_aaaaaaaaaaaa"]}}]"#;
    let retitled = entry(1, "ready", "self/probe", writes, "");
    host.request(&StepCall::seed_device(&johns(&[&retitled], ""))).unwrap();
    push(&mut host, "{}", 1);

    let skewed = r#"{"n":1,"s":"refused","code":"clock-skew"}"#;
    hear(&mut host, 200, &answer("ep-1", 0, &[skewed]), 2);

    assert_eq!(
        written(&host, "g1"),
        r#"[{"born":"5000:0:r_aaaaaaaaaaaa","f":{"title":["New title","5000:1:r_aaaaaaaaaaaa"]},"id":"card0001","t":"card"}]"#
    );
    let meta = first_replica(&host).get("meta").unwrap().clone();
    assert_eq!(
        meta.get("hlcHigh").unwrap().as_str(),
        Some("5000:1:r_aaaaaaaaaaaa")
    );
}

// John Doe's cursor stands at 9. What the server took at 9 or before is in his rows, and its entry leaves the queue with the answer; what it took later waits for a pull.
#[test]
fn an_answer_ends_the_entries_a_cursor_covers_already_and_no_other() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    let cursor = r#","cursors":{"self/probe":{"cursor":"eyJlIjoiZXAtMSIsIm0iOiJsaXZlIiwicyI6OX0","digest":"0000000000000000000000000000000000000000000000000000000000000000","booted":true}}"#;
    let cards: Vec<String> = (1..=3).map(new_card).collect();
    let cards: Vec<&str> = cards.iter().map(String::as_str).collect();
    host.request(&StepCall::seed_device(&johns(&cards, cursor))).unwrap();
    push(&mut host, r#"{"limit":2}"#, 1);

    let results = [
        r#"{"n":1,"s":"ok","seq":9}"#,
        r#"{"n":2,"s":"ok","seq":10}"#,
    ];
    hear(&mut host, 200, &answer("ep-1", 2, &results), 2);
    assert_eq!(queue(&host), pairs(&[("g2", "acked"), ("g3", "ready")]));

    let meta = first_replica(&host).get("meta").unwrap().clone();
    assert_eq!(
        meta.get("admittedHigh").unwrap().as_str(),
        Some("1000:0:r_aaaaaaaaaaaa")
    );
}

// The server was restored and took the card at a seq the old epoch's cursor is long past. That cursor says nothing of the new epoch: the entry stays until the new one is read.
#[test]
fn a_cursor_of_the_epoch_before_covers_nothing_a_restored_server_took() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    let cursor = r#","cursors":{"self/probe":{"cursor":"eyJlIjoiZXAtMSIsIm0iOiJsaXZlIiwicyI6OX0","digest":"0000000000000000000000000000000000000000000000000000000000000000","booted":true}}"#;
    host.request(&StepCall::seed_device(&johns(&[&new_card(1)], cursor))).unwrap();
    push(&mut host, "{}", 1);

    let taken = r#"{"n":1,"s":"ok","seq":2}"#;
    hear(&mut host, 200, &answer("ep-2", 1, &[taken]), 2);

    assert_eq!(queue(&host), pairs(&[("g1", "acked")]));
}

// A command wrote the probe's scope and a tree that died since. Nothing more will come of the tree, and the cursor covers the rest: the entry ends, and does not stay acked for good.
#[test]
fn a_command_that_wrote_a_tree_known_gone_ends_without_it() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    let command = r#""cmd":{"name":"probe.branch","args":{"parent":"b_00000001","child":"b_00000002","title":"Branch"}}"#;
    let predictions =
        r#","predictions":[{"scope":"self/probe","d":[]},{"scope":"tree/b_00000001","d":[]}]"#;
    let branched = entry(1, "ready", "self/probe", command, predictions);
    let rest = r#","cursors":{"self/probe":{"cursor":"eyJlIjoiZXAtMSIsIm0iOiJsaXZlIiwicyI6OX0","digest":"0000000000000000000000000000000000000000000000000000000000000000","booted":true}},
                  "known":{"tree/b_00000001":"gone"}"#;
    host.request(&StepCall::seed_device(&johns(&[&branched], rest))).unwrap();
    push(&mut host, "{}", 1);

    let taken = r#"{"n":1,"s":"ok","seq":2,"write":[],"detail":{"windmillKit":{"v":1,"effects":[
        {"scope":"self/probe","beforeSeq":1,"seq":2,"rows":[]},{"scope":"tree/b_00000001","beforeSeq":3,"seq":4,"rows":[]}]}}}"#;
    let turns = hear(&mut host, 200, &answer("ep-1", 1, &[taken]), 2);

    assert!(turns.iter().all(|turn| turn.telemetry().is_empty()));
    assert_eq!(queue(&host), []);
}

// What John Doe wrote over a card whose making was refused is an orphan of that. A server that finds its clock ahead says nothing new of it: it ends in the notice of what it hung on, and does not go round for ever. Where that notice is gone it has one of its own, and whoever runs the service hears of it.
#[test]
fn an_orphan_ends_in_its_origins_notice_whatever_it_is_refused_for() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let writes = r#""d":[{"t":"card","id":"card0001","born":"900:0:r_aaaaaaaaaaaa","f":{"title":["New title","1000:0:r_aaaaaaaaaaaa"]}}]"#;
    let orphan = entry(
        2,
        "sent",
        "self/probe",
        writes,
        r#","n":1,"digest":"7a58e6bffafdd5527c11a456d1aaa5a10c82b60ba56a84f6504137e6e575704f","orphanOf":"g1/0""#,
    );
    let orphan = orphan.replace(r#""gestureId":"g2","d""#, r#""gestureId":"g2","n":1,"d""#);
    let origins = r#","notices":[{"id":"notice:g1/0","scope":"self/probe","code":"invalid","at":4000,
        "content":{"d":[{"t":"card","id":"card0001","born":"900:0:r_aaaaaaaaaaaa","life":["alive","900:0:r_aaaaaaaaaaaa"],"f":{"title":["Old title","900:0:r_aaaaaaaaaaaa"]}}]}}]"#;

    let mut ended = Vec::new();
    for notices in [origins, ""] {
        let mut host = MemoryHost::new(&probe);
        host.request(&StepCall::seed_device(&johns(&[&orphan], notices))).unwrap();
        push(&mut host, "{}", 1);
        let skewed = r#"{"n":1,"s":"refused","code":"clock-skew"}"#;
        let turns = hear(&mut host, 200, &answer("ep-1", 1, &[skewed]), 2);

        let replica = first_replica(&host);
        let notices = replica.get("notices").unwrap().as_array().unwrap().iter();
        let ids = notices.map(|notice| notice.get("id").unwrap().as_str().unwrap().to_string());
        let told = turns.iter().flat_map(Decided::telemetry);
        ended.push((
            queue(&host).len(),
            ids.collect::<Vec<String>>(),
            told.map(|word| word.canonical().into_string()).collect::<Vec<String>>(),
        ));
    }

    assert_eq!(
        ended,
        [
            (0, vec!["notice:g1/0".to_string()], vec![]),
            (
                0,
                vec!["notice:g2/0".to_string()],
                vec![r#"{"event":"sync-orphan-origin-gone"}"#.to_string()]
            ),
        ]
    );
}

// Three of John Doe's cards were refused, two by one answer and one by the next. He reads the notices in the order it happened, whatever their ids are.
#[test]
fn notices_stand_in_the_order_their_entries_were_refused() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    let cards = [(1, "g9"), (2, "g8"), (3, "g7")].map(|(order, gesture)| {
        let card = new_card(order);
        card.replace(&format!(r#""g{order}""#), &format!(r#""{gesture}""#))
            .replace(&format!("g{order}/0"), &format!("{gesture}/0"))
    });
    let cards: Vec<&str> = cards.iter().map(String::as_str).collect();
    host.request(&StepCall::seed_device(&johns(&cards, ""))).unwrap();

    push(&mut host, r#"{"limit":2}"#, 1);
    let both = [
        r#"{"n":1,"s":"refused","code":"invalid"}"#,
        r#"{"n":2,"s":"refused","code":"invalid"}"#,
    ];
    hear(&mut host, 200, &answer("ep-1", 2, &both), 2);
    push(&mut host, "{}", 3);
    let last = r#"{"n":3,"s":"refused","code":"invalid"}"#;
    hear(&mut host, 200, &answer("ep-1", 3, &[last]), 4);

    let replica = first_replica(&host);
    let notices = replica.get("notices").unwrap().as_array().unwrap().iter();
    let ids: Vec<&str> =
        notices.map(|notice| notice.get("id").unwrap().as_str().unwrap()).collect();
    assert_eq!(ids, ["notice:g9/0", "notice:g8/0", "notice:g7/0"]);
}

// John Doe started a run, which the server resolved to one it had, and says now that it made that one anew. What he wrote of it since carries its birth of before, which the server would refuse.
#[test]
fn a_record_its_server_made_again_gives_what_was_queued_of_it_its_new_birth() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    let start =
        r#""cmd":{"name":"probe.start","args":{"id":"run00009","startedAt":1000,"join":true}}"#;
    let known = r#","writeTargets":[{"t":"run","from":"run00009","id":"run00001","born":"900:0:r_cccccccccccc"}]"#;
    let label = r#""d":[{"t":"run","id":"run00001","born":"900:0:r_cccccccccccc","f":{"label":["Morning","1000:0:r_aaaaaaaaaaaa"]}}]"#;
    let entries = [
        entry(1, "ready", "self/probe", start, known),
        entry(2, "ready", "self/probe", label, ""),
    ];
    let entries: Vec<&str> = entries.iter().map(String::as_str).collect();
    host.request(&StepCall::seed_device(&johns(&entries, ""))).unwrap();
    push(&mut host, "{}", 1);

    let made = r#"{"n":1,"s":"ok","seq":2,"write":[{"t":"run","from":"run00009","id":"run00001","born":"1300:0:r_cccccccccccc"}]}"#;
    hear(&mut host, 200, &answer("ep-1", 1, &[made]), 2);

    assert_eq!(
        written(&host, "g2"),
        r#"[{"born":"1300:0:r_cccccccccccc","f":{"label":["Morning","1000:0:r_aaaaaaaaaaaa"]},"id":"run00001","t":"run"}]"#
    );
}

// An answer names a run its command never told of. A delete of another run, queued behind it, may be of the one that run turned out to be, which John Doe never saw: it is refused, and told to him.
#[test]
fn a_queued_delete_that_may_be_of_a_record_the_answer_made_known_is_refused_and_told() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    let start =
        r#""cmd":{"name":"probe.start","args":{"id":"run00009","startedAt":1000,"join":true}}"#;
    let delete = r#""d":[{"t":"run","id":"run00007","born":"900:0:r_aaaaaaaaaaaa","life":["dead","1000:0:r_aaaaaaaaaaaa"]}]"#;
    let entries = [
        entry(1, "ready", "self/probe", start, r#","writeTargets":[]"#),
        entry(2, "ready", "self/probe", delete, ""),
    ];
    let entries: Vec<&str> = entries.iter().map(String::as_str).collect();
    host.request(&StepCall::seed_device(&johns(&entries, ""))).unwrap();
    push(&mut host, "{}", 1);

    let made = r#"{"n":1,"s":"ok","seq":2,"write":[{"t":"run","from":"run00009","id":"run00001","born":"1300:0:r_cccccccccccc"}]}"#;
    hear(&mut host, 200, &answer("ep-1", 1, &[made]), 2);

    assert_eq!(queue(&host), pairs(&[("g1", "acked")]));
    let replica = first_replica(&host);
    let notices = replica.get("notices").unwrap().as_array().unwrap().iter();
    let told = notices.map(|notice| {
        let member = |name: &str| notice.get(name).unwrap().as_str().unwrap().to_string();
        (member("id"), member("code"))
    });
    assert_eq!(
        told.collect::<Vec<_>>(),
        pairs(&[("notice:g2/0", "target-merged")])
    );
}

// A store that keeps a session remembers the id its replica had, by which the session's server knows it.
#[test]
fn a_replica_that_took_another_id_leaves_the_one_before_where_its_session_finds_it() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    let device = text(&johns(&[&new_card(1)], ""));
    let session = r#""meta":{"session":{"id":"first session","account":"John Doe","pushedReplica":null,"state":"held"}},"replicas""#;
    let device = device.replacen(r#""replicas""#, session, 1);
    host.request(&StepCall::seed_device(&json(&device))).unwrap();
    push(&mut host, "{}", 1);

    let forked = r#"{"as":"John Doe","epoch":"ep-1","error":"replica-forked","serverTime":5000}"#;
    hear(&mut host, 409, forked, 2);

    let device = json(host.query(&StepCall::device()).unwrap().as_str());
    assert_eq!(
        text(device.get("meta").unwrap().get("formerReplicas").unwrap()),
        r#"["rp_000000000000000000000000000000b1"]"#
    );
}

// An answer to a command, longer than the law lets one be, was cut or is no server's of the law: nothing of it is taken, and the command goes again as it was.
#[test]
fn an_answer_to_a_command_that_is_longer_than_any_may_be_takes_nothing() {
    let limits = Limits::new().with_scoped_response_max_bytes(ByteCount::new(100));
    let probe = Replica::new(load_probe_registry().unwrap()).with_limits(limits);
    let mut host = MemoryHost::new(&probe);
    let command = r#""cmd":{"name":"probe.capture","args":{}}"#;
    let captured = entry(
        1,
        "ready",
        "self/probe",
        command,
        r#","predictions":[{"scope":"self/probe","d":[]}]"#,
    );
    host.request(&StepCall::seed_device(&johns(&[&captured], ""))).unwrap();
    push(&mut host, "{}", 1);

    let taken = r#"{"n":1,"s":"ok","seq":2,"write":[],"detail":{"windmillKit":{"v":1,"effects":[{"scope":"self/probe","beforeSeq":1,"seq":2,"rows":[]}]}}}"#;
    let step = json(&format!(
        r#"{{"response":{{"status":200,"body":{}}}}}"#,
        answer("ep-1", 1, &[taken])
    ));
    let call = StepCall::push_response(&step, starting_actor(), at(2), &[], &[], &[0; 8]);
    let refused = host.decide_step(&call, None).unwrap_err();

    assert!(
        matches!(refused, HostError::Refused(Refusal::UnreadAnswer)),
        "{refused}"
    );
    assert_eq!(queue(&host), pairs(&[("g1", "sent")]));
}

// The server took the command and told of its scopes out of their order, which no server of the law does. Its word of what it took is not read, and whoever runs the service hears of it; the command is taken all the same: it ends there, and is never sent again.
#[test]
fn a_receipt_out_of_its_order_is_reported_and_its_command_ends_all_the_same() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let command = r#""cmd":{"name":"probe.branch","args":{"parent":"b_00000001","child":"b_00000002","title":"Branch"}}"#;
    let predictions = r#","predictions":[{"scope":"self/probe","d":[]},{"scope":"tree/b_00000001","d":[]},{"scope":"tree/b_00000002","d":[]}]"#;
    let branched = entry(1, "ready", "self/probe", command, predictions);
    let effect = |scope: &str, seq: u64| {
        format!(r#"{{"scope":"{scope}","beforeSeq":1,"seq":{seq},"rows":[]}}"#)
    };
    let origin = effect("self/probe", 2);
    let parent = effect("tree/b_00000001", 3);
    let child = effect("tree/b_00000002", 4);

    let mut heard = Vec::new();
    for effects in [[&origin, &parent, &child], [&origin, &child, &parent]] {
        let mut host = MemoryHost::new(&probe);
        host.request(&StepCall::seed_device(&johns(&[&branched], ""))).unwrap();
        push(&mut host, "{}", 1);

        let taken = format!(
            r#"{{"n":1,"s":"ok","seq":2,"write":[],"detail":{{"windmillKit":{{"v":1,"effects":[{},{},{}]}}}}}}"#,
            effects[0], effects[1], effects[2]
        );
        let turns = hear(&mut host, 200, &answer("ep-1", 1, &[&taken]), 2);

        let told = turns.iter().flat_map(Decided::telemetry);
        let told: Vec<String> = told.map(|word| word.canonical().into_string()).collect();
        heard.push((queue(&host), told));
    }

    assert_eq!(
        heard,
        [
            (pairs(&[("g1", "acked")]), vec![]),
            (
                vec![],
                vec![r#"{"event":"sync-push-malformed"}"#.to_string()]
            ),
        ]
    );
}

// The server stamped the title of the plan ahead of every clock John's phone has seen. The title he gives it next is stamped later still: were it not, the server would keep its own and his would be lost without a word.
#[test]
fn what_is_written_after_a_receipt_is_stamped_later_than_all_the_receipt_says() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    let command = r#""cmd":{"name":"probe.branch","args":{"parent":"b_00000001","child":"b_00000002","title":"Branch"}}"#;
    let predictions = r#","predictions":[{"scope":"self/probe","d":[]},{"scope":"tree/b_00000001","d":[]},{"scope":"tree/b_00000002","d":[]}]"#;
    let branched = entry(1, "ready", "self/probe", command, predictions);
    let plan = r#","confirmed":{"tree/b_00000001":[{"t":"meta","id":"meta","f":{"title":["Parent","1000:0:r_aaaaaaaaaaaa"]},"seq":5,"rc":5000,"ru":5000}]},
                    "cursors":{"tree/b_00000001":{"cursor":"eyJlIjoiZXAtMSIsIm0iOiJsaXZlIiwicyI6NX0",
                                                  "digest":"9dc6740dee98ee2376c6d0c6d34c3564981a75bed01ace6a6efeaecc23df6083","booted":true}}"#;
    host.request(&StepCall::seed_device(&johns(&[&branched], plan))).unwrap();
    push(&mut host, "{}", 1);

    let titled = r#"{"t":"meta","id":"meta","beforeRowSeq":5,"rowSeq":6,"slots":[{"slot":{"kind":"field","name":"title"},"version":{"kind":"stamp","stamp":"9000:0:srv"}}]}"#;
    let taken = format!(
        r#"{{"n":1,"s":"ok","seq":2,"write":[],"detail":{{"windmillKit":{{"v":1,"effects":[
             {{"scope":"self/probe","beforeSeq":1,"seq":2,"rows":[]}},{{"scope":"tree/b_00000001","beforeSeq":5,"seq":6,"rows":[{titled}]}},
             {{"scope":"tree/b_00000002","beforeSeq":null,"seq":null,"rows":[]}}]}}}}}}"#
    );
    hear(&mut host, 200, &answer("ep-1", 1, &[&taken]), 2);

    let retitled = json(
        r#"{"scope":"tree/b_00000001","changes":[{"op":"write","t":"meta","id":"meta","f":{"title":"Johns plan"}}]}"#,
    );
    let binding = json(host.query(&StepCall::binding()).unwrap().as_str());
    let gesture = [GestureId::new("g2")];
    let commit = StepCall::commit(&retitled, &binding, starting_actor(), at(3), &gesture, &[]);
    host.request(&commit).unwrap();

    assert_eq!(queue(&host), pairs(&[("g1", "acked"), ("g2", "ready")]));
    assert_eq!(
        written(&host, "g2"),
        r#"[{"f":{"title":["Johns plan","9000:1:r_aaaaaaaaaaaa"]},"id":"meta","t":"meta"}]"#
    );
}

// John Doe's command titled the plan, and since then he labelled a tag of it, unless someone else titles the plan first. The server stamped the title by its own clock. The label waits for that stamp now: with the one the phone had guessed, the server would take his own title for someone else's and refuse the label.
#[test]
fn a_guard_on_what_a_command_predicted_follows_it_to_the_stamp_its_receipt_says() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    let command = r#""cmd":{"name":"probe.branch","args":{"parent":"b_00000001","child":"b_00000002","title":"Branch"}}"#;
    let predictions = r#","predictions":[{"scope":"self/probe","d":[]},
        {"scope":"tree/b_00000001","d":[{"t":"meta","id":"meta","f":{"title":["Branch","1000:0:r_aaaaaaaaaaaa"]}}]},
        {"scope":"tree/b_00000002","d":[]}]"#;
    let label = r#""d":[{"t":"tag","id":"oak","born":"1000:0:r_aaaaaaaaaaaa","life":["alive","1000:0:r_aaaaaaaaaaaa"],
                        "f":{"label":["Oak","1000:0:r_aaaaaaaaaaaa"]}}],
                   "guard":[{"t":"meta","id":"meta","field":"title","stamp":"1000:0:r_aaaaaaaaaaaa"}]"#;
    let entries = [
        entry(1, "ready", "self/probe", command, predictions),
        entry(2, "ready", "tree/b_00000001", label, ""),
    ];
    let entries: Vec<&str> = entries.iter().map(String::as_str).collect();
    host.request(&StepCall::seed_device(&johns(&entries, ""))).unwrap();
    push(&mut host, r#"{"limit":1}"#, 1);

    let titled = r#"{"t":"meta","id":"meta","beforeRowSeq":5,"rowSeq":6,"slots":[{"slot":{"kind":"field","name":"title"},"version":{"kind":"stamp","stamp":"9000:0:srv"}}]}"#;
    let taken = format!(
        r#"{{"n":1,"s":"ok","seq":2,"write":[],"detail":{{"windmillKit":{{"v":1,"effects":[
             {{"scope":"self/probe","beforeSeq":1,"seq":2,"rows":[]}},{{"scope":"tree/b_00000001","beforeSeq":5,"seq":6,"rows":[{titled}]}},
             {{"scope":"tree/b_00000002","beforeSeq":null,"seq":null,"rows":[]}}]}}}}}}"#
    );
    hear(&mut host, 200, &answer("ep-1", 1, &[&taken]), 2);

    assert_eq!(queue(&host), pairs(&[("g1", "acked"), ("g2", "ready")]));
    let replica = first_replica(&host);
    let labelled = &replica.get("outbox").unwrap().as_array().unwrap()[1];
    assert_eq!(
        text(labelled.get("intent").unwrap().get("guard").unwrap()),
        r#"[{"field":"title","id":"meta","stamp":"9000:0:srv","t":"meta"}]"#
    );
}
