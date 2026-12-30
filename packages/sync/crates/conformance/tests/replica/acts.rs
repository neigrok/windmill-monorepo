use std::fs;
use std::path::PathBuf;

use sync_conformance::corpus::{Corpus, GOLDEN_CORPUS};
use sync_conformance::errors::HostError;
use sync_conformance::probe::{PROBE_REGISTRY, load_probe_registry};
use sync_conformance::replica::act_readings::ActsRead;
use sync_conformance::replica::client_steps::{StepCall, StepHost, starting_actor};
use sync_conformance::replica::door_host::DoorHost;
use sync_conformance::replica::memory_host::MemoryHost;
use sync_core::id::{GestureId, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_replica::clock::ClockReading;
use sync_replica::door::Door;
use sync_replica::errors::{Malformed, MalformedReason, Refusal};
use sync_replica::replica::Replica;
use sync_replica::views::view::ViewKind;

// John Doe's replica of the probe, which sent a card's new title and then made the board of one tree.
fn device() -> Json {
    let device = br#"{"active":"rp_00000000000000000000000000000001","replicas":[{
        "meta":{"replica":"rp_00000000000000000000000000000001","state":"bound","account":"John Doe","nextN":2,
                "hlc":{"ms":2500,"counter":0},"hlcHigh":"2500:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:",
                "serverOffsetMs":100,"offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false},
        "outbox":[{"localId":"g_sent/0","gestureId":"g_sent","lineage":"John Doe","scope":"self/probe","state":"sent",
                   "commitOrder":3,"releaseAt":0,"stamp":"2000:0:r_aaaaaaaaaaaa","n":1,
                   "digest":"f78f862c5df6ec76e9328e10234217637fb76293a1ad610b85bbbc69e30bdddf",
                   "intent":{"scope":"self/probe","gestureId":"g_sent","n":1,
                             "d":[{"t":"card","id":"card0001","born":"1000:0:r_aaaaaaaaaaaa",
                                   "f":{"title":["Big task","2000:0:r_aaaaaaaaaaaa"]}}]}},
                  {"localId":"g_open/0","gestureId":"g_open","lineage":"John Doe","scope":"self/probe","state":"ready",
                   "commitOrder":4,"releaseAt":0,"stamp":"2400:0:r_aaaaaaaaaaaa",
                   "intent":{"scope":"self/probe","gestureId":"g_open",
                             "d":[{"t":"board","id":"b_00000001","born":"2400:0:r_aaaaaaaaaaaa",
                                   "life":["alive","2400:0:r_aaaaaaaaaaaa"]}]}}]}]}"#;
    Json::parse(device).unwrap()
}

// An act of the corpus's step, asked by the host's first tab at 5000 on the device's clock, with the gesture id minted for it.
fn asked(host: &dyn StepHost, minted: &str, segments: &str, given: &str) -> StepCall {
    let binding = host.query(&StepCall::binding()).unwrap();
    let binding = Json::parse(binding.as_str().as_bytes()).unwrap();
    let step = format!(r#"{{"op":"commitAct","segments":[{segments}],"given":[{given}]}}"#);
    let step = Json::parse(step.as_bytes()).unwrap();

    let moment = ClockReading::new(5000, 1000, "first boot");
    let minted = [GestureId::new(minted)];
    StepCall::commit_act(&step, &binding, starting_actor(), moment, &minted, &[])
}

// The device a host's store holds, in the corpus's form.
fn stored(host: &dyn StepHost) -> String {
    host.query(&StepCall::device()).unwrap().into_string()
}

#[test]
fn what_is_read_through_the_first_gestures_of_an_act_is_what_their_commit_leaves() {
    let corpus = Corpus::new(PathBuf::from(GOLDEN_CORPUS));
    let replica = Replica::new(load_probe_registry().unwrap());

    let read = ActsRead::over(&corpus, "", &replica, replica.registry()).unwrap();

    let expected = ActsRead {
        committed: 552,
        unwritten: 373,
        refused: 11,
        thrown: 77,
        answers: 16557,
    };
    assert_eq!(read, expected);
}

#[test]
fn what_is_read_through_an_act_by_the_door_is_what_its_commit_leaves() {
    let corpus = Corpus::new(PathBuf::from(GOLDEN_CORPUS));
    let registry = load_probe_registry().unwrap();
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();

    let read = ActsRead::over(&corpus, "", &door, &registry).unwrap();

    let expected = ActsRead {
        committed: 552,
        unwritten: 373,
        refused: 11,
        thrown: 77,
        answers: 16557,
    };
    assert_eq!(read, expected);
}

// A board given its id and the gestures in its tree, in either order; one closed again before its tree is written; a tree whose board is already there; and one whose board was closed before the act, which is refused as a commit there is. An id given in a tree awaits its board, and nothing is asked of a tree that no id was given in.
#[test]
fn a_tree_an_id_was_given_in_is_written_only_once_its_board_stands() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();
    let mut by_calls = MemoryHost::new(&replica);
    let mut through_the_door = DoorHost::new(&door);
    let hosts: [&mut dyn StepHost; 2] = [&mut by_calls, &mut through_the_door];

    let open =
        r#"{"scope":"self/probe","changes":[{"op":"create","t":"board","id":"b_00000002"}]}"#;
    let close =
        r#"{"scope":"self/probe","changes":[{"op":"delete","t":"board","id":"b_00000002"}]}"#;
    let tag = |tree: &str| {
        format!(
            r#"{{"scope":"tree/{tree}","changes":[{{"op":"create","t":"tag","id":"oak","f":{{"label":"Oak"}}}}]}}"#
        )
    };
    let given = |tree: &str| format!(r#"{{"scope":"tree/{tree}","t":"tag","id":"oak"}}"#);
    let new_tag = tag("b_00000002");
    let in_new_tree = given("b_00000002");

    let mut refused = Vec::new();
    let mut committed = Vec::new();
    for host in hosts {
        host.request(&StepCall::seed_device(&device())).unwrap();
        let before = stored(host);
        let tag_first = format!("{new_tag},{open}");
        let closed_first = format!("{open},{close},{new_tag}");
        for segments in [&new_tag, &tag_first, &closed_first] {
            let act = asked(host, "g_refused", segments, &in_new_tree);
            refused.push(host.request(&act).unwrap_err());
        }
        assert_eq!(stored(host), before);

        let act = asked(host, "g_first", &tag("b_00000001"), &given("b_00000001"));
        committed.push(host.request(&act).unwrap().into_string());
        let act = asked(host, "g_next", &format!("{open},{new_tag}"), &in_new_tree);
        committed.push(host.request(&act).unwrap().into_string());
        let act = asked(host, "g_last", &tag("b_00000003"), &given("b_00000001"));
        committed.push(host.request(&act).unwrap().into_string());
        let opened_and_closed = format!("{open},{close}").replace("b_00000002", "b_00000004");
        host.request(&asked(host, "g_closed", &opened_and_closed, "")).unwrap();
        let act = asked(host, "g_late", &tag("b_00000004"), &given("b_00000004"));
        committed.push(host.request(&act).unwrap().into_string());
    }

    let segments = [0, 0, 2];
    let by_calls = segments.map(|segment| {
        let unborn = Malformed::new(MalformedReason::Unborn).in_segment(segment);
        HostError::Refused(Refusal::Malformed(unborn))
    });
    let through_the_door = segments.map(|segment| HostError::DoorRefused {
        code: "malformed".into(),
        reason: Some("unborn".into()),
        change: None,
        segment: Some(segment),
    });
    assert_eq!(refused, [by_calls, through_the_door].concat());
    let in_open_tree = concat!(
        r#"{"gestureId":"g_first","releaseAt":null,"retired":[],"segments":["#,
        r#"{"ids":["oak"],"localIds":["g_first/0"],"scope":"tree/b_00000001","stamp":"5100:0:r_aaaaaaaaaaaa"}],"superseded":[]}"#
    );
    let in_new_tree = concat!(
        r#"{"gestureId":"g_next","releaseAt":null,"retired":[],"segments":["#,
        r#"{"ids":["b_00000002"],"localIds":["g_next/0"],"scope":"self/probe","stamp":"5100:1:r_aaaaaaaaaaaa"},"#,
        r#"{"ids":["oak"],"localIds":["g_next/1"],"scope":"tree/b_00000002","stamp":"5100:2:r_aaaaaaaaaaaa"}],"superseded":[]}"#
    );
    let in_unasked_tree = concat!(
        r#"{"gestureId":"g_last","releaseAt":null,"retired":[],"segments":["#,
        r#"{"ids":["oak"],"localIds":["g_last/0"],"scope":"tree/b_00000003","stamp":"5100:3:r_aaaaaaaaaaaa"}],"superseded":[]}"#
    );
    let in_closed_tree = r#"{"refused":"scope-dead","segment":0}"#;
    assert_eq!(
        committed,
        [
            in_open_tree,
            in_new_tree,
            in_unasked_tree,
            in_closed_tree,
            in_open_tree,
            in_new_tree,
            in_unasked_tree,
            in_closed_tree,
        ]
    );
}

// A tree the device follows and one it has unsent work in, of neither of which it knows the board: another person's trees have none here. The device keeps something of each, so neither is yet to be born.
#[test]
fn a_tree_the_device_keeps_anything_of_is_written_though_its_board_is_unknown() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&replica);
    let followed = r#""cursors":{"tree/b_00000005":{"cursor":"eyJlIjoiZXAtMSIsIm0iOiJsaXZlIiwicyI6Mn0","digest":"617418f16c3b7b1c1b9c75a077405160ba5cc6945c7c780cbd6fd81b6bb0f1d8","booted":true}},"outbox":"#;
    let device = Canonical::new(&device()).into_string().replace(r#""outbox":"#, followed);
    let device = Json::parse(device.as_bytes()).unwrap();
    host.request(&StepCall::seed_device(&device)).unwrap();

    let tag = |tree: &str, id: &str| {
        format!(
            r#"{{"scope":"tree/{tree}","changes":[{{"op":"create","t":"tag","id":"{id}","f":{{"label":"Oak"}}}}]}}"#
        )
    };
    let given = |tree: &str| format!(r#"{{"scope":"tree/{tree}","t":"tag","id":"oak"}}"#);
    host.request(&asked(&host, "g_unsent", &tag("b_00000006", "elm"), "")).unwrap();

    let answers = ["b_00000005", "b_00000006"].map(|tree| {
        let act = asked(&host, tree, &tag(tree, "oak"), &given(tree));
        host.request(&act).unwrap().into_string()
    });

    let written = |tree: &str, counter: u8| {
        format!(
            r#"{{"gestureId":"{tree}","releaseAt":null,"retired":[],"segments":[{{"ids":["oak"],"localIds":["{tree}/0"],"scope":"tree/{tree}","stamp":"5100:{counter}:r_aaaaaaaaaaaa"}}],"superseded":[]}}"#
        )
    };
    assert_eq!(
        answers,
        [written("b_00000005", 1), written("b_00000006", 2)]
    );
}

// A commit that is too large leaves a notice. The same gesture in an act leaves none, nor what the gesture before it wrote, and a question asked through the act says which gesture it was.
#[test]
fn an_act_that_a_rule_of_the_device_refuses_writes_nothing_and_no_notice() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();
    let mut by_calls = MemoryHost::new(&replica);
    let mut through_the_door = DoorHost::new(&door);
    let hosts: [&mut dyn StepHost; 2] = [&mut by_calls, &mut through_the_door];
    let own = ScopeRef::new("self/probe").unwrap();

    let small = r#"{"scope":"self/probe","changes":[{"op":"create","t":"run","id":"run00001","f":{"label":"Small task"}}]}"#;
    let large = format!(
        r#"{{"scope":"self/probe","changes":[{{"op":"create","t":"run","id":"run00002","f":{{"label":"{}"}}}}]}}"#,
        "Big task ".repeat(600_000)
    );
    let segments = format!("{small},{large}");
    let too_large = r#"{"refused":"too-large","segment":1}"#;

    for host in hosts {
        host.request(&StepCall::seed_device(&device())).unwrap();
        let before = stored(host);
        let act = asked(host, "g_act", &segments, "");

        let answer = host.request(&act).unwrap().into_string();
        let read = host.query(&StepCall::view(&own, ViewKind::Drawn).through(act));

        assert_eq!(answer, too_large);
        assert!(
            matches!(read, Err(HostError::ActRefused(refused)) if refused.as_str() == too_large)
        );
        assert_eq!(stored(host), before);
    }
}

// The hold is the act's: every entry of it is held to one deadline, by the device's clock, and a gesture that wrote nothing has no stamp. An act that wrote a device row alone holds nothing.
#[test]
fn an_act_that_holds_holds_each_of_its_gestures_to_one_deadline() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device())).unwrap();
    let segments = r#"{"scope":"self/probe","opts":{"hold":true},"changes":[{"op":"create","t":"run","id":"run00001","f":{"label":"Big task"}}]},
        {"scope":"self/probe","changes":[{"op":"update","t":"run","id":"run00001","f":{"label":"Big task"}}]},
        {"scope":"tree/b_00000001","changes":[{"op":"write","t":"meta","id":"meta","f":{"title":"Small task"}}]}"#;

    let act = asked(&host, "g_act", segments, "");
    let answer = host.request(&act).unwrap();
    let device = Json::parse(stored(&host).as_bytes()).unwrap();
    let replicas = device.get("replicas").and_then(Json::as_array).unwrap();
    let outbox = replicas[0].get("outbox").and_then(Json::as_array).unwrap();
    let said = ["localId", "commitOrder", "state", "releaseAt", "stamp"];
    let entries: Vec<String> = outbox
        .iter()
        .map(|entry| {
            said.map(|part| Canonical::new(entry.get(part).unwrap()).into_string()).join(" ")
        })
        .collect();

    let racked = r#"{"scope":"self/probe","opts":{"hold":true,"local":{"rack":{"plates":[20]}}},"changes":[]}"#;
    let racked = host.request(&asked(&host, "g_rack", racked, "")).unwrap();

    assert_eq!(
        answer.as_str(),
        concat!(
            r#"{"gestureId":"g_act","releaseAt":14000,"retired":[],"segments":["#,
            r#"{"ids":["run00001"],"localIds":["g_act/0"],"scope":"self/probe","stamp":"5100:0:r_aaaaaaaaaaaa"},"#,
            r#"{"ids":["run00001"],"localIds":[],"scope":"self/probe","stamp":null},"#,
            r#"{"ids":["meta"],"localIds":["g_act/1"],"scope":"tree/b_00000001","stamp":"5100:1:r_aaaaaaaaaaaa"}],"superseded":[]}"#
        )
    );
    assert_eq!(
        entries,
        [
            r#""g_sent/0" 3 "sent" 0 "2000:0:r_aaaaaaaaaaaa""#,
            r#""g_open/0" 4 "ready" 0 "2400:0:r_aaaaaaaaaaaa""#,
            r#""g_act/0" 5 "held" 14000 "5100:0:r_aaaaaaaaaaaa""#,
            r#""g_act/1" 6 "held" 14000 "5100:1:r_aaaaaaaaaaaa""#,
        ]
    );
    assert_eq!(
        racked.as_str(),
        concat!(
            r#"{"gestureId":"g_rack","releaseAt":null,"retired":[],"segments":["#,
            r#"{"ids":[],"localIds":[],"scope":"self/probe","stamp":"5100:2:r_aaaaaaaaaaaa"}],"superseded":[]}"#
        )
    );
}

// An id its product gave is held against every gesture of the device, once: the act's own second gesture finds it in the entries of the first.
#[test]
fn an_act_under_an_id_the_device_carries_is_refused_and_under_a_free_one_names_each_entry_by_it() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device())).unwrap();
    let binding = host.query(&StepCall::binding()).unwrap();
    let binding = Json::parse(binding.as_str().as_bytes()).unwrap();
    let under = |id: &str| {
        let step = format!(
            r#"{{"op":"commitAct","opts":{{"gestureId":"{id}"}},"segments":[
                {{"scope":"self/probe","changes":[{{"op":"create","t":"run","id":"run00001"}}]}},
                {{"scope":"tree/b_00000001","changes":[{{"op":"write","t":"meta","id":"meta","f":{{"title":"Big task"}}}}]}}]}}"#
        );
        let step = Json::parse(step.as_bytes()).unwrap();
        let moment = ClockReading::new(5000, 1000, "first boot");
        StepCall::commit_act(&step, &binding, starting_actor(), moment, &[], &[])
    };

    let taken = host.request(&under("g_sent"));
    let free = host.request(&under("g_given")).unwrap();

    let gesture_taken = Malformed::new(MalformedReason::GestureTaken).in_segment(0);
    assert_eq!(
        taken,
        Err(HostError::Refused(Refusal::Malformed(gesture_taken)))
    );
    assert_eq!(
        free.as_str(),
        concat!(
            r#"{"gestureId":"g_given","releaseAt":null,"retired":[],"segments":["#,
            r#"{"ids":["run00001"],"localIds":["g_given/0"],"scope":"self/probe","stamp":"5100:0:r_aaaaaaaaaaaa"},"#,
            r#"{"ids":["meta"],"localIds":["g_given/1"],"scope":"tree/b_00000001","stamp":"5100:1:r_aaaaaaaaaaaa"}],"superseded":[]}"#
        )
    );
}

// Two records that leave their ids to their types, in two gestures: the second's id is made of the bytes that follow the first's, as in one gesture of both, and the act asks for what its gestures take together. A run asks for bytes to spare, since it reads past those its alphabet does not hold.
#[test]
fn the_gestures_of_an_act_read_their_hosts_random_bytes_one_after_another() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device())).unwrap();
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();
    let mut through_the_door = DoorHost::new(&door);
    through_the_door.request(&StepCall::seed_device(&device())).unwrap();
    let binding = host.query(&StepCall::binding()).unwrap();
    let binding = Json::parse(binding.as_str().as_bytes()).unwrap();
    let commit = |segments: &str, minted: &str, draws: u8| {
        let step = format!(r#"{{"op":"commitAct","segments":[{segments}]}}"#);
        let step = Json::parse(step.as_bytes()).unwrap();
        let moment = ClockReading::new(5000, 1000, "first boot");
        let minted = [GestureId::new(minted)];
        // The board's bytes begin at another letter than the run's.
        let drawn: Vec<u8> = (0..draws).map(|draw| draw + draw / 16).collect();
        StepCall::commit_act(&step, &binding, starting_actor(), moment, &minted, &drawn)
    };
    let segments = r#"{"scope":"self/probe","changes":[{"op":"create","t":"run"}]},
        {"scope":"self/probe","changes":[{"op":"create","t":"board"}]}"#;

    let asked = [0, 16].map(|draws| host.request(&commit(segments, "g_act", draws)).unwrap_err());
    let own = ScopeRef::new("self/probe").unwrap();
    let through = StepCall::view(&own, ViewKind::Drawn).through(commit(segments, "g_act", 16));
    let read = [host.query(&through), through_the_door.query(&through)];
    let committed = host.request(&commit(segments, "g_act", 24)).unwrap();

    assert_eq!(
        asked,
        [66, 24].map(|draws| HostError::LacksDraws {
            call: "commitAct",
            draws,
        })
    );
    // A question read through the act lacks them for the act, and says so.
    let for_the_act = Err(HostError::LacksDraws {
        call: "commitAct",
        draws: 24,
    });
    assert_eq!(read, [for_the_act.clone(), for_the_act]);
    assert_eq!(
        committed.as_str(),
        concat!(
            r#"{"gestureId":"g_act","releaseAt":null,"retired":[],"segments":["#,
            r#"{"ids":["0123456789ABCDEF"],"localIds":["g_act/0"],"scope":"self/probe","stamp":"5100:0:r_aaaaaaaaaaaa"},"#,
            r#"{"ids":["b_12345678"],"localIds":["g_act/1"],"scope":"self/probe","stamp":"5100:1:r_aaaaaaaaaaaa"}],"superseded":[]}"#
        )
    );
}

// A day scored, then deleted or scored anew, and put back as it was before either was sent: what stood between ends and nothing takes its place. A gesture that only ends others has written, so it has a stamp and what it ended is gone.
#[test]
fn a_gesture_of_an_act_that_only_ends_what_waits_is_written() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let signed_out = br#"{"active":"rp_00000000000000000000000000000001","replicas":[{
        "meta":{"replica":"rp_00000000000000000000000000000001","state":"anon","nextN":1,
                "hlc":{"ms":0,"counter":0},"hlcHigh":"0:0:","admittedHigh":"0:0:","serverOffsetMs":0,
                "offsetSamples":[],"serverEpoch":null,"ackThrough":0,"authPaused":false}}]}"#;
    let signed_out = Json::parse(signed_out).unwrap();
    let gesture = |change: &str, opts: &str| {
        format!(
            r#"{{"scope":"self/probe","opts":{opts},"changes":[{{{change},"t":"day","id":"2025-01-31"}}]}}"#
        )
    };
    let scored = r#""op":"put","f":{"score":7}"#;
    let deleted = gesture(r#""op":"delete""#, r#"{"hold":true}"#);
    let scored_anew = gesture(r#""op":"put","f":{"score":9}"#, "{}");
    let retiring = gesture(scored, r#"{"retire":[{"t":"day","id":"2025-01-31"}]}"#);
    let superseding = gesture(scored, r#"{"supersede":["g_between"]}"#);

    let answers = [(deleted, retiring), (scored_anew, superseding)].map(|(between, put_back)| {
        let mut host = MemoryHost::new(&replica);
        host.request(&StepCall::seed_device(&signed_out)).unwrap();
        host.request(&asked(&host, "g_scored", &gesture(scored, "{}"), "")).unwrap();
        host.request(&asked(&host, "g_between", &between, "")).unwrap();

        let answer = host.request(&asked(&host, "g_back", &put_back, "")).unwrap();
        assert!(!stored(&host).contains("g_between"));
        answer.into_string()
    });

    let ended = |retired: &str, superseded: &str| {
        format!(
            r#"{{"gestureId":"g_back","releaseAt":null,"retired":[{retired}],"segments":[{{"ids":["2025-01-31"],"localIds":[],"scope":"self/probe","stamp":"5000:2:r_aaaaaaaaaaaa"}}],"superseded":[{superseded}]}}"#
        )
    };
    let between = r#""g_between""#;
    assert_eq!(answers, [ended(between, ""), ended("", between)]);
}
