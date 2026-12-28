use sync_conformance::errors::HostError;
use sync_conformance::probe::load_probe_registry;
use sync_conformance::replica::client_steps::{StepCall, StepHost, starting_actor};
use sync_conformance::replica::memory_host::MemoryHost;
use sync_core::cursor::Cursor;
use sync_core::digest::Digest;
use sync_core::id::{ReplicaId, ScopeRef};
use sync_core::json::Json;
use sync_core::row::Row;
use sync_core::seq::Seq;
use sync_replica::call::{Call, Heard, Request};
use sync_replica::clock::ClockReading;
use sync_replica::decisions::puller::frame::Frame;
use sync_replica::decisions::puller::pull::Pull;
use sync_replica::errors::Refusal;
use sync_replica::heard::live::LiveWord;
use sync_replica::heard::peer::PeerPost;
use sync_replica::heard::presence::PresenceWord;
use sync_replica::instance::open::{OpenScope, TabId};
use sync_replica::limits::Limits;
use sync_replica::model::device_meta::ForkGuard;
use sync_replica::model::replica_meta::Binding;
use sync_replica::outcome::{Decided, Next, Outbound};
use sync_replica::queries::binding::BindingQuery;
use sync_replica::replica::Replica;

// What a host does with the live socket beyond the corpus's frames, which come over a socket nobody opened: when it is open, what it is told to follow, and what becomes of a message as the socket, the pull and the person move.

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

fn at(mono: u64) -> ClockReading {
    ClockReading::new(5000 + mono, mono, "first boot")
}

fn tree(id: &str) -> OpenScope {
    OpenScope::new(&ScopeRef::new(&format!("tree/{id}")).unwrap()).unwrap()
}

fn card(id: &str, title: &str, seq: u64) -> String {
    format!(
        r#"{{"born":"1000:0:r_cccccccccccc","f":{{"title":["{title}","{seq}:0:r_cccccccccccc"]}},"id":"{id}",
             "life":["alive","1000:0:r_cccccccccccc"],"rc":1000,"ru":1000,"seq":{seq},"t":"card"}}"#
    )
}

fn digest(rows: &[String]) -> String {
    let registry = load_probe_registry().unwrap();
    let hashes = rows.iter().map(|row| {
        let row = Row::decode_paged(&registry, &json(row)).unwrap();
        row.page_form().hash()
    });
    hashes.fold(Digest::ZERO, |digest, hash| digest.apply(None, hash)).to_string()
}

fn page(scope: &str, rows: &[String], seq: u64) -> String {
    let cursor = Cursor::live("ep-1", Seq::new(seq).unwrap(), None).encode();
    format!(
        r#"{{"scope":"{scope}","kind":"rows","rows":[{}],"cursor":"{cursor}","more":false,"seq":{seq},"digest":"{}"}}"#,
        rows.join(","),
        digest(rows)
    )
}

// One intent's change of the product's scope, after which the scope holds the rows of `all`.
fn change(rows: &[String], seq: u64, all: &[String]) -> String {
    format!(
        r#"{{"op":"change","as":"John Doe","scope":"self/probe","epoch":"ep-1","seq":{seq},"rows":[{}],"digest":"{}"}}"#,
        rows.join(","),
        digest(all)
    )
}

fn ending(op: &str, scope: &str) -> String {
    format!(r#"{{"op":"{op}","as":"John Doe","scope":"{scope}"}}"#)
}

// An engine started over a store with a person before it, once the server said hello.
fn started<'r>(probe: &'r Replica, device: &Json) -> MemoryHost<'r> {
    let mut host = MemoryHost::new(probe);
    host.request(&StepCall::seed_device(device)).unwrap();
    let guard = [ForkGuard::new("fg_00000000000000000000000000000001")];
    let start = StepCall::engine_start(
        &json(r#"{"present":true}"#),
        &[],
        &[starting_actor()],
        &guard,
    );
    host.request(&start).unwrap();

    let body = r#"{"as":"John Doe","epoch":"ep-1","minSchema":1,"registry":"probe","schema":1,"serverTime":5000}"#;
    let step = json(&format!(r#"{{"response":{{"status":200,"body":{body}}}}}"#));
    host.request(&StepCall::hello(&step, starting_actor(), &at(0), &[0; 8])).unwrap();
    host
}

fn pull(host: &mut MemoryHost<'_>, mono: u64) -> Decided {
    let pull = Pull::new("1", host.instance(), at(mono));
    host.decide(&Call::new(Request::Pull(Box::new(pull)))).unwrap()
}

// The scopes a pull asks for.
fn asked(decided: &Decided) -> Vec<String> {
    let body = json(decided.answer().unwrap().canonical().as_str());
    let scopes = body.get("scopes").and_then(Json::as_array).unwrap_or_default().iter();
    scopes.map(|asked| asked.get("scope").unwrap().as_str().unwrap().to_string()).collect()
}

// The answer to the pull that is out, taken whole by a device whose sleeps are half of the longest they may be. It answers its last turn.
fn answer(host: &mut MemoryHost<'_>, pages: &[String], mono: u64) -> Decided {
    let step = json(&format!(
        r#"{{"response":{{"status":200,"body":{{"as":"John Doe","epoch":"ep-1","serverTime":5000,"pages":[{}]}}}}}}"#,
        pages.join(",")
    ));
    let half = [128, 0, 0, 0, 0, 0, 0, 0];
    let call = StepCall::pull_response(&step, starting_actor(), at(mono), &[], &[], &half);
    loop {
        let decided = host.decide_step(&call, None).unwrap();
        if !decided.next().again() {
            return decided;
        }
    }
}

fn binding(host: &MemoryHost<'_>) -> Binding {
    let binding = host.read(&sync_replica::call::Query::Binding(BindingQuery)).unwrap();
    Binding::decode(&json(binding.canonical().as_str())).unwrap()
}

fn open(host: &mut MemoryHost<'_>, missed: bool, mono: u64) -> Next {
    let binding = binding(host);
    let moment = at(mono);
    host.hear(&Heard::Live(LiveWord::Opened {
        binding,
        missed,
        moment,
    }))
}

// One message of the socket: what became of it, and what the engine does then.
fn frame_under(
    host: &mut MemoryHost<'_>,
    opened_under: Binding,
    frame: &str,
    mono: u64,
) -> (String, Next) {
    let bytes = frame.as_bytes().to_vec();
    let frame = Frame::new("1", bytes, Some(opened_under), host.instance(), at(mono));
    let call = Call::new(Request::Frame(Box::new(frame)));
    let half = [128, 0, 0, 0, 0, 0, 0, 0];
    let decided = host.decide(&call.with_draws(&half)).unwrap();
    let taken = json(decided.answer().unwrap().canonical().as_str());
    (taken.as_str().unwrap().to_string(), decided.next().clone())
}

fn frame(host: &mut MemoryHost<'_>, text: &str, mono: u64) -> (String, Next) {
    let binding = binding(host);
    frame_under(host, binding, text, mono)
}

// What the socket is told, a line for each message.
fn said(next: &Next) -> Vec<String> {
    let said = next.send().iter().filter_map(|outbound| match outbound {
        Outbound::Live(frame) => {
            let frame = json(frame.canonical().as_str());
            let scopes = frame.get("scopes").unwrap().as_array().unwrap().iter();
            let scopes: Vec<&str> = scopes.map(|scope| scope.as_str().unwrap()).collect();
            let op = frame.get("op").unwrap().as_str().unwrap();
            Some(format!("{op} {}", scopes.join(" ")))
        }
        Outbound::Scopes(_) => None,
    });
    said.collect()
}

// The titles of the cards the device holds of the server's.
fn cards(host: &MemoryHost<'_>) -> Vec<String> {
    let device = json(host.query(&StepCall::device()).unwrap().as_str());
    let replica = &device.get("replicas").unwrap().as_array().unwrap()[0];
    let rows = replica.get("confirmed").and_then(|confirmed| confirmed.get("self/probe"));
    let rows = rows.and_then(Json::as_array).unwrap_or_default().iter();
    let title = |row: &Json| {
        let title = row.get("f")?.get("title")?.as_array()?.first()?.as_str()?;
        Some(title.to_string())
    };
    rows.filter_map(title).collect()
}

// A socket is asked for once the set is known. It is told of each scope as the set takes it in and as it lets it go, whoever holds it open, and once.
#[test]
fn the_socket_is_told_to_follow_the_set_as_it_moves() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = started(&probe, &johns(""));
    assert!(!host.instance().wants_live());

    let pulled = pull(&mut host, 1);
    assert!(pulled.next().live());
    assert_eq!(said(pulled.next()), Vec::<String>::new());
    answer(&mut host, &[page("self/probe", &[], 1)], 2);
    assert_eq!(said(&open(&mut host, false, 3)), ["sub self/probe"]);

    host.request(&StepCall::subscribe(&tree("b_00000001"))).unwrap();
    let opened = pull(&mut host, 4);
    assert_eq!(
        said(opened.next()),
        ["sub tree/b_00000001 self/overlay/b_00000001"]
    );
    let pages = [
        page("tree/b_00000001", &[], 1),
        page("self/overlay/b_00000001", &[], 1),
    ];
    assert_eq!(
        said(answer(&mut host, &pages, 5).next()),
        Vec::<String>::new()
    );

    // Another tab opens the same tree and one more, and this one closes its own.
    let theirs = PeerPost::Scopes {
        tab: TabId::new("second tab"),
        scopes: vec![tree("b_00000001"), tree("b_00000002")],
    };
    assert_eq!(host.hear(&Heard::Peer(theirs)).pull(), Some(5));
    host.request(&StepCall::unsubscribe(
        &tree("b_00000001"),
        starting_actor(),
    ))
    .unwrap();
    let widened = pull(&mut host, 6);
    assert_eq!(
        said(widened.next()),
        ["sub tree/b_00000002 self/overlay/b_00000002"]
    );
    let pages = [
        page("tree/b_00000002", &[], 1),
        page("self/overlay/b_00000002", &[], 1),
    ];
    answer(&mut host, &pages, 7);

    let left = PeerPost::Bye {
        tab: TabId::new("second tab"),
    };
    host.hear(&Heard::Peer(left));
    let narrowed = pull(&mut host, 8);
    assert_eq!(asked(&narrowed), Vec::<String>::new());
    assert_eq!(
        said(narrowed.next()),
        ["unsub tree/b_00000001 tree/b_00000002 self/overlay/b_00000001 self/overlay/b_00000002"]
    );
}

// The next change is applied as it comes, and one after a gap brings a pull. While that pull is out nothing comes between its rows: a frame is left to one pull more.
#[test]
fn a_change_is_applied_where_it_follows_and_pulled_where_it_does_not() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = started(&probe, &johns(""));
    pull(&mut host, 1);
    let first = card("card0001", "First", 1);
    answer(
        &mut host,
        &[page("self/probe", std::slice::from_ref(&first), 1)],
        2,
    );
    open(&mut host, false, 3);

    let second = card("card0002", "Second", 2);
    let both = [first, second.clone()];
    let (taken, _) = frame(
        &mut host,
        &change(std::slice::from_ref(&second), 2, &both),
        4,
    );
    assert_eq!((taken.as_str(), cards(&host).len()), ("applied", 2));

    let fourth = card("card0004", "Fourth", 4);
    let (taken, next) = frame(
        &mut host,
        &change(std::slice::from_ref(&fourth), 4, &both),
        5,
    );
    assert_eq!((taken.as_str(), next.pull()), ("pull", Some(5)));
    assert_eq!(asked(&pull(&mut host, 5)), ["self/probe"]);

    let fifth = card("card0005", "Fifth", 5);
    let (taken, next) = frame(&mut host, &change(&[fifth], 5, &both), 6);
    assert_eq!((taken.as_str(), next.pull()), ("pull", None));
    assert_eq!(cards(&host), ["First", "Second"]);

    let third = card("card0003", "Third", 3);
    let step = page("self/probe", &[third, fourth], 4);
    answer(&mut host, &[step], 7);
    assert_eq!(asked(&pull(&mut host, 8)), ["self/probe"]);
}

// The app writes on the same store, so a message of more rows than one turn takes is left to a pull, which takes them in turns.
#[test]
fn a_change_of_more_rows_than_one_turn_takes_comes_with_a_pull() {
    let limits = Limits::new().with_rows_per_turn(2);
    let probe = Replica::new(load_probe_registry().unwrap()).with_limits(limits);
    let mut host = started(&probe, &johns(""));
    pull(&mut host, 1);
    answer(&mut host, &[page("self/probe", &[], 1)], 2);
    open(&mut host, false, 3);

    let new = ["card0001", "card0002", "card0003"].map(|id| card(id, "New", 2));
    let (taken, next) = frame(&mut host, &change(&new, 2, &new), 4);
    assert_eq!((taken.as_str(), next.pull()), ("pull", Some(4)));
    assert_eq!(cards(&host), Vec::<String>::new());

    assert_eq!(asked(&pull(&mut host, 4)), ["self/probe"]);
    answer(&mut host, &[page("self/probe", &new, 2)], 5);
    assert_eq!(cards(&host), ["New", "New", "New"]);

    let moved = ["card0001", "card0002"].map(|id| card(id, "Moved", 3));
    let after = [&moved[..], &new[2..]].concat();
    let (taken, _) = frame(&mut host, &change(&moved, 3, &after), 6);
    assert_eq!(taken, "applied");
    assert_eq!(cards(&host), ["Moved", "Moved", "New"]);
}

// The rows a frame leaves are not the server's by their sum: the scope is read anew.
#[test]
fn a_change_whose_sum_does_not_match_has_its_scope_read_anew() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = started(&probe, &johns(""));
    pull(&mut host, 1);
    answer(&mut host, &[page("self/probe", &[], 1)], 2);
    open(&mut host, false, 3);

    let new = [card("card0002", "Second", 2)];
    let (taken, next) = frame(&mut host, &change(&new, 2, &[]), 4);
    assert_eq!((taken.as_str(), next.pull()), ("applied", Some(4)));

    let body = json(pull(&mut host, 5).answer().unwrap().canonical().as_str());
    assert_eq!(
        body,
        json(r#"{"scopes":[{"cursor":null,"scope":"self/probe"}]}"#)
    );
}

// A frame covers more of what John Doe wrote than one turn lets go of. The rest goes with the pull it calls for.
#[test]
fn what_a_frame_covers_past_one_turn_goes_with_the_next_pull() {
    let limits = Limits::new().with_settled_per_turn(1);
    let probe = Replica::new(load_probe_registry().unwrap()).with_limits(limits);
    let entry = |order: u64| {
        format!(
            r#"{{"localId":"g{order}/0","gestureId":"g{order}","lineage":"John Doe","scope":"self/probe","state":"acked",
                 "resultEpoch":"ep-1","resultSeq":2,"commitOrder":{order},"releaseAt":0,"stamp":"1000:0:r_aaaaaaaaaaaa",
                 "intent":{{"scope":"self/probe","gestureId":"g{order}",
                            "d":[{{"t":"card","id":"card0002","f":{{"title":["Mine {order}","1000:0:r_aaaaaaaaaaaa"]}}}}]}}}}"#
        )
    };
    let outbox = format!(r#","outbox":[{},{}]"#, entry(1), entry(2));
    let mut host = started(&probe, &johns(&outbox));
    pull(&mut host, 1);
    answer(&mut host, &[page("self/probe", &[], 1)], 2);
    open(&mut host, false, 3);
    let waiting = |host: &MemoryHost<'_>| {
        let device = json(host.query(&StepCall::device()).unwrap().as_str());
        let replica = device.get("replicas").unwrap().as_array().unwrap()[0].clone();
        replica.get("outbox").and_then(Json::as_array).map_or(0, <[Json]>::len)
    };

    let new = [card("card0002", "Second", 2)];
    let (taken, next) = frame(&mut host, &change(&new, 2, &new), 4);
    assert_eq!((taken.as_str(), next.pull()), ("applied", Some(4)));
    assert_eq!(waiting(&host), 1);

    pull(&mut host, 5);
    let none: [String; 0] = [];
    let nothing_new = page("self/probe", &none, 2).replace(&digest(&none), &digest(&new));
    answer(&mut host, &[nothing_new], 6);
    assert_eq!(waiting(&host), 0);
}

// John Doe's board is known to the server, which says its tree is not found: an old word. The tree is pulled again alone, after sleeps that double, and is not followed until its rows come. A stretch of thirty seconds with no doubt starts the sleeps anew.
#[test]
fn a_tree_in_doubt_is_pulled_alone_after_growing_sleeps_and_followed_once_it_is_there() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = started(&probe, &johns(""));
    let board = r#"{"born":"1000:0:r_cccccccccccc","f":{"title":["Board","1000:0:r_cccccccccccc"]},"id":"b_00000001",
        "life":["alive","1000:0:r_cccccccccccc"],"rc":1000,"ru":1000,"seq":1,"t":"board"}"#
        .to_string();
    pull(&mut host, 1);
    answer(&mut host, &[page("self/probe", &[board], 1)], 2);
    pull(&mut host, 3);
    let both = [
        page("tree/b_00000001", &[], 1),
        page("self/overlay/b_00000001", &[], 1),
    ];
    answer(&mut host, &both, 4);
    assert_eq!(
        said(&open(&mut host, false, 5)),
        ["sub self/probe tree/b_00000001 self/overlay/b_00000001"]
    );

    let gone = ending("not-found", "tree/b_00000001");
    let (taken, next) = frame(&mut host, &gone, 100);
    assert_eq!((taken.as_str(), next.pull()), ("ignored", Some(600)));
    assert_eq!(said(&next), Vec::<String>::new());

    let not_found = r#"{"scope":"tree/b_00000001","kind":"not-found"}"#.to_string();
    let mut dues = Vec::new();
    let mut due = 600;
    for _ in 0..6 {
        assert_eq!(asked(&pull(&mut host, due)), ["tree/b_00000001"]);
        let next = answer(&mut host, std::slice::from_ref(&not_found), due).next().clone();
        dues.push(next.pull().unwrap() - due);
        due = next.pull().unwrap();
    }
    assert_eq!(dues, [1_000, 2_000, 4_000, 8_000, 15_000, 15_000]);

    pull(&mut host, due);
    let there = answer(&mut host, &[page("tree/b_00000001", &[], 1)], due);
    assert_eq!(said(there.next()), ["sub tree/b_00000001"]);
    let (_, next) = frame(&mut host, &gone, due + 29_000);
    assert_eq!(next.pull(), Some(due + 44_000));

    pull(&mut host, due + 44_000);
    answer(&mut host, &[page("tree/b_00000001", &[], 1)], due + 44_000);
    let (_, next) = frame(&mut host, &gone, due + 74_000);
    assert_eq!(next.pull(), Some(due + 74_500));

    // Nobody is there to wait for it, and the return pulls every scope.
    assert_eq!(
        host.hear(&Heard::Presence(PresenceWord::Behind)).pull(),
        None
    );
    let moment = at(due + 74_100);
    let back = host.hear(&Heard::Presence(PresenceWord::Front { moment }));
    assert_eq!(back.pull(), Some(due + 74_100));
}

// The server ends a scope the replica has no word against. It is told nothing more of it, and neither of its overlay.
#[test]
fn a_tree_that_ended_is_let_go_of_with_its_overlay() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = started(&probe, &johns(""));
    host.request(&StepCall::subscribe(&tree("b_00000001"))).unwrap();
    pull(&mut host, 1);
    let pages = [
        page("self/probe", &[], 1),
        page("tree/b_00000001", &[], 1),
        page("self/overlay/b_00000001", &[], 1),
    ];
    answer(&mut host, &pages, 2);
    open(&mut host, false, 3);

    let (taken, next) = frame(&mut host, &ending("gone", "tree/b_00000001"), 4);
    assert_eq!(taken, "gone");
    assert_eq!(said(&next), ["unsub self/overlay/b_00000001"]);

    let (late, _) = frame(&mut host, &ending("gone", "self/overlay/b_00000001"), 5);
    assert_eq!(late, "outside");
}

// A word that ends a scope comes while a pull of it is out. The scope is not followed again before the pull is answered: the server would only end it again.
#[test]
fn a_scope_that_ended_under_a_pull_is_not_followed_before_the_answer() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = started(&probe, &johns(""));
    host.request(&StepCall::subscribe(&tree("b_00000001"))).unwrap();
    pull(&mut host, 1);
    open(&mut host, false, 2);

    let (taken, next) = frame(&mut host, &ending("gone", "tree/b_00000001"), 3);

    assert_eq!(taken, "pull");
    assert_eq!(said(&next), Vec::<String>::new());
}

// A socket that fails brings a pull of every scope at once, and so does the next that opens, once it is told what to follow. One its host closed brings none.
#[test]
fn every_scope_is_pulled_after_a_socket_failed_and_none_after_it_was_closed() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = started(&probe, &johns(""));
    pull(&mut host, 1);
    answer(&mut host, &[page("self/probe", &[], 1)], 2);
    open(&mut host, false, 3);

    let moment = at(10);
    let ended = host.hear(&Heard::Live(LiveWord::Ended { moment }));
    assert_eq!((ended.pull(), ended.live()), (Some(10), true));
    pull(&mut host, 10);
    answer(&mut host, &[page("self/probe", &[], 1)], 11);

    let again = open(&mut host, true, 20);
    assert_eq!(said(&again), ["sub self/probe"]);
    assert_eq!(again.pull(), Some(11));
    assert_eq!(asked(&pull(&mut host, 20)), ["self/probe"]);
    answer(&mut host, &[page("self/probe", &[], 1)], 21);

    let behind = host.hear(&Heard::Presence(PresenceWord::Behind));
    assert_eq!((behind.pull(), behind.live()), (None, false));
    let moment = at(22);
    let closed = host.hear(&Heard::Live(LiveWord::Closed { moment }));
    assert_eq!((closed.pull(), closed.live()), (None, false));
}

// The socket was opened with nobody signed in, and its last message comes after John Doe signed in under the same replica. It was served to nobody, which says nothing of his credential. The socket is closed, and one of his own takes its place.
#[test]
fn a_message_of_the_socket_before_a_person_signed_in_changes_nothing_of_his() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mine = r#"{"localId":"g1/0","gestureId":"g1","lineage":"anon","scope":"self/probe","state":"ready","commitOrder":1,
        "releaseAt":0,"stamp":"1000:0:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"g1",
        "d":[{"t":"card","id":"card0001","f":{"title":["Mine","1000:0:r_aaaaaaaaaaaa"]}}]}}"#;
    let nobodys = r#"{"active":"rp_000000000000000000000000000000a1","replicas":[{
        "meta":{"replica":"rp_000000000000000000000000000000a1","state":"anon","nextN":1,
                "hlc":{"ms":1000,"counter":0},"hlcHigh":"1000:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,
                "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false},"outbox":["#;
    let nobodys = format!("{nobodys}{mine}]}}]}}");
    let mut host = started(&probe, &json(&nobodys));
    host.request(&StepCall::subscribe(&tree("b_00000001"))).unwrap();
    pull(&mut host, 1);
    answer(&mut host, &[page("tree/b_00000001", &[], 1)], 2);
    let nobody = binding(&host);
    assert_eq!(said(&open(&mut host, false, 3)), ["sub tree/b_00000001"]);

    let replica = ReplicaId::new("rp_000000000000000000000000000000b1").unwrap();
    let sign_in = StepCall::sign_in(
        &json(r#"{"account":"John Doe","decisions":{"probe":"add"}}"#),
        &[replica],
    );
    host.request(&sign_in).unwrap();
    let late = r#"{"op":"gone","as":null,"scope":"tree/b_00000001"}"#;
    let (taken, _) = frame_under(&mut host, nobody, late, 4);
    assert_eq!(taken, "outside");

    let moment = at(5);
    host.hear(&Heard::Puller(
        sync_replica::heard::puller::PullerWord::Wake { moment },
    ));
    let pulled = pull(&mut host, 5);
    assert_eq!(
        asked(&pulled),
        ["self/probe", "tree/b_00000001", "self/overlay/b_00000001"]
    );
    assert_eq!(said(pulled.next()), Vec::<String>::new());
    assert!(!pulled.next().live());

    let moment = at(6);
    assert!(host.hear(&Heard::Live(LiveWord::Closed { moment })).live());
    assert_eq!(
        said(&open(&mut host, false, 7)),
        ["sub self/probe tree/b_00000001 self/overlay/b_00000001"]
    );
}

// The server took John Doe for signed out: nothing is applied, the socket is closed, and nothing is asked before his credential is back.
#[test]
fn a_message_served_to_another_pauses_the_replica_and_closes_the_socket() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = started(&probe, &johns(""));
    pull(&mut host, 1);
    answer(&mut host, &[page("self/probe", &[], 1)], 2);
    open(&mut host, false, 3);

    let new = [card("card0002", "Second", 2)];
    let theirs = change(&new, 2, &new).replace("John Doe", "Jane Roe");
    let (taken, next) = frame(&mut host, &theirs, 4);

    assert_eq!(taken, "paused");
    assert_eq!((next.pull(), next.live()), (None, false));
    assert_eq!(cards(&host), Vec::<String>::new());
}

// Its host takes the socket for broken, as it would one that ended.
#[test]
fn a_message_that_does_not_read_is_refused_and_changes_nothing() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = started(&probe, &johns(""));
    let new = [card("card0002", "Second", 2)];
    let whole = change(&new, 2, &new);
    let before = host.query(&StepCall::device()).unwrap();

    let broken = [
        "canary".to_string(),
        r#"{"scope":"self/probe"}"#.to_string(),
        whole.replace("self/probe", "canary"),
        whole.replace(r#""seq":2,"rows""#, r#""seq":"canary","rows""#),
        whole.replace("1000:0:r_cccccccccccc", "canary"),
        whole.replace(&digest(&new), "canary"),
    ];
    for message in broken {
        let opened_under = binding(&host);
        let bytes = message.clone().into_bytes();
        let frame = Frame::new("1", bytes, Some(opened_under), host.instance(), at(1));
        let refused = host.decide(&Call::new(Request::Frame(Box::new(frame)))).unwrap_err();

        assert!(
            matches!(refused, HostError::Refused(Refusal::UnreadAnswer)),
            "{message}"
        );
        assert!(!refused.to_string().contains("canary"));
    }

    assert_eq!(host.query(&StepCall::device()).unwrap(), before);
    let (taken, _) = frame(&mut host, r#"{"op":"canary"}"#, 2);
    assert_eq!(taken, "ignored");
}
