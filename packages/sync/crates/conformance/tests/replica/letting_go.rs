use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use sync_conformance::differential::generator::Draws;
use sync_conformance::errors::HostError;
use sync_conformance::probe::{PROBE_REGISTRY, load_probe_registry};
use sync_conformance::replica::client_steps::{StepCall, StepHost, starting_actor};
use sync_conformance::replica::door_host::DoorHost;
use sync_conformance::replica::memory_host::MemoryHost;
use sync_core::id::{GestureId, ReplicaId};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::limits::ByteCount;
use sync_core::stamp::Actor;
use sync_replica::call::Query;
use sync_replica::clock::ClockReading;
use sync_replica::door::Door;
use sync_replica::errors::FrameFault;
use sync_replica::instance::actor::EngineActor;
use sync_replica::limits::Limits;
use sync_replica::model::notice::{Notice, NoticeContent, ReadNotice};
use sync_replica::outcome::Answer;
use sync_replica::queries::notices::NoticesQuery;
use sync_replica::replica::Replica;

// A gesture that carries on what a notice holds lets go of that notice in its own commit (engine.md D-17). No vector of the corpus names one, since the law asks no client to.

fn json(text: &str) -> Json {
    Json::parse(text.as_bytes()).unwrap()
}

// A refusal of a card with one word, in the law's form.
fn notice(gesture: &str, word: &str, more: &str) -> String {
    format!(
        r#"{{"id":"notice:{gesture}/0","scope":"self/probe","code":"invalid","at":1000,
            "content":{{"d":[{{"t":"card","id":"card0009","born":"1000:0:r_aaaaaaaaaaaa","f":{{"title":["{word}","1000:0:r_aaaaaaaaaaaa"]}}}}]}}{more}}}"#
    )
}

// John Doe's replica with these notices, and Jane Doe's beside it, which lies dormant and holds one of its own.
fn two_replicas(johns: &[String], rest: &str) -> Json {
    let replica = |id: &str, state: &str, account: &str, held: &str| {
        format!(
            r#"{{"meta":{{"replica":"rp_0000000000000000000000000000000{id}","state":"{state}","account":"{account}","nextN":1,
                         "hlc":{{"ms":0,"counter":0}},"hlcHigh":"0:0:","admittedHigh":"0:0:","serverOffsetMs":0,
                         "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false}},{held}}}"#
        )
    };
    let johns = format!(r#""notices":[{}]{rest}"#, johns.join(","));
    let janes = format!(r#""notices":[{}]"#, notice("g_jane", "Janes task", ""));
    json(&format!(
        r#"{{"active":"rp_00000000000000000000000000000001","replicas":[{},{}]}}"#,
        replica("1", "bound", "John Doe", &johns),
        replica("2", "dormant", "Jane Doe", &janes)
    ))
}

// A commit asked by the host's first tab, `now` on the device's clock.
fn asked(host: &dyn StepHost, step: &str, minted: &str, now: u64) -> StepCall {
    let binding = json(host.query(&StepCall::binding()).unwrap().as_str());
    let moment = ClockReading::new(5000 + now, now, "first boot");
    StepCall::commit(
        &json(step),
        &binding,
        starting_actor(),
        moment,
        &[GestureId::new(minted)],
        &[],
    )
}

// John's notices as his replica holds them: the gesture each is of, whether it is dismissed, and the title it holds.
fn johns_notices(host: &dyn StepHost) -> Vec<(String, bool, String)> {
    let device = json(host.query(&StepCall::device()).unwrap().as_str());
    let johns = &device.get("replicas").unwrap().as_array().unwrap()[0];
    let notices = johns.get("notices").and_then(Json::as_array).unwrap_or_default().iter();
    let told = notices.map(|notice| {
        let id = notice.get("id").unwrap().as_str().unwrap();
        let written = &notice.get("content").unwrap().get("d").unwrap().as_array().unwrap()[0];
        let title = &written.get("f").unwrap().get("title").unwrap().as_array().unwrap()[0];
        (
            id.trim_start_matches("notice:").to_string(),
            notice.get("dismissed").is_some(),
            title.as_str().unwrap().to_string(),
        )
    });
    told.collect()
}

fn told(expected: &[(&str, bool, &str)]) -> Vec<(String, bool, String)> {
    let expected = expected.iter();
    expected.map(|(id, dismissed, title)| (id.to_string(), *dismissed, title.to_string())).collect()
}

// John's server, as his phone hears of it.
struct Server;

impl Server {
    // What the phone sends now: each intent's number and what it writes.
    fn push(host: &mut MemoryHost<'_>, now: u64) -> Vec<(u64, String)> {
        let moment = ClockReading::new(5000 + now, now, "first boot");
        let call = StepCall::push(&json(r#"{"appVersion":"1.0"}"#), starting_actor(), moment);
        let body = json(host.request(&call).unwrap().as_str());

        let intents = body.get("intents").and_then(Json::as_array).unwrap_or_default().iter();
        let carried = intents.map(|intent| {
            let n = intent.get("n").unwrap().as_number().unwrap().safe_count().unwrap();
            (n, Canonical::new(intent.get("d").unwrap()).into_string())
        });
        carried.collect()
    }

    fn answer(host: &mut MemoryHost<'_>, now: u64, results: &str) {
        let step = json(&format!(
            r#"{{"response":{{"status":200,"body":{{"as":"John Doe","epoch":"ep-1","serverTime":{},{results}}}}}}}"#,
            5000 + now
        ));
        let minted = [ReplicaId::new("rp_000000000000000000000000000000b2").unwrap()];
        let actors = [EngineActor::new(Actor::new("r_bbbbbbbbbbbb").unwrap()).unwrap()];
        let moment = ClockReading::new(5000 + now, now, "first boot");
        let call =
            StepCall::push_response(&step, starting_actor(), moment, &minted, &actors, &[0; 8]);
        host.request(&call).unwrap();
    }
}

// The notices John is shown.
fn shown(replica: &Replica, host: &MemoryHost<'_>) -> Vec<Notice> {
    let query = Query::Notices(NoticesQuery::new(replica.registry(), "probe").unwrap());
    let Answer::Notices(notices) = host.read(&query).unwrap() else {
        panic!("a query for notices is answered them");
    };
    notices.shown().to_vec()
}

// The titles of those notices that no dismissal has met.
fn titles_not_met(replica: &Replica, host: &MemoryHost<'_>) -> Vec<String> {
    let shown = shown(replica, host);
    let contents = shown.iter().flat_map(Notice::undismissed_content);
    let contents =
        contents.flat_map(|content| std::iter::once(content).chain(content.dependents()));
    let titles = contents.flat_map(NoticeContent::deltas).map(|delta| {
        let title = delta.to_json().get("f").unwrap().get("title").unwrap().clone();
        title.as_array().unwrap()[0].as_str().unwrap().to_string()
    });
    titles.collect()
}

// John's gesture carries on one of his two notices. It names three more: one he dismissed before, Jane's and one no notice has. They are said as done with nothing touched, and what a reader is told to read again is the notice's scope beside the gesture's own.
#[test]
fn a_gesture_lets_go_of_the_notices_it_names_as_it_is_queued_and_of_no_other() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();
    let johns = [
        notice("g_first", "First task", ""),
        notice("g_second", "Second task", ""),
        notice("g_seen", "Seen task", r#","dismissed":true"#),
    ];
    let device = two_replicas(&johns, "");
    let step = r#"{"op":"commit","scope":"self/probe",
        "changes":[{"op":"create","t":"card","id":"card0001","f":{"title":"First task"}}],
        "opts":{"letGo":[{"id":"notice:g_first/0","dependents":0},{"id":"notice:g_seen/0","dependents":0},{"id":"notice:g_jane/0","dependents":0},{"id":"notice:g_none/0","dependents":0}]}}"#;

    let mut by_calls = MemoryHost::new(&replica);
    let mut through_the_door = DoorHost::new(&door);
    let hosts: [&mut dyn StepHost; 2] = [&mut by_calls, &mut through_the_door];
    for host in hosts {
        host.request(&StepCall::seed_device(&device)).unwrap();
        let answer = host.request(&asked(host, step, "g_again", 0)).unwrap();

        assert_eq!(
            answer.as_str(),
            r#"{"localIds":["g_again/0"],"retired":[],"stamp":"5000:0:r_aaaaaaaaaaaa"}"#
        );
        assert_eq!(
            johns_notices(host),
            told(&[
                ("g_first/0", true, "First task"),
                ("g_second/0", false, "Second task"),
                ("g_seen/0", true, "Seen task"),
            ])
        );
        let changes: Vec<&str> = host.changes().iter().map(Canonical::as_str).collect();
        assert_eq!(
            changes,
            [concat!(
                r#"{"ended":[],"entries":["g_again/0"],"notices":["self/probe"],"#,
                r#""rows":[],"scopes":[{"records":[{"id":"card0001","t":"card"}],"scope":"self/probe"}]}"#
            )]
        );

        let device = json(host.query(&StepCall::device()).unwrap().as_str());
        let janes = &device.get("replicas").unwrap().as_array().unwrap()[1];
        let janes = &janes.get("notices").unwrap().as_array().unwrap()[0];
        assert_eq!(janes.get("dismissed"), None);
    }

    // The notices are read in the one round that reads all a commit does.
    assert_eq!(by_calls.most_rounds().get("commit"), Some(&1));
}

// Refused at its cap, in a tree known gone, or as a call that is none, a held one among them, a gesture is queued nowhere, and the notice it named is as it was. One too large for a push stands whole in a notice of its own: what it carried on is told there, so the old notice goes, or the person would read it twice.
#[test]
fn a_gesture_that_is_kept_nowhere_lets_go_of_nothing_and_one_kept_in_a_notice_of_its_own_does() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let johns = [notice("g_first", "First task", "")];
    let step = |scope: &str, changes: &str, let_go: &str| {
        format!(
            r#"{{"op":"commit","scope":"{scope}","changes":[{changes}],"opts":{{"letGo":[{let_go}]}}}}"#
        )
    };
    let new_card = r#"{"op":"create","t":"card","id":"card0001","f":{"title":"First task"}}"#;
    let four_cards: Vec<String> = (1..=4)
        .map(|place| {
            format!(
                r#"{{"op":"create","t":"card","id":"card000{place}","f":{{"title":"First task"}}}}"#
            )
        })
        .collect();
    let new_title = r#"{"op":"write","t":"meta","id":"meta","f":{"title":"First tree"}}"#;
    let first = r#"{"id":"notice:g_first/0","dependents":0}"#;
    let twice =
        r#"{"id":"notice:g_first/0","dependents":0},{"id":"notice:g_first/0","dependents":1}"#;
    let unread = r#""notice:g_first/0""#;

    let of_a_tree_gone = two_replicas(&johns, r#","known":{"tree/b_00000001":"gone"}"#);
    let empty = two_replicas(&johns, "");
    let kept = [("g_first/0", false, "First task")];
    let moved = [
        ("g_first/0", true, "First task"),
        ("g_again/0", false, "First task"),
    ];
    let as_read = "notices by their ids and how many dependents each was read with, each once";
    let not_as_read = FrameFault::shape("args.opts.letGo", as_read);
    let held = step("self/probe", new_card, first).replace(r#""letGo""#, r#""hold":true,"letGo""#);
    let no_undo = FrameFault::shape("args.opts.letGo", "none in a gesture an Undo may take back");
    let refused = |code: &str| Ok(json(&format!(r#"{{"refused":"{code}"}}"#)));
    struct Case<'c> {
        device: &'c Json,
        push_max_bytes: usize,
        step: String,
        answer: Result<Json, HostError>,
        left: &'c [(&'c str, bool, &'c str)],
    }
    let cases = [
        Case {
            device: &empty,
            push_max_bytes: 10_000,
            step: step("self/probe", &four_cards.join(","), first),
            answer: Ok(json(
                r#"{"detail":{"cap":3,"type":"card"},"refused":"cap"}"#,
            )),
            left: &kept,
        },
        Case {
            device: &of_a_tree_gone,
            push_max_bytes: 10_000,
            step: step("tree/b_00000001", new_title, first),
            answer: refused("scope-dead"),
            left: &kept,
        },
        Case {
            device: &empty,
            push_max_bytes: 10_000,
            step: step("self/probe", new_card, twice),
            answer: Err(HostError::Arguments(not_as_read.clone())),
            left: &kept,
        },
        Case {
            device: &empty,
            push_max_bytes: 10_000,
            step: step("self/probe", new_card, unread),
            answer: Err(HostError::Arguments(not_as_read)),
            left: &kept,
        },
        Case {
            device: &empty,
            push_max_bytes: 10_000,
            step: held,
            answer: Err(HostError::Arguments(no_undo)),
            left: &kept,
        },
        Case {
            device: &empty,
            push_max_bytes: 150,
            step: step("self/probe", new_card, first),
            answer: refused("too-large"),
            left: &moved,
        },
    ];

    for case in cases {
        let limits = Limits::new().with_push_max_bytes(ByteCount::new(case.push_max_bytes));
        let replica = probe.with_limits(limits);
        let mut host = MemoryHost::new(&replica);
        host.request(&StepCall::seed_device(case.device)).unwrap();

        let answered = host.request(&asked(&host, &case.step, "g_again", 0));

        assert_eq!(answered.map(|answer| json(answer.as_str())), case.answer);
        assert_eq!(johns_notices(&host), told(case.left));
    }
}

// Each gesture of an act lets go of its own, one that writes nothing among them. Where the last is refused the act leaves nothing, and where an Undo may take the act back it is none.
#[test]
fn an_act_lets_go_of_all_its_gestures_name_or_of_nothing() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let johns = [
        notice("g_first", "First task", ""),
        notice("g_second", "Second task", ""),
    ];
    let device = two_replicas(&johns, r#","known":{"tree/b_00000001":"gone"}"#);

    let carried_on = r#"{"scope":"self/probe",
        "changes":[{"op":"create","t":"card","id":"card0001","f":{"title":"First task"}}],
        "opts":{"letGo":[{"id":"notice:g_first/0","dependents":0}]}}"#;
    let given_up = r#"{"scope":"self/probe","changes":[],"opts":{"letGo":[{"id":"notice:g_second/0","dependents":0}]}}"#;
    let in_a_tree_gone = r#"{"scope":"tree/b_00000001",
        "changes":[{"op":"write","t":"meta","id":"meta","f":{"title":"First tree"}}]}"#;
    let held = r#"{"scope":"self/probe",
        "changes":[{"op":"create","t":"card","id":"card0002","f":{"title":"Next task"}}],
        "opts":{"hold":true}}"#;
    let act = |last: &str| {
        let segments = format!("{carried_on},{given_up}{last}");
        let step = json(&format!(r#"{{"op":"commitAct","segments":[{segments}]}}"#));

        let mut host = MemoryHost::new(&replica);
        host.request(&StepCall::seed_device(&device)).unwrap();
        let binding = json(host.query(&StepCall::binding()).unwrap().as_str());
        let moment = ClockReading::new(5000, 0, "first boot");
        let minted = [GestureId::new("g_again")];
        let call = StepCall::commit_act(&step, &binding, starting_actor(), moment, &minted, &[]);

        let answered = host.request(&call).map(|answer| json(answer.as_str()));
        let refused = answered.map(|answer| answer.get("refused").cloned());
        (refused, johns_notices(&host))
    };

    let gone = told(&[
        ("g_first/0", true, "First task"),
        ("g_second/0", true, "Second task"),
    ]);
    assert_eq!(act(""), (Ok(None), gone));

    let kept = told(&[
        ("g_first/0", false, "First task"),
        ("g_second/0", false, "Second task"),
    ]);
    let refused = Json::String("scope-dead".into());
    assert_eq!(
        act(&format!(",{in_a_tree_gone}")),
        (Ok(Some(refused)), kept.clone())
    );

    let no_undo = FrameFault::shape("args.opts.letGo", "none in an act an Undo may take back");
    assert_eq!(
        act(&format!(",{held}")),
        (Err(HostError::Arguments(no_undo)), kept)
    );
}

// John edits a memo of the account's, and the server refuses it. By its revision the entry named the text he edited, which nobody may have any more once another phone has written. His notice names the text itself, and what he makes of the two is one memo. So it is with a gesture too large for a push, whose notice is written at once.
#[test]
fn a_refused_text_stands_in_its_notice_with_the_one_it_was_edited_from() {
    let row = r#"{"t":"mark","id":"oak","f":{"done":[false,"1000:0:r_aaaaaaaaaaaa"]},
        "x":{"memo":{"text":"draft one","rev":3,"merged":false}},"seq":3,"rc":3000,"ru":3000}"#;
    let cursor = r#"{"cursor":"eyJlIjoiZXAtMSIsIm0iOiJsaXZlIiwicyI6M30",
        "digest":"bc31d225bfa8df14800dccb951c87d46f8c5f08e38a9eaf089dddefa8782b190","booted":true}"#;
    let held = format!(
        r#","confirmed":{{"self/overlay/b_00000001":[{row}]}},"cursors":{{"self/overlay/b_00000001":{cursor}}}"#
    );
    let device = two_replicas(&[], &held);
    let step = r#"{"op":"commit","scope":"self/overlay/b_00000001",
        "changes":[{"op":"write","t":"mark","id":"oak","x":{"memo":"draft one, edited"}}]}"#;
    let refused_edit = |replica: &Replica, host: &MemoryHost<'_>| {
        let shown = shown(replica, host);
        let contents = shown.iter().flat_map(Notice::undismissed_content);
        let deltas = contents.flat_map(NoticeContent::deltas);
        deltas.map(|delta| delta.to_json().get("x").unwrap().clone()).collect::<Vec<Json>>()
    };
    let with_its_text =
        json(r#"{"memo":{"text":"draft one, edited","base":{"text":"draft one"}}}"#);

    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    host.request(&StepCall::seed_device(&device)).unwrap();
    host.request(&asked(&host, step, "g_edited", 0)).unwrap();
    let pushed = Server::push(&mut host, 1);
    assert!(pushed[0].1.contains(r#""base":{"rev":3}"#));
    Server::answer(
        &mut host,
        2,
        r#""lastN":1,"results":[{"n":1,"s":"refused","code":"too-large"}]"#,
    );
    assert_eq!(refused_edit(&probe, &host), vec![with_its_text.clone()]);

    let small = probe.with_limits(Limits::new().with_push_max_bytes(ByteCount::new(150)));
    let mut host = MemoryHost::new(&small);
    host.request(&StepCall::seed_device(&device)).unwrap();
    host.request(&asked(&host, step, "g_edited", 0)).unwrap();
    assert_eq!(refused_edit(&small, &host), [with_its_text]);
}

// John's first card is refused while a gesture that leans on it is on its way, with the card it made beside. Both stand in the notice, which he lets go of as he writes their titles again. The second card is still drawn, and he gives it a newer title, which falls to the same notice once the server has refused the gesture. The notice comes back whole, as the law has it: what no dismissal met in it is the newer value of the field, and neither older one is told again.
#[test]
fn a_newer_value_of_a_field_he_let_go_of_is_told_and_the_older_one_is_not() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&two_replicas(&[], ""))).unwrap();
    let step = |changes: &str, opts: &str| {
        format!(r#"{{"op":"commit","scope":"self/probe","changes":[{changes}],"opts":{{{opts}}}}}"#)
    };
    let written = step(
        r#"{"op":"create","t":"card","id":"card0001","f":{"title":"First card"}}"#,
        "",
    );
    let beside = step(
        r#"{"op":"update","t":"card","id":"card0001","f":{"title":"First again"}},
           {"op":"create","t":"card","id":"card0002","f":{"title":"Next card"}}"#,
        r#""atomic":true"#,
    );
    let carried_on = step(
        r#"{"op":"create","t":"card","id":"card0003","f":{"title":"Both cards"}}"#,
        r#""letGo":[{"id":"notice:g_written/0","dependents":1}]"#,
    );
    let newer = step(
        r#"{"op":"update","t":"card","id":"card0002","f":{"title":"Newer title"}}"#,
        "",
    );

    host.request(&asked(&host, &written, "g_written", 0)).unwrap();
    host.request(&asked(&host, &beside, "g_beside", 1)).unwrap();
    assert_eq!(Server::push(&mut host, 2).len(), 2);
    Server::answer(
        &mut host,
        3,
        r#""lastN":1,"results":[{"n":1,"s":"refused","code":"invalid"}],"retry":{"n":2,"retryAfterMs":0}"#,
    );
    assert_eq!(
        titles_not_met(&replica, &host),
        ["First card", "First again", "Next card"]
    );

    host.request(&asked(&host, &carried_on, "g_carried_on", 4)).unwrap();
    host.request(&asked(&host, &newer, "g_newer", 5)).unwrap();
    assert_eq!(titles_not_met(&replica, &host), Vec::<String>::new());

    let pushed = Server::push(&mut host, 6).into_iter();
    assert_eq!(pushed.map(|(n, _)| n).collect::<Vec<u64>>(), [2, 3]);
    Server::answer(
        &mut host,
        7,
        r#""lastN":3,"results":[{"n":2,"s":"refused","code":"unknown-record"},{"n":3,"s":"ok","seq":1}]"#,
    );
    assert_eq!(titles_not_met(&replica, &host), ["Newer title"]);
    assert_eq!(
        johns_notices(&host),
        told(&[("g_written/0", false, "First card")])
    );

    // Let go of again, it is told no more.
    host.request(&StepCall::dismiss(&["notice:g_written/0"])).unwrap();
    assert_eq!(titles_not_met(&replica, &host), Vec::<String>::new());
}

// John reads a notice. Before he lets go of what he read, the server answers and more folds into it. That stands and is told, whether he carries the rest on or gives it up, and letting go by the same reading once more takes nothing of it.
#[test]
fn what_came_to_a_notice_after_it_was_read_is_told_whichever_way_it_is_let_go_of() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let step = |changes: &str, opts: &str| {
        format!(r#"{{"op":"commit","scope":"self/probe","changes":[{changes}],"opts":{{{opts}}}}}"#)
    };
    let written = step(
        r#"{"op":"create","t":"card","id":"card0001","f":{"title":"First card"}}"#,
        "",
    );
    let beside = step(
        r#"{"op":"update","t":"card","id":"card0001","f":{"title":"First again"}},
           {"op":"create","t":"card","id":"card0002","f":{"title":"Next card"}}"#,
        r#""atomic":true"#,
    );
    let newer = step(
        r#"{"op":"update","t":"card","id":"card0002","f":{"title":"Newer title"}}"#,
        "",
    );

    for is_carried_on in [true, false] {
        let mut host = MemoryHost::new(&replica);
        host.request(&StepCall::seed_device(&two_replicas(&[], ""))).unwrap();
        host.request(&asked(&host, &written, "g_written", 0)).unwrap();
        host.request(&asked(&host, &beside, "g_beside", 1)).unwrap();
        Server::push(&mut host, 2);
        Server::answer(
            &mut host,
            3,
            r#""lastN":1,"results":[{"n":1,"s":"refused","code":"invalid"}],"retry":{"n":2,"retryAfterMs":0}"#,
        );
        let read = shown(&replica, &host)[0].as_read();
        assert_eq!(read, ReadNotice::new("notice:g_written/0", 1));

        host.request(&asked(&host, &newer, "g_newer", 4)).unwrap();
        Server::push(&mut host, 5);
        Server::answer(
            &mut host,
            6,
            r#""lastN":3,"results":[{"n":2,"s":"refused","code":"unknown-record"},{"n":3,"s":"ok","seq":1}]"#,
        );
        assert_eq!(
            titles_not_met(&replica, &host),
            ["First card", "First again", "Next card", "Newer title"]
        );

        if is_carried_on {
            let carried_on = step(
                r#"{"op":"create","t":"card","id":"card0003","f":{"title":"All three"}}"#,
                &format!(r#""letGo":[{}]"#, Canonical::new(&read.to_json()).as_str()),
            );
            host.request(&asked(&host, &carried_on, "g_carried_on", 7)).unwrap();
        } else {
            host.request(&StepCall::dismiss_as_read(std::slice::from_ref(&read))).unwrap();
        }
        assert_eq!(titles_not_met(&replica, &host), ["Newer title"]);

        let before = ReadNotice::new("notice:g_written/0", 0);
        host.request(&StepCall::dismiss_as_read(&[before])).unwrap();
        assert_eq!(titles_not_met(&replica, &host), ["Newer title"]);

        let read = shown(&replica, &host)[0].as_read();
        host.request(&StepCall::dismiss_as_read(&[read])).unwrap();
        assert_eq!(titles_not_met(&replica, &host), Vec::<String>::new());
    }
}

// The words of a text, in the order they stand in it.
fn words(text: &str) -> Vec<String> {
    let after = text.split("\"word").skip(1);
    after.map(|after| format!("word{}", &after[..4])).collect()
}

// A walk of one seed: John writes words, his server takes and refuses them as it likes, and he reads what was refused and later carries it on or gives it up. At every step each word he wrote stands in one place: in the queue, in a notice no dismissal met, on the server, or given up.
struct Walk<'r> {
    replica: &'r Replica,
    host: MemoryHost<'r>,
    draws: Draws,
    now: u64,
    gestures: u64,
    written: u64,
    // What he holds and nobody has, which the store must tell of, each word once.
    held: BTreeSet<String>,
    // What each intent the last push carried writes, by its number, until it is answered.
    pushed: BTreeMap<u64, String>,
    // The notices as he last read them, until he does something about them.
    read: Vec<Notice>,
    // The runs whose making was refused: what writes to one is refused as well.
    unmade: BTreeSet<String>,
    // How often each thing happened that the walk is for.
    met: BTreeMap<&'static str, u64>,
}

impl<'r> Walk<'r> {
    fn new(replica: &'r Replica, seed: u64) -> Self {
        let mut host = MemoryHost::new(replica);
        host.request(&StepCall::seed_device(&two_replicas(&[], ""))).unwrap();
        Self {
            replica,
            host,
            draws: Draws::new(seed),
            now: 0,
            gestures: 0,
            written: 0,
            held: BTreeSet::new(),
            pushed: BTreeMap::new(),
            read: Vec::new(),
            unmade: BTreeSet::new(),
            met: BTreeMap::new(),
        }
    }

    fn step(&mut self) {
        self.now += 1 + self.draws.below(40_000);
        match self.draws.below(100) {
            0..=9 => self.write(),
            10..=39 => self.write_more(),
            40..=79 if self.pushed.is_empty() => self.push(),
            40..=79 => self.answer(),
            80..=92 => self.carry_on(),
            _ => self.give_up(),
        }
    }

    fn word(&mut self) -> String {
        self.written += 1;
        let word = format!("word{:04}", self.written);
        self.held.insert(word.clone());
        word
    }

    // A run of its own for a word, under an id no gesture before gave: one that is drawn already would be made by no write.
    fn new_run(&self, word: &str) -> String {
        let gesture = self.gestures;
        format!(
            r#"{{"op":"create","t":"run","id":"run_{gesture}_{word}","f":{{"startedAt":1000,"label":"{word}"}}}}"#
        )
    }

    fn commit(&mut self, changes: &[String], let_go: &[ReadNotice]) -> Json {
        self.gestures += 1;
        let let_go = let_go.iter().map(|read| Canonical::new(&read.to_json()).into_string());
        let let_go: Vec<String> = let_go.collect();
        let step = format!(
            r#"{{"op":"commit","scope":"self/probe","changes":[{}],"opts":{{"atomic":true,"letGo":[{}]}}}}"#,
            changes.join(","),
            let_go.join(",")
        );
        let gesture = format!("g{}", self.gestures);
        let call = asked(&self.host, &step, &gesture, self.now);
        json(self.host.request(&call).unwrap().as_str())
    }

    fn write(&mut self) {
        let word = self.word();
        let run = self.new_run(&word);
        self.commit(&[run], &[]);
    }

    // A word over one that is still queued, and often a new run beside it: refused with the first, or after it.
    fn write_more(&mut self) {
        let queued = self.queued();
        // What is written over an entry that a notice tells already comes to that notice later.
        let over_told = self.draws.percent(80) && queued.iter().any(|(is_told, _)| *is_told);
        let written_over = queued.iter().filter(|(is_told, _)| *is_told || !over_told);
        let runs: Vec<String> = written_over.flat_map(|(_, intent)| Self::runs(intent)).collect();
        let Some(run) = self.draws.pick(&runs) else {
            return;
        };

        let word = self.word();
        let update =
            format!(r#"{{"op":"update","t":"run","id":"{run}","f":{{"label":"{word}"}}}}"#);
        let beside = self.draws.percent(80).then(|| self.word());
        let beside = beside.map(|word| self.new_run(&word));
        let changes: Vec<String> = [update].into_iter().chain(beside).collect();
        self.commit(&changes, &[]);
    }

    fn push(&mut self) {
        self.pushed = Server::push(&mut self.host, self.now).into_iter().collect();
    }

    // The server answers the first of what was pushed, or more, and has the rest sent again.
    fn answer(&mut self) {
        let pushed: Vec<(u64, String)> = std::mem::take(&mut self.pushed).into_iter().collect();
        let answered = match self.draws.percent(60) {
            true => 1,
            false => 1 + self.draws.below(pushed.len() as u64) as usize,
        };

        let mut results = Vec::new();
        for (n, written) in &pushed[..answered] {
            if self.unmade.iter().any(|run| written.contains(run)) {
                self.unmade.extend(Self::runs(written));
                results.push(format!(
                    r#"{{"n":{n},"s":"refused","code":"unknown-record"}}"#
                ));
                continue;
            }
            if self.draws.percent(50) {
                let taken = words(written);
                self.held.retain(|word| !taken.contains(word));
                results.push(format!(r#"{{"n":{n},"s":"ok","seq":{n}}}"#));
                continue;
            }
            if written.contains("\"life\"") {
                self.unmade.extend(Self::runs(written));
            }
            results.push(format!(r#"{{"n":{n},"s":"refused","code":"invalid"}}"#));
        }
        let retry = match pushed.get(answered) {
            Some((n, _)) => format!(r#","retry":{{"n":{n},"retryAfterMs":0}}"#),
            None => String::new(),
        };
        let last_n = pushed[answered - 1].0;
        let results = results.join(",");
        let body = format!(r#""lastN":{last_n},"results":[{results}]{retry}"#);
        Server::answer(&mut self.host, self.now, &body);
    }

    // The runs an intent makes.
    fn runs(written: &str) -> Vec<String> {
        let intent = json(written);
        let deltas = intent.as_array().unwrap().iter();
        let made = deltas.filter(|delta| delta.get("life").is_some());
        made.map(|delta| delta.get("id").unwrap().as_str().unwrap().to_string()).collect()
    }

    // Some of the notices are carried on as runs of their own, in one gesture that lets go of them, which may not fit a push.
    fn carry_on(&mut self) {
        let mut told = self.reading();
        told.retain(|_| self.draws.percent(60));
        if told.is_empty() {
            return;
        }

        let runs: Vec<String> =
            told.iter().flat_map(Self::words_told).map(|word| self.new_run(&word)).collect();
        let none = ReadNotice::new("notice:g_none/0", 0);
        let let_go: Vec<ReadNotice> = told.iter().map(Notice::as_read).chain([none]).collect();
        let answer = self.commit(&runs, &let_go);

        let kept = match answer.get("refused") {
            Some(_) => "carried on into a notice",
            None => "carried on into the queue",
        };
        *self.met.entry(kept).or_default() += 1;
    }

    // What he read some steps ago, or nothing where he only reads now. More may have come to it since.
    fn reading(&mut self) -> Vec<Notice> {
        let now = shown(self.replica, &self.host);
        if self.read.is_empty() {
            self.read = now;
            return Vec::new();
        }

        let read = std::mem::take(&mut self.read);
        let more = read.iter().filter(|read| {
            let held = now.iter().find(|notice| notice.id() == read.id());
            held.is_some_and(|held| held.as_read() != read.as_read())
        });
        *self.met.entry("more came after the reading").or_default() += more.count() as u64;
        read
    }

    fn give_up(&mut self) {
        let told = self.reading();
        let Some(notice) = self.draws.pick(&told).cloned() else {
            return;
        };

        for word in Self::words_told(&notice) {
            self.held.remove(&word);
        }
        self.host.request(&StepCall::dismiss_as_read(&[notice.as_read()])).unwrap();
        *self.met.entry("given up").or_default() += 1;
    }

    fn words_told(notice: &Notice) -> Vec<String> {
        let told = notice.undismissed_content().into_iter();
        told.flat_map(|content| words(Canonical::new(&content.to_json()).as_str())).collect()
    }

    // What each entry writes that the server did not answer, and whether a notice tells it already, since what it leans on was refused.
    fn queued(&self) -> Vec<(bool, String)> {
        let device = json(self.host.query(&StepCall::device()).unwrap().as_str());
        let johns = &device.get("replicas").unwrap().as_array().unwrap()[0];
        let entries = johns.get("outbox").and_then(Json::as_array).unwrap_or_default().iter();
        let unsent = entries.filter(|entry| entry.get("state").unwrap().as_str() != Some("acked"));
        let queued = unsent.map(|entry| {
            let written = Canonical::new(entry.get("intent").unwrap().get("d").unwrap());
            (entry.get("orphanOf").is_some(), written.into_string())
        });
        queued.collect()
    }

    // Every word the store tells of as John's own, as often as it does.
    fn standing(&mut self) -> Vec<String> {
        let queued = self.queued();
        let told = shown(self.replica, &self.host);
        let again = told.iter().filter(|notice| {
            let whole = notice.content().unwrap().to_json();
            Self::words_told(notice) != words(Canonical::new(&whole).as_str())
        });
        *self.met.entry("told again after a dismissal").or_default() += again.count() as u64;

        let queued = queued.iter().filter(|(is_told, _)| !is_told);
        let queued = queued.flat_map(|(_, written)| words(written));
        let mut standing: Vec<String> =
            queued.chain(told.iter().flat_map(Self::words_told)).collect();
        standing.sort();
        standing
    }
}

#[test]
fn on_any_walk_of_refusals_each_word_that_was_carried_on_stands_in_one_place() {
    let limits = Limits::new().with_push_max_bytes(ByteCount::new(1500));
    let replica = Replica::new(load_probe_registry().unwrap()).with_limits(limits);
    let walks = std::env::var("FUZZ_N").map_or(8, |walks| walks.parse().unwrap());

    let mut met: BTreeMap<&str, u64> = BTreeMap::new();
    for seed in 1..=walks {
        let mut walk = Walk::new(&replica, seed);
        for step in 0..300 {
            walk.step();
            let held: Vec<String> = walk.held.iter().cloned().collect();
            assert_eq!(walk.standing(), held, "seed {seed}, step {step}");
        }
        for (what, times) in walk.met {
            *met.entry(what).or_default() += times;
        }
    }

    // The walks went where the promise could break.
    let ways = [
        "carried on into a notice",
        "carried on into the queue",
        "given up",
        "told again after a dismissal",
        "more came after the reading",
    ];
    assert!(
        ways.iter().all(|way| met.get(way).is_some_and(|times| *times > 0)),
        "{met:?}"
    );
}
