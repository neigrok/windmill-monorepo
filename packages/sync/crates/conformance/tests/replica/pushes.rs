use std::fs;

use sync_conformance::errors::HostError;
use sync_conformance::probe::{PROBE_REGISTRY, load_probe_registry};
use sync_conformance::replica::client_steps::{StepCall, StepHost, starting_actor};
use sync_conformance::replica::door_host::{DoorHost, DoorOutcome};
use sync_conformance::replica::memory_host::MemoryHost;
use sync_core::id::ReplicaId;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::limits::PUSH_MAX_BYTES;
use sync_core::stamp::Actor;
use sync_replica::call::{Call, Heard, Query, Request};
use sync_replica::clock::ClockReading;
use sync_replica::decisions::sender::hello::Hello;
use sync_replica::door::Door;
use sync_replica::errors::Refusal;
use sync_replica::heard::sender::SenderWord;
use sync_replica::instance::actor::EngineActor;
use sync_replica::instance::sender::ServerAsk;
use sync_replica::model::replica_meta::Binding;
use sync_replica::outcome::Decided;
use sync_replica::queries::binding::BindingQuery;
use sync_replica::replica::Replica;
use sync_replica::sender::server_answer::ServerAnswer;

// What a host does with the sender beyond the corpus's steps: a queue longer than one push, an answer taken over several turns, and what is asked of the server next.

fn json(text: &str) -> Json {
    Json::parse(text.as_bytes()).unwrap()
}

// A gesture John Doe made, of one card: a new one, or a title over one that is there.
fn entry(order: u64, state: &str, card: &str, creates: bool) -> String {
    let release_at = if state == "held" { 9000 } else { 0 };
    let life = match creates {
        true => r#""born":"1000:0:r_aaaaaaaaaaaa","life":["alive","1000:0:r_aaaaaaaaaaaa"],"#,
        false => "",
    };
    format!(
        r#"{{"localId":"g{order}/0","gestureId":"g{order}","scope":"self/probe","state":"{state}","commitOrder":{order},
             "lineage":"John Doe","releaseAt":{release_at},"stamp":"1000:0:r_aaaaaaaaaaaa",
             "intent":{{"scope":"self/probe","gestureId":"g{order}",
                       "d":[{{"t":"card","id":"{card}",{life}"f":{{"title":["Task {order}","1000:0:r_aaaaaaaaaaaa"]}}}}]}}}}"#
    )
}

fn johns(entries: &[String]) -> Json {
    json(&format!(
        r#"{{"active":"rp_000000000000000000000000000000b1","replicas":[{{
             "meta":{{"replica":"rp_000000000000000000000000000000b1","state":"bound","account":"John Doe","nextN":1,
                     "hlc":{{"ms":1000,"counter":0}},"hlcHigh":"1000:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,
                     "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false}},
             "outbox":[{}]}}]}}"#,
        entries.join(",")
    ))
}

fn new_cards(orders: std::ops::RangeInclusive<u64>) -> Vec<String> {
    orders.map(|order| entry(order, "ready", &format!("card{order:04}"), true)).collect()
}

fn at(mono: u64) -> ClockReading {
    ClockReading::new(5000 + mono, mono, "first boot")
}

fn push(host: &mut MemoryHost<'_>, mono: u64) -> Option<Json> {
    let call = StepCall::push(&json("{}"), starting_actor(), at(mono));
    let decided = host.decide_step(&call, None).unwrap();
    let answer = json(decided.answer().unwrap().canonical().as_str());
    Some(answer).filter(|answer| *answer != Json::Null)
}

fn answer(
    host: &mut MemoryHost<'_>,
    status: u64,
    body: &str,
    mono: u64,
) -> Result<Decided, HostError> {
    let step = json(&format!(
        r#"{{"response":{{"status":{status},"body":{body}}}}}"#
    ));
    let call = StepCall::push_response(&step, starting_actor(), at(mono), &[], &[], &[0; 8]);
    host.decide_step(&call, None)
}

// An answer that takes nothing of a push, to a device whose sleeps are half of the longest they may be.
fn refuse_whole(host: &mut MemoryHost<'_>, status: u64, mono: u64) -> Result<Decided, HostError> {
    let step = json(&format!(
        r#"{{"response":{{"status":{status},"body":{{}}}}}}"#
    ));
    let half = [128, 0, 0, 0, 0, 0, 0, 0];
    let call = StepCall::push_response(&step, starting_actor(), at(mono), &[], &[], &half);
    host.decide_step(&call, None)
}

// An answer that takes every entry up to a number, each at a seq of its own.
fn taken(through: u64) -> String {
    let results: Vec<String> =
        (1..=through).map(|n| format!(r#"{{"n":{n},"s":"ok","seq":{n}}}"#)).collect();
    format!(
        r#"{{"as":"John Doe","epoch":"ep-1","serverTime":5000,"lastN":{through},"results":[{}]}}"#,
        results.join(",")
    )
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

fn queued(host: &MemoryHost<'_>, state: &str) -> usize {
    let device = json(host.query(&StepCall::device()).unwrap().as_str());
    let replica = &device.get("replicas").unwrap().as_array().unwrap()[0];
    let entries = replica.get("outbox").and_then(Json::as_array).unwrap_or_default().iter();
    entries.filter(|entry| entry.get("state").unwrap().as_str() == Some(state)).count()
}

fn acked_through(host: &MemoryHost<'_>) -> Option<u64> {
    let device = json(host.query(&StepCall::device()).unwrap().as_str());
    let replica = &device.get("replicas").unwrap().as_array().unwrap()[0];
    replica.get("meta").unwrap().get("ackThrough").unwrap().as_number().unwrap().safe_count()
}

// A card is made in a held gesture and retitled six hundred times since, which all waits with it. The two made after are sent all the same, though a push reads the first of a long queue alone until those do not fill it.
#[test]
fn a_push_reads_past_whatever_waits_behind_a_held_gesture() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    let mut entries = vec![entry(1, "held", "card0001", true)];
    entries.extend((2..=601).map(|order| entry(order, "ready", "card0001", false)));
    entries.extend(new_cards(602..=603));
    host.request(&StepCall::seed_device(&johns(&entries))).unwrap();

    let body = push(&mut host, 1).unwrap();

    assert_eq!(
        carried(&body),
        [(1, "g602".to_string()), (2, "g603".to_string())]
    );
    assert_eq!(
        [
            queued(&host, "sent"),
            queued(&host, "ready"),
            queued(&host, "held")
        ],
        [2, 600, 1]
    );
}

// The server took a push of forty. The process that heard it ends once a part of it is in, and the next one says the rest again, under the numbers they went with: each gesture is answered once.
#[test]
fn a_process_that_ends_between_two_turns_of_an_answer_is_told_the_rest_of_it_again() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    host.request(&StepCall::seed_device(&johns(&new_cards(1..=40)))).unwrap();
    let whole = carried(&push(&mut host, 1).unwrap());

    // The first turn checks the answer and takes nothing of it, and each after it takes sixteen.
    let mut turns = Vec::new();
    for _ in 0..3 {
        let decided = answer(&mut host, 200, &taken(40), 2).unwrap();
        turns.push((
            decided.next().again(),
            queued(&host, "sent"),
            queued(&host, "acked"),
        ));
    }
    assert_eq!(turns, [(true, 40, 0), (true, 24, 16), (true, 8, 32)]);
    assert_eq!(acked_through(&host), Some(0));

    let mut next = MemoryHost::reopened(&probe, host.store().clone());
    let again = carried(&push(&mut next, 3).unwrap());
    assert_eq!(again, whole[32..]);

    let mut turns = 0;
    let last = loop {
        let decided = answer(&mut next, 200, &taken(40), 4).unwrap();
        turns += 1;
        if !decided.next().again() {
            break decided;
        }
    };
    assert_eq!(turns, 2);
    assert_eq!([queued(&next, "sent"), queued(&next, "acked")], [0, 40]);
    assert_eq!(acked_through(&next), Some(40));

    let wanted = last.instance().unwrap().puller().wanted().iter();
    let wanted: Vec<String> = wanted.map(|scope| scope.to_string()).collect();
    assert_eq!(wanted, ["self/probe"]);
    assert_eq!(push(&mut next, 5), None);
}

// An answer that does not hold together is refused whole: its host says there was none, and the same push goes again after a while.
#[test]
fn an_answer_that_cannot_be_read_takes_nothing_and_the_same_push_goes_again() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    host.request(&StepCall::seed_device(&johns(&new_cards(1..=2)))).unwrap();
    let sent = push(&mut host, 1000);
    let stored = host.query(&StepCall::device()).unwrap();

    let unread = [
        "null",
        r#""a page of the network's own""#,
        r#"{"as":"John Doe","epoch":"ep-1","serverTime":5000,"lastN":2,"results":[{"n":1,"s":"ok"}]}"#,
        r#"{"as":"John Doe","epoch":"ep-1","serverTime":5000,"lastN":2,"results":[{"n":1,"s":"late","seq":1}]}"#,
        r#"{"as":"John Doe","serverTime":5000,"lastN":2,"results":[]}"#,
    ];
    for body in unread {
        let refused = answer(&mut host, 200, body, 1100).unwrap_err();
        assert!(
            matches!(refused, HostError::Refused(Refusal::UnreadAnswer)),
            "{body}: {refused}"
        );
    }
    assert_eq!(host.query(&StepCall::device()).unwrap(), stored);
    assert_eq!(host.instance().sender().ask(), None);

    // Half of the first sleep's second, as the byte drawn says.
    let gave_up = Heard::Sender(SenderWord::Unanswered {
        moment: at(1100),
        live: false,
        drawn: [128, 0, 0, 0, 0, 0, 0, 0],
    });
    let prepared = probe.prepare(&gave_up, host.instance());
    assert_eq!(prepared.next().ask(), Some(ServerAsk::Push { at: 1600 }));
    assert_eq!(push(&mut host, 1600), sent);
}

// Nothing is sent before the server said hello, and nothing once it named another registry; a kick asks at once, though no earlier than a server asked for.
#[test]
fn a_sender_asks_for_a_hello_first_and_then_for_a_push_no_earlier_than_its_server_allows() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    host.request(&StepCall::seed_device(&johns(&new_cards(1..=1)))).unwrap();
    let kicked = |host: &MemoryHost<'_>, mono: u64| {
        let kick = Heard::Sender(SenderWord::Kick { moment: at(mono) });
        probe.prepare(&kick, host.instance()).next().ask()
    };

    let mut starting = MemoryHost::reopened(&probe, host.store().clone());
    starting
        .request(&StepCall::engine_start(
            &json("{}"),
            &[],
            &[starting_actor()],
            &[],
        ))
        .unwrap();
    assert_eq!(kicked(&starting, 10), Some(ServerAsk::Hello { at: 10 }));
    assert_eq!(push(&mut starting, 10), None);

    // A network's own page is no word of the server's, so it names no registry.
    let hello = |body: &str| {
        let step = json(&format!(r#"{{"response":{{"status":200,"body":{body}}}}}"#));
        StepCall::hello(&step, starting_actor(), &at(15), &[0; 8])
    };
    let refused = starting.decide_step(&hello("null"), None).unwrap_err();
    assert!(
        matches!(refused, HostError::Refused(Refusal::UnreadAnswer)),
        "{refused}"
    );

    assert_eq!(kicked(&host, 20), Some(ServerAsk::Push { at: 20 }));
    push(&mut host, 20).unwrap();
    assert_eq!(kicked(&host, 30), None);

    let busy = r#"{"error":"busy","retryAfterMs":3000,"serverTime":5000}"#;
    let decided = answer(&mut host, 503, busy, 100).unwrap();
    assert_eq!(decided.next().ask(), Some(ServerAsk::Push { at: 3100 }));
    assert_eq!(kicked(&host, 200), Some(ServerAsk::Push { at: 3100 }));
    assert_eq!(kicked(&host, 4000), Some(ServerAsk::Push { at: 4000 }));

    // A process that starts within that wait finds it in the store, and is told how much of it is left.
    let mut next = MemoryHost::reopened(&probe, host.store().clone());
    let early = StepCall::push(&json("{}"), starting_actor(), at(1100));
    let decided = next.decide_step(&early, None).unwrap();
    assert_eq!(
        decided.answer().unwrap().canonical(),
        Canonical::new(&Json::Null)
    );
    assert_eq!(decided.next().ask(), Some(ServerAsk::Push { at: 3100 }));
}

// A hello went out with nobody signed in, and John Doe signed in under the same replica before its answer came. What the server says of itself is taken, and that it knows nobody is no word of John's credential: his work goes, after a hello of his own where this one opened nothing.
#[test]
fn a_hello_asked_for_before_a_person_signed_in_does_not_sign_him_out() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mine = entry(1, "ready", "card0001", true).replace("John Doe", "anon");
    let nobody = json(&format!(
        r#"{{"active":"rp_000000000000000000000000000000a1","replicas":[{{
             "meta":{{"replica":"rp_000000000000000000000000000000a1","state":"anon","nextN":1,
                     "hlc":{{"ms":1000,"counter":0}},"hlcHigh":"1000:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,
                     "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false}},
             "outbox":[{mine}]}}]}}"#
    ));
    let served = r#"{"as":null,"epoch":"ep-1","minSchema":1,"registry":"probe","schema":1,"serverTime":5000}"#;
    let turned_away = r#"{"error":"unauthenticated"}"#;

    let after = |status: u16, body: &str| {
        let mut host = MemoryHost::new(&probe);
        host.request(&StepCall::seed_device(&nobody)).unwrap();
        let start = StepCall::engine_start(&json("{}"), &[], &[starting_actor()], &[]);
        host.request(&start).unwrap();
        let binding = host.read(&Query::Binding(BindingQuery)).unwrap();
        let binding = Binding::decode(&json(binding.canonical().as_str())).unwrap();

        let sign_in = json(r#"{"account":"John Doe","decisions":{"probe":"add"}}"#);
        host.request(&StepCall::sign_in(&sign_in, &[])).unwrap();
        let answer = ServerAnswer::new(status, body.as_bytes(), at(10), at(10));
        let hello = Hello::new("1", answer, Some(binding), false, host.instance());
        let call = Call::new(Request::Hello(Box::new(hello)));
        let decided = host.decide(&call.with_draws(&[128, 0, 0, 0, 0, 0, 0, 0])).unwrap();
        (decided.next().ask(), push(&mut host, 20).is_some())
    };

    assert_eq!(after(200, served), (Some(ServerAsk::Push { at: 10 }), true));
    assert_eq!(
        after(401, turned_away),
        (Some(ServerAsk::Hello { at: 510 }), false)
    );
}

// What a command does is known only once it is answered, so what John Doe made after it waits.
#[test]
fn what_was_made_after_a_command_waits_until_the_command_is_answered() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let start = r#"{"localId":"g2/0","gestureId":"g2","scope":"self/probe","state":"ready","commitOrder":2,
                    "lineage":"John Doe","releaseAt":0,"stamp":"1000:0:r_aaaaaaaaaaaa",
                    "intent":{"scope":"self/probe","gestureId":"g2",
                              "cmd":{"name":"probe.start","args":{"id":"run00009","startedAt":1000}}}}"#;
    let entries = [
        entry(1, "ready", "card0001", true),
        start.to_string(),
        entry(3, "ready", "card0003", true),
    ];
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&johns(&entries))).unwrap();

    let first = push(&mut host, 1).unwrap();
    let again = push(&mut host, 2).unwrap();
    while answer(&mut host, 200, &taken(2), 3).unwrap().next().again() {}
    let after = push(&mut host, 4).unwrap();

    let both = [(1, "g1".to_string()), (2, "g2".to_string())];
    assert_eq!(carried(&first), both);
    assert_eq!(carried(&again), both);
    assert_eq!(carried(&after), [(3, "g3".to_string())]);
}

// Whoever is leaving is asked what becomes of the rest of his work, and a replica whose account is signed out for its server waits for its credential. Neither sends an entry meanwhile, nor numbers one.
#[test]
fn nothing_is_sent_while_a_sign_out_asks_what_becomes_of_it_or_the_account_is_signed_out() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let stored = Canonical::new(&johns(&new_cards(1..=2))).into_string();
    let with_sign_out =
        |sign_out: &str| stored.replacen('{', &format!(r#"{{"meta":{{"signOut":{sign_out}}},"#), 1);
    let asking = with_sign_out(r#"{"holder":"first tab","phase":"decision"}"#);
    let flushing = with_sign_out(r#"{"holder":"first tab","phase":"flush","deadline":10000}"#);
    let signed_out = stored.replace(r#""authPaused":false"#, r#""authPaused":true"#);
    let numbered = |stored: &str, mono: u64| {
        let mut host = MemoryHost::new(&replica);
        host.request(&StepCall::seed_device(&json(stored))).unwrap();
        let sent = push(&mut host, mono).map_or(0, |body| carried(&body).len());
        assert_eq!(queued(&host, "sent"), sent);
        sent
    };

    assert_eq!(numbered(&asking, 1), 0);
    assert_eq!(numbered(&flushing, 4999), 2);
    assert_eq!(numbered(&flushing, 5000), 0);
    assert_eq!(numbered(&signed_out, 1), 0);
}

// The commas between the entries count: over four lengths next to each other the last card fits, and then waits for the next push, and no body is over the limit.
#[test]
fn a_push_is_never_a_byte_over_its_limit() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let sent = |padding: usize| {
        let title = format!("Task 1 {}", "x".repeat(padding));
        let mut entries = new_cards(1..=3);
        entries[0] = entries[0].replace("Task 1", &title);
        let mut host = MemoryHost::new(&replica);
        host.request(&StepCall::seed_device(&johns(&entries))).unwrap();
        let body = push(&mut host, 1).unwrap();
        (carried(&body).len(), Canonical::new(&body).as_str().len())
    };

    let most = PUSH_MAX_BYTES.get();
    let (_, unpadded) = sent(0);
    let fitting = most - unpadded;

    assert_eq!(sent(fitting - 1), (3, most - 1));
    assert_eq!(sent(fitting), (3, most));
    assert_eq!(sent(fitting + 1).0, 2);
    assert_eq!(sent(fitting + 2).0, 2);
}

// The end of a run waits behind its start, which John Doe may still take back, and what he made after the end waits with it: once the end is answered it may read otherwise.
#[test]
fn what_was_made_after_a_command_that_waits_itself_waits_with_it() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let command = |order: u64, state: &str, release_at: u64, cmd: &str| {
        format!(
            r#"{{"localId":"g{order}/0","gestureId":"g{order}","scope":"self/probe","state":"{state}","commitOrder":{order},
                 "lineage":"John Doe","releaseAt":{release_at},"stamp":"1000:0:r_aaaaaaaaaaaa",
                 "intent":{{"scope":"self/probe","gestureId":"g{order}","cmd":{cmd}}},
                 "predict":[{{"t":"run","id":"run00009","born":"1000:0:r_aaaaaaaaaaaa","life":["alive","1000:0:r_aaaaaaaaaaaa"]}}]}}"#
        )
    };
    let start = r#"{"name":"probe.start","args":{"id":"run00009","startedAt":1000}}"#;
    let end = r#"{"name":"probe.end","args":{"runId":"run00009","endedAt":2000}}"#;
    let entries = [
        command(1, "held", 9000, start),
        command(2, "ready", 0, end),
        entry(3, "ready", "card0003", true),
    ];
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&johns(&entries))).unwrap();

    assert_eq!(push(&mut host, 1), None);
    assert_eq!(queued(&host, "ready"), 2);
}

// The server took a card, was restored to a copy from before it, and took the next card since. Whether it still holds the first nobody can say, so nothing of its answer counts and both go again under a new id.
#[test]
fn a_restored_server_is_sent_again_what_it_took_before_and_what_it_takes_now() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&johns(&new_cards(1..=2)))).unwrap();
    let first = StepCall::push(&json(r#"{"limit":1}"#), starting_actor(), at(1));
    host.decide_step(&first, None).unwrap();
    while answer(&mut host, 200, &taken(1), 2).unwrap().next().again() {}
    assert_eq!(queued(&host, "acked"), 1);
    push(&mut host, 3).unwrap();

    let restored = taken(2).replace("ep-1", "ep-2");
    let minted = [ReplicaId::new("rp_000000000000000000000000000000b2").unwrap()];
    let actors = [EngineActor::new(Actor::new("r_bbbbbbbbbbbb").unwrap()).unwrap()];
    let step = json(&format!(
        r#"{{"response":{{"status":200,"body":{restored}}}}}"#
    ));
    let answered =
        StepCall::push_response(&step, starting_actor(), at(4), &minted, &actors, &[0; 8]);
    while host.decide_step(&answered, None).unwrap().next().again() {}

    let again = [(1, "g1".to_string()), (2, "g2".to_string())];
    let request = StepCall::push(&json("{}"), starting_actor(), at(5));
    let request = host.decide_step(&request, None).unwrap();
    let request = json(request.answer().unwrap().canonical().as_str());
    assert_eq!(carried(&request), again);
    assert_eq!(
        request.get("replica").unwrap().as_str(),
        Some("rp_000000000000000000000000000000b2")
    );
}

// A release of the server that calls every push malformed is taken at its word, as the law says: each push is halved at once until one entry goes alone, and that one ends refused. The next push then waits, longer each time, and John Doe, who goes on tapping, cuts no wait short. In the end nothing is left to send, and all he wrote stands in his notices: the title he gave a card later beside the card.
#[test]
fn a_server_that_takes_no_push_empties_a_queue_slowly_and_leaves_every_word_in_the_notices() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let mut entries = new_cards(1..=4);
    entries.push(entry(5, "ready", "card0001", false));
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&johns(&entries))).unwrap();

    let mut sent = Vec::new();
    let mut mono = 1;
    while let Some(body) = push(&mut host, mono) {
        refuse_whole(&mut host, 400, mono).unwrap();
        let tapped = Heard::Sender(SenderWord::Kick { moment: at(mono) });
        let kicked = replica.prepare(&tapped, host.instance()).next().ask();
        let Some(ServerAsk::Push { at: next }) = kicked else {
            panic!("a push is asked for");
        };

        let waited = next - mono;
        if waited > 0 {
            assert_eq!(push(&mut host, next - 1), None);
        }
        sent.push((carried(&body).len(), waited));
        mono = next;
    }

    assert_eq!(
        sent,
        [
            (5, 0),
            (3, 0),
            (2, 0),
            (1, 500),
            (3, 0),
            (2, 0),
            (1, 1000),
            (2, 0),
            (1, 2000),
            (1, 4000),
        ]
    );
    let device = json(host.query(&StepCall::device()).unwrap().as_str());
    let johns = &device.get("replicas").unwrap().as_array().unwrap()[0];
    assert!(johns.get("outbox").is_none_or(|outbox| outbox.as_array().unwrap().is_empty()));
    let notices = johns.get("notices").unwrap().as_array().unwrap().iter();
    let told: Vec<(&str, Vec<String>)> = notices
        .map(|notice| {
            let said = Canonical::new(notice).into_string();
            let titles = (1..=5).map(|order| format!("Task {order}"));
            let titles = titles.filter(|title| said.contains(title));
            (
                notice.get("code").unwrap().as_str().unwrap(),
                titles.collect(),
            )
        })
        .collect();
    assert_eq!(
        told,
        [
            ("invalid", vec!["Task 1".to_string(), "Task 5".to_string()]),
            ("invalid", vec!["Task 2".to_string()]),
            ("invalid", vec!["Task 3".to_string()]),
            ("invalid", vec!["Task 4".to_string()]),
        ]
    );
}

// While the push of John Doe's first tab was out, his second tab heard that the replica's id is forked, and sent the card again under a new id and the same number. The answer to the first tab says nothing of that push.
#[test]
fn an_answer_to_a_push_of_an_id_the_store_no_longer_has_takes_nothing_of_the_id_it_has() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&johns(&new_cards(1..=1)))).unwrap();
    push(&mut host, 1).unwrap();

    let second_tab = EngineActor::new(Actor::new("r_cccccccccccc").unwrap()).unwrap();
    let minted = [ReplicaId::new("rp_000000000000000000000000000000b2").unwrap()];
    let actors = [EngineActor::new(Actor::new("r_bbbbbbbbbbbb").unwrap()).unwrap()];
    let forked = json(
        r#"{"response":{"status":409,"body":{"as":"John Doe","epoch":"ep-1","error":"replica-forked","serverTime":5000}}}"#,
    );
    let forked = StepCall::push_response(&forked, second_tab, at(2), &minted, &actors, &[0; 8]);
    host.decide_step(&forked, None).unwrap();
    host.decide_step(&StepCall::push(&json("{}"), second_tab, at(3)), None).unwrap();
    assert_eq!(queued(&host, "sent"), 1);

    let answered = answer(&mut host, 200, &taken(1), 4).unwrap();
    assert!(!answered.next().again());
    assert_eq!(answered.next().ask(), Some(ServerAsk::Push { at: 0 }));
    assert_eq!((queued(&host, "sent"), queued(&host, "acked")), (1, 0));
}

// Two cards of John Doe's are truly malformed, with good ones behind each. Each costs what is behind it one short wait: the push that is taken between them begins the count anew.
#[test]
fn an_entry_that_is_malformed_itself_costs_those_behind_it_one_short_wait() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&johns(&new_cards(1..=4)))).unwrap();

    let mut waited = Vec::new();
    let mut mono = 1;
    while let Some(body) = push(&mut host, mono) {
        let sent = carried(&body);
        let malformed = sent.iter().any(|(_, gesture)| gesture == "g1" || gesture == "g3");
        let answered = match malformed {
            true => refuse_whole(&mut host, 400, mono).unwrap(),
            false => loop {
                let last = sent.last().unwrap().0;
                let answered = answer(&mut host, 200, &taken(last), mono).unwrap();
                if !answered.next().again() {
                    break answered;
                }
            },
        };
        let Some(ServerAsk::Push { at: next }) = answered.next().ask() else {
            panic!("a push is asked for");
        };

        if next > mono {
            waited.push(next - mono);
        }
        mono = next.max(mono);
    }

    assert_eq!(waited, [500, 500]);
    assert_eq!(queued(&host, "acked"), 2);
}

// Before the wait, an hour of such a server took a queue of 6,000 entries whole. Its answers take no time here, which is the worst a network can do, and each sleep is half of the longest it may be.
#[test]
fn an_hour_of_a_server_that_takes_no_push_costs_a_queue_some_thirty_entries() {
    let replica = Replica::new(load_probe_registry().unwrap());

    for status in [400, 413] {
        let mut host = MemoryHost::new(&replica);
        host.request(&StepCall::seed_device(&johns(&new_cards(1..=100)))).unwrap();

        let mut mono = 1;
        while mono < 3_600_000 {
            push(&mut host, mono).unwrap();
            let refused = refuse_whole(&mut host, status, mono).unwrap();
            let Some(ServerAsk::Push { at: next }) = refused.next().ask() else {
                panic!("a push is asked for");
            };
            mono = next.max(mono);
        }

        assert_eq!(queued(&host, "ready") + queued(&host, "sent"), 68);
    }
}

// The wait is in the store as one the server asked for is, so that an engine started anew does not begin with the next entry at once.
#[test]
fn an_engine_started_anew_waits_out_what_a_refused_entry_left() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&johns(&new_cards(1..=2)))).unwrap();
    for _ in 0..2 {
        push(&mut host, 1).unwrap();
        refuse_whole(&mut host, 400, 1).unwrap();
    }

    let mut host = MemoryHost::reopened(&replica, host.store().clone());
    assert_eq!(push(&mut host, 500), None);
    assert_eq!(
        carried(&push(&mut host, 501).unwrap()),
        [(1, "g2".to_string())]
    );
}

// A person's words are in a card's title, its id, a run's label and what a server says of them. However a push goes, no word of theirs is in what a host may log: the first frame of an outcome, an error's text, an event or telemetry.
#[test]
fn nothing_a_host_may_log_of_a_push_and_its_answers_holds_what_a_person_wrote() {
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();
    let card = entry(1, "ready", "card_canary1", true).replace("Task 1", "canary");
    let start = r#"{"localId":"g2/0","gestureId":"g2","scope":"self/probe","state":"ready","commitOrder":2,
                    "lineage":"John Doe","releaseAt":0,"stamp":"1000:0:r_aaaaaaaaaaaa",
                    "intent":{"scope":"self/probe","gestureId":"g2",
                              "cmd":{"name":"probe.start","args":{"id":"run_canary1","startedAt":1000,"label":"canary"}}}}"#;
    let refusal = r#"{"n":1,"s":"refused","code":"cap","detail":{"note":"canary"}}"#;
    let refused = taken(2).replace(r#"{"n":1,"s":"ok","seq":1}"#, refusal);
    let answers = [
        (200, taken(2)),
        (200, refused.clone()),
        (200, refused.replace(r#""cap""#, r#""canary""#)),
        (200, taken(2).replace("John Doe", "canary")),
        (200, taken(2).replace("ep-1", "canary")),
        (200, taken(2).replace(r#""seq":2"#, r#""seq":"canary""#)),
        (200, r#"{"canary":"canary"}"#.to_string()),
        (400, r#"{"error":"canary"}"#.to_string()),
        (
            409,
            r#"{"as":"John Doe","epoch":"ep-1","error":"canary"}"#.to_string(),
        ),
        (
            409,
            r#"{"as":"John Doe","epoch":"ep-1","error":"replica-forked"}"#.to_string(),
        ),
        (503, r#"{"error":"canary"}"#.to_string()),
    ];

    let mut heard = 0;
    for (status, body) in answers {
        let mut host = DoorHost::new(&door);
        let device = johns(&[card.clone(), start.to_string()]);
        host.request(&StepCall::seed_device(&device)).unwrap();
        let answer = json(&format!(
            r#"{{"response":{{"status":{status},"body":{body}}}}}"#
        ));
        let minted = [ReplicaId::new("rp_000000000000000000000000000000b2").unwrap()];
        let actors = [EngineActor::new(Actor::new("r_bbbbbbbbbbbb").unwrap()).unwrap()];
        let push = StepCall::push(&json("{}"), starting_actor(), at(1));
        let answered =
            StepCall::push_response(&answer, starting_actor(), at(2), &minted, &actors, &[0; 8]);

        let mut said: Vec<String> = Vec::new();
        for call in [&push, &answered, &answered] {
            let mut crossing = host.crossing(call);
            loop {
                let outcome = door.decide(&crossing.frames());
                let first = outcome.frames().unwrap()[0].to_vec();
                said.push(String::from_utf8(first).unwrap());
                let outcome = DoorOutcome::new(&outcome).unwrap();
                if outcome.text("outcome").unwrap() != "lacks" {
                    break;
                }
                for (selection, asked) in outcome.rows().unwrap() {
                    crossing.load(selection, &host.store().load(&asked));
                }
            }

            let ended = host.decide(host.crossing(call));
            said.extend(ended.err().map(|error| error.to_string()));
        }
        said.extend(host.events().iter().map(|event| event.as_str().to_string()));
        said.extend(host.telemetry().iter().map(|word| word.as_str().to_string()));

        heard += said.len();
        let spoken = said.iter().find(|said| said.contains("canary"));
        assert_eq!(spoken, None, "after {status} {body}");
    }
    assert_ne!(heard, 0);
}
