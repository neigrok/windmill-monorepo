use sync_conformance::errors::HostError;
use sync_conformance::probe::load_probe_registry;
use sync_conformance::replica::client_steps::{StepCall, StepHost, starting_actor};
use sync_conformance::replica::memory_host::MemoryHost;
use sync_core::cursor::Cursor;
use sync_core::digest::Digest;
use sync_core::id::{GestureId, ReplicaId, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::row::Row;
use sync_core::seq::Seq;
use sync_replica::clock::ClockReading;
use sync_replica::limits::Limits;
use sync_replica::outcome::{Decided, StoreChange, Telemetry};
use sync_replica::replica::Replica;
use sync_replica::views::view::ViewKind;

// What a row costs that the server gives again and this build cannot read, met by whichever call reads it first: its scope is let go of and pulled anew. Nothing the person made goes with it, and no other scope.

fn json(text: &str) -> Json {
    Json::parse(text.as_bytes()).unwrap()
}

fn at(mono: u64) -> ClockReading {
    ClockReading::new(5000 + mono, mono, "first boot")
}

fn scope(text: &str) -> ScopeRef {
    ScopeRef::new(text).unwrap()
}

fn card(no: u64) -> String {
    format!(
        r#"{{"born":"1000:0:r_cccccccccccc","f":{{"title":["Task {no}","1000:0:r_cccccccccccc"]}},"id":"card000{no}",
             "life":["alive","1000:0:r_cccccccccccc"],"rc":1000,"ru":1000,"seq":{no},"t":"card"}}"#
    )
}

fn tag() -> String {
    r#"{"born":"1000:0:r_cccccccccccc","f":{"label":["Elm","1000:0:r_cccccccccccc"]},"id":"elm",
        "life":["alive","1000:0:r_cccccccccccc"],"rc":1000,"ru":1000,"seq":1,"t":"tag"}"#
        .into()
}

fn digest(rows: &[String]) -> String {
    let registry = load_probe_registry().unwrap();
    let hashes = rows.iter().map(|row| {
        let row = Row::decode_paged(&registry, &json(row)).unwrap();
        row.page_form().hash()
    });
    hashes.fold(Digest::ZERO, |digest, hash| digest.apply(None, hash)).to_string()
}

fn cursor(seq: u64) -> String {
    Cursor::live("ep-1", Seq::new(seq).unwrap(), None).encode()
}

// The third card as no build of the app wrote it.
fn unread_card() -> String {
    r#"{"t":"card","id":"card0003","born":"Dear diary","seq":3}"#.into()
}

// John Doe's store: three cards of the product's own scope, a tree with one tag, and a title he wrote and has not sent.
fn johns(third: &str) -> Json {
    let sound = [
        ("self/probe", 3, (1..=3).map(card).collect()),
        ("tree/b_00000001", 1, vec![tag()]),
    ];
    let cursors = sound.map(|(scope, seq, rows)| {
        let digest = digest(&rows);
        format!(
            r#""{scope}":{{"cursor":"{}","digest":"{digest}","booted":true}}"#,
            cursor(seq)
        )
    });
    json(&format!(
        r#"{{"active":"rp_000000000000000000000000000000b1","replicas":[{{
             "meta":{{"replica":"rp_000000000000000000000000000000b1","state":"bound","account":"John Doe","nextN":1,
                     "hlc":{{"ms":5000,"counter":0}},"hlcHigh":"5000:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,
                     "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false}},
             "cursors":{{{}}},
             "confirmed":{{"self/probe":[{},{},{third}],"tree/b_00000001":[{}]}},
             "outbox":[{{"localId":"g1/0","gestureId":"g1","lineage":"John Doe","scope":"self/probe","state":"ready",
                         "commitOrder":1,"releaseAt":0,"stamp":"5000:0:r_aaaaaaaaaaaa",
                         "intent":{{"scope":"self/probe","gestureId":"g1",
                                   "d":[{{"t":"card","id":"card0001","f":{{"title":["Johns","5000:0:r_aaaaaaaaaaaa"]}}}}]}}}}]}}]}}"#,
        cursors.join(","),
        card(1),
        card(2),
        tag()
    ))
}

fn device(host: &MemoryHost<'_>) -> String {
    host.query(&StepCall::device()).unwrap().into_string()
}

// The records a scope is drawn with, each by its id and what it is called.
fn drawn(host: &MemoryHost<'_>, of: &str) -> Result<Vec<String>, HostError> {
    let view = host.query(&StepCall::view(&scope(of), ViewKind::Drawn))?;
    let view = json(view.as_str());
    let records = view.get("records").unwrap().as_array().unwrap().iter();
    let named = records.map(|record| {
        let fields = record.get("f").unwrap();
        let called = fields.get("title").or(fields.get("label")).unwrap().as_array().unwrap();
        let id = record.get("id").unwrap().as_str().unwrap();
        format!("{id} {}", called[0].as_str().unwrap())
    });
    Ok(named.collect())
}

// What a call named that is to be forgotten first.
fn unread<A: std::fmt::Debug>(ended: Result<A, HostError>) -> Canonical {
    match ended {
        Err(HostError::Forgets(unread)) => unread,
        ended => panic!("the call names what is to be forgotten: {ended:?}"),
    }
}

fn forget(host: &mut MemoryHost<'_>, unread: &Canonical, mono: u64) -> Decided {
    host.decide_step(&StepCall::forget(unread, starting_actor(), at(mono)), None).unwrap()
}

fn retitle(host: &mut MemoryHost<'_>, id: &str, title: &str) -> Result<Canonical, HostError> {
    let binding = json(host.query(&StepCall::binding()).unwrap().as_str());
    let step = json(&format!(
        r#"{{"scope":"self/probe","changes":[{{"op":"update","t":"card","id":"{id}","f":{{"title":"{title}"}}}}]}}"#
    ));
    let minted = [GestureId::new("g2")];
    host.request(&StepCall::commit(
        &step,
        &binding,
        starting_actor(),
        at(2),
        &minted,
        &[],
    ))
}

fn pull(host: &mut MemoryHost<'_>, mono: u64) -> String {
    let call = StepCall::pull(&json("{}"), starting_actor(), at(mono));
    host.request(&call).unwrap().into_string()
}

// One turn of an answer that brings the product's scope to its head.
fn take(host: &mut MemoryHost<'_>, mono: u64) -> Result<Decided, HostError> {
    let rows: Vec<String> = (1..=3).map(card).collect();
    let step = json(&format!(
        r#"{{"response":{{"status":200,"body":{{"as":"John Doe","epoch":"ep-1","serverTime":5000,"pages":[
             {{"scope":"self/probe","kind":"rows","rows":[{}],"cursor":"{}","more":false,"seq":3,"digest":"{}"}}]}}}}}}"#,
        rows.join(","),
        cursor(3),
        digest(&rows)
    ));
    let call = StepCall::pull_response(&step, starting_actor(), at(mono), &[], &[], &[0; 8]);
    host.decide_step(&call, None)
}

fn pulled(host: &MemoryHost<'_>) -> String {
    let asked = StepCall::pulled(&scope("self/probe"), starting_actor());
    host.query(&asked).unwrap().into_string()
}

#[test]
fn a_reading_and_a_write_that_meet_an_unread_row_change_nothing_and_go_on_once_its_scope_is_forgotten()
 {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    host.request(&StepCall::seed_device(&johns(&unread_card()))).unwrap();
    let before = device(&host);

    let by_reading = unread(drawn(&host, "self/probe"));
    let by_writing = unread(retitle(&mut host, "card0003", "Big task"));
    let named = r#"{"scopes":[["rp_000000000000000000000000000000b1","self/probe"]],"tables":["ConfirmedRow"]}"#;
    assert_eq!([by_reading.as_str(), by_writing.as_str()], [named, named]);
    assert_eq!(device(&host), before);

    let forgotten = forget(&mut host, &by_reading, 1);
    let change = forgotten.change().map(StoreChange::canonical).unwrap();
    let told: Vec<String> =
        forgotten.telemetry().iter().map(|word| Telemetry::canonical(word).into_string()).collect();
    assert_eq!(
        change.as_str(),
        r#"{"ended":[],"entries":[],"notices":[],"rows":[],"scopes":[{"scope":"self/probe"}]}"#
    );
    assert_eq!(
        told,
        [r#"{"event":"sync-undecodable","table":"ConfirmedRow"}"#]
    );

    // His own title is drawn over nothing and still to be sent, and he goes on writing before the scope is here again.
    assert_eq!(drawn(&host, "self/probe").unwrap(), ["card0001 Johns"]);
    assert_eq!(drawn(&host, "tree/b_00000001").unwrap(), ["elm Elm"]);
    let push = StepCall::push(&json("{}"), starting_actor(), at(3));
    let sent = json(host.request(&push).unwrap().as_str());
    let sent = sent.get("intents").unwrap().as_array().unwrap();
    assert_eq!(sent.len(), 1);
}

// A page of three cards meets the unread one beneath its third, two rows a turn: what the first turn wrote goes with the scope, and the answer that was out for it brings nothing more.
#[test]
fn an_answer_that_meets_an_unread_row_halfway_is_let_go_of_and_its_scope_is_pulled_from_nothing() {
    let limits = Limits::new().with_rows_per_turn(2);
    let probe = Replica::new(load_probe_registry().unwrap()).with_limits(limits);
    let mut host = MemoryHost::new(&probe);
    host.request(&StepCall::seed_device(&johns(&unread_card()))).unwrap();

    pull(&mut host, 1);
    take(&mut host, 2).unwrap();
    take(&mut host, 2).unwrap();
    let met = unread(take(&mut host, 2));
    let next = forget(&mut host, &met, 3).next().clone();
    // The answer that is out ends first.
    assert_eq!(next.pull(), None);
    let mut last = take(&mut host, 4).unwrap();
    while last.next().again() {
        last = take(&mut host, 4).unwrap();
    }

    assert_eq!(last.next().pull(), Some(4));
    assert_eq!(drawn(&host, "self/probe").unwrap(), ["card0001 Johns"]);
    let nowhere = r#"{"scopes":[{"cursor":null,"scope":"self/probe"}]}"#;
    assert_eq!(pull(&mut host, 5), nowhere);

    while take(&mut host, 6).unwrap().next().again() {}
    let cards = ["card0001 Johns", "card0002 Task 2", "card0003 Task 3"];
    assert_eq!(drawn(&host, "self/probe").unwrap(), cards);
}

// One turn lets go of all that a call met, so that a store of many damaged scopes does not cost its host a turn for each.
#[test]
fn a_new_epoch_that_meets_two_unread_cursors_names_both_and_one_forgetting_lets_go_of_them() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    let torn = Canonical::new(&johns(&card(3))).into_string();
    let torn = torn.replace(r#""booted":true"#, r#""booted":"yes""#);
    host.request(&StepCall::seed_device(&json(&torn))).unwrap();

    let replica = [ReplicaId::new("rp_000000000000000000000000000000b2").unwrap()];
    let actor = [starting_actor()];
    let restored = json(r#"{"epoch":"ep-2"}"#);
    let restored = StepCall::epoch_change(&restored, starting_actor(), &replica, &actor);
    let met = unread(host.request(&restored));
    let john = "rp_000000000000000000000000000000b1";
    let both = format!(
        r#"{{"scopes":[["{john}","self/probe"],["{john}","tree/b_00000001"]],"tables":["CursorRec"]}}"#
    );
    assert_eq!(met.as_str(), both);

    forget(&mut host, &met, 1);
    let nowhere = r#"{"scopes":[{"cursor":null,"scope":"self/probe"}]}"#;
    host.request(&restored).unwrap();
    assert_eq!(pull(&mut host, 2), nowhere);
    assert_eq!(drawn(&host, "self/probe").unwrap(), ["card0001 Johns"]);
    assert_eq!(
        drawn(&host, "tree/b_00000001").unwrap(),
        Vec::<String>::new()
    );
}

// Jane signed out with a title still to be sent, and her copy of the same scope is the damaged one. It goes with none of John's, and nothing of his is read or pulled again for it.
#[test]
fn a_damaged_scope_of_a_person_who_is_signed_out_is_forgotten_without_her_unsent_or_what_is_drawn()
{
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    let replica = |third: &str| {
        let device = johns(third);
        let replicas = device.get("replicas").unwrap().as_array().unwrap();
        Canonical::new(&replicas[0]).into_string()
    };
    let hers = replica(&unread_card());
    let hers =
        hers.replace("b1\"", "b2\"").replace("John Doe", "Jane Roe").replace("bound", "dormant");
    let both = format!(
        r#"{{"active":"rp_000000000000000000000000000000b1","replicas":[{},{hers}]}}"#,
        replica(&card(3))
    );
    host.request(&StepCall::seed_device(&json(&both))).unwrap();

    let named = r#"{"scopes":[["rp_000000000000000000000000000000b2","self/probe"]],"tables":["ConfirmedRow"]}"#;
    let forgotten = forget(&mut host, &Canonical::parse(named.as_bytes()).unwrap(), 1);

    let change = forgotten.change().map(StoreChange::canonical);
    assert_eq!(change.as_ref().map(Canonical::as_str), None);
    assert_eq!(forgotten.next().pull(), None);
    let left = json(&device(&host));
    let [his, hers] = left.get("replicas").unwrap().as_array().unwrap() else {
        panic!("two replicas are here");
    };
    assert_eq!(Canonical::new(his).as_str(), replica(&card(3)));
    let parts = |part: &str| {
        let part = hers.get(part).and_then(Json::as_object).map(|part| part.members().iter());
        part.map(|scopes| scopes.map(|(scope, _)| scope.to_string()).collect::<Vec<String>>())
    };
    assert_eq!(parts("confirmed").unwrap(), ["tree/b_00000001"]);
    assert_eq!(parts("cursors").unwrap(), ["tree/b_00000001"]);
    assert_eq!(hers.get("outbox").unwrap().as_array().unwrap().len(), 1);
}

// Whether the copy is as new as this start is said of each scope by its own pull, and no more once what it brought is let go of or the engine starts again.
#[test]
fn a_scope_is_whole_since_the_start_from_a_pull_that_reached_its_head_until_it_is_forgotten() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    host.request(&StepCall::seed_device(&johns(&card(3)))).unwrap();
    let at_head = |since_start: bool| {
        format!(
            r#"{{"checkpoint":{{"cleanSeq":3,"epoch":"ep-1"}},"firstPullComplete":true,"pulledSinceStart":{since_start}}}"#
        )
    };

    let before = pulled(&host);
    pull(&mut host, 1);
    let asked = pulled(&host);
    while take(&mut host, 2).unwrap().next().again() {}
    let reached = pulled(&host);
    let another_start = pulled(&MemoryHost::reopened(&probe, host.store().clone()));
    let forgotten = r#"{"scopes":[["rp_000000000000000000000000000000b1","self/probe"]],"tables":["CursorRec"]}"#;
    forget(
        &mut host,
        &Canonical::parse(forgotten.as_bytes()).unwrap(),
        3,
    );
    let let_go = pulled(&host);

    assert_eq!([before, asked], [at_head(false), at_head(false)]);
    assert_eq!(reached, at_head(true));
    assert_eq!(another_start, at_head(false));
    assert_eq!(
        let_go,
        r#"{"checkpoint":{"cleanSeq":null,"epoch":"ep-1"},"firstPullComplete":false,"pulledSinceStart":false}"#
    );
}
