use sync_conformance::errors::HostError;
use sync_conformance::probe::load_probe_registry;
use sync_conformance::replica::client_steps::{StepCall, StepHost, starting_actor};
use sync_conformance::replica::memory_host::MemoryHost;
use sync_core::id::GestureId;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::order_key::OrderKey;
use sync_replica::clock::ClockReading;
use sync_replica::errors::{Malformed, MalformedReason, Refusal};
use sync_replica::replica::Replica;

// What the corpus pins of a commit that retires and of one that supersedes no test here repeats. These hold what no claimed vector reaches. Three rules whose vectors commit a command, and so wait for the piece that commits one, stand here over a seeded queue: a held gesture that runs a command is not retired, a retire beside a supersede folds once and as a replacement, and a supersede of a death folds the command that inherits it. And a gesture one entry of which does more than remove, a gesture both retired and superseded, the cap, the list and the minted id that a commit reads as its ending leaves the queue, the inverse request whose slot a commit ends, where a supersede the queue does not bear is said, and how many loads each kind of commit takes.

// A commit of the corpus's step, asked by the host's first tab at a reading of the device's clock, with the bytes its host drew.
fn asked(host: &dyn StepHost, step: &str, now: u64, drawn: &[u8]) -> StepCall {
    let binding = host.query(&StepCall::binding()).unwrap();
    let binding = Json::parse(binding.as_str().as_bytes()).unwrap();
    let step = Json::parse(step.as_bytes()).unwrap();
    let minted: [GestureId; 0] = [];

    let moment = ClockReading::new(now, now, "first boot");
    StepCall::commit(&step, &binding, starting_actor(), moment, &minted, drawn)
}

// What a commit leaves of a seeded device: its answer, each entry of the queue by its local id with its state and its intent, and what it told of the store.
fn committed(device: &str, step: &str, now: u64) -> (String, Vec<[String; 3]>, Vec<String>) {
    let replica = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&replica);
    let device = Json::parse(device.as_bytes()).unwrap();
    host.request(&StepCall::seed_device(&device)).unwrap();

    let answer = host.request(&asked(&host, step, now, &[])).unwrap().into_string();

    let after = host.query(&StepCall::device()).unwrap();
    let after = Json::parse(after.as_str().as_bytes()).unwrap();
    let replicas = after.get("replicas").and_then(Json::as_array).unwrap();
    let outbox = replicas[0].get("outbox").and_then(Json::as_array).unwrap_or_default();
    let text =
        |entry: &Json, member: &str| entry.get(member).and_then(Json::as_str).unwrap().to_string();
    let intent = |entry: &Json| Canonical::new(entry.get("intent").unwrap()).into_string();
    let queued =
        outbox.iter().map(|entry| [text(entry, "localId"), text(entry, "state"), intent(entry)]);

    let told = host.changes().iter().map(|change| change.as_str().to_string());
    (answer, queued.collect(), told.collect())
}

// A retire ends a held gesture that only removes records it lists, and none that does more. One that also runs a command of its own stays: what that command asked of the server is not taken back by writing the record again, so the put of the first day is drawn over its held death as a new life. One whose other entry writes a record stays whole, the entry that removes a listed record with it: a gesture is taken back whole or not at all. The plain removal ends, and the put of its day carries the life that stood before it.
#[test]
fn a_retire_ends_a_held_gesture_that_only_removes_and_none_that_does_more() {
    let device = r#"{"active":"rp_00000000000000000000000000000001","replicas":[
        {"meta":{"replica":"rp_00000000000000000000000000000001","state":"bound","account":"John Doe","nextN":1,
                 "hlc":{"ms":5000,"counter":2},"hlcHigh":"5000:2:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,
                 "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false},
         "outbox":[
            {"localId":"kept/0","gestureId":"kept","lineage":"John Doe","scope":"self/probe","state":"ready","commitOrder":1,"releaseAt":0,
             "stamp":"4000:0:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"kept","d":[
                 {"t":"day","id":"2026-09-02","life":["alive","4000:0:r_aaaaaaaaaaaa"],"f":{"score":[7,"4000:0:r_aaaaaaaaaaaa"]}}]}},
            {"localId":"ended/0","gestureId":"ended","lineage":"John Doe","scope":"self/probe","state":"held","commitOrder":2,"releaseAt":14000,
             "stamp":"5000:0:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"ended",
                 "cmd":{"name":"probe.end","args":{"runId":"run00001","endedAt":5000}},
                 "d":[{"t":"day","id":"2026-09-01","life":["dead","5000:0:r_aaaaaaaaaaaa"]}]},
             "predict":[{"t":"run","id":"run00001","born":"1300:0:srv","f":{"endedAt":[5000,"5000:0:r_aaaaaaaaaaaa"]}}]},
            {"localId":"plain/0","gestureId":"plain","lineage":"John Doe","scope":"self/probe","state":"held","commitOrder":3,"releaseAt":14000,
             "stamp":"5000:1:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"plain","d":[
                 {"t":"day","id":"2026-09-02","life":["dead","5000:1:r_aaaaaaaaaaaa"]}]}},
            {"localId":"half/0","gestureId":"half","lineage":"John Doe","scope":"self/probe","state":"held","commitOrder":4,"releaseAt":14000,
             "stamp":"5000:2:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"half","d":[
                 {"t":"day","id":"2026-09-03","life":["dead","5000:2:r_aaaaaaaaaaaa"]}]}},
            {"localId":"half/1","gestureId":"half","lineage":"John Doe","scope":"self/probe","state":"held","commitOrder":5,"releaseAt":14000,
             "stamp":"5000:2:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"half","d":[
                 {"t":"day","id":"2026-09-04","life":["alive","5000:2:r_aaaaaaaaaaaa"],"f":{"score":[5,"5000:2:r_aaaaaaaaaaaa"]}}]}}]}]}"#;
    let step = r#"{"op":"commit","scope":"self/probe","deviceNow":5001,
        "changes":[{"op":"put","t":"day","id":"2026-09-01","f":{"score":9}},{"op":"put","t":"day","id":"2026-09-02","f":{"score":8}}],
        "opts":{"gestureId":"again","retire":[{"t":"day","id":"2026-09-01"},{"t":"day","id":"2026-09-02"},{"t":"day","id":"2026-09-03"}]}}"#;

    let (answer, queued, told) = committed(device, step, 5001);

    assert_eq!(
        answer,
        r#"{"localIds":["again/0","again/1"],"retired":["plain"],"stamp":"5001:0:r_aaaaaaaaaaaa"}"#
    );
    assert_eq!(
        queued,
        [
            [
                "kept/0",
                "ready",
                concat!(
                    r#"{"d":[{"f":{"score":[7,"4000:0:r_aaaaaaaaaaaa"]},"id":"2026-09-02","life":["alive","4000:0:r_aaaaaaaaaaaa"],"t":"day"}],"#,
                    r#""gestureId":"kept","scope":"self/probe"}"#,
                ),
            ],
            [
                "ended/0",
                "held",
                concat!(
                    r#"{"cmd":{"args":{"endedAt":5000,"runId":"run00001"},"name":"probe.end"},"#,
                    r#""d":[{"id":"2026-09-01","life":["dead","5000:0:r_aaaaaaaaaaaa"],"t":"day"}],"gestureId":"ended","scope":"self/probe"}"#,
                ),
            ],
            [
                "half/0",
                "held",
                r#"{"d":[{"id":"2026-09-03","life":["dead","5000:2:r_aaaaaaaaaaaa"],"t":"day"}],"gestureId":"half","scope":"self/probe"}"#,
            ],
            [
                "half/1",
                "held",
                concat!(
                    r#"{"d":[{"f":{"score":[5,"5000:2:r_aaaaaaaaaaaa"]},"id":"2026-09-04","life":["alive","5000:2:r_aaaaaaaaaaaa"],"t":"day"}],"#,
                    r#""gestureId":"half","scope":"self/probe"}"#,
                ),
            ],
            [
                "again/0",
                "ready",
                concat!(
                    r#"{"d":[{"f":{"score":[9,"5001:0:r_aaaaaaaaaaaa"]},"id":"2026-09-01","life":["alive","5001:0:r_aaaaaaaaaaaa"],"t":"day"}],"#,
                    r#""gestureId":"again","scope":"self/probe"}"#,
                ),
            ],
            [
                "again/1",
                "ready",
                concat!(
                    r#"{"d":[{"f":{"score":[8,"5001:0:r_aaaaaaaaaaaa"]},"id":"2026-09-02","life":["alive","4000:0:r_aaaaaaaaaaaa"],"t":"day"}],"#,
                    r#""gestureId":"again","scope":"self/probe"}"#,
                ),
            ],
        ]
    );
    assert_eq!(
        told,
        [concat!(
            r#"{"ended":[{"event":"retire","localId":"plain/0","outcome":"undone"}],"entries":["again/0","again/1"],"notices":[],"rows":[],"#,
            r#""scopes":[{"records":[{"id":"2026-09-01","t":"day"},{"id":"2026-09-02","t":"day"}],"scope":"self/probe"}]}"#,
        )]
    );
}

// A commit that retires and supersedes folds what depends on both in one pass, as a replacement. The held removal ends by the retire and the replaced create by the fold. The command that predicted over the removal's death goes with it, and since a replacement is numbered after what stands, the later guard on the run that command predicted goes too. A retire alone folds the same command and leaves that guard where it is.
#[test]
fn a_retire_beside_a_supersede_folds_once_and_takes_the_guards_a_replacement_takes() {
    let device = r#"{"active":"rp_00000000000000000000000000000001","replicas":[
        {"meta":{"replica":"rp_00000000000000000000000000000001","state":"anon","nextN":1,
                 "hlc":{"ms":5000,"counter":4},"hlcHigh":"5000:4:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,
                 "offsetSamples":[],"serverEpoch":null,"ackThrough":0,"authPaused":false},
         "outbox":[
            {"localId":"first/0","gestureId":"first","lineage":"anon","scope":"self/probe","state":"ready","commitOrder":1,"releaseAt":0,
             "stamp":"5000:0:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"first","d":[
                 {"t":"card","id":"card0010","born":"5000:0:r_aaaaaaaaaaaa","life":["alive","5000:0:r_aaaaaaaaaaaa"],
                  "f":{"title":["Original card","5000:0:r_aaaaaaaaaaaa"]}}]}},
            {"localId":"kept/0","gestureId":"kept","lineage":"anon","scope":"self/probe","state":"ready","commitOrder":2,"releaseAt":0,
             "stamp":"5000:1:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"kept","d":[
                 {"t":"day","id":"2026-09-01","life":["alive","5000:1:r_aaaaaaaaaaaa"],"f":{"score":[7,"5000:1:r_aaaaaaaaaaaa"]}}]}},
            {"localId":"removed/0","gestureId":"removed","lineage":"anon","scope":"self/probe","state":"held","commitOrder":3,"releaseAt":14000,
             "stamp":"5000:2:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"removed","d":[
                 {"t":"day","id":"2026-09-01","life":["dead","5000:2:r_aaaaaaaaaaaa"]}]}},
            {"localId":"started/0","gestureId":"started","lineage":"anon","scope":"self/probe","state":"ready","commitOrder":4,"releaseAt":0,
             "stamp":"5000:3:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"started",
                 "cmd":{"name":"probe.start","args":{"id":"run00009","startedAt":5000,"join":true}}},
             "predict":[{"t":"run","id":"run00009","born":"5000:3:r_aaaaaaaaaaaa","life":["alive","5000:3:r_aaaaaaaaaaaa"],
                         "f":{"startedAt":[5000,"5000:3:r_aaaaaaaaaaaa"]}},
                        {"t":"day","id":"2026-09-01","life":["dead","5000:2:r_aaaaaaaaaaaa"]}]},
            {"localId":"guarded/0","gestureId":"guarded","lineage":"anon","scope":"self/probe","state":"ready","commitOrder":5,"releaseAt":0,
             "stamp":"5000:4:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"guarded",
                 "guard":[{"t":"run","id":"run00009","field":"startedAt","stamp":"5000:3:r_aaaaaaaaaaaa"}],
                 "d":[{"t":"card","id":"card0011","born":"5000:4:r_aaaaaaaaaaaa","life":["alive","5000:4:r_aaaaaaaaaaaa"],
                       "f":{"title":["Guarded card","5000:4:r_aaaaaaaaaaaa"]}}]}}]}]}"#;
    let both = r#"{"op":"commit","scope":"self/probe","deviceNow":5001,
        "changes":[{"op":"create","t":"card","id":"card0010","f":{"title":"Latest card"}},{"op":"put","t":"day","id":"2026-09-01","f":{"score":9}}],
        "opts":{"gestureId":"latest","supersede":["first"],"retire":[{"t":"day","id":"2026-09-01"}]}}"#;
    let retire_alone = r#"{"op":"commit","scope":"self/probe","deviceNow":5001,
        "changes":[{"op":"put","t":"day","id":"2026-09-01","f":{"score":9}}],
        "opts":{"gestureId":"latest","retire":[{"t":"day","id":"2026-09-01"}]}}"#;

    let (answer, queued, told) = committed(device, both, 5001);
    let (alone_answer, alone_queued, alone_told) = committed(device, retire_alone, 5001);

    let first = concat!(
        r#"{"d":[{"born":"5000:0:r_aaaaaaaaaaaa","f":{"title":["Original card","5000:0:r_aaaaaaaaaaaa"]},"id":"card0010","#,
        r#""life":["alive","5000:0:r_aaaaaaaaaaaa"],"t":"card"}],"gestureId":"first","scope":"self/probe"}"#,
    );
    let kept = concat!(
        r#"{"d":[{"f":{"score":[7,"5000:1:r_aaaaaaaaaaaa"]},"id":"2026-09-01","life":["alive","5000:1:r_aaaaaaaaaaaa"],"t":"day"}],"#,
        r#""gestureId":"kept","scope":"self/probe"}"#,
    );
    let unguarded = concat!(
        r#"{"d":[{"born":"5000:4:r_aaaaaaaaaaaa","f":{"title":["Guarded card","5000:4:r_aaaaaaaaaaaa"]},"id":"card0011","#,
        r#""life":["alive","5000:4:r_aaaaaaaaaaaa"],"t":"card"}],"gestureId":"guarded","scope":"self/probe"}"#,
    );
    let guarded = concat!(
        r#"{"d":[{"born":"5000:4:r_aaaaaaaaaaaa","f":{"title":["Guarded card","5000:4:r_aaaaaaaaaaaa"]},"id":"card0011","#,
        r#""life":["alive","5000:4:r_aaaaaaaaaaaa"],"t":"card"}],"gestureId":"guarded","#,
        r#""guard":[{"field":"startedAt","id":"run00009","stamp":"5000:3:r_aaaaaaaaaaaa","t":"run"}],"scope":"self/probe"}"#,
    );
    let latest_card = concat!(
        r#"{"d":[{"born":"5001:0:r_aaaaaaaaaaaa","f":{"title":["Latest card","5001:0:r_aaaaaaaaaaaa"]},"id":"card0010","#,
        r#""life":["alive","5001:0:r_aaaaaaaaaaaa"],"t":"card"}],"gestureId":"latest","scope":"self/probe"}"#,
    );
    // The put carries the life the day had before the removal: the removal and the prediction over its death are out of what it is diffed against.
    let latest_day = concat!(
        r#"{"d":[{"f":{"score":[9,"5001:0:r_aaaaaaaaaaaa"]},"id":"2026-09-01","life":["alive","5000:1:r_aaaaaaaaaaaa"],"t":"day"}],"#,
        r#""gestureId":"latest","scope":"self/probe"}"#,
    );

    assert_eq!(
        answer,
        r#"{"localIds":["latest/0","latest/1"],"retired":["removed"],"stamp":"5001:0:r_aaaaaaaaaaaa","superseded":["first"]}"#
    );
    assert_eq!(
        queued,
        [
            ["kept/0", "ready", kept],
            ["guarded/0", "ready", unguarded],
            ["latest/0", "ready", latest_card],
            ["latest/1", "ready", latest_day],
        ]
    );
    assert_eq!(
        told,
        [concat!(
            r#"{"ended":[{"event":"retire","localId":"removed/0","outcome":"undone"},"#,
            r#"{"event":"silent-fold","localId":"first/0","outcome":"undone"},"#,
            r#"{"event":"silent-fold","localId":"started/0","outcome":"undone"}],"#,
            r#""entries":["guarded/0","latest/0","latest/1"],"notices":[],"rows":[],"#,
            r#""scopes":[{"records":[{"id":"card0010","t":"card"},{"id":"2026-09-01","t":"day"},{"id":"run00009","t":"run"}],"scope":"self/probe"}]}"#,
        )]
    );

    assert_eq!(
        alone_answer,
        r#"{"localIds":["latest/0"],"retired":["removed"],"stamp":"5001:0:r_aaaaaaaaaaaa"}"#
    );
    assert_eq!(
        alone_queued,
        [
            ["first/0", "ready", first],
            ["kept/0", "ready", kept],
            ["guarded/0", "ready", guarded],
            ["latest/0", "ready", latest_day],
        ]
    );
    assert_eq!(
        alone_told,
        [concat!(
            r#"{"ended":[{"event":"retire","localId":"removed/0","outcome":"undone"},"#,
            r#"{"event":"silent-fold","localId":"started/0","outcome":"undone"}],"#,
            r#""entries":["latest/0"],"notices":[],"rows":[],"#,
            r#""scopes":[{"records":[{"id":"2026-09-01","t":"day"},{"id":"run00009","t":"run"}],"scope":"self/probe"}]}"#,
        )]
    );
}

// A supersede of a removal folds the command that predicted over the death it wrote, in an entry that stands: the entry loses the command with what it predicted, and with it the lap it wrote about the run the command was to start. Its update of a card and its guard on that card lean on neither, and stay.
#[test]
fn a_supersede_of_a_death_folds_the_command_that_inherits_it_and_what_leans_on_its_prediction() {
    let device = r#"{"active":"rp_00000000000000000000000000000001","replicas":[
        {"meta":{"replica":"rp_00000000000000000000000000000001","state":"anon","nextN":1,
                 "hlc":{"ms":5001,"counter":0},"hlcHigh":"5001:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,
                 "offsetSamples":[],"serverEpoch":null,"ackThrough":0,"authPaused":false},
         "outbox":[
            {"localId":"removed/0","gestureId":"removed","lineage":"anon","scope":"self/probe","state":"ready","commitOrder":1,"releaseAt":0,
             "stamp":"5000:0:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"removed","d":[
                 {"t":"day","id":"2026-09-01","life":["dead","5000:0:r_aaaaaaaaaaaa"]}]}},
            {"localId":"started/0","gestureId":"started","lineage":"anon","scope":"self/probe","state":"ready","commitOrder":2,"releaseAt":0,
             "stamp":"5001:0:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"started",
                 "cmd":{"name":"probe.start","args":{"id":"run0000c1","startedAt":5001,"join":true}},
                 "guard":[{"t":"card","id":"card0001","field":"title","stamp":"1001:0:r_aaaaaaaaaaaa"}],
                 "d":[{"t":"lap","id":"lap0000c1","born":"5001:0:r_aaaaaaaaaaaa","life":["alive","5001:0:r_aaaaaaaaaaaa"],
                       "f":{"at":[5001,"5001:0:r_aaaaaaaaaaaa"],"runId":["run0000c1","5001:0:r_aaaaaaaaaaaa"],"weight":[10,"5001:0:r_aaaaaaaaaaaa"]}},
                      {"t":"card","id":"card0001","born":"1001:0:r_aaaaaaaaaaaa","f":{"title":["Kept card","5001:0:r_aaaaaaaaaaaa"]}}]},
             "predict":[{"t":"run","id":"run0000c1","born":"5001:0:r_aaaaaaaaaaaa","life":["alive","5001:0:r_aaaaaaaaaaaa"],
                         "f":{"startedAt":[5001,"5001:0:r_aaaaaaaaaaaa"]}},
                        {"t":"day","id":"2026-09-01","life":["dead","5000:0:r_aaaaaaaaaaaa"],"f":{"score":[2,"5001:0:r_aaaaaaaaaaaa"]}}]}]}]}"#;
    let step = r#"{"op":"commit","scope":"self/probe","deviceNow":5002,
        "changes":[{"op":"put","t":"day","id":"2026-09-01","f":{"score":9}}],
        "opts":{"gestureId":"latest","supersede":["removed"]}}"#;

    let (answer, queued, told) = committed(device, step, 5002);

    assert_eq!(
        answer,
        r#"{"localIds":["latest/0"],"retired":[],"stamp":"5002:0:r_aaaaaaaaaaaa","superseded":["removed"]}"#
    );
    assert_eq!(
        queued,
        [
            [
                "started/0",
                "ready",
                concat!(
                    r#"{"d":[{"born":"1001:0:r_aaaaaaaaaaaa","f":{"title":["Kept card","5001:0:r_aaaaaaaaaaaa"]},"id":"card0001","t":"card"}],"#,
                    r#""gestureId":"started","guard":[{"field":"title","id":"card0001","stamp":"1001:0:r_aaaaaaaaaaaa","t":"card"}],"#,
                    r#""scope":"self/probe"}"#,
                ),
            ],
            [
                "latest/0",
                "ready",
                concat!(
                    r#"{"d":[{"f":{"score":[9,"5002:0:r_aaaaaaaaaaaa"]},"id":"2026-09-01","life":["alive","5002:0:r_aaaaaaaaaaaa"],"t":"day"}],"#,
                    r#""gestureId":"latest","scope":"self/probe"}"#,
                ),
            ],
        ]
    );
    assert_eq!(
        told,
        [concat!(
            r#"{"ended":[{"event":"silent-fold","localId":"removed/0","outcome":"undone"}],"#,
            r#""entries":["started/0","latest/0"],"notices":[],"rows":[],"#,
            r#""scopes":[{"records":[{"id":"2026-09-01","t":"day"},{"id":"lap0000c1","t":"lap"},{"id":"run0000c1","t":"run"}],"scope":"self/probe"}]}"#,
        )]
    );
}

// No vector ends by a commit an entry that is the slot of an inverse request. The slot settles as it does under an Undo, each of its operations skipped as `undone`, the request whose last slot it was closes with its result, and the journal lets go of the act only that request kept.
#[test]
fn a_commit_settles_the_inverse_slot_of_an_entry_it_ends_and_the_journal_lets_its_act_go() {
    let target = r#"{"scope":"self/probe","t":"card","id":"card0009","slot":{"kind":"field","name":"title"}}"#;
    let device = format!(
        r#"{{"active":"rp_00000000000000000000000000000001","replicas":[
            {{"meta":{{"replica":"rp_00000000000000000000000000000001","state":"anon","nextN":1,
                     "hlc":{{"ms":5000,"counter":0}},"hlcHigh":"5000:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,
                     "offsetSamples":[],"serverEpoch":null,"ackThrough":0,"authPaused":false}},
             "outbox":[
                {{"localId":"new/0","gestureId":"new","lineage":"anon","scope":"self/probe","state":"ready","commitOrder":1,"releaseAt":0,
                  "stamp":"5000:0:r_aaaaaaaaaaaa","inverseOf":"g5","intent":{{"scope":"self/probe","gestureId":"new","d":[
                      {{"t":"card","id":"card0009","born":"5000:0:r_aaaaaaaaaaaa","life":["alive","5000:0:r_aaaaaaaaaaaa"],
                        "f":{{"title":["Original title","5000:0:r_aaaaaaaaaaaa"]}}}}]}}}}],
             "journal":[{{"version":1,"actId":"g2","retained":true,"sourceEntries":[]}},
                        {{"version":1,"actId":"g6","retained":false,"sourceEntries":[]}}],
             "inverses":[
                {{"version":1,"requestId":"g5","sourceActId":"g6","inverseActId":"new","state":"waiting","requestedAt":4000,"localChanged":false,
                  "slots":[{{"localId":"new/0","commitOrder":1,"originScope":"self/probe","state":"waiting",
                            "recipe":{{"kind":"restore","command":"probe.restore","operations":[
                                {{"kind":"field","target":{target},"before":"Original title","reference":{{"kind":"unbound"}}}},
                                {{"kind":"field","target":{target},"before":"Older title","reference":{{"kind":"unbound"}}}}]}}}}]}}]}}]}}"#
    );
    let step = r#"{"op":"commit","scope":"self/probe","deviceNow":5001,
        "changes":[{"op":"create","t":"card","id":"card0009","f":{"title":"Late task"}}],
        "opts":{"gestureId":"latest","supersede":["new"]}}"#;
    let act = r#"{"op":"commitAct","opts":{"gestureId":"latest"},"segments":[{"scope":"self/probe",
        "changes":[{"op":"create","t":"card","id":"card0009","f":{"title":"Late task"}}],
        "opts":{"supersede":["new"]}}]}"#;

    let device = Json::parse(device.as_bytes()).unwrap();
    let act = Json::parse(act.as_bytes()).unwrap();
    let replica = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device)).unwrap();
    let mut act_host = MemoryHost::new(&replica);
    act_host.request(&StepCall::seed_device(&device)).unwrap();

    let answer = host.request(&asked(&host, step, 5001, &[])).unwrap().into_string();
    let binding = act_host.query(&StepCall::binding()).unwrap();
    let binding = Json::parse(binding.as_str().as_bytes()).unwrap();
    let moment = ClockReading::new(5001, 5001, "first boot");
    let act = StepCall::commit_act(&act, &binding, starting_actor(), moment, &[], &[]);
    act_host.request(&act).unwrap();

    let after = host.query(&StepCall::device()).unwrap();
    let after = Json::parse(after.as_str().as_bytes()).unwrap();
    let replicas = after.get("replicas").and_then(Json::as_array).unwrap();
    let listed = |part: &str, member: &str| -> Vec<String> {
        let records = replicas[0].get(part).and_then(Json::as_array).unwrap_or_default();
        let named = records.iter().map(|record| record.get(member).and_then(Json::as_str));
        named.map(|name| name.unwrap().to_string()).collect()
    };
    let inverses = replicas[0].get("inverses").map(|part| Canonical::new(part).into_string());

    // The request had two operations to send and sent none: its result counts both skipped.
    let settled = concat!(
        r#"[{"inverseActId":"new","localChanged":false,"requestId":"g5","requestedAt":4000,"#,
        r#""result":{"appliedCount":0,"changed":false,"inverseActId":"new","kind":"settled","requestId":"g5","skippedCount":2},"#,
        r#""slots":[{"commitOrder":1,"localId":"new/0","originScope":"self/probe","#,
        r#""outcomes":[{"code":"undone","index":0,"s":"skipped"},{"code":"undone","index":1,"s":"skipped"}],"#,
        r#""recipe":{"command":"probe.restore","kind":"withdrawn"},"state":"settled"}],"#,
        r#""sourceActId":"g6","state":"settled","version":1}]"#,
    );
    assert_eq!(
        answer,
        r#"{"localIds":["latest/0"],"retired":[],"stamp":"5001:0:r_aaaaaaaaaaaa","superseded":["new"]}"#
    );
    assert_eq!(listed("outbox", "localId"), ["latest/0"]);
    assert_eq!(inverses, Some(settled.to_string()));
    let reported: Vec<&str> = host.telemetry().iter().map(Canonical::as_str).collect();
    assert_eq!(
        reported,
        [r#"{"applied":0,"event":"sync-inverse","outcome":"settled","skipped":2}"#]
    );
    assert_eq!(listed("journal", "actId"), ["g2"]);

    // An act of that one gesture reports the same.
    assert_eq!(act_host.telemetry(), host.telemetry());
}

// The law throws on a supersede only once it judged the scope and took a stamp, so neither a dead tree nor a clock with no stamp left is hidden by one: the scope's refusal is the commit's answer, the clock's fault is said, and the supersede is malformed only where both passed. A gesture the queue does not hold and one an entry of which bears a number are malformed alike. No anonymous replica numbers an entry, so only a store no build wrote shows the second.
#[test]
fn a_supersede_the_queue_does_not_bear_is_said_after_a_dead_scope_and_a_clock_without_a_stamp() {
    // A board made and deleted again, both ready, so what is stored holds its tree dead; and a card whose create bears a number.
    let device = |seen: &str| {
        format!(
            r#"{{"active":"rp_00000000000000000000000000000001","replicas":[
                {{"meta":{{"replica":"rp_00000000000000000000000000000001","state":"anon","nextN":2,
                         "hlc":{{"ms":2600,"counter":0}},"hlcHigh":"{seen}","admittedHigh":"0:0:","serverOffsetMs":0,
                         "offsetSamples":[],"serverEpoch":null,"ackThrough":0,"authPaused":false}},
                 "outbox":[
                    {{"localId":"board/0","gestureId":"board","lineage":"anon","scope":"self/probe","state":"ready","commitOrder":1,"releaseAt":0,
                      "stamp":"2400:0:r_aaaaaaaaaaaa","intent":{{"scope":"self/probe","gestureId":"board","d":[
                          {{"t":"board","id":"b_00000001","born":"2400:0:r_aaaaaaaaaaaa","life":["alive","2400:0:r_aaaaaaaaaaaa"]}}]}}}},
                    {{"localId":"closed/0","gestureId":"closed","lineage":"anon","scope":"self/probe","state":"ready","commitOrder":2,"releaseAt":0,
                      "stamp":"2500:0:r_aaaaaaaaaaaa","intent":{{"scope":"self/probe","gestureId":"closed","d":[
                          {{"t":"board","id":"b_00000001","born":"2400:0:r_aaaaaaaaaaaa","life":["dead","2500:0:r_aaaaaaaaaaaa"]}}]}}}},
                    {{"localId":"numbered/0","gestureId":"numbered","lineage":"anon","scope":"self/probe","state":"ready","commitOrder":3,"releaseAt":0,
                      "stamp":"2600:0:r_aaaaaaaaaaaa","n":1,"intent":{{"scope":"self/probe","gestureId":"numbered","n":1,"d":[
                          {{"t":"card","id":"card0010","born":"2600:0:r_aaaaaaaaaaaa","life":["alive","2600:0:r_aaaaaaaaaaaa"],
                            "f":{{"title":["Original card","2600:0:r_aaaaaaaaaaaa"]}}}}]}}}}]}}]}}"#
        )
    };
    let seen_so_far = "2600:0:r_aaaaaaaaaaaa";
    let seen_the_last = "9007199254740991:4294967295:r_aaaaaaaaaaaa";
    let tagged = r#"{"op":"commit","scope":"tree/b_00000001","deviceNow":5000,
        "changes":[{"op":"create","t":"tag","id":"urgent","f":{"label":"Urgent"}}],"opts":{"supersede":["nosuch"]}}"#;
    let scored = |gesture: &str| {
        format!(
            r#"{{"op":"commit","scope":"self/probe","deviceNow":5000,
                "changes":[{{"op":"put","t":"day","id":"2026-09-01","f":{{"score":9}}}}],"opts":{{"supersede":["{gesture}"]}}}}"#
        )
    };

    let replica = Replica::new(load_probe_registry().unwrap());
    let answered = |seen: &str, step: &str| {
        let mut host = MemoryHost::new(&replica);
        let device = Json::parse(device(seen).as_bytes()).unwrap();
        host.request(&StepCall::seed_device(&device)).unwrap();

        let answer = host.request(&asked(&host, step, 5000, &[]));
        (answer.map(Canonical::into_string), host.changes().len())
    };

    let into_the_dead_tree = answered(seen_so_far, tagged);
    let without_a_stamp = answered(seen_the_last, &scored("nosuch"));
    let of_no_gesture = answered(seen_so_far, &scored("nosuch"));
    let of_a_numbered_gesture = answered(seen_so_far, &scored("numbered"));

    let malformed = |reason: MalformedReason| {
        Err(HostError::Refused(Refusal::Malformed(Malformed::new(
            reason,
        ))))
    };
    assert_eq!(
        into_the_dead_tree,
        (Ok(r#"{"refused":"scope-dead"}"#.to_string()), 0)
    );
    assert_eq!(without_a_stamp, (malformed(MalformedReason::Clock), 0));
    assert_eq!(
        [of_no_gesture, of_a_numbered_gesture],
        [
            (malformed(MalformedReason::SupersedeGesture), 0),
            (malformed(MalformedReason::SupersedeGesture), 0)
        ]
    );
}

// A gesture that a commit both retires and supersedes ends once, each entry by the retire, and is answered once under each name, however many entries it holds.
#[test]
fn a_gesture_retired_and_superseded_ends_once_by_the_retire_and_is_answered_as_both() {
    let device = r#"{"active":"rp_00000000000000000000000000000001","replicas":[
        {"meta":{"replica":"rp_00000000000000000000000000000001","state":"anon","nextN":1,
                 "hlc":{"ms":5000,"counter":0},"hlcHigh":"5000:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,
                 "offsetSamples":[],"serverEpoch":null,"ackThrough":0,"authPaused":false},
         "outbox":[
            {"localId":"gone/0","gestureId":"gone","lineage":"anon","scope":"self/probe","state":"held","commitOrder":1,"releaseAt":14000,
             "stamp":"5000:0:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"gone","d":[
                 {"t":"day","id":"2026-09-01","life":["dead","5000:0:r_aaaaaaaaaaaa"]}]}},
            {"localId":"gone/1","gestureId":"gone","lineage":"anon","scope":"self/probe","state":"held","commitOrder":2,"releaseAt":14000,
             "stamp":"5000:0:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"gone","d":[
                 {"t":"day","id":"2026-09-02","life":["dead","5000:0:r_aaaaaaaaaaaa"]}]}}]}]}"#;
    let step = r#"{"op":"commit","scope":"self/probe","deviceNow":5001,
        "changes":[{"op":"put","t":"day","id":"2026-09-01","f":{"score":9}}],
        "opts":{"gestureId":"again","retire":[{"t":"day","id":"2026-09-01"},{"t":"day","id":"2026-09-02"}],"supersede":["gone"]}}"#;

    let (answer, queued, told) = committed(device, step, 5001);

    assert_eq!(
        answer,
        r#"{"localIds":["again/0"],"retired":["gone"],"stamp":"5001:0:r_aaaaaaaaaaaa","superseded":["gone"]}"#
    );
    assert_eq!(
        queued,
        [[
            "again/0",
            "ready",
            concat!(
                r#"{"d":[{"f":{"score":[9,"5001:0:r_aaaaaaaaaaaa"]},"id":"2026-09-01","life":["alive","5001:0:r_aaaaaaaaaaaa"],"t":"day"}],"#,
                r#""gestureId":"again","scope":"self/probe"}"#,
            ),
        ]]
    );
    assert_eq!(
        told,
        [concat!(
            r#"{"ended":[{"event":"retire","localId":"gone/0","outcome":"undone"},{"event":"retire","localId":"gone/1","outcome":"undone"}],"#,
            r#""entries":["again/0"],"notices":[],"rows":[],"#,
            r#""scopes":[{"records":[{"id":"2026-09-01","t":"day"},{"id":"2026-09-02","t":"day"}],"scope":"self/probe"}]}"#,
        )]
    );
}

// What a commit reads of the queue beside its diff is read as its ending leaves it. Three cards are the cap, and with three queued a fourth is refused. A fourth that supersedes the third is not, since the create it replaces gives its slot back. The bytes that mint the third's id mint it again, since nothing is drawn under it. And dropped below the first it stands before the second, since the third stands between them no longer. A fifth with an id of its own takes that place from the fourth: a record is no neighbour of itself, so only another id says that the place was free.
#[test]
fn a_commit_reads_its_cap_its_list_and_its_minted_id_as_its_ending_leaves_the_queue() {
    let device = r#"{"active":"rp_00000000000000000000000000000001","replicas":[
        {"meta":{"replica":"rp_00000000000000000000000000000001","state":"anon","nextN":1,
                 "hlc":{"ms":5000,"counter":0},"hlcHigh":"5000:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,
                 "offsetSamples":[],"serverEpoch":null,"ackThrough":0,"authPaused":false}}]}"#;
    let device = Json::parse(device.as_bytes()).unwrap();
    let created = |card: &str, opts: &str| {
        format!(
            r#"{{"op":"commit","scope":"self/probe","deviceNow":5001,
                "changes":[{{"op":"create","t":"card",{card}}}],"opts":{opts}}}"#
        )
    };
    let queued = [
        created(
            r#""id":"card0001","f":{"ord":"a0"}"#,
            r#"{"gestureId":"first"}"#,
        ),
        created(
            r#""id":"card0002","f":{"ord":"a2"}"#,
            r#"{"gestureId":"second"}"#,
        ),
        created(
            r#""id":"aaaaaaaaaaaaaaaa","f":{"ord":"a1"}"#,
            r#"{"gestureId":"between"}"#,
        ),
    ];
    let below_the_first = r#""anchor":{"field":"ord","below":"card0001"}"#;
    let one_too_many = created(below_the_first, r#"{"gestureId":"latest"}"#);
    let replacing = created(
        below_the_first,
        r#"{"gestureId":"latest","supersede":["between"]}"#,
    );
    let replacing_again = created(
        r#""id":"card0005","anchor":{"field":"ord","below":"card0001"}"#,
        r#"{"gestureId":"last","supersede":["latest"]}"#,
    );
    let drawn = [[36; 16], [37; 16]].concat();

    let replica = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device)).unwrap();
    for commit in &queued {
        host.request(&asked(&host, commit, 5001, &[])).unwrap();
    }

    let written = |host: &MemoryHost<'_>| -> Vec<[String; 3]> {
        let device = host.query(&StepCall::device()).unwrap();
        let device = Json::parse(device.as_str().as_bytes()).unwrap();
        let replicas = device.get("replicas").and_then(Json::as_array).unwrap();
        let outbox = replicas[0].get("outbox").and_then(Json::as_array).unwrap();

        let written = outbox.iter().map(|entry| {
            let local_id = entry.get("localId").and_then(Json::as_str).unwrap();
            let deltas =
                entry.get("intent").and_then(|intent| intent.get("d")?.as_array()).unwrap();
            let id = deltas[0].get("id").and_then(Json::as_str).unwrap();
            let ord = deltas[0]
                .get("f")
                .and_then(|fields| fields.get("ord")?.as_array()?.first()?.as_str());
            [local_id, id, ord.unwrap()].map(str::to_string)
        });
        written.collect()
    };

    let refused = host.request(&asked(&host, &one_too_many, 5001, &drawn)).unwrap();
    let replaced = host.request(&asked(&host, &replacing, 5001, &drawn)).unwrap();
    let once = written(&host);
    host.request(&asked(&host, &replacing_again, 5001, &[])).unwrap();
    let twice = written(&host);

    let key = |text: &str| OrderKey::new(text).unwrap();
    let before_the_second = OrderKey::between(Some(&key("a0")), Some(&key("a2"))).unwrap();
    assert_eq!(
        [refused.into_string(), replaced.into_string()],
        [
            r#"{"detail":{"cap":3,"type":"card"},"refused":"cap"}"#,
            r#"{"localIds":["latest/0"],"retired":[],"stamp":"5001:3:r_aaaaaaaaaaaa","superseded":["between"]}"#,
        ]
    );
    assert_eq!(
        [once, twice],
        [
            [
                ["first/0", "card0001", "a0"],
                ["second/0", "card0002", "a2"],
                ["latest/0", "aaaaaaaaaaaaaaaa", before_the_second.as_str()],
            ],
            [
                ["first/0", "card0001", "a0"],
                ["second/0", "card0002", "a2"],
                ["last/0", "card0005", before_the_second.as_str()],
            ],
        ]
    );
}

// A load answers what a commit asked, and a commit asks only for what it can name. A plain one names its records and then the other half of each entry those met: two loads. A supersede names its gestures from the first, so its ending is planned once the halves are in, and only then is it known how many of the last entries of each state may have ended: a third. A retire finds a held removal by the record it lists and reads that gesture whole before it is judged, a load of its own before that third: four.
#[test]
fn a_plain_commit_takes_two_loads_a_supersede_three_and_a_retire_four() {
    // The last entry of each state is another than those the three meet: a commit asks for the last ones from the first, so an entry that is one comes whole without its second load.
    let device = r#"{"active":"rp_00000000000000000000000000000001","replicas":[
        {"meta":{"replica":"rp_00000000000000000000000000000001","state":"anon","nextN":1,
                 "hlc":{"ms":5000,"counter":3},"hlcHigh":"5000:3:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,
                 "offsetSamples":[],"serverEpoch":null,"ackThrough":0,"authPaused":false},
         "outbox":[
            {"localId":"first/0","gestureId":"first","lineage":"anon","scope":"self/probe","state":"ready","commitOrder":1,"releaseAt":0,
             "stamp":"5000:0:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"first","d":[
                 {"t":"day","id":"2026-09-02","life":["alive","5000:0:r_aaaaaaaaaaaa"],"f":{"score":[7,"5000:0:r_aaaaaaaaaaaa"]}}]}},
            {"localId":"removed/0","gestureId":"removed","lineage":"anon","scope":"self/probe","state":"held","commitOrder":2,"releaseAt":14000,
             "stamp":"5000:1:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"removed","d":[
                 {"t":"day","id":"2026-09-01","life":["dead","5000:1:r_aaaaaaaaaaaa"]}]}},
            {"localId":"later/0","gestureId":"later","lineage":"anon","scope":"self/probe","state":"ready","commitOrder":3,"releaseAt":0,
             "stamp":"5000:2:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"later","d":[
                 {"t":"day","id":"2026-09-03","life":["alive","5000:2:r_aaaaaaaaaaaa"],"f":{"score":[7,"5000:2:r_aaaaaaaaaaaa"]}}]}},
            {"localId":"last/0","gestureId":"last","lineage":"anon","scope":"self/probe","state":"held","commitOrder":4,"releaseAt":14000,
             "stamp":"5000:3:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"last","d":[
                 {"t":"day","id":"2026-09-04","life":["alive","5000:3:r_aaaaaaaaaaaa"],"f":{"score":[7,"5000:3:r_aaaaaaaaaaaa"]}}]}}]}]}"#;
    let device = Json::parse(device.as_bytes()).unwrap();
    let plain = r#"{"op":"commit","scope":"self/probe","deviceNow":5001,
        "changes":[{"op":"put","t":"day","id":"2026-09-02","f":{"score":8}}],"opts":{"gestureId":"plain"}}"#;
    let superseding = r#"{"op":"commit","scope":"self/probe","deviceNow":5001,
        "changes":[{"op":"put","t":"day","id":"2026-09-02","f":{"score":8}}],"opts":{"gestureId":"latest","supersede":["first"]}}"#;
    let retiring = r#"{"op":"commit","scope":"self/probe","deviceNow":5001,
        "changes":[{"op":"put","t":"day","id":"2026-09-01","f":{"score":9}}],
        "opts":{"gestureId":"again","retire":[{"t":"day","id":"2026-09-01"}]}}"#;

    let replica = Replica::new(load_probe_registry().unwrap());
    let loads = [plain, superseding, retiring].map(|step| {
        let mut host = MemoryHost::new(&replica);
        host.request(&StepCall::seed_device(&device)).unwrap();

        host.request(&asked(&host, step, 5001, &[])).unwrap();
        host.most_rounds().get("commit").copied()
    });

    assert_eq!(loads, [Some(2), Some(3), Some(4)]);
}
