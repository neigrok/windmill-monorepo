use std::collections::BTreeSet;
use std::fs;

use sync_conformance::errors::HostError;
use sync_conformance::probe::{PROBE_REGISTRY, load_probe_registry};
use sync_conformance::replica::client_steps::{StepCall, StepHost, starting_actor};
use sync_conformance::replica::door_host::{DoorCall, DoorHost};
use sync_conformance::replica::memory_host::MemoryHost;
use sync_core::id::{GestureId, ReplicaId};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::limits::STORED_MAX_DEPTH;
use sync_replica::call::{Call, Request};
use sync_replica::clock::ClockReading;
use sync_replica::door::Door;
use sync_replica::errors::{FrameFault, Malformed, MalformedReason, Refusal};
use sync_replica::given::Given;
use sync_replica::model::notice::{Notice, NoticeContent};
use sync_replica::outcome::Decision;
use sync_replica::replica::Replica;
use sync_replica::store::key::{Handle, Table};
use sync_replica::store::selection::{Direction, KeySet, Selection};
use sync_replica::store::slice::Slice;

use crate::corpus_devices::CorpusDevices;

// What the corpus pins of a commit no test here repeats. These hold what no claimed vector reaches: the id a host mints, a hold under a clock the server corrected, a record put again, the bound of what a store holds and where it meets the door's own, a tree whose board is deleted, the five holders of a gesture id and how little is asked of each, and the gate.

// John Doe's replica of the probe, whose clock knows the server's 100 ahead. One card is confirmed, the corpus's own row with the digest that sums it. The entry that renamed it is sent, third in the replica's order, and behind it a board is made and deleted again, both ready. It holds its product's own scope as known gone, which only a tree or an overlay is refused by.
fn device() -> Json {
    let device = br#"{"active":"rp_00000000000000000000000000000001","replicas":[{
        "meta":{"replica":"rp_00000000000000000000000000000001","state":"bound","account":"John Doe","nextN":2,
                "hlc":{"ms":2500,"counter":0},"hlcHigh":"2500:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:",
                "serverOffsetMs":100,"offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false},
        "confirmed":{"self/probe":[{"t":"card","id":"card0001","life":["alive","1000:0:r_aaaaaaaaaaaa"],
                                    "born":"1000:0:r_aaaaaaaaaaaa","f":{"title":["Plan","1000:0:r_aaaaaaaaaaaa"]},
                                    "seq":1,"rc":1000,"ru":1000}]},
        "cursors":{"self/probe":{"cursor":"eyJlIjoiZXAtMSIsIm0iOiJsaXZlIiwicyI6MX0","booted":true,
                                 "digest":"2dfcefc26756aea94dccb354cbe7b83167fa945cd2b4e73fe94d053dfb8db4b2"}},
        "known":{"self/probe":"gone"},
        "outbox":[{"localId":"g_sent/0","gestureId":"g_sent","lineage":"John Doe","scope":"self/probe","state":"sent",
                   "commitOrder":3,"releaseAt":0,"stamp":"2000:0:r_aaaaaaaaaaaa","n":1,
                   "digest":"f78f862c5df6ec76e9328e10234217637fb76293a1ad610b85bbbc69e30bdddf",
                   "intent":{"scope":"self/probe","gestureId":"g_sent","n":1,
                             "d":[{"t":"card","id":"card0001","born":"1000:0:r_aaaaaaaaaaaa",
                                   "f":{"title":["Big task","2000:0:r_aaaaaaaaaaaa"]}}]}},
                  {"localId":"g_board/0","gestureId":"g_board","lineage":"John Doe","scope":"self/probe","state":"ready",
                   "commitOrder":4,"releaseAt":0,"stamp":"2400:0:r_aaaaaaaaaaaa",
                   "intent":{"scope":"self/probe","gestureId":"g_board",
                             "d":[{"t":"board","id":"b_00000001","born":"2400:0:r_aaaaaaaaaaaa",
                                   "life":["alive","2400:0:r_aaaaaaaaaaaa"]}]}},
                  {"localId":"g_closed/0","gestureId":"g_closed","lineage":"John Doe","scope":"self/probe","state":"ready",
                   "commitOrder":5,"releaseAt":0,"stamp":"2500:0:r_aaaaaaaaaaaa",
                   "intent":{"scope":"self/probe","gestureId":"g_closed",
                             "d":[{"t":"board","id":"b_00000001","born":"2400:0:r_aaaaaaaaaaaa",
                                   "life":["dead","2500:0:r_aaaaaaaaaaaa"]}]}}]}]}"#;
    Json::parse(device).unwrap()
}

// A commit of the corpus's step, asked by the host's first tab at 5000 on the device's clock, with the gesture ids minted for it.
fn asked(host: &dyn StepHost, step: &str, minted: &[&str]) -> StepCall {
    let binding = host.query(&StepCall::binding()).unwrap();
    let binding = Json::parse(binding.as_str().as_bytes()).unwrap();
    let step = Json::parse(step.as_bytes()).unwrap();
    let minted: Vec<GestureId> = minted.iter().map(|id| GestureId::new(id)).collect();

    let moment = ClockReading::new(5000, 1000, "first boot");
    StepCall::commit(&step, &binding, starting_actor(), moment, &minted, &[])
}

// A commit that gives the card a title, under its opts.
fn retitled(host: &dyn StepHost, title: &Json, opts: &str, minted: &[&str]) -> StepCall {
    let step = format!(
        r#"{{"op":"commit","scope":"self/probe","opts":{opts},
            "changes":[{{"op":"update","t":"card","id":"card0001","f":{{"title":{}}}}}]}}"#,
        Canonical::new(title).as_str()
    );
    asked(host, &step, minted)
}

// A title nested in so many lists, one inside the other.
fn nested(levels: usize) -> Json {
    let innermost = Json::String("Deep task".into());
    (0..levels).fold(innermost, |inner, _| Json::Array(Box::new([inner])))
}

// The newest entry of the queue a host's store holds, in the corpus's form.
fn last_entry(host: &dyn StepHost) -> String {
    let device = host.query(&StepCall::device()).unwrap();
    let device = Json::parse(device.as_str().as_bytes()).unwrap();
    let replicas = device.get("replicas").and_then(Json::as_array).unwrap();

    let outbox = replicas[0].get("outbox").and_then(Json::as_array).unwrap();
    Canonical::new(outbox.last().unwrap()).into_string()
}

#[test]
fn a_commit_asks_for_its_gesture_id_once_every_row_is_in_and_takes_the_one_its_host_mints() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();
    let mut by_calls = MemoryHost::new(&replica);
    let mut through_the_door = DoorHost::new(&door);
    let hosts: [&mut dyn StepHost; 2] = [&mut by_calls, &mut through_the_door];
    let small = Json::String("Small task".into());
    let late = Json::String("Late task".into());

    let mut handed_two = Vec::new();
    for host in hosts {
        host.request(&StepCall::seed_device(&device())).unwrap();

        // A host that minted none is asked for one, and for nothing else: the rows are in by then.
        let lacked = host.request(&retitled(host, &small, "{}", &[])).unwrap_err();
        assert_eq!(
            lacked,
            HostError::LacksIds {
                call: "commit",
                kinds: vec!["gesture".into()],
            }
        );
        let two = retitled(host, &small, "{}", &["g_first", "g_second"]);
        handed_two.push(host.request(&two).unwrap_err());

        // The entry follows the last the replica committed, in whatever state that one is, and is stamped at the server's present as the replica knows it.
        let committed = host.request(&retitled(host, &small, "{}", &["g_first"])).unwrap();
        assert_eq!(
            committed.as_str(),
            r#"{"localIds":["g_first/0"],"retired":[],"stamp":"5100:0:r_aaaaaaaaaaaa"}"#
        );
        assert_eq!(
            last_entry(host),
            concat!(
                r#"{"commitOrder":6,"gestureId":"g_first","intent":{"d":[{"born":"1000:0:r_aaaaaaaaaaaa","#,
                r#""f":{"title":["Small task","5100:0:r_aaaaaaaaaaaa"]},"id":"card0001","t":"card"}],"gestureId":"g_first","#,
                r#""scope":"self/probe"},"lineage":"John Doe","localId":"g_first/0","releaseAt":0,"scope":"self/probe","#,
                r#""stamp":"5100:0:r_aaaaaaaaaaaa","state":"ready"}"#
            )
        );

        // The id its product gave names the gesture, and the one its host minted beside it is spent. A register it lists twice is guarded once, at the stamp the entry before it left in what is stored. A register the server writes is guarded like any other: a run's that no store holds bears no stamp, and goes with the gesture's first intent, since no delta writes its record.
        let title = r#"{"t":"card","id":"card0001","field":"title"}"#;
        let ended = r#"{"t":"run","id":"run00001","field":"endedAt"}"#;
        let opts = format!(r#"{{"gestureId":"g_given","guard":[{title},{ended},{title}]}}"#);
        let given = retitled(host, &late, &opts, &["g_second"]);
        assert_eq!(
            host.request(&given).unwrap().as_str(),
            r#"{"localIds":["g_given/0"],"retired":[],"stamp":"5100:1:r_aaaaaaaaaaaa"}"#
        );
        assert_eq!(
            last_entry(host),
            concat!(
                r#"{"commitOrder":7,"gestureId":"g_given","intent":{"d":[{"born":"1000:0:r_aaaaaaaaaaaa","#,
                r#""f":{"title":["Late task","5100:1:r_aaaaaaaaaaaa"]},"id":"card0001","t":"card"}],"gestureId":"g_given","#,
                r#""guard":[{"field":"title","id":"card0001","stamp":"5100:0:r_aaaaaaaaaaaa","t":"card"},"#,
                r#"{"field":"endedAt","id":"run00001","stamp":null,"t":"run"}],"#,
                r#""scope":"self/probe"},"lineage":"John Doe","localId":"g_given/0","releaseAt":0,"scope":"self/probe","#,
                r#""stamp":"5100:1:r_aaaaaaaaaaaa","state":"ready"}"#
            )
        );

        // Two registers of one record, the first listed again after the second: the repeat stands where it was first listed.
        let body = r#"{"t":"card","id":"card0001","field":"body"}"#;
        let opts = format!(r#"{{"guard":[{title},{body},{title}]}}"#);
        host.request(&retitled(host, &small, &opts, &["g_third"])).unwrap();

        let entry = Json::parse(last_entry(host).as_bytes()).unwrap();
        let guards = entry.get("intent").and_then(|intent| intent.get("guard"));
        let guards = guards.and_then(Json::as_array).unwrap();
        let fields = guards.iter().map(|guard| guard.get("field").and_then(Json::as_str));
        assert_eq!(fields.collect::<Vec<_>>(), [Some("title"), Some("body")]);
    }

    // A commit names one gesture, so two ids are one too many, at their own place.
    let one_at_most = "one gesture id at most: a commit names one gesture";
    assert_eq!(
        handed_two,
        [
            HostError::Arguments(FrameFault::shape("args.gestureIds", one_at_most)),
            HostError::DoorUnreadable {
                frame: 0,
                fault: "shape".into(),
                place: Some("args.gestureIds".into()),
            },
        ]
    );
    // Two loads: what the gesture names, then the rows and the other halves those named. The decision is the third evaluation.
    assert_eq!(by_calls.most_rounds().get("commit"), Some(&2));
    assert_eq!(through_the_door.most_rounds().get("commit"), Some(&2));
}

#[test]
fn a_held_gesture_is_stamped_at_the_servers_present_and_released_by_the_devices_clock() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device())).unwrap();
    let late = Json::String("Late task".into());

    let held = host.request(&retitled(&host, &late, r#"{"hold":true}"#, &["g_first"])).unwrap();

    // The replica knows the server's clock 100 ahead of the device's 5000. The stamp bears it. The deadline does not: it is nine seconds on by the clock the device's timer reads.
    assert_eq!(
        held.as_str(),
        r#"{"localIds":["g_first/0"],"retired":[],"stamp":"5100:0:r_aaaaaaaaaaaa"}"#
    );
    assert_eq!(
        last_entry(&host),
        concat!(
            r#"{"commitOrder":6,"gestureId":"g_first","intent":{"d":[{"born":"1000:0:r_aaaaaaaaaaaa","#,
            r#""f":{"title":["Late task","5100:0:r_aaaaaaaaaaaa"]},"id":"card0001","t":"card"}],"gestureId":"g_first","#,
            r#""scope":"self/probe"},"lineage":"John Doe","localId":"g_first/0","releaseAt":14000,"scope":"self/probe","#,
            r#""stamp":"5100:0:r_aaaaaaaaaaaa","state":"held"}"#
        )
    );
}

// The corpus's vector of a record put again waits for the steps that confirm its death first. What it holds is here over the queue alone: a put that makes a record present again reads no value of the dead one, and a change that says what a record holds writes nothing, alone or as the second change of its record.
#[test]
fn a_record_put_again_is_written_whole_and_what_a_record_holds_is_not_written_again() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device())).unwrap();
    let day = |change: &str| {
        format!(
            r#"{{"op":"commit","scope":"self/probe","changes":[{{"op":"put","t":"day","id":"2025-01-31",{change}}}]}}"#
        )
    };
    let scored = day(r#""f":{"score":7}"#);
    let removed = day(r#""present":false"#);
    let titled = r#"{"op":"commit","scope":"tree/b_00000002",
                     "changes":[{"op":"write","t":"meta","id":"meta","f":{"title":"Plan B"}}]}"#;

    // The day is scored and removed: it is dead in what is drawn, and still shows its score there.
    host.request(&asked(&host, &scored, &["g_first"])).unwrap();
    host.request(&asked(&host, &removed, &["g_second"])).unwrap();
    host.request(&asked(&host, &scored, &["g_third"])).unwrap();
    let put_again = last_entry(&host);

    let same_put = host.request(&asked(&host, &scored, &["g_fourth"])).unwrap();
    let written = host.request(&asked(&host, titled, &["g_fifth"])).unwrap();
    let same_write = host.request(&asked(&host, titled, &["g_sixth"])).unwrap();

    // Two changes of one card, of which the second says the title the card shows: that one is no change, so the card is written once and not twice.
    let retitled_once = r#"{"op":"commit","scope":"self/probe","changes":[
                             {"op":"update","t":"card","id":"card0001","f":{"title":"Small task"}},
                             {"op":"update","t":"card","id":"card0001","f":{"title":"Big task"}}]}"#;
    let written_once = host.request(&asked(&host, retitled_once, &["g_seventh"])).unwrap();
    let retitled_entry = last_entry(&host);

    assert_eq!(
        put_again,
        concat!(
            r#"{"commitOrder":8,"gestureId":"g_third","intent":{"d":[{"f":{"score":[7,"5100:2:r_aaaaaaaaaaaa"]},"#,
            r#""id":"2025-01-31","life":["alive","5100:2:r_aaaaaaaaaaaa"],"t":"day"}],"gestureId":"g_third","#,
            r#""scope":"self/probe"},"lineage":"John Doe","localId":"g_third/0","releaseAt":0,"scope":"self/probe","#,
            r#""stamp":"5100:2:r_aaaaaaaaaaaa","state":"ready"}"#
        )
    );
    // A tree's commit reads its board's scope beside its own, in the same two loads.
    assert_eq!(host.most_rounds().get("commit"), Some(&2));
    // A gesture that writes nothing still took its id and its stamp.
    assert_eq!(
        [same_put.as_str(), written.as_str(), same_write.as_str()],
        [
            r#"{"localIds":[],"retired":[],"stamp":"5100:3:r_aaaaaaaaaaaa"}"#,
            r#"{"localIds":["g_fifth/0"],"retired":[],"stamp":"5100:4:r_aaaaaaaaaaaa"}"#,
            r#"{"localIds":[],"retired":[],"stamp":"5100:5:r_aaaaaaaaaaaa"}"#,
        ]
    );

    assert_eq!(
        written_once.as_str(),
        r#"{"localIds":["g_seventh/0"],"retired":[],"stamp":"5100:6:r_aaaaaaaaaaaa"}"#
    );
    assert_eq!(
        retitled_entry,
        concat!(
            r#"{"commitOrder":10,"gestureId":"g_seventh","intent":{"d":[{"born":"1000:0:r_aaaaaaaaaaaa","#,
            r#""f":{"title":["Small task","5100:6:r_aaaaaaaaaaaa"]},"id":"card0001","t":"card"}],"gestureId":"g_seventh","#,
            r#""scope":"self/probe"},"lineage":"John Doe","localId":"g_seventh/0","releaseAt":0,"scope":"self/probe","#,
            r#""stamp":"5100:6:r_aaaaaaaaaaaa","state":"ready"}"#
        )
    );
}

// The corpus revives one spent id alone. Where a gesture revives several, each is born as the spent id of its own name.
#[test]
fn each_revive_of_a_gesture_is_born_as_the_spent_id_of_its_own_name() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&replica);
    let device = br#"{"active":"rp_00000000000000000000000000000001","replicas":[{
        "meta":{"replica":"rp_00000000000000000000000000000001","state":"bound","account":"John Doe","nextN":1,
                "hlc":{"ms":0,"counter":0},"hlcHigh":"0:0:","admittedHigh":"0:0:",
                "serverOffsetMs":0,"offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false},
        "spentIds":{"tree/b_00000001":[{"t":"tag","id":"ash","born":"800:0:r_aaaaaaaaaaaa"},
                                       {"t":"tag","id":"oak","born":"900:0:r_aaaaaaaaaaaa"}]}}]}"#;
    host.request(&StepCall::seed_device(&Json::parse(device).unwrap())).unwrap();

    let step = r#"{"op":"commit","scope":"tree/b_00000001","opts":{"atomic":true},
                   "changes":[{"op":"revive","t":"tag","id":"oak"},{"op":"revive","t":"tag","id":"ash"}]}"#;
    host.request(&asked(&host, step, &["g_first"])).unwrap();

    let entry = Json::parse(last_entry(&host).as_bytes()).unwrap();
    let deltas = entry.get("intent").and_then(|intent| intent.get("d")).and_then(Json::as_array);
    let born = deltas.unwrap().iter().map(|delta| {
        let id = delta.get("id").and_then(Json::as_str);
        let born = delta.get("born").and_then(Json::as_str);
        (id, born)
    });
    assert_eq!(
        born.collect::<Vec<_>>(),
        [
            (Some("oak"), Some("900:0:r_aaaaaaaaaaaa")),
            (Some("ash"), Some("800:0:r_aaaaaaaaaaaa")),
        ]
    );
}

#[test]
fn a_gesture_no_store_takes_is_malformed_and_one_at_the_bound_of_depth_is_written() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device())).unwrap();
    let small = Json::String("Small task".into());

    // The bound is the delta's: what a store holds, less the containers the deepest form lays over a written delta. A title lies three containers down in its delta: the delta, its registers and the register.
    let deepest = STORED_MAX_DEPTH - NoticeContent::CONTAINERS_OVER_A_DELTA - 3;
    // Neither gesture is handed an id, and neither is asked for one: a gesture that is refused takes none.
    let too_deep = host.request(&retitled(&host, &nested(deepest + 1), "{}", &[])).unwrap_err();
    // U+0000 in the id of a record the gesture only guards is in the entry all the same.
    let guard = r#"{"guard":[{"t":"card","id":"card\u0000001","field":"title"}]}"#;
    let nul = host.request(&retitled(&host, &small, guard, &[])).unwrap_err();
    // Every string is judged before any depth, the id its product gave among them.
    let nul_id = r#"{"gestureId":"a\u0000"}"#;
    let nul_in_its_id =
        host.request(&retitled(&host, &nested(deepest + 1), nul_id, &[])).unwrap_err();

    // A change that writes nothing leaves no delta, and a fault stands at the place of its change among the changes: every delta is measured, and the third change is the one too deep. With U+0000 in a change after it the gesture is `nul`, there.
    let unchanged = r#"{"op":"update","t":"card","id":"card0001","f":{"title":"Big task"}}"#;
    let fine = r#"{"op":"create","t":"card","id":"card0002","f":{"title":"Small task"}}"#;
    let deep = format!(
        r#"{{"op":"create","t":"card","id":"card0003","f":{{"title":{}}}}}"#,
        Canonical::new(&nested(deepest + 1)).as_str()
    );
    let with_nul = r#"{"op":"create","t":"card","id":"card0004","f":{"title":"Nul\u0000task"}}"#;
    let three =
        format!(r#"{{"op":"commit","scope":"self/probe","changes":[{unchanged},{fine},{deep}]}}"#);
    let deep_at_its_change = host.request(&asked(&host, &three, &[])).unwrap_err();
    let four = format!(
        r#"{{"op":"commit","scope":"self/probe","changes":[{unchanged},{fine},{deep},{with_nul}]}}"#
    );
    let nul_before_depth = host.request(&asked(&host, &four, &[])).unwrap_err();

    let at_the_bound =
        host.request(&retitled(&host, &nested(deepest), "{}", &["g_first"])).unwrap();

    assert_eq!(
        [
            too_deep,
            nul,
            nul_in_its_id,
            deep_at_its_change,
            nul_before_depth
        ],
        [
            HostError::Refused(Refusal::Malformed(Malformed::at(
                MalformedReason::TooDeep,
                0
            ))),
            HostError::Refused(Refusal::Malformed(Malformed::new(MalformedReason::Nul))),
            HostError::Refused(Refusal::Malformed(Malformed::new(MalformedReason::Nul))),
            HostError::Refused(Refusal::Malformed(Malformed::at(
                MalformedReason::TooDeep,
                2
            ))),
            HostError::Refused(Refusal::Malformed(Malformed::at(MalformedReason::Nul, 3))),
        ]
    );
    assert_eq!(
        at_the_bound.as_str(),
        r#"{"localIds":["g_first/0"],"retired":[],"stamp":"5100:0:r_aaaaaaaaaaaa"}"#
    );

    // The deepest form that delta can come to lie in is a notice's, where a refusal folds it in as a dependent's. Built of the delta the commit wrote, the law's form of it nests what a store holds and no more.
    let entry = Json::parse(last_entry(&host).as_bytes()).unwrap();
    let deltas = entry.get("intent").and_then(|intent| intent.get("d")).and_then(Json::as_array);
    let law = format!(
        r#"{{"id":"notice:g_other/0","scope":"self/probe","code":"invalid","at":1000,
             "content":{{"dependents":[{{"d":[{}]}}]}}}}"#,
        Canonical::new(&deltas.unwrap()[0]).as_str()
    );
    let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
    let registry = load_probe_registry().unwrap();
    let notice = Notice::new(handle, 0, &registry, &Json::parse(law.as_bytes()).unwrap()).unwrap();

    let form = Json::parse(notice.canonical().as_str().as_bytes()).unwrap();

    assert!(!notice.is_hidden());
    assert_eq!(form.depth(), STORED_MAX_DEPTH);
}

// What a command predicts in a scope of its own is stored whole beside its entry. A value there that nests too deep is refused as a change's is, before a store holds what it could never read again.
#[test]
fn a_command_whose_own_scopes_prediction_nests_too_deep_is_malformed_and_writes_nothing() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device())).unwrap();
    let before = last_entry(&host);

    let deep = format!(
        r#"{{"op":"commit","scope":"self/probe","changes":[],"opts":{{
            "cmd":{{"name":"probe.branch","args":{{"parent":"b_00000001","child":"b_00000002","title":"Branch"}}}},
            "scopedPredict":[{{"scope":"self/probe","changes":[{{"op":"create","t":"board","id":"b_00000002"}}]}},
                             {{"scope":"tree/b_00000002","changes":[{{"op":"write","t":"meta","id":"meta","f":{{"title":{}}}}}]}}]}}}}"#,
        Canonical::new(&nested(STORED_MAX_DEPTH)).as_str()
    );
    let refused = host.request(&asked(&host, &deep, &["g_first"])).unwrap_err();

    assert_eq!(
        refused,
        HostError::Refused(Refusal::Malformed(Malformed::new(MalformedReason::TooDeep)))
    );
    assert_eq!(last_entry(&host), before);
}

// Where the two bounds of depth meet. The commit's is the delta's, which a title passes from 121 lists on: the 128 containers a store holds, less the 5 a notice lays over a dependent's delta and the 3 of the delta over its value. The door's is its parser's: 1,000 containers of a frame. A host of the calls hands over no frame, so it hears the commit's fault however deep the value.
#[test]
fn by_the_calls_a_value_past_the_stored_bound_is_too_deep_however_deep_it_is() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device())).unwrap();

    let mut heard = Vec::new();
    for levels in [121, 128, 995, 996] {
        let deep = retitled(&host, &nested(levels), "{}", &["g_first"]);
        heard.push(host.request(&deep).unwrap_err());
    }

    let too_deep = Malformed::at(MalformedReason::TooDeep, 0);
    assert_eq!(
        heard,
        vec![HostError::Refused(Refusal::Malformed(too_deep)); 4]
    );
}

// Through the door the same value is in a frame its parser reads first, five containers down: the frame, its arguments, the changes, the change and its values. Up to the parser's bound the door reads the call and the commit refuses the gesture as before. One list more and the door cannot read its call, which is its host's fault to hear and no word about the gesture.
#[test]
fn through_the_door_a_value_is_too_deep_until_the_doors_parser_reads_no_deeper() {
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();
    let mut host = DoorHost::new(&door);
    host.request(&StepCall::seed_device(&device())).unwrap();

    let mut heard = Vec::new();
    for levels in [121, 128, 995, 996] {
        let deep = retitled(&host, &nested(levels), "{}", &["g_first"]);
        heard.push(host.request(&deep).unwrap_err());
    }

    let too_deep = HostError::DoorRefused {
        code: "malformed".into(),
        reason: Some("too-deep".into()),
        change: Some(0),
        segment: None,
    };
    let unreadable = HostError::DoorUnreadable {
        frame: 0,
        fault: "json".into(),
        place: None,
    };
    assert_eq!(
        heard,
        [too_deep.clone(), too_deep.clone(), too_deep, unreadable]
    );
}

#[test]
fn a_tree_whose_board_is_deleted_in_what_is_stored_refuses_a_commit_and_nothing_is_written() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device())).unwrap();
    let before = host.query(&StepCall::device()).unwrap();

    // The board's delete is ready, so what is stored holds the board dead, and its tree with it. The refusal is the commit's answer, and takes no gesture id.
    let tagged = r#"{"op":"commit","scope":"tree/b_00000001",
                     "changes":[{"op":"create","t":"tag","id":"urgent","f":{"label":"Urgent"}}]}"#;
    let refused = host.request(&asked(&host, tagged, &[])).unwrap();

    assert_eq!(refused.as_str(), r#"{"refused":"scope-dead"}"#);
    assert_eq!(host.query(&StepCall::device()).unwrap(), before);
}

// The order of a commit's answers around that refusal, which no vector holds. An id that is taken is the gesture's own fault, said whatever its scope has come to. A stamp is taken only by a gesture its scope does not refuse, so a clock with no stamp left is no fault of a commit into a dead tree.
#[test]
fn a_taken_id_is_said_before_a_dead_scope_and_a_dead_scope_before_a_clock_with_no_stamp_left() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&replica);
    // The replica has seen the last stamp there is: the last safe count and the last counter. Its clock has none after it.
    let seen_the_last = Canonical::new(&device()).into_string().replace(
        r#""hlcHigh":"2500:0:r_aaaaaaaaaaaa""#,
        r#""hlcHigh":"9007199254740991:4294967295:r_aaaaaaaaaaaa""#,
    );
    let seen_the_last = Json::parse(seen_the_last.as_bytes()).unwrap();
    host.request(&StepCall::seed_device(&seen_the_last)).unwrap();
    let tagged = |opts: &str| {
        format!(
            r#"{{"op":"commit","scope":"tree/b_00000001","opts":{opts},
                 "changes":[{{"op":"create","t":"tag","id":"urgent","f":{{"label":"Urgent"}}}}]}}"#
        )
    };

    // The dead board's tree, under the id of the entry that was sent and under none; then the card of a scope nothing refuses.
    let taken = host.request(&asked(&host, &tagged(r#"{"gestureId":"g_sent"}"#), &[])).unwrap_err();
    let dead = host.request(&asked(&host, &tagged("{}"), &[])).unwrap();
    let small = Json::String("Small task".into());
    let no_stamp = host.request(&retitled(&host, &small, "{}", &[])).unwrap_err();

    let malformed =
        |reason: MalformedReason| HostError::Refused(Refusal::Malformed(Malformed::new(reason)));
    assert_eq!(
        [taken, no_stamp],
        [
            malformed(MalformedReason::GestureTaken),
            malformed(MalformedReason::Clock)
        ]
    );
    assert_eq!(dead.as_str(), r#"{"refused":"scope-dead"}"#);
}

// The corpus holds a commit under an id an entry of its own replica carries. The law's rule is wider: an id names one gesture on the device, in whichever of five tables it is carried and in whichever replica.
#[test]
fn over_every_corpus_device_a_commit_under_an_id_the_device_carries_is_refused_as_taken() {
    let taken = HostError::Refused(Refusal::Malformed(Malformed::new(
        MalformedReason::GestureTaken,
    )));
    let moment = ClockReading::new(5000, 1000, "first boot");
    let mut holders = BTreeSet::new();

    let corpora = CorpusDevices::all();
    for corpus in &corpora {
        let product = corpus.registry().products()[0].name().as_str();

        for device in corpus.devices() {
            // A store with no replica that writes, or whose replicas do not decode, takes no commit at all.
            let mut host = device.seeded(corpus.replica());
            let Ok(binding) = host.query(&StepCall::binding()) else {
                continue;
            };
            let binding = Json::parse(binding.as_str().as_bytes()).unwrap();
            if binding == Json::Null {
                continue;
            }

            let mut carried = Vec::new();
            for (_, replica) in device.replicas() {
                let records =
                    |part: &str| replica.get(part).and_then(Json::as_array).unwrap_or_default();
                let said = |record: &Json, member: &str| {
                    record.get(member).and_then(Json::as_str).map(String::from)
                };

                carried.extend(
                    records("outbox")
                        .iter()
                        .filter_map(|entry| Some(("an entry", said(entry, "gestureId")?))),
                );
                carried.extend(records("notices").iter().filter_map(|notice| {
                    let local_id = said(notice, "id")?.strip_prefix("notice:")?.to_string();
                    Some(("a notice", local_id.rsplit_once('/')?.0.to_string()))
                }));
                carried.extend(
                    records("journal")
                        .iter()
                        .filter_map(|act| Some(("an act", said(act, "actId")?))),
                );
                for request in records("inverses") {
                    carried.extend(said(request, "requestId").map(|id| ("a request", id)));
                    carried.extend(said(request, "inverseActId").map(|id| ("a request", id)));
                }
                carried.extend(records("cancellations").iter().filter_map(|cancellation| {
                    Some(("a cancellation", said(cancellation, "inverseActId")?))
                }));
            }

            // A gesture that changes nothing is still a gesture under its id.
            for (holder, id) in carried {
                let step = format!(
                    r#"{{"op":"commit","scope":"self/{product}","changes":[],"opts":{{"gestureId":{}}}}}"#,
                    Canonical::new(&Json::String(id.into())).as_str()
                );
                let step = Json::parse(step.as_bytes()).unwrap();
                let call =
                    StepCall::commit(&step, &binding, starting_actor(), moment.clone(), &[], &[]);

                assert_eq!(
                    host.request(&call).unwrap_err(),
                    taken,
                    "{}",
                    device.place()
                );
                holders.insert(holder);
            }
        }
    }

    assert_eq!(
        holders.into_iter().collect::<Vec<&str>>(),
        [
            "a cancellation",
            "a notice",
            "a request",
            "an act",
            "an entry"
        ]
    );
}

// Whether an id is taken is all the check asks, and one record of each table that can carry it answers that: each of the five ranges is asked for its first record and no more.
#[test]
fn a_commit_under_an_id_its_product_gave_asks_one_record_of_each_table_that_can_carry_it() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device())).unwrap();

    let small = Json::String("Small task".into());
    let asked_under_an_id = retitled(&host, &small, r#"{"gestureId":"g_given"}"#, &[]);
    let given = Given::new(
        Some(host.tab(starting_actor())),
        asked_under_an_id.moment().cloned(),
        asked_under_an_id.gesture_ids().map(<[GestureId]>::to_vec),
        asked_under_an_id.draws().map(<[u8]>::to_vec),
    );
    let request = Request::decode(
        replica.registry(),
        asked_under_an_id.name(),
        asked_under_an_id.args(),
        given,
    );
    let call = Call::new(request.unwrap());

    let id = GestureId::new("g_given");
    let carried_in = Table::gesture_holders().map(|table| KeySet::gesture(table, &id));
    let mut asked = Vec::new();
    let mut loaded = Slice::default();
    loop {
        match replica.decide(&call, loaded) {
            Decision::Lacks(lacks, read) => {
                let rows = lacks.rows().iter();
                asked.extend(rows.filter(|row| carried_in.contains(row.key_set())).cloned());

                let answered = lacks.rows().iter().map(|row| host.store().load(row).unwrap());
                loaded = read.with(answered.collect());
            }
            Decision::Decided(_) => break,
            Decision::Refused(_) | Decision::Forgets(_) | Decision::Corrupt(_) => {
                panic!("the gesture is one its store takes")
            }
        }
    }

    let one_of_each = carried_in.map(|key_set| Selection::first(key_set, 1, Direction::Ascending));
    assert_eq!(asked, one_of_each);
}

#[test]
fn a_commit_passes_the_gate_of_the_binding_it_was_planned_under_and_says_what_its_host_left_out() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();
    let mut by_calls = MemoryHost::new(&replica);
    by_calls.request(&StepCall::seed_device(&device())).unwrap();
    let mut through_the_door = DoorHost::new(&door);
    through_the_door.request(&StepCall::seed_device(&device())).unwrap();

    // Planned while the replica was nobody's, and under no binding at all: John Doe signed in since.
    let crossing = |binding: &str, given: &str| {
        let args = format!(
            r#"{{"binding":{binding},"scope":"self/probe","changes":[{{"op":"delete","t":"card","id":"card0001"}}]{given}}}"#
        );
        DoorCall::request("commit", Json::parse(args.as_bytes()).unwrap())
    };
    let given =
        r#","moment":{"boot":"first boot","mono":1000,"wall":5000},"gestureIds":["g_first"]"#;
    let started =
        br#"{"actor":"r_aaaaaaaaaaaa","open":{"held":[],"peers":[]},"presence":{"present":true},"sender":{"awaitsHello":false,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0}}}"#;
    let mut refused = Vec::new();
    for planned in [
        r#"{"handle":"rp_00000000000000000000000000000001"}"#,
        "null",
    ] {
        let call = crossing(planned, given).with_instance(starting_actor(), started);
        refused.push(through_the_door.decide(call.with_draws(&[])).err());
    }
    let replica_changed = HostError::DoorRefused {
        code: "replica-changed".into(),
        reason: None,
        change: None,
        segment: None,
    };
    assert_eq!(
        refused,
        [Some(replica_changed.clone()), Some(replica_changed)]
    );

    // What a commit reads of its host is each said: the instance, the clocks, the ids and the random bytes, of which the last two may be none but not left out.
    let own = r#"{"account":"John Doe","handle":"rp_00000000000000000000000000000001"}"#;
    let unreadable = |call: DoorCall| {
        let outcome = door.decide(&call.frames());
        String::from_utf8(outcome.frames().unwrap()[0].to_vec()).unwrap()
    };
    let faulted = |place: &str| {
        format!(r#"{{"fault":"shape","frame":0,"outcome":"unreadable","place":"{place}"}}"#)
    };
    let clocks = r#","moment":{"boot":"first boot","mono":1000,"wall":5000}"#;
    assert_eq!(unreadable(crossing(own, given)), faulted("args.instance"));
    assert_eq!(
        unreadable(crossing(own, r#","gestureIds":[]"#).with_instance(starting_actor(), started)),
        faulted("args.moment")
    );
    assert_eq!(
        unreadable(crossing(own, clocks).with_instance(starting_actor(), started)),
        faulted("args.gestureIds")
    );
    let no_list = format!(r#"{clocks},"gestureIds":"g_first""#);
    assert_eq!(
        unreadable(crossing(own, &no_list).with_instance(starting_actor(), started)),
        faulted("args.gestureIds")
    );
    assert_eq!(
        unreadable(crossing(own, given).with_instance(starting_actor(), started)),
        faulted("args.draws")
    );

    // Nothing was written by any of them.
    let before = Canonical::new(&device());
    assert_eq!(by_calls.query(&StepCall::device()).unwrap(), before);
    assert_eq!(through_the_door.query(&StepCall::device()).unwrap(), before);
}
