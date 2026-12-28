use sync_conformance::errors::HostError;
use sync_conformance::probe::load_probe_registry;
use sync_conformance::replica::client_steps::{StepCall, StepHost, starting_actor};
use sync_conformance::replica::memory_host::MemoryHost;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_replica::call::Heard;
use sync_replica::clock::ClockReading;
use sync_replica::errors::Refusal;
use sync_replica::heard::sender::SenderWord;
use sync_replica::instance::sender::ServerAsk;
use sync_replica::outcome::Decided;
use sync_replica::replica::Replica;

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

    let scopes: Vec<String> = last.next().acked().iter().map(|scope| scope.to_string()).collect();
    assert_eq!(scopes, ["self/probe"]);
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
