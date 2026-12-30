use std::fs;

use sync_conformance::probe::{PROBE_REGISTRY, load_probe_registry};
use sync_conformance::replica::client_steps::{StepCall, StepHost, starting_actor};
use sync_conformance::replica::door_host::{DoorHost, DoorOutcome};
use sync_conformance::replica::memory_host::MemoryHost;
use sync_core::cursor::{Cursor, CursorMode};
use sync_core::digest::Digest;
use sync_core::id::{GestureId, ReplicaId, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::row::Row;
use sync_core::seq::Seq;
use sync_core::stamp::Actor;
use sync_replica::call::{Call, Heard, Request};
use sync_replica::clock::ClockReading;
use sync_replica::decisions::puller::pull::Pull;
use sync_replica::door::Door;
use sync_replica::heard::puller::PullerWord;
use sync_replica::instance::actor::EngineActor;
use sync_replica::instance::open::OpenScope;
use sync_replica::instance::sender::ServerAsk;
use sync_replica::limits::Limits;
use sync_replica::model::device_meta::ForkGuard;
use sync_replica::outcome::Decided;
use sync_replica::queries::whole::WholeQuery;
use sync_replica::replica::Replica;
use sync_replica::views::view::ViewKind;

// What a host does with the puller beyond the corpus's steps: an answer taken over many turns with a person at work between them, one that is cut anywhere, and when the next pull is due.

fn json(text: &str) -> Json {
    Json::parse(text.as_bytes()).unwrap()
}

// John Doe's store under epoch `ep-1`: his bound replica, and what else a test gives it.
fn johns(rest: &str) -> Json {
    json(&format!(
        r#"{{"active":"rp_000000000000000000000000000000b1","replicas":[{{
             "meta":{{"replica":"rp_000000000000000000000000000000b1","state":"bound","account":"John Doe","nextN":1,
                     "hlc":{{"ms":1000,"counter":0}},"hlcHigh":"1000:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,
                     "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false}}{rest}}}]}}"#
    ))
}

// An entry the server took under a seq, or one still to be sent where it has none.
fn entry(order: u64, scope: &str, delta: &str, taken_at: Option<u64>) -> String {
    let state = match taken_at {
        Some(seq) => format!(r#""state":"acked","resultEpoch":"ep-1","resultSeq":{seq}"#),
        None => r#""state":"ready""#.to_string(),
    };
    format!(
        r#"{{"localId":"g{order}/0","gestureId":"g{order}","lineage":"John Doe","scope":"{scope}",{state},
             "commitOrder":{order},"releaseAt":0,"stamp":"1000:0:r_aaaaaaaaaaaa",
             "intent":{{"scope":"{scope}","gestureId":"g{order}","d":[{delta}]}}}}"#
    )
}

fn title(id: &str, title: &str) -> String {
    format!(r#"{{"t":"card","id":"{id}","f":{{"title":["{title}","5000:0:r_aaaaaaaaaaaa"]}}}}"#)
}

fn card(id: &str, title: &str, seq: u64) -> String {
    format!(
        r#"{{"born":"1000:0:r_cccccccccccc","f":{{"title":["{title}","{seq}:0:r_cccccccccccc"]}},"id":"{id}",
             "life":["alive","1000:0:r_cccccccccccc"],"rc":1000,"ru":1000,"seq":{seq},"t":"card"}}"#
    )
}

fn cards(seqs: std::ops::RangeInclusive<u64>, word: &str) -> Vec<String> {
    seqs.map(|seq| card(&format!("card{seq:04}"), &format!("{word} {seq}"), seq)).collect()
}

fn cursor(epoch: &str, seq: u64) -> String {
    Cursor::live(epoch, Seq::new(seq).unwrap(), None).encode()
}

fn digest(rows: &[String]) -> String {
    let registry = load_probe_registry().unwrap();
    let hashes = rows.iter().map(|row| {
        let row = Row::decode_paged(&registry, &json(row)).unwrap();
        row.page_form().hash()
    });
    hashes.fold(Digest::ZERO, |digest, hash| digest.apply(None, hash)).to_string()
}

// A page that brings a scope to its head, at which the scope holds the rows of `all`.
fn page(scope: &str, rows: &[String], seq: u64, all: &[String]) -> String {
    format!(
        r#"{{"scope":"{scope}","kind":"rows","rows":[{}],"cursor":"{}","more":false,"seq":{seq},"digest":"{}"}}"#,
        rows.join(","),
        cursor("ep-1", seq),
        digest(all)
    )
}

fn answer(epoch: &str, pages: &[String]) -> String {
    format!(
        r#"{{"as":"John Doe","epoch":"{epoch}","serverTime":5000,"pages":[{}]}}"#,
        pages.join(",")
    )
}

fn at(mono: u64) -> ClockReading {
    ClockReading::new(5000 + mono, mono, "first boot")
}

// A host whose turns take two rows and settle one entry.
fn small_turns() -> Replica {
    let limits = Limits::new().with_rows_per_turn(2).with_settled_per_turn(1);
    Replica::new(load_probe_registry().unwrap()).with_limits(limits)
}

// An engine started over the store, with a person before it or none.
fn start(host: &mut MemoryHost<'_>, present: bool) {
    let step = json(&format!(r#"{{"present":{present}}}"#));
    let guard = [ForkGuard::new("fg_00000000000000000000000000000001")];
    host.request(&StepCall::engine_start(
        &step,
        &[],
        &[starting_actor()],
        &guard,
    ))
    .unwrap();
}

// The hello that lets it ask on, and when it pulls then.
fn hello(host: &mut MemoryHost<'_>, mono: u64) -> Option<u64> {
    let body = r#"{"as":"John Doe","epoch":"ep-1","minSchema":1,"registry":"probe","schema":1,"serverTime":5000}"#;
    let step = json(&format!(r#"{{"response":{{"status":200,"body":{body}}}}}"#));
    let call = StepCall::hello(&step, starting_actor(), &at(mono), &[0; 8]);
    host.decide_step(&call, None).unwrap().next().pull()
}

// What the whole subscription set is asked from.
fn pull(host: &mut MemoryHost<'_>, mono: u64) -> Json {
    let call = StepCall::pull(&json("{}"), starting_actor(), at(mono));
    let decided = host.decide_step(&call, None).unwrap();
    json(decided.answer().unwrap().canonical().as_str())
}

// The scopes the puller asks for of itself, as its host asks it.
fn pull_wanted(host: &mut MemoryHost<'_>, mono: u64) -> Vec<String> {
    let pull = Pull::new("1", host.instance(), at(mono));
    let decided = host.decide(&Call::new(Request::Pull(Box::new(pull)))).unwrap();
    asked(&json(decided.answer().unwrap().canonical().as_str()))
}

fn asked(body: &Json) -> Vec<String> {
    let scopes = body.get("scopes").and_then(Json::as_array).unwrap_or_default().iter();
    scopes.map(|asked| asked.get("scope").unwrap().as_str().unwrap().to_string()).collect()
}

// One turn of an answer, to a device whose sleeps are half of the longest they may be.
fn take(host: &mut MemoryHost<'_>, status: u64, body: &str, mono: u64) -> Decided {
    let step = json(&format!(
        r#"{{"response":{{"status":{status},"body":{body}}}}}"#
    ));
    let minted = [ReplicaId::new("rp_000000000000000000000000000000b2").unwrap()];
    let half = [128, 0, 0, 0, 0, 0, 0, 0];
    let actors = [starting_actor()];
    let call = StepCall::pull_response(&step, starting_actor(), at(mono), &minted, &actors, &half);
    host.decide_step(&call, None).unwrap()
}

fn hear(host: &mut MemoryHost<'_>, status: u64, body: &str, mono: u64) -> Vec<Decided> {
    let mut turns = Vec::new();
    loop {
        turns.push(take(host, status, body, mono));
        if !turns.last().unwrap().next().again() {
            return turns;
        }
    }
}

fn outcomes(decided: &Decided) -> String {
    let outcomes = json(decided.answer().unwrap().canonical().as_str());
    let outcomes = outcomes.as_array().unwrap().iter().map(|page| {
        let member = |name: &str| page.get(name).unwrap().as_str().unwrap().to_string();
        format!("{} {}", member("scope"), member("outcome"))
    });
    outcomes.collect::<Vec<String>>().join(", ")
}

fn device(host: &MemoryHost<'_>) -> String {
    host.query(&StepCall::device()).unwrap().into_string()
}

// The cards of the product's scope as they are drawn, by their titles.
fn drawn(host: &MemoryHost<'_>) -> Vec<String> {
    let scope = ScopeRef::new("self/probe").unwrap();
    let view = json(host.query(&StepCall::view(&scope, ViewKind::Drawn)).unwrap().as_str());
    let records = view.get("records").unwrap().as_array().unwrap().iter();
    let titles = records.filter_map(|record| {
        let title = record.get("f")?.get("title")?.as_array()?.first()?;
        let dead = record.get("life")?.as_array()?.first()?.as_str() == Some("dead");
        (!dead).then(|| title.as_str().unwrap().to_string())
    });
    titles.collect()
}

fn queue(host: &MemoryHost<'_>) -> Vec<String> {
    let device = json(&device(host));
    let replica = &device.get("replicas").unwrap().as_array().unwrap()[0];
    let entries = replica.get("outbox").and_then(Json::as_array).unwrap_or_default().iter();
    let member = |entry: &Json, name: &str| entry.get(name).unwrap().as_str().unwrap().to_string();
    entries
        .map(|entry| format!("{} {}", member(entry, "gestureId"), member(entry, "state")))
        .collect()
}

// A device that read five cards up to seq 5.
fn five_cards(rest: &str) -> Json {
    let rows = cards(1..=5, "Task");
    johns(&format!(
        r#","cursors":{{"self/probe":{{"cursor":"{}","digest":"{}","booted":true}}}},"confirmed":{{"self/probe":[{}]}}{rest}"#,
        cursor("ep-1", 5),
        digest(&rows),
        rows.join(",")
    ))
}

// The server tells its new epoch by another answer than the pull's.
fn restore(host: &mut MemoryHost<'_>) {
    let minted = [ReplicaId::new("rp_000000000000000000000000000000b2").unwrap()];
    let actor = EngineActor::new(Actor::new("r_aaaaaaaaaaaa").unwrap()).unwrap();
    let restored = json(r#"{"epoch":"ep-2"}"#);
    let change = StepCall::epoch_change(&restored, starting_actor(), &minted, &[actor]);
    host.request(&change).unwrap();
}

// John retitled one card, deleted another and made a third while offline. A page changes every card under him, two rows a turn, and he retitles one more between two turns: what he sees of his own never flickers, and all of it is still to be sent.
#[test]
fn what_a_person_wrote_and_has_not_sent_stands_over_every_row_that_arrives_beneath_it() {
    let probe = small_turns();
    let mut host = MemoryHost::new(&probe);
    let deleted = r#"{"t":"card","id":"card0002","life":["dead","5000:0:r_aaaaaaaaaaaa"]}"#;
    let made = r#"{"t":"card","id":"card0009","born":"5000:0:r_aaaaaaaaaaaa","life":["alive","5000:0:r_aaaaaaaaaaaa"],"f":{"title":["Johns new one","5000:0:r_aaaaaaaaaaaa"]}}"#;
    let entries = [
        entry(1, "self/probe", &title("card0001", "Johns first"), None),
        entry(2, "self/probe", deleted, None),
        entry(3, "self/probe", made, None),
    ];
    let outbox = format!(r#","outbox":[{}]"#, entries.join(","));
    host.request(&StepCall::seed_device(&five_cards(&outbox))).unwrap();

    let changed: Vec<String> = (1..=5)
        .map(|card_no| {
            card(
                &format!("card{card_no:04}"),
                &format!("Moved {card_no}"),
                card_no + 5,
            )
        })
        .collect();
    let body = answer("ep-1", &[page("self/probe", &changed, 10, &changed)]);
    pull(&mut host, 1);

    let mut seen = vec![drawn(&host).join(", ")];
    for turn in 1.. {
        let decided = take(&mut host, 200, &body, 2);
        if turn == 2 {
            let commit = json(
                r#"{"scope":"self/probe","changes":[{"op":"update","t":"card","id":"card0005","f":{"title":"Johns fifth"}}]}"#,
            );
            let binding = json(host.query(&StepCall::binding()).unwrap().as_str());
            let gesture = [GestureId::new("g4")];
            let commit =
                StepCall::commit(&commit, &binding, starting_actor(), at(3), &gesture, &[]);
            host.request(&commit).unwrap();
        }
        seen.push(drawn(&host).join(", "));
        if !decided.next().again() {
            break;
        }
    }

    assert_eq!(
        seen,
        [
            "Johns first, Task 3, Task 4, Task 5, Johns new one",
            "Johns first, Task 3, Task 4, Task 5, Johns new one",
            "Johns first, Task 3, Task 4, Johns fifth, Johns new one",
            "Johns first, Moved 3, Moved 4, Johns fifth, Johns new one",
            "Johns first, Moved 3, Moved 4, Johns fifth, Johns new one",
            "Johns first, Moved 3, Moved 4, Johns fifth, Johns new one",
        ]
    );
    assert_eq!(
        queue(&host),
        ["g1 ready", "g2 ready", "g3 ready", "g4 ready"]
    );
}

// The page of a scope that begins anew over cards already read, one of a live scope that covers three entries, and the end of a tree, in one answer. The process ends after each of its turns, and the next one asks again: the device ends as if nothing had cut it, whatever the first had taken.
#[test]
fn an_answer_cut_after_any_turn_and_pulled_again_leaves_what_it_leaves_whole() {
    let probe = small_turns();
    let tree = r#"{"f":{"title":["Plan","1000:0:r_cccccccccccc"]},"id":"meta","rc":1000,"ru":1000,"seq":1,"t":"meta"}"#;
    let old = cards(1..=5, "Task");
    let entries = [
        entry(1, "self/probe", &title("card0001", "Taken"), Some(6)),
        entry(2, "self/probe", &title("card0002", "Taken"), Some(7)),
        entry(3, "self/probe", &title("card0003", "Waiting"), None),
        entry(4, "self/probe", &title("card0004", "Taken"), Some(8)),
    ];
    let seeded = johns(&format!(
        r#","cursors":{{"self/probe":{{"cursor":null,"digest":"{}","booted":true}},
                        "tree/b_00000001":{{"cursor":"{}","digest":"{}","booted":true}}}},
           "confirmed":{{"self/probe":[{}],"tree/b_00000001":[{tree}]}},"outbox":[{}]"#,
        digest(&old),
        cursor("ep-1", 1),
        digest(&[tree.to_string()]),
        old.join(","),
        entries.join(",")
    ));

    let new = cards(3..=9, "New");
    let body = answer(
        "ep-1",
        &[
            page("self/probe", &new, 9, &new),
            r#"{"scope":"tree/b_00000001","kind":"gone"}"#.to_string(),
        ],
    );
    let open = |host: &mut MemoryHost<'_>| {
        let tree = OpenScope::new(&ScopeRef::new("tree/b_00000001").unwrap()).unwrap();
        host.request(&StepCall::subscribe(&tree)).unwrap();
    };

    let mut whole = MemoryHost::new(&probe);
    whole.request(&StepCall::seed_device(&seeded)).unwrap();
    open(&mut whole);
    pull(&mut whole, 1);
    let turns = hear(&mut whole, 200, &body, 2);
    let went: Vec<String> = turns.iter().map(outcomes).collect();
    let applied = "self/probe applied";
    let both = "self/probe applied, tree/b_00000001 gone";
    assert_eq!(
        went,
        [
            "",
            "self/probe partial",
            "self/probe partial",
            "self/probe partial",
            "self/probe unsettled",
            "self/probe unsettled",
            applied,
            both,
            both,
            both,
            both,
            both,
        ]
    );
    let end = device(&whole);
    assert_eq!(queue(&whole), ["g3 ready"]);
    assert_eq!(
        drawn(&whole),
        [
            "Waiting", "New 4", "New 5", "New 6", "New 7", "New 8", "New 9"
        ]
    );

    for cut in 0..turns.len() {
        let mut host = MemoryHost::new(&probe);
        host.request(&StepCall::seed_device(&seeded)).unwrap();
        open(&mut host);
        pull(&mut host, 1);
        (0..cut).for_each(|_| drop(take(&mut host, 200, &body, 2)));

        // Between two turns John sees the old cards or the new ones, never some of each.
        let seen = drawn(&host);
        assert!(
            seen == ["Taken", "Taken", "Waiting", "Taken", "Task 5"]
                || !seen.contains(&"Task 5".to_string()),
            "cut after {cut}: {seen:?}"
        );

        // Once the cursor is in, the server has nothing new to say of the scope, and it says so again.
        let mut next = MemoryHost::reopened(&probe, host.store().clone());
        open(&mut next);
        let again = pull(&mut next, 1);
        let scopes = again.get("scopes").and_then(Json::as_array).unwrap();
        let of = |scope: &str| {
            let of = |asked: &&Json| asked.get("scope").unwrap().as_str() == Some(scope);
            scopes.iter().find(of).map(|asked| asked.get("cursor").unwrap().clone())
        };
        let unread = match of("self/probe") == Some(Json::Null) {
            true => &new[..],
            false => &[],
        };
        let mut pages = vec![page("self/probe", unread, 9, &new)];
        if of("tree/b_00000001").is_some() {
            pages.push(r#"{"scope":"tree/b_00000001","kind":"gone"}"#.to_string());
        }
        hear(&mut next, 200, &answer("ep-1", &pages), 2);

        let ended = |device: &str| {
            let device = json(device);
            let replica = device.get("replicas").unwrap().as_array().unwrap()[0].clone();
            ["confirmed", "cursors", "known", "outbox", "staging"].map(|part| {
                let part = replica.get(part).cloned().unwrap_or(Json::Null);
                Canonical::new(&part).into_string()
            })
        };
        assert_eq!(ended(&device(&next)), ended(&end), "cut after {cut}");
        // And no row is left that no view reads.
        let left = next.store().bodies().len();
        assert_eq!(left, whole.store().bodies().len(), "cut after {cut}");
    }
}

// A push heard that the server was restored while a page of the epoch before was half in. No later turn of it writes a row, the scope begins anew, and what the server lost of John's is sent again.
#[test]
fn a_server_restored_in_the_middle_of_an_answer_leaves_none_of_the_rest_of_it() {
    let probe = small_turns();
    let mut host = MemoryHost::new(&probe);
    let taken = entry(1, "self/probe", &title("card0001", "Johns first"), Some(6));
    let outbox = format!(r#","outbox":[{taken}]"#);
    host.request(&StepCall::seed_device(&five_cards(&outbox))).unwrap();
    let new = cards(6..=9, "New");
    let all: Vec<String> = cards(1..=5, "Task").into_iter().chain(new.clone()).collect();
    let body = answer("ep-1", &[page("self/probe", &new, 9, &all)]);
    pull(&mut host, 1);
    take(&mut host, 200, &body, 2);
    take(&mut host, 200, &body, 2);

    restore(&mut host);
    let left = hear(&mut host, 200, &body, 3);

    let answers = left.iter().map(|turn| turn.answer().unwrap().canonical().as_str().to_string());
    assert_eq!(answers.collect::<Vec<String>>(), ["null"]);
    assert_eq!(queue(&host), ["g1 ready"]);
    assert_eq!(
        drawn(&host),
        [
            "Johns first",
            "Task 2",
            "Task 3",
            "Task 4",
            "Task 5",
            "New 6",
            "New 7"
        ]
    );
    let again = pull(&mut host, 4);
    let from = again.get("scopes").unwrap().as_array().unwrap()[0].get("cursor").unwrap();
    assert_eq!(*from, Json::Null);
}

// One row of a tree is nothing its type may hold. Nothing of that page is taken, the page beside it is, and the tree alone is asked for again, after a sleep.
#[test]
fn a_page_that_does_not_read_takes_nothing_and_stops_no_other() {
    let probe = small_turns();
    let mut host = MemoryHost::new(&probe);
    host.request(&StepCall::seed_device(&five_cards(""))).unwrap();
    let tree = OpenScope::new(&ScopeRef::new("tree/b_00000001").unwrap()).unwrap();
    host.request(&StepCall::subscribe(&tree)).unwrap();
    assert_eq!(
        asked(&pull(&mut host, 1)),
        ["self/probe", "tree/b_00000001", "self/overlay/b_00000001"]
    );

    let new = cards(6..=6, "New");
    let all = cards(1..=5, "Task").into_iter().chain(new.clone()).collect::<Vec<String>>();
    let broken = r#"{"scope":"tree/b_00000001","kind":"rows","rows":[{"t":"meta","id":"meta","f":{"title":["Plan","1000:0:r_cccccccccccc"]},"rc":1000,"ru":1000,"seq":1},{"t":"tag","id":"oak","life":["alive","not a stamp"],"rc":1000,"ru":1000,"seq":2}],"more":false,"seq":2,"cursor":"CURSOR","digest":"0000000000000000000000000000000000000000000000000000000000000000"}"#;
    let body = answer(
        "ep-1",
        &[
            broken.replace("CURSOR", &cursor("ep-1", 2)),
            page("self/probe", &new, 6, &all),
            page("self/overlay/b_00000001", &[], 1, &[]),
        ],
    );
    let last = hear(&mut host, 200, &body, 100).pop().unwrap();

    assert_eq!(
        outcomes(&last),
        "tree/b_00000001 unread, self/probe applied, self/overlay/b_00000001 applied"
    );
    assert_eq!(drawn(&host).last().unwrap(), "New 6");
    assert!(!device(&host).contains("Plan"));
    assert_eq!(last.next().pull(), Some(600));
    assert_eq!(pull_wanted(&mut host, 600), ["tree/b_00000001"]);
}

// An answer whose envelope does not read is none: its host says so, nothing was taken, and the same scopes go again after a sleep.
#[test]
fn an_answer_that_is_none_leaves_the_store_and_its_scopes_are_asked_for_again() {
    let probe = small_turns();
    let mut host = MemoryHost::new(&probe);
    host.request(&StepCall::seed_device(&five_cards(""))).unwrap();
    let before = device(&host);
    pull(&mut host, 1);

    let step = json(r#"{"response":{"status":200,"body":{"pages":[{"kind":"rows"}]}}}"#);
    let call = StepCall::pull_response(&step, starting_actor(), at(100), &[], &[], &[128; 8]);
    let refused = host.decide_step(&call, None).unwrap_err();
    assert_eq!(
        refused.to_string(),
        "the replica refused: the server's answer is none of the law's, so nothing of it was taken"
    );
    let lost = Heard::Puller(PullerWord::Unanswered {
        moment: at(100),
        live: false,
        drawn: [128, 0, 0, 0, 0, 0, 0, 0],
    });
    let prepared = probe.prepare(&lost, host.instance());

    assert_eq!(device(&host), before);
    assert_eq!(prepared.next().pull(), Some(600));
    let wanted = prepared.instance().puller().wanted().iter();
    let wanted: Vec<String> = wanted.map(ScopeRef::to_string).collect();
    assert_eq!(wanted, ["self/probe"]);
}

// Twenty trees are open. One pull asks for no more than sixteen scopes, the rest go in the next at once, and what one brought is not asked for again.
#[test]
fn a_set_longer_than_one_pull_goes_in_several_without_a_wait() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    host.request(&StepCall::seed_device(&johns(""))).unwrap();
    for tree in 1..=10 {
        let tree = ScopeRef::new(&format!("tree/b_{tree:08}")).unwrap();
        host.request(&StepCall::subscribe(&OpenScope::new(&tree).unwrap())).unwrap();
    }

    let mut asked_for = vec![asked(&pull(&mut host, 1))];
    loop {
        let pages = asked_for.last().unwrap().iter().map(|scope| page(scope, &[], 1, &[]));
        let body = answer("ep-1", &pages.collect::<Vec<String>>());
        let last = hear(&mut host, 200, &body, 2).pop().unwrap();
        if last.instance().unwrap().puller().wanted().is_empty() {
            break;
        }
        assert_eq!(last.next().pull(), Some(2));
        asked_for.push(pull_wanted(&mut host, 2));
    }

    let counts: Vec<usize> = asked_for.iter().map(Vec::len).collect();
    assert_eq!(counts, [16, 5]);
    let mut every = asked_for.concat();
    every.sort();
    every.dedup();
    assert_eq!(every.len(), 21);
}

// John Doe's phone, on which two of his titles were taken by the server. The page that covers both is in and the first was let go, one a turn, when the process ended; this is the next one over the store.
fn ended_before_the_second_was_let_go(probe: &Replica) -> MemoryHost<'_> {
    let mut host = MemoryHost::new(probe);
    let entries = [
        entry(1, "self/probe", &title("card0001", "Johns first"), Some(6)),
        entry(2, "self/probe", &title("card0002", "Johns second"), Some(7)),
    ];
    let outbox = format!(r#","outbox":[{}]"#, entries.join(","));
    host.request(&StepCall::seed_device(&five_cards(&outbox))).unwrap();

    pull(&mut host, 1);
    let body = answer(
        "ep-1",
        &[page("self/probe", &johns_titles(), 7, &both_read())],
    );
    take(&mut host, 200, &body, 2);
    take(&mut host, 200, &body, 2);
    assert_eq!(queue(&host), ["g2 acked"]);
    MemoryHost::reopened(probe, host.store().clone())
}

// The two cards as the server has them with his titles, and the scope with both.
fn johns_titles() -> Vec<String> {
    let titled = |no: u64, title: &str| {
        card(&format!("card{no:04}"), title, no + 5).replace(
            &format!("{}:0:r_cccccccccccc", no + 5),
            "5000:0:r_aaaaaaaaaaaa",
        )
    };
    vec![titled(1, "Johns first"), titled(2, "Johns second")]
}

fn both_read() -> Vec<String> {
    johns_titles().into_iter().chain(cards(3..=5, "Task")).collect()
}

// John gives the second card another title.
fn retitle(host: &mut MemoryHost<'_>, title: &str) {
    let commit = json(&format!(
        r#"{{"scope":"self/probe","changes":[{{"op":"update","t":"card","id":"card0002","f":{{"title":"{title}"}}}}]}}"#
    ));
    let binding = json(host.query(&StepCall::binding()).unwrap().as_str());
    let gesture = [GestureId::new("g3")];
    host.request(&StepCall::commit(
        &commit,
        &binding,
        starting_actor(),
        at(3),
        &gesture,
        &[],
    ))
    .unwrap();
}

// The gestures a push carries now.
fn pushed(host: &mut MemoryHost<'_>) -> Vec<String> {
    let call = StepCall::push(&json("{}"), starting_actor(), at(9));
    let decided = host.decide_step(&call, None).unwrap();
    let body = json(decided.answer().unwrap().canonical().as_str());
    let intents = body.get("intents").and_then(Json::as_array).unwrap_or_default().iter();
    intents.map(|intent| intent.get("gestureId").unwrap().as_str().unwrap().to_string()).collect()
}

// The server is restored to a time before both titles, and the pull that finds so begins the scope anew.
fn pull_from_the_restored(host: &mut MemoryHost<'_>) {
    let old = cards(1..=5, "Task");
    pull(host, 4);
    hear(host, 200, &answer("ep-2", &[]), 5);
    assert_eq!(asked(&pull(host, 6)), ["self/probe"]);

    let anew = page("self/probe", &old, 5, &old).replace(&cursor("ep-1", 5), &cursor("ep-2", 5));
    hear(host, 200, &answer("ep-2", &[anew]), 7);
}

#[test]
fn what_a_cursor_covered_when_the_process_ended_is_let_go_by_the_next_pull() {
    let probe = small_turns();
    let mut host = ended_before_the_second_was_let_go(&probe);
    assert_eq!(pushed(&mut host), Vec::<String>::new());

    pull(&mut host, 4);
    let nothing_new = page("self/probe", &[], 7, &both_read());
    hear(&mut host, 200, &answer("ep-1", &[nothing_new]), 5);

    assert_eq!(queue(&host), Vec::<String>::new());
    assert_eq!(
        drawn(&host),
        ["Johns first", "Johns second", "Task 3", "Task 4", "Task 5"]
    );
}

// What the server lost of John's is on the phone still where the queue has not let it go, and it goes again, once.
#[test]
fn what_a_cursor_covered_when_the_process_ended_goes_again_once_to_a_restored_server() {
    let probe = small_turns();
    let mut host = ended_before_the_second_was_let_go(&probe);

    pull_from_the_restored(&mut host);

    assert_eq!(queue(&host), ["g2 ready"]);
    assert_eq!(pushed(&mut host), ["g2"]);
    let taken = json(
        r#"{"response":{"status":200,"body":{"as":"John Doe","epoch":"ep-2","lastN":1,"serverTime":5000,"results":[{"n":1,"s":"ok","seq":6}]}}}"#,
    );
    for _ in 0..2 {
        let taking = StepCall::push_response(&taken, starting_actor(), at(10), &[], &[], &[128; 8]);
        host.decide_step(&taking, None).unwrap();
    }
    assert_eq!(queue(&host), ["g2 acked"]);
    assert_eq!(pushed(&mut host), Vec::<String>::new());
    assert_eq!(
        drawn(&host),
        ["Task 1", "Johns second", "Task 3", "Task 4", "Task 5"]
    );
}

#[test]
fn a_record_written_again_over_what_a_cursor_covered_when_the_process_ended_keeps_the_later_title()
{
    let probe = small_turns();

    let mut host = ended_before_the_second_was_let_go(&probe);
    retitle(&mut host, "Johns later");
    pull(&mut host, 4);
    let nothing_new = page("self/probe", &[], 7, &both_read());
    hear(&mut host, 200, &answer("ep-1", &[nothing_new]), 5);
    assert_eq!(queue(&host), ["g3 ready"]);
    assert_eq!(pushed(&mut host), ["g3"]);
    assert_eq!(
        drawn(&host),
        ["Johns first", "Johns later", "Task 3", "Task 4", "Task 5"]
    );

    let mut host = ended_before_the_second_was_let_go(&probe);
    retitle(&mut host, "Johns later");
    pull_from_the_restored(&mut host);
    assert_eq!(pushed(&mut host), ["g2", "g3"]);
    assert_eq!(
        drawn(&host),
        ["Task 1", "Johns later", "Task 3", "Task 4", "Task 5"]
    );
}

// Seventy entries the server took later than the page tells stand before three it covers, and one between those. A turn settles one entry, and looks at no more than sixty-four: were it to stop at either, John Doe's changes would wait in the queue for a pull that nothing asks for.
#[test]
fn every_entry_a_page_covers_is_let_go_of_whatever_stands_before_it_or_between() {
    let probe = small_turns();
    let mut host = MemoryHost::new(&probe);
    let is_covered = |order: u64| [71, 72, 74].contains(&order);
    let entries = (1..=74).map(|order| {
        let delta = title("card0001", &format!("Mine {order}"));
        entry(
            order,
            "self/probe",
            &delta,
            Some(if is_covered(order) { 6 } else { 100 }),
        )
    });
    let entries: Vec<String> = entries.collect();
    let outbox = format!(r#","outbox":[{}]"#, entries.join(","));
    host.request(&StepCall::seed_device(&five_cards(&outbox))).unwrap();
    pull(&mut host, 1);

    let new = cards(6..=6, "New");
    let all: Vec<String> = cards(1..=5, "Task").into_iter().chain(new.clone()).collect();
    let body = answer("ep-1", &[page("self/probe", &new, 6, &all)]);
    hear(&mut host, 200, &body, 2);

    let waiting: Vec<String> = (1..=70).chain([73]).map(|n| format!("g{n} acked")).collect();
    assert_eq!(queue(&host), waiting);
}

// John Doe's command joined another board and only guessed the birth of a tag in its tree; two titles of his for that tag carry the guess. This is what they write once the tree is pulled, with these rows.
fn labels_after_the_tree_came(rows: &[String]) -> Vec<String> {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    let command = r#"{"localId":"g1/0","gestureId":"g1","lineage":"John Doe","scope":"self/probe","state":"acked","commitOrder":1,
        "releaseAt":0,"stamp":"1000:0:r_aaaaaaaaaaaa","n":1,"digest":"7a58e6bffafdd5527c11a456d1aaa5a10c82b60ba56a84f6504137e6e575704f",
        "resultSeq":2,"resultEpoch":"ep-1",
        "intent":{"scope":"self/probe","gestureId":"g1","n":1,
                  "cmd":{"name":"probe.branch","args":{"parent":"b_00000001","child":"b_00000002","title":"Branch"}}},
        "writeTargets":[{"t":"board","from":"b_00000002","id":"b_00000003","born":"900:0:r_cccccccccccc"}],
        "predictions":[{"scope":"self/probe","d":[],"resultSeq":2},
                       {"scope":"tree/b_00000003","resultSeq":4,
                        "d":[{"t":"tag","id":"oak","born":"1000:0:r_aaaaaaaaaaaa","life":["alive","1000:0:r_aaaaaaaaaaaa"],
                              "f":{"color":["green","1000:0:r_aaaaaaaaaaaa"],"label":["Oak","1000:0:r_aaaaaaaaaaaa"]}}]}],
        "acceptedEffects":[{"scope":"self/probe","beforeSeq":1,"seq":2,"rows":[]},
                           {"scope":"tree/b_00000003","beforeSeq":3,"seq":4,"rows":[]}]}"#;
    let label = |order: u64| {
        let stamp = format!("{order}000:0:r_aaaaaaaaaaaa");
        let delta = format!(
            r#"{{"t":"tag","id":"oak","born":"1000:0:r_aaaaaaaaaaaa","f":{{"label":["Oak {order}","{stamp}"]}}}}"#
        );
        entry(order, "tree/b_00000003", &delta, None)
            .replace(r#""stamp":"1000:0:"#, &format!(r#""stamp":"{order}000:0:"#))
    };
    let outbox = format!(r#","outbox":[{command},{},{}]"#, label(2), label(3));
    host.request(&StepCall::seed_device(&johns(&outbox))).unwrap();
    pull(&mut host, 1);

    let body = answer("ep-1", &[page("tree/b_00000003", rows, 4, rows)]);
    hear(&mut host, 200, &body, 2);

    let device = json(&device(&host));
    let replica = &device.get("replicas").unwrap().as_array().unwrap()[0];
    let entries = replica.get("outbox").unwrap().as_array().unwrap().iter();
    let unsent = entries.filter(|entry| entry.get("state").unwrap().as_str() == Some("ready"));
    let written =
        unsent.map(|entry| Canonical::new(entry.get("intent").unwrap().get("d").unwrap()));
    written.map(Canonical::into_string).collect()
}

// Sent with the guess, the server would refuse them.
#[test]
fn what_carries_a_guessed_birth_takes_the_one_the_pulled_record_has() {
    let oak = r#"{"t":"tag","id":"oak","born":"900:0:r_cccccccccccc","seq":4,"life":["alive","900:0:r_cccccccccccc"],
        "f":{"label":["Oak","900:0:r_cccccccccccc"]},"rc":900,"ru":900}"#;

    assert_eq!(
        labels_after_the_tree_came(&[oak.to_string()]),
        [
            r#"[{"born":"900:0:r_cccccccccccc","f":{"label":["Oak 2","2000:0:r_aaaaaaaaaaaa"]},"id":"oak","t":"tag"}]"#,
            r#"[{"born":"900:0:r_cccccccccccc","f":{"label":["Oak 3","3000:0:r_aaaaaaaaaaaa"]},"id":"oak","t":"tag"}]"#,
        ]
    );
}

#[test]
fn the_first_that_carries_a_guessed_birth_makes_the_record_the_pulled_scope_lacks() {
    assert_eq!(
        labels_after_the_tree_came(&[]),
        [
            r#"[{"born":"2000:0:r_aaaaaaaaaaaa","f":{"color":["green","2000:0:r_aaaaaaaaaaaa"],"label":["Oak 2","2000:0:r_aaaaaaaaaaaa"]},"id":"oak","life":["alive","2000:0:r_aaaaaaaaaaaa"],"t":"tag"}]"#,
            r#"[{"born":"2000:0:r_aaaaaaaaaaaa","f":{"label":["Oak 3","3000:0:r_aaaaaaaaaaaa"]},"id":"oak","t":"tag"}]"#,
        ]
    );
}

// Another device made a board. Its row comes with the product's page, and its tree and its overlay are pulled at once, before anything calls for them; what was read already is not asked for again.
#[test]
fn a_board_that_arrives_brings_its_tree_and_its_overlay_in_the_next_pull() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    host.request(&StepCall::seed_device(&johns(""))).unwrap();
    assert_eq!(asked(&pull(&mut host, 1)), ["self/probe"]);

    let board = r#"{"born":"1000:0:r_cccccccccccc","id":"b_00000001","life":["alive","1000:0:r_cccccccccccc"],"rc":1000,"ru":1000,"seq":1,"t":"board"}"#.to_string();
    let rows = [board];
    let body = answer("ep-1", &[page("self/probe", &rows, 1, &rows)]);
    let last = hear(&mut host, 200, &body, 2).pop().unwrap();

    assert_eq!(last.next().pull(), Some(2));
    assert_eq!(
        pull_wanted(&mut host, 2),
        ["tree/b_00000001", "self/overlay/b_00000001"]
    );
}

// Whoever shows a scope learns that this is all of it, though the pull brings nothing to show. Later pulls, and one that is still halfway, say nothing of the kind.
#[test]
fn a_scope_is_named_as_arrived_where_its_first_pull_ends_and_never_again() {
    let probe = small_turns();
    // Of each turn that has anything to tell: how many scopes arrived, and whether it moved a record.
    let told = |turns: Vec<Decided>| -> Vec<(usize, bool)> {
        let turns = turns.iter().map(|turn| (turn.arrived().len(), turn.change().is_some()));
        turns.filter(|turn| *turn != (0, false)).collect()
    };

    let mut empty = MemoryHost::new(&probe);
    empty.request(&StepCall::seed_device(&johns(""))).unwrap();
    pull(&mut empty, 1);
    let nothing = answer("ep-1", &[page("self/probe", &[], 0, &[])]);
    let first = told(hear(&mut empty, 200, &nothing, 2));
    pull(&mut empty, 3);
    let second = told(hear(&mut empty, 200, &nothing, 4));
    assert_eq!((first, second), (vec![(1, false)], vec![]));

    let mut filled = MemoryHost::new(&probe);
    filled.request(&StepCall::seed_device(&johns(""))).unwrap();
    let rows = cards(1..=5, "Task");
    let boot = CursorMode::Boot {
        as_of: Seq::new(5).unwrap(),
    };
    let halfway = Cursor::new("ep-1", boot, Seq::new(3).unwrap(), None).unwrap().encode();
    let three = page("self/probe", &rows[..3], 3, &rows[..3]);
    let three = three.replace(r#""more":false"#, r#""more":true"#);
    let three = three.replace(&cursor("ep-1", 3), &halfway);

    pull(&mut filled, 1);
    let first = told(hear(&mut filled, 200, &answer("ep-1", &[three]), 2));
    pull(&mut filled, 3);
    let rest = answer("ep-1", &[page("self/probe", &rows[3..], 5, &rows)]);
    let second = told(hear(&mut filled, 200, &rest, 4));
    assert_eq!(
        (first, second),
        (vec![(0, true), (0, true)], vec![(1, true)])
    );
}

// Whoever shows a scope says that something is not there only where all of it is here: once its first pull ended, where the server has ended it or knows none, and in a store that nobody is signed in to.
#[test]
fn a_scope_is_whole_where_no_more_of_it_can_come() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let whole = |host: &MemoryHost<'_>| {
        ["self/probe", "tree/b_00000001", "tree/b_00000002"].map(|scope| {
            let scope = ScopeRef::new(scope).unwrap();
            host.read(&WholeQuery::new(scope)).unwrap()
        })
    };
    let store = |johns: Json| {
        let mut host = MemoryHost::new(&probe);
        host.request(&StepCall::seed_device(&johns)).unwrap();
        host
    };

    let mut host = store(johns(""));
    for tree in ["tree/b_00000001", "tree/b_00000002"] {
        let tree = OpenScope::new(&ScopeRef::new(tree).unwrap()).unwrap();
        host.request(&StepCall::subscribe(&tree)).unwrap();
    }
    pull(&mut host, 1);
    let asked = whole(&host);
    let ends = [
        page("self/probe", &[], 0, &[]),
        r#"{"scope":"tree/b_00000001","kind":"gone"}"#.to_string(),
        r#"{"scope":"tree/b_00000002","kind":"not-found"}"#.to_string(),
    ];
    hear(&mut host, 200, &answer("ep-1", &ends), 2);
    let answered = whole(&host);

    let nobodys = Canonical::new(&johns("")).as_str().replace(r#""account":"John Doe","#, "");
    let signed_out = whole(&store(json(&nobodys.replace("bound", "anon"))));
    assert_eq!(
        [asked, answered, signed_out],
        [[false; 3], [true; 3], [true; 3]]
    );
}

// The server says there is more and gives the cursor it was asked from. That brings the scope no further, so it is asked again after a sleep and not at once, over and over.
#[test]
fn a_page_that_brings_its_scope_no_further_is_followed_by_a_sleep() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    host.request(&StepCall::seed_device(&five_cards(""))).unwrap();
    pull(&mut host, 1);

    let same = page("self/probe", &[], 9, &[]).replace(r#""more":false"#, r#""more":true"#);
    let same = same.replace(&cursor("ep-1", 9), &cursor("ep-1", 5));
    let last = hear(&mut host, 200, &answer("ep-1", &[same]), 100).pop().unwrap();

    assert_eq!(outcomes(&last), "self/probe applied");
    assert_eq!(last.next().pull(), Some(600));
}

// A tree is gone. What the server took of John Doe's in it is let go of, and what he has not sent yet stays: its push says what became of it.
#[test]
fn what_was_not_sent_into_a_tree_that_is_gone_stays_in_the_queue() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    let label = |order: u64, taken_at: Option<u64>| {
        let delta = format!(
            r#"{{"t":"tag","id":"oak","born":"900:0:r_cccccccccccc","f":{{"label":["Oak {order}","1000:0:r_aaaaaaaaaaaa"]}}}}"#
        );
        entry(order, "tree/b_00000001", &delta, taken_at)
    };
    let outbox = format!(r#","outbox":[{},{}]"#, label(1, Some(3)), label(2, None));
    host.request(&StepCall::seed_device(&johns(&outbox))).unwrap();
    let tree = OpenScope::new(&ScopeRef::new("tree/b_00000001").unwrap()).unwrap();
    host.request(&StepCall::subscribe(&tree)).unwrap();
    pull(&mut host, 1);

    let gone = r#"{"scope":"tree/b_00000001","kind":"gone"}"#.to_string();
    hear(&mut host, 200, &answer("ep-1", &[gone]), 2);

    assert_eq!(queue(&host), ["g2 ready"]);
}

// John Doe closed a tree with one change of his in it taken by the server and one that is still to be sent.
#[test]
fn what_was_not_sent_into_a_tree_that_was_closed_stays_in_the_queue() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    let label = |order: u64, taken_at: Option<u64>| {
        let delta = format!(
            r#"{{"t":"tag","id":"oak","born":"900:0:r_cccccccccccc","f":{{"label":["Oak {order}","1000:0:r_aaaaaaaaaaaa"]}}}}"#
        );
        entry(order, "tree/b_00000001", &delta, taken_at)
    };
    let outbox = format!(r#","outbox":[{},{}]"#, label(1, Some(3)), label(2, None));
    host.request(&StepCall::seed_device(&johns(&outbox))).unwrap();
    let tree = OpenScope::new(&ScopeRef::new("tree/b_00000001").unwrap()).unwrap();
    host.request(&StepCall::subscribe(&tree)).unwrap();
    assert_eq!(queue(&host), ["g1 acked", "g2 ready"]);

    host.request(&StepCall::unsubscribe(&tree, starting_actor())).unwrap();

    assert_eq!(queue(&host), ["g2 ready"]);
}

// Nobody was signed in as the pull went out, and John Doe signed in under the same replica before it was answered, or after. The answer was served to nobody, which says nothing of his credential: he is not paused, and all that is his is pulled, what nobody had pulled among it.
#[test]
fn what_nobody_asked_for_is_asked_for_again_for_the_person_who_signed_in() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mine = entry(1, "self/probe", &title("card0001", "Mine"), None).replace("John Doe", "anon");
    let nobodys = r#"{"active":"rp_000000000000000000000000000000a1","replicas":[{
        "meta":{"replica":"rp_000000000000000000000000000000a1","state":"anon","nextN":1,
                "hlc":{"ms":1000,"counter":0},"hlcHigh":"1000:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,
                "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false},"outbox":["#;
    let nobodys = json(&format!("{nobodys}{mine}]}}]}}"));
    let tree = |id: &str| OpenScope::new(&ScopeRef::new(id).unwrap()).unwrap();
    let served = answer("ep-1", &[page("tree/b_00000001", &[], 1, &[])]);
    let served = served.replace(r#""as":"John Doe""#, r#""as":null"#);

    for answered_before in [false, true] {
        let mut host = MemoryHost::new(&probe);
        host.request(&StepCall::seed_device(&nobodys)).unwrap();
        host.request(&StepCall::subscribe(&tree("tree/b_00000001"))).unwrap();
        assert_eq!(pull_wanted(&mut host, 1), ["tree/b_00000001"]);

        if answered_before {
            hear(&mut host, 200, &served, 2);
        }
        let sign_in = json(r#"{"account":"John Doe","decisions":{"probe":"add"}}"#);
        let replica = ReplicaId::new("rp_000000000000000000000000000000b1").unwrap();
        host.request(&StepCall::sign_in(&sign_in, &[replica])).unwrap();
        if !answered_before {
            hear(&mut host, 200, &served, 2);
        }
        host.request(&StepCall::subscribe(&tree("tree/b_00000002"))).unwrap();

        assert_eq!(
            pull_wanted(&mut host, 3),
            [
                "self/probe",
                "tree/b_00000001",
                "self/overlay/b_00000001",
                "tree/b_00000002",
                "self/overlay/b_00000002"
            ]
        );
    }
}

// John ran a command whose answer wrote into a tree he neither holds open nor has a board of. Nothing but the command names that tree, and what it waits for comes with its rows alone.
#[test]
fn a_tree_only_a_command_wrote_into_is_pulled_until_its_rows_are_in() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    let command = r#"{"localId":"g1/0","gestureId":"g1","lineage":"John Doe","scope":"self/probe","state":"acked","resultEpoch":"ep-1","resultSeq":1,
        "commitOrder":1,"releaseAt":0,"stamp":"1000:0:r_aaaaaaaaaaaa",
        "intent":{"scope":"self/probe","gestureId":"g1","cmd":{"name":"probe.capture","args":{}}},
        "predictions":[{"scope":"tree/b_00000001","resultSeq":2,"d":[]}]}"#;
    host.request(&StepCall::seed_device(&johns(&format!(
        r#","outbox":[{command}]"#
    ))))
    .unwrap();

    assert_eq!(
        asked(&pull(&mut host, 1)),
        ["self/probe", "tree/b_00000001"]
    );
    let body = answer("ep-1", &[page("tree/b_00000001", &[], 2, &[])]);
    hear(&mut host, 200, &body, 2);

    assert_eq!(queue(&host), [""; 0]);
    assert_eq!(asked(&pull(&mut host, 3)), ["self/probe"]);
}

// Four answers that leave something of the cards to come: a page with more behind it, a scope to begin anew, cards that are not the server's by their digest, and a server that was restored between two turns. No one else calls for the rest, so the puller does, at once.
#[test]
fn what_an_answer_leaves_to_come_is_asked_for_at_once() {
    let probe = small_turns();
    let new = cards(6..=6, "New");
    let all: Vec<String> = cards(1..=5, "Task").into_iter().chain(new.clone()).collect();
    let whole = page("self/probe", &new, 6, &all);
    let next_after = |answered: &str, restored: bool| {
        let mut host = MemoryHost::new(&probe);
        host.request(&StepCall::seed_device(&five_cards(""))).unwrap();
        start(&mut host, true);
        hello(&mut host, 0);
        assert_eq!(pull_wanted(&mut host, 1), ["self/probe"]);

        if restored {
            take(&mut host, 200, answered, 2);
            restore(&mut host);
        }
        let last = hear(&mut host, 200, answered, 2).pop().unwrap();
        assert!(last.next().pull().is_some_and(|due| due <= 2));
        pull_wanted(&mut host, 3)
    };

    let at_once = ["self/probe"];
    let more = whole.replace(r#""more":false"#, r#""more":true"#);
    assert_eq!(next_after(&answer("ep-1", &[more]), false), at_once);
    let reset = r#"{"scope":"self/probe","kind":"reset"}"#.to_string();
    assert_eq!(next_after(&answer("ep-1", &[reset]), false), at_once);
    let another = page("self/probe", &new, 6, &new);
    assert_eq!(next_after(&answer("ep-1", &[another]), false), at_once);
    let whole = answer("ep-1", &[whole]);
    assert_eq!(next_after(&whole, true), at_once);
    // Of the whole page nothing is left. The set alone is looked at again, for its rows may have brought a board.
    assert_eq!(next_after(&whole, false), [""; 0]);
}

// A server that says a scope twice in one answer: the first page moves the cursor the second goes on from, so the second is let go of, and what it brought is asked for again.
#[test]
fn a_second_page_of_a_scope_in_one_answer_is_asked_for_again() {
    let probe = small_turns();
    let mut host = MemoryHost::new(&probe);
    host.request(&StepCall::seed_device(&five_cards(""))).unwrap();
    pull(&mut host, 1);

    let new = cards(6..=7, "New");
    let old = cards(1..=5, "Task");
    let six = [&old[..], &new[..1]].concat();
    let seven = [&old[..], &new].concat();
    let pages = [
        page("self/probe", &new[..1], 6, &six),
        page("self/probe", &new[1..], 7, &seven),
    ];
    let last = hear(&mut host, 200, &answer("ep-1", &pages), 2).pop().unwrap();

    assert_eq!(outcomes(&last), "self/probe applied, self/probe stale");
    assert_eq!(pull_wanted(&mut host, 3), ["self/probe"]);
}

// John opened a tree he never read, and its rows were on their way when the server was restored, or when he closed the tree, or closed it and opened it again. None of the rest is taken: beside what is lost of the rows before, it would pass for the whole tree.
#[test]
fn the_rest_of_a_first_reading_is_let_go_of_where_what_it_goes_on_from_is_gone() {
    let probe = small_turns();
    let tree = OpenScope::new(&ScopeRef::new("tree/b_00000001").unwrap()).unwrap();
    let tag = |seq: u64| {
        let stamp = "1000:0:r_cccccccccccc";
        format!(
            r#"{{"born":"{stamp}","f":{{"label":["Tag {seq}","{stamp}"]}},"id":"tag{seq}","life":["alive","{stamp}"],"rc":1000,"ru":1000,"seq":{seq},"t":"tag"}}"#
        )
    };
    let tags: Vec<String> = (1..=4).map(tag).collect();
    let body = answer("ep-1", &[page("tree/b_00000001", &tags, 4, &tags)]);
    let begun = |turns: usize| {
        let mut host = MemoryHost::new(&probe);
        host.request(&StepCall::seed_device(&five_cards(""))).unwrap();
        host.request(&StepCall::subscribe(&tree)).unwrap();
        pull(&mut host, 1);
        (0..turns).for_each(|_| drop(take(&mut host, 200, &body, 2)));
        host
    };
    let rest = |host: &mut MemoryHost<'_>| {
        let turns = hear(host, 200, &body, 3);
        let device = json(&device(host));
        let replica = device.get("replicas").unwrap().as_array().unwrap()[0].clone();
        let rows = replica.get("confirmed").and_then(|rows| rows.get("tree/b_00000001").cloned());
        (
            turns.last().unwrap().answer().unwrap().canonical().as_str().to_string(),
            rows,
        )
    };
    let of_the_tree =
        |outcome: &str| format!(r#"[{{"outcome":"{outcome}","scope":"tree/b_00000001"}}]"#);

    let mut restored = begun(1);
    restore(&mut restored);
    assert_eq!(rest(&mut restored), ("null".to_string(), None));

    let mut closed = begun(2);
    closed.request(&StepCall::unsubscribe(&tree, starting_actor())).unwrap();
    assert_eq!(rest(&mut closed), (of_the_tree("outside"), None));

    let mut opened_again = begun(2);
    assert_eq!(rest(&mut begun(2)).0, of_the_tree("applied"));
    opened_again.request(&StepCall::unsubscribe(&tree, starting_actor())).unwrap();
    opened_again.request(&StepCall::subscribe(&tree)).unwrap();
    assert_eq!(rest(&mut opened_again), (of_the_tree("stale"), None));
}

// John opened a tree and closed it before anything was asked of the server.
#[test]
fn a_tree_closed_before_its_pull_went_out_is_not_asked_for() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    host.request(&StepCall::seed_device(&johns(""))).unwrap();
    pull(&mut host, 1);
    let read = answer("ep-1", &[page("self/probe", &[], 1, &[])]);
    hear(&mut host, 200, &read, 2);

    let tree = OpenScope::new(&ScopeRef::new("tree/b_00000001").unwrap()).unwrap();
    host.request(&StepCall::subscribe(&tree)).unwrap();
    host.request(&StepCall::unsubscribe(&tree, starting_actor())).unwrap();

    assert_eq!(pull_wanted(&mut host, 3), [""; 0]);
}

// A tree was asked for before John made its board, and he deleted the board again before the answer came. The server found no tree because it heard of neither yet: its word is no word on the board, which an Undo of the delete brings back.
#[test]
fn a_tree_whose_board_is_still_to_be_sent_is_not_taken_for_missing() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    host.request(&StepCall::seed_device(&five_cards(""))).unwrap();
    let tree = OpenScope::new(&ScopeRef::new("tree/b_00000001").unwrap()).unwrap();
    host.request(&StepCall::subscribe(&tree)).unwrap();
    pull(&mut host, 1);

    let changes = [
        (
            "g1",
            r#"{"op":"create","t":"board","id":"b_00000001","f":{}}"#,
        ),
        ("g2", r#"{"op":"delete","t":"board","id":"b_00000001"}"#),
    ];
    for (gesture, change) in changes {
        let commit = json(&format!(r#"{{"scope":"self/probe","changes":[{change}]}}"#));
        let binding = json(host.query(&StepCall::binding()).unwrap().as_str());
        let gesture = [GestureId::new(gesture)];
        let commit = StepCall::commit(&commit, &binding, starting_actor(), at(2), &gesture, &[]);
        host.request(&commit).unwrap();
    }
    let missing = r#"{"scope":"tree/b_00000001","kind":"not-found"}"#.to_string();
    let taken = hear(&mut host, 200, &answer("ep-1", &[missing]), 3).pop().unwrap();

    assert_eq!(outcomes(&taken), "tree/b_00000001 ignored");
}

// John's label for a tree was taken by the server, and the next pull says the tree's board was deleted. Its rows will not come, so the label waits for them no longer.
#[test]
fn what_was_taken_for_a_tree_goes_as_its_board_arrives_deleted() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    let label = r#"{"t":"tag","id":"oak","born":"900:0:r_cccccccccccc","f":{"label":["Oak","1000:0:r_aaaaaaaaaaaa"]}}"#;
    let outbox = format!(
        r#","outbox":[{}]"#,
        entry(1, "tree/b_00000001", label, Some(3))
    );
    host.request(&StepCall::seed_device(&five_cards(&outbox))).unwrap();
    let tree = OpenScope::new(&ScopeRef::new("tree/b_00000001").unwrap()).unwrap();
    host.request(&StepCall::subscribe(&tree)).unwrap();

    let deleted = r#"{"t":"board","id":"b_00000001","born":"900:0:r_cccccccccccc","life":["dead","1000:0:r_cccccccccccc"],"rc":900,"ru":1000,"seq":6}"#;
    let deleted = [deleted.to_string()];
    let body = answer(
        "ep-1",
        &[page("self/probe", &deleted, 6, &cards(1..=5, "Task"))],
    );

    pull(&mut host, 1);
    assert_eq!(queue(&host), ["g1 acked"]);
    let taken = hear(&mut host, 200, &body, 2).pop().unwrap();

    assert_eq!(outcomes(&taken), "self/probe applied");
    assert_eq!(queue(&host), [""; 0]);
}

// A tree the server ended is not asked for when John closes it and opens it again, and stays ended where a word about the tree beside it says less.
#[test]
fn a_scope_that_is_gone_is_never_asked_for_again() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    host.request(&StepCall::seed_device(&five_cards(""))).unwrap();
    let tree = OpenScope::new(&ScopeRef::new("tree/b_00000001").unwrap()).unwrap();
    let other = OpenScope::new(&ScopeRef::new("tree/b_00000002").unwrap()).unwrap();
    host.request(&StepCall::subscribe(&tree)).unwrap();
    host.request(&StepCall::subscribe(&other)).unwrap();
    pull(&mut host, 1);

    let ends = [
        r#"{"scope":"tree/b_00000001","kind":"gone"}"#.to_string(),
        r#"{"scope":"self/overlay/b_00000002","kind":"gone"}"#.to_string(),
        r#"{"scope":"tree/b_00000002","kind":"not-found"}"#.to_string(),
    ];
    hear(&mut host, 200, &answer("ep-1", &ends), 2);
    assert_eq!(asked(&pull(&mut host, 3)), ["self/probe"]);

    for opened in [&tree, &other] {
        host.request(&StepCall::unsubscribe(opened, starting_actor())).unwrap();
        host.request(&StepCall::subscribe(opened)).unwrap();
    }

    assert_eq!(
        asked(&pull(&mut host, 4)),
        ["self/probe", "tree/b_00000002"]
    );
}

// John had a tree open that is none of his when the process ended, with its rows read and his label for it taken by the server. The next process opens nothing, and its first pull lets go of all of it.
#[test]
fn what_was_read_of_a_tree_that_nobody_opened_again_goes_with_the_first_pull() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    let plan = r#"{"f":{"title":["Plan","1000:0:r_cccccccccccc"]},"id":"meta","rc":1000,"ru":1000,"seq":1,"t":"meta"}"#;
    let label = r#"{"t":"tag","id":"oak","born":"900:0:r_cccccccccccc","f":{"label":["Oak","1000:0:r_aaaaaaaaaaaa"]}}"#;
    let left = format!(
        r#","cursors":{{"tree/b_00000001":{{"cursor":"{}","digest":"{}","booted":true}}}},"confirmed":{{"tree/b_00000001":[{plan}]}},"outbox":[{}]"#,
        cursor("ep-1", 1),
        digest(&[plan.to_string()]),
        entry(1, "tree/b_00000001", label, Some(3))
    );
    host.request(&StepCall::seed_device(&johns(&left))).unwrap();

    assert_eq!(asked(&pull(&mut host, 1)), ["self/probe"]);

    let device = json(&device(&host));
    let replica = &device.get("replicas").unwrap().as_array().unwrap()[0];
    let parts = ["meta", "confirmed", "cursors", "outbox"];
    let left = parts.into_iter().filter(|part| replica.get(part).is_some());
    assert_eq!(left.collect::<Vec<&str>>(), ["meta"]);
}

// John wrote into a tree the server finds nowhere, once before he heard of it. The replica remembers what the server said for as long as he holds the tree open or his change is queued, and for no longer.
#[test]
fn a_tree_that_was_not_found_is_remembered_while_it_is_open_or_written() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let tree = OpenScope::new(&ScopeRef::new("tree/b_00000001").unwrap()).unwrap();
    let label = r#"{"t":"tag","id":"oak","born":"900:0:r_cccccccccccc","f":{"label":["Oak","1000:0:r_aaaaaaaaaaaa"]}}"#;
    let remembered = |outbox: &[String]| {
        let mut host = MemoryHost::new(&probe);
        let outbox = format!(r#","outbox":[{}]"#, outbox.join(","));
        host.request(&StepCall::seed_device(&five_cards(&outbox))).unwrap();
        host.request(&StepCall::subscribe(&tree)).unwrap();
        pull(&mut host, 1);
        let missing = r#"{"scope":"tree/b_00000001","kind":"not-found"}"#.to_string();
        hear(&mut host, 200, &answer("ep-1", &[missing]), 2);

        let known = |host: &MemoryHost<'_>| {
            let device = json(&device(host));
            let replica = &device.get("replicas").unwrap().as_array().unwrap()[0];
            replica.get("known").map(|known| Canonical::new(known).into_string())
        };
        let open = known(&host);
        host.request(&StepCall::unsubscribe(&tree, starting_actor())).unwrap();
        (open, known(&host))
    };

    let both = r#"{"self/overlay/b_00000001":"not-found","tree/b_00000001":"not-found"}"#;
    let both = Some(both.to_string());
    assert_eq!(remembered(&[]), (both.clone(), None));
    let unsent = entry(1, "tree/b_00000001", label, None);
    assert_eq!(remembered(&[unsent]), (both.clone(), both));
}

// The server was restored while a push of John's was out, and the pull hears it first. The push went under an id that is his no longer, so the next one goes at once and carries the change again.
#[test]
fn a_push_that_is_out_does_not_hold_the_queue_once_a_pull_heard_of_a_restored_server() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    let waiting = entry(1, "self/probe", &title("card0001", "Johns first"), None);
    let outbox = format!(r#","outbox":[{waiting}]"#);
    host.request(&StepCall::seed_device(&five_cards(&outbox))).unwrap();
    start(&mut host, true);
    hello(&mut host, 0);
    assert_eq!(pushed(&mut host), ["g1"]);

    pull(&mut host, 9);
    let turns = hear(&mut host, 200, &answer("ep-2", &[]), 10);

    let asked = turns.iter().find_map(|turn| turn.next().ask());
    assert_eq!(asked, Some(ServerAsk::Push { at: 10 }));
    assert_eq!(pushed(&mut host), ["g1"]);
}

// The server took the replica's id for another device's while a pull was out, so the replica has a new one. The answer went to the one before: nothing of it is taken, and the scope is asked for again.
#[test]
fn an_answer_to_the_replica_under_its_id_before_is_let_go_of() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    host.request(&StepCall::seed_device(&johns(""))).unwrap();
    assert_eq!(asked(&pull(&mut host, 1)), ["self/probe"]);

    let replica = ReplicaId::new("rp_000000000000000000000000000000c1").unwrap();
    host.request(&StepCall::reidentify(
        starting_actor(),
        &[replica],
        &[starting_actor()],
    ))
    .unwrap();
    let new = cards(1..=1, "Task");
    let body = answer("ep-1", &[page("self/probe", &new, 1, &new)]);
    let taken = hear(&mut host, 200, &body, 2).pop().unwrap();

    assert_eq!(taken.answer().unwrap().canonical().as_str(), "null");
    assert_eq!(pull_wanted(&mut host, 3), ["self/probe"]);
}

// The server fails a tree each time it is asked for alone, and answers the rest. The command whose answer joined its record into that tree waits for five minutes and no longer.
#[test]
fn a_scope_whose_pulls_keep_failing_is_asked_for_alone_and_holds_what_waits_for_it_five_minutes() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    let command = r#"{"localId":"g1/0","gestureId":"g1","lineage":"John Doe","scope":"self/probe","state":"acked","resultEpoch":"ep-1","resultSeq":1,
        "commitOrder":1,"releaseAt":0,"stamp":"1000:0:r_aaaaaaaaaaaa",
        "intent":{"scope":"self/probe","gestureId":"g1","cmd":{"name":"probe.branch","args":{"parent":"b_00000001","child":"b_00000002","title":"Branch"}}},
        "writeTargets":[{"t":"board","from":"b_00000002","id":"b_00000001"}],
        "predictions":[{"scope":"tree/b_00000001","resultSeq":2,
                        "d":[{"t":"tag","id":"oak","born":"1000:0:r_aaaaaaaaaaaa","life":["alive","1000:0:r_aaaaaaaaaaaa"],"f":{"label":["Oak","1000:0:r_aaaaaaaaaaaa"]}}]}]}"#;
    let label = r#"{"t":"tag","id":"elm","born":"900:0:r_cccccccccccc","f":{"label":["Elm","1000:0:r_aaaaaaaaaaaa"]}}"#;
    let label = entry(2, "tree/b_00000001", label, Some(3));
    let outbox = format!(r#","outbox":[{command},{label}]"#);
    host.request(&StepCall::seed_device(&johns(&outbox))).unwrap();
    start(&mut host, true);
    hello(&mut host, 0);

    let other = OpenScope::new(&ScopeRef::new("tree/b_00000003").unwrap()).unwrap();
    let mut mono = host.instance().pull_due().unwrap();
    let mut told = Vec::new();
    while queue(&host) == ["g1 acked", "g2 acked"] && mono < 1_000_000 {
        let scopes = pull_wanted(&mut host, mono);
        let last = match scopes.contains(&"tree/b_00000001".to_string()) {
            true => {
                told.push(scopes);
                hear(&mut host, 503, "{}", mono).pop().unwrap()
            }
            false => {
                // He opens another tree while the failing one is the next to be asked for.
                if told.is_empty() {
                    host.request(&StepCall::subscribe(&other)).unwrap();
                }
                let pages: Vec<String> =
                    scopes.iter().map(|scope| page(scope, &[], 1, &[])).collect();
                hear(&mut host, 200, &answer("ep-1", &pages), mono).pop().unwrap()
            }
        };
        mono = last.next().pull().unwrap();
    }

    assert!(
        told.iter().all(|scopes| *scopes == ["tree/b_00000001"]),
        "{told:?}"
    );
    // What he wrote himself in that tree guessed nothing, and is still drawn until its row comes.
    assert_eq!(queue(&host), ["g2 acked"]);
    assert!((300_000..700_000).contains(&mono), "{mono}");
}

// The same tree, whose first page comes after four minutes of faults with more behind it, and whose pulls fail again from then on; or whose replica takes another id then. The five minutes begin anew: what waits for its rows does not go while they are on their way.
#[test]
fn the_five_minutes_of_a_failing_scope_begin_anew_with_a_page_of_it_and_with_another_id() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let command = r#"{"localId":"g1/0","gestureId":"g1","lineage":"John Doe","scope":"self/probe","state":"acked","resultEpoch":"ep-1","resultSeq":1,
        "commitOrder":1,"releaseAt":0,"stamp":"1000:0:r_aaaaaaaaaaaa",
        "intent":{"scope":"self/probe","gestureId":"g1","cmd":{"name":"probe.branch","args":{"parent":"b_00000001","child":"b_00000002","title":"Branch"}}},
        "writeTargets":[{"t":"board","from":"b_00000002","id":"b_00000001"}],
        "predictions":[{"scope":"tree/b_00000001","resultSeq":2,
                        "d":[{"t":"tag","id":"oak","born":"1000:0:r_aaaaaaaaaaaa","life":["alive","1000:0:r_aaaaaaaaaaaa"],"f":{"label":["Oak","1000:0:r_aaaaaaaaaaaa"]}}]}]}"#;
    let outbox = format!(r#","outbox":[{command}]"#);
    for renewed in [false, true] {
        let mut host = MemoryHost::new(&probe);
        host.request(&StepCall::seed_device(&johns(&outbox))).unwrap();
        start(&mut host, true);
        hello(&mut host, 0);

        let mut mono = host.instance().pull_due().unwrap();
        let mut anew_at = None;
        while queue(&host) == ["g1 acked"] && mono < 1_000_000 {
            let scopes = pull_wanted(&mut host, mono);
            let fails = scopes == ["tree/b_00000001"] && (mono < 240_000 || anew_at.is_some());
            let last = match fails {
                true => hear(&mut host, 503, "{}", mono).pop().unwrap(),
                false => {
                    let pages = scopes.iter().map(|scope| page(scope, &[], 1, &[]));
                    let mut pages: Vec<String> = pages.collect();
                    if scopes == ["tree/b_00000001"] {
                        anew_at = Some(mono);
                        pages = vec![pages[0].replace(r#""more":false"#, r#""more":true"#)];
                    }
                    hear(&mut host, 200, &answer("ep-1", &pages), mono).pop().unwrap()
                }
            };
            mono = last.next().pull().unwrap();

            if renewed && fails && anew_at.is_none() && mono >= 200_000 {
                let ids = [ReplicaId::new("rp_000000000000000000000000000000c1").unwrap()];
                let renewal = StepCall::reidentify(starting_actor(), &ids, &[starting_actor()]);
                host.request(&renewal).unwrap();
                anew_at = Some(mono);
                mono = mono.max(host.instance().pull_due().unwrap());
            }
        }

        let waited = mono - anew_at.unwrap();
        assert!((300_000..700_000).contains(&waited), "{renewed} {waited}");
    }
}

// A host asks when the puller says so: not before the hello, at once after it, again after a while where a person is there, and never of itself where none is, the credential is gone or the build is refused.
#[test]
fn the_next_pull_is_due_as_the_instance_says() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let due = |present: bool, status: u64| {
        let mut host = MemoryHost::new(&probe);
        host.request(&StepCall::seed_device(&johns(""))).unwrap();
        start(&mut host, present);

        let started = host.instance().pull_due();
        let greeted = hello(&mut host, 10);
        pull_wanted(&mut host, 10);
        let out = host.instance().pull_due();
        assert_eq!(pull_wanted(&mut host, 11), [""; 0]);
        let body = match status {
            426 => r#"{"error":"upgrade-required"}"#.to_string(),
            _ => answer("ep-1", &[page("self/probe", &[], 1, &[])]),
        };
        let last = hear(&mut host, status, &body, 100).pop().unwrap();
        let may_ask = !asked(&pull(&mut host, 1000)).is_empty();
        assert_eq!(may_ask, status != 401 && status != 426);
        ([started, greeted, out], last.next().pull())
    };

    let asked = [None, Some(0), None];
    assert_eq!(due(true, 200), (asked, Some(300_100)));
    assert_eq!(due(false, 200), (asked, None));
    assert_eq!(due(true, 500), (asked, Some(600)));
    assert_eq!(due(true, 401), (asked, None));
    assert_eq!(due(true, 426), (asked, None));
}

// The puller rests after a server's fault, and without end where the credential is gone. A person who comes back, or signs in again, is pulled for at once, and no second pull is due while that one is out.
#[test]
fn a_person_who_comes_back_is_pulled_for_at_once_whatever_the_puller_rests_for() {
    let probe = Replica::new(load_probe_registry().unwrap());
    for status in [200, 401, 503] {
        let mut host = MemoryHost::new(&probe);
        host.request(&StepCall::seed_device(&johns(""))).unwrap();
        start(&mut host, true);
        hello(&mut host, 0);
        pull_wanted(&mut host, 1);
        let read = answer("ep-1", &[page("self/probe", &[], 1, &[])]);
        hear(&mut host, status, &read, 2);

        let back = Heard::Puller(PullerWord::Wake { moment: at(3) });
        let woken = probe.prepare(&back, host.instance());
        assert_eq!(woken.next().pull(), Some(3), "{status}");

        let again = Pull::new("1", woken.instance().clone(), at(3));
        let decided = host.decide(&Call::new(Request::Pull(Box::new(again)))).unwrap();
        assert_eq!(decided.next().pull(), None, "{status}");
    }
}

// A person's words are in the rows a pull or a message of the live socket brings, and a server may say them where a word of its own belongs. However they are taken, no word of theirs is in what a host may log: the first frame of an outcome, an error's text, an event or telemetry.
#[test]
fn nothing_a_host_may_log_of_what_the_puller_hears_holds_what_a_person_wrote() {
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();
    let new = [card("card_canary1", "canary", 6)];
    let all: Vec<String> = cards(1..=5, "Task").into_iter().chain(new.clone()).collect();
    let read = answer("ep-1", &[page("self/probe", &new, 6, &all)]);
    let answers = [
        (200, read.clone()),
        // Another digest than the scope's, which is told in telemetry.
        (200, answer("ep-1", &[page("self/probe", &new, 6, &new)])),
        (200, read.replace("1000:0:r_cccccccccccc", "canary")),
        (200, read.replace(r#""t":"card""#, r#""t":"canary""#)),
        (200, read.replace(&cursor("ep-1", 6), "canary")),
        (200, read.replace("John Doe", "canary")),
        (
            200,
            read.replace(r#""epoch":"ep-1""#, r#""epoch":"canary""#),
        ),
        (200, read.replace(r#""kind":"rows""#, r#""kind":"canary""#)),
        (200, r#"{"canary":"canary"}"#.to_string()),
        (400, r#"{"error":"canary"}"#.to_string()),
        (503, r#"{"error":"canary"}"#.to_string()),
    ];

    let answers = answers.map(|(status, body)| {
        let step = format!(r#"{{"response":{{"status":{status},"body":{body}}}}}"#);
        let minted = [ReplicaId::new("rp_000000000000000000000000000000b2").unwrap()];
        let actors = [starting_actor()];
        let pull = StepCall::pull(&json("{}"), starting_actor(), at(1));
        let answered = StepCall::pull_response(
            &json(&step),
            starting_actor(),
            at(2),
            &minted,
            &actors,
            &[0; 8],
        );
        (step, vec![pull, answered.clone(), answered])
    });

    let change = |digest: &str| {
        format!(
            r#"{{"op":"change","as":"John Doe","scope":"self/probe","epoch":"ep-1","seq":6,"rows":[{}],"digest":"{digest}"}}"#,
            new[0]
        )
    };
    let whole = change(&digest(&all));
    let messages = [
        whole.clone(),
        change(&digest(&new)),
        whole.replace("1000:0:r_cccccccccccc", "canary"),
        whole.replace("John Doe", "canary"),
        whole.replace("self/probe", "canary"),
        whole.replace("ep-1", "canary"),
        whole.replace(&digest(&all), "canary"),
        whole.replace(r#""op":"change""#, r#""op":"canary""#),
        r#""canary""#.to_string(),
    ];
    let messages = messages.map(|message| {
        let step = format!(r#"{{"frame":{message}}}"#);
        let frame = StepCall::frame(&json(&step), starting_actor(), at(1), &[0; 8]);
        (step, vec![frame])
    });

    let mut heard = 0;
    for (step, calls) in answers.into_iter().chain(messages) {
        let mut host = DoorHost::new(&door);
        host.request(&StepCall::seed_device(&five_cards(""))).unwrap();

        let mut said: Vec<String> = Vec::new();
        for call in &calls {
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
        assert_eq!(spoken, None, "after {step}");
    }
    assert_ne!(heard, 0);
}
