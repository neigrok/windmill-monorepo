use sync_conformance::errors::HostError;
use sync_conformance::probe::load_probe_registry;
use sync_conformance::replica::client_steps::{StepCall, StepHost, starting_actor};
use sync_conformance::replica::memory_host::MemoryHost;
use sync_core::cursor::{Cursor, CursorKey};
use sync_core::digest::Digest;
use sync_core::id::{GestureId, RecordId, ReplicaId, ScopeRef};
use sync_core::json::Json;
use sync_core::row::Row;
use sync_core::seq::Seq;
use sync_replica::call::{Call, Heard, Query, Request};
use sync_replica::clock::ClockReading;
use sync_replica::decisions::puller::frame::Frame;
use sync_replica::decisions::puller::pull::Pull;
use sync_replica::decisions::puller::pull_response::PullResponse;
use sync_replica::errors::Refusal;
use sync_replica::heard::live::LiveWord;
use sync_replica::heard::peer::PeerPost;
use sync_replica::heard::presence::PresenceWord;
use sync_replica::heard::puller::PullerWord;
use sync_replica::heard::sender::SenderWord;
use sync_replica::instance::open::{OpenScope, TabId};
use sync_replica::instance::sender::ServerAsk;
use sync_replica::instance::value::Instance;
use sync_replica::limits::Limits;
use sync_replica::model::device_meta::ForkGuard;
use sync_replica::model::replica_meta::Binding;
use sync_replica::outcome::{Decided, Next, Outbound};
use sync_replica::puller::pull_answer::PullAnswer;
use sync_replica::queries::binding::BindingQuery;
use sync_replica::queries::freshness::FreshnessQuery;
use sync_replica::queries::pulled::PulledQuery;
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
    answer_as(host, "John Doe", "ep-1", pages, mono)
}

// The same for whoever the server took the device for, under the epoch it is in. A replica of another epoch is given a new id.
fn answer_as(
    host: &mut MemoryHost<'_>,
    account: &str,
    epoch: &str,
    pages: &[String],
    mono: u64,
) -> Decided {
    let step = json(&format!(
        r#"{{"response":{{"status":200,"body":{{"as":"{account}","epoch":"{epoch}","serverTime":5000,"pages":[{}]}}}}}}"#,
        pages.join(",")
    ));
    let half = [128, 0, 0, 0, 0, 0, 0, 0];
    let replica = [ReplicaId::new("rp_000000000000000000000000000000b2").unwrap()];
    // The test's one tab keeps its actor through it.
    let renewed = [starting_actor()];
    loop {
        let tab = starting_actor();
        let call = StepCall::pull_response(&step, tab, at(mono), &replica, &renewed, &half);
        let decided = host.decide_step(&call, None).unwrap();
        if !decided.next().again() {
            return decided;
        }
    }
}

fn binding(host: &MemoryHost<'_>) -> Binding {
    let binding = host.read(&Query::Binding(BindingQuery)).unwrap();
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

// The server's time is told of a scope for as long as its socket tells of it: not before the scope is followed or was read once, nor once the device's clock has jumped, nor while it is in doubt, nor after the socket has closed.
#[test]
fn a_scope_is_live_while_the_socket_tells_of_it_and_the_clock_stands() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = started(&probe, &johns(""));
    let fresh = |host: &MemoryHost<'_>, moment: ClockReading| {
        let own = ScopeRef::new("self/probe").unwrap();
        let asked = StepCall::freshness(&own, starting_actor(), moment);
        host.query(&asked).unwrap().into_string()
    };
    let unknown = r#"{"serverNow":null,"syncLive":false}"#;

    pull(&mut host, 1);
    open(&mut host, false, 1);
    assert_eq!(fresh(&host, at(1)), unknown);
    answer(&mut host, &[page("self/probe", &[], 1)], 2);
    // The server's clock read 5000 as the answer came, at 5002 by the device's.
    assert_eq!(
        fresh(&host, at(100)),
        r#"{"serverNow":5098,"syncLive":true}"#
    );
    let jumped = ClockReading::new(65_000, 100, "first boot");
    assert_eq!(fresh(&host, jumped), unknown);

    // The server says it is no more, so tells of it no longer, though its rows are here.
    frame(&mut host, &ending("gone", "self/probe"), 101);
    assert_eq!(fresh(&host, at(101)), unknown);
    pull(&mut host, 601);
    answer(&mut host, &[page("self/probe", &[], 1)], 602);
    assert_ne!(fresh(&host, at(603)), unknown);

    host.hear(&Heard::Live(LiveWord::Ended { moment: at(604) }));
    assert_eq!(fresh(&host, at(605)), unknown);
}

// The answer to a pull was on its way as the device's clock was set, so it says nothing of the server's.
#[test]
fn a_scope_whose_answer_straddled_a_jump_of_the_clock_tells_no_time() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let registry = load_probe_registry().unwrap();
    let mut host = started(&probe, &johns(""));
    pull(&mut host, 1);
    let body = format!(
        r#"{{"as":"John Doe","epoch":"ep-1","serverTime":5000,"pages":[{}]}}"#,
        page("self/probe", &[], 1)
    );
    let set = |mono: u64| ClockReading::new(65_000 + mono, mono, "first boot");
    let came = PullAnswer::new(&registry, 200, body.into_bytes(), at(1), set(2));
    loop {
        let taking = PullResponse::new("1", came.clone(), true, host.instance(), set(2));
        let taken = host.decide(&Call::new(Request::PullResponse(Box::new(taking)))).unwrap();
        if !taken.next().again() {
            break;
        }
    }
    let binding = binding(&host);
    let moment = set(3);
    host.hear(&Heard::Live(LiveWord::Opened {
        binding,
        missed: false,
        moment,
    }));

    let own = ScopeRef::new("self/probe").unwrap();
    let asked = StepCall::freshness(&own, starting_actor(), set(4));
    assert_eq!(
        host.query(&asked).unwrap().as_str(),
        r#"{"serverNow":null,"syncLive":false}"#
    );
}

// Another tab signed John out and Jane in, and read her scope of the same name. What John's tab heard of his is not said of hers.
#[test]
fn a_tab_that_followed_one_persons_scope_says_nothing_new_of_anothers() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = started(&probe, &johns(""));
    pull(&mut host, 1);
    answer(&mut host, &[page("self/probe", &[], 1)], 2);
    open(&mut host, false, 3);
    let johns_tab = host.instance();

    let ids = [
        "rp_000000000000000000000000000000a2",
        "rp_000000000000000000000000000000c1",
    ];
    let ids = ids.map(|id| ReplicaId::new(id).unwrap());
    let sign_out = json(r#"{"op":"signOut","choice":"keep"}"#);
    host.request(&StepCall::sign_out(&sign_out, &ids[..1])).unwrap();
    let jane = json(r#"{"account":"Jane Roe","decisions":{"probe":"add"}}"#);
    host.request(&StepCall::sign_in(&jane, &ids[1..])).unwrap();
    host.hear(&Heard::Puller(PullerWord::Wake { moment: at(5) }));
    pull(&mut host, 5);
    let hers = [page("self/probe", &[], 1)];
    answer_as(&mut host, "Jane Roe", "ep-1", &hers, 6);

    let own = ScopeRef::new("self/probe").unwrap();
    let fresh = |tab: Instance| {
        let fresh = FreshnessQuery::new(own.clone(), tab, at(7));
        host.read(&Query::Freshness(fresh)).unwrap().canonical().into_string()
    };
    let pulled = |tab: Instance| {
        let pulled = PulledQuery::new(own.clone(), tab);
        let pulled = host.read(&Query::Pulled(pulled)).unwrap().canonical();
        json(pulled.as_str()).get("pulledSinceStart") == Some(&Json::Bool(true))
    };
    assert_eq!(
        fresh(johns_tab.clone()),
        r#"{"serverNow":null,"syncLive":false}"#
    );
    assert_eq!([pulled(johns_tab), pulled(host.instance())], [false, true]);
}

// A tab whose socket is open says no time once nobody looks at it, nor once another tab paused the replica or began to sign it out, of which it hears by the store alone.
#[test]
fn a_tab_that_still_follows_a_scope_tells_no_time_of_it_once_the_replica_is_paused_or_left() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = started(&probe, &johns(""));
    pull(&mut host, 1);
    answer(&mut host, &[page("self/probe", &[], 1)], 2);
    open(&mut host, false, 3);
    let tab = host.instance();
    let tells = |host: &MemoryHost<'_>, tab: Instance| {
        let own = ScopeRef::new("self/probe").unwrap();
        let fresh = FreshnessQuery::new(own, tab, at(4));
        let fresh = json(host.read(&Query::Freshness(fresh)).unwrap().canonical().as_str());
        fresh.get("syncLive") == Some(&Json::Bool(true))
    };
    assert!(tells(&host, tab.clone()));

    host.hear(&Heard::Presence(PresenceWord::Behind));
    assert!(!tells(&host, host.instance()));

    let begin = json(r#"{"op":"beginSignOut","holder":"second tab"}"#);
    host.request(&StepCall::begin_sign_out(&begin, at(4))).unwrap();
    assert!(!tells(&host, tab.clone()));
    let cancel = json(r#"{"op":"cancelSignOut","holder":"second tab"}"#);
    host.request(&StepCall::cancel_sign_out(&cancel)).unwrap();
    assert!(tells(&host, tab.clone()));

    let paused = change(&[], 2, &[]).replace("John Doe", "Jane Roe");
    assert_eq!(frame(&mut host, &paused, 4).0, "paused");
    assert!(!tells(&host, tab));
}

// The last start read the scope whole. In this one the server first gives a part of it, and then an end nobody believes.
#[test]
fn a_scope_is_whole_since_the_start_only_from_a_page_that_reached_its_head() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let read = Cursor::live("ep-1", Seq::new(1).unwrap(), None).encode();
    let read = format!(
        r#","cursors":{{"self/probe":{{"cursor":"{read}","digest":"{}","booted":true}}}}"#,
        digest(&[])
    );
    let is_new = |host: &MemoryHost<'_>| {
        let own = ScopeRef::new("self/probe").unwrap();
        let pulled = StepCall::pulled(&own, starting_actor());
        let pulled = json(host.query(&pulled).unwrap().as_str());
        pulled.get("pulledSinceStart") == Some(&Json::Bool(true))
    };

    let mut ended = started(&probe, &johns(&read));
    pull(&mut ended, 1);
    let gone = r#"{"scope":"self/probe","kind":"gone"}"#.to_string();
    answer(&mut ended, &[gone], 2);
    assert!(!is_new(&ended));

    let mut halfway = started(&probe, &johns(&read));
    let cards = [card("card0001", "Big task", 2)];
    let whole = page("self/probe", &cards, 2);
    let end = json(&whole).get("cursor").unwrap().as_str().unwrap().to_string();
    let key = CursorKey::new("card", RecordId::named("card0001"));
    let part = Cursor::live("ep-1", Seq::new(2).unwrap(), Some(key)).encode();
    let part = whole.replace(&end, &part).replace(r#""more":false"#, r#""more":true"#);
    pull(&mut halfway, 1);
    answer(&mut halfway, &[part], 2);
    assert!(!is_new(&halfway));

    pull(&mut halfway, 3);
    answer(
        &mut halfway,
        &[page("self/probe", &[], 2).replace(&digest(&[]), &digest(&cards))],
        4,
    );
    assert!(is_new(&halfway));
}

// A tree is new for as long as it is followed: closed and opened again, or ended by the server, it is read anew before it counts as new.
#[test]
fn a_tree_is_whole_since_the_start_for_as_long_as_it_is_followed() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = started(&probe, &johns(""));
    let opened = tree("b_00000001");
    let is_new = |host: &MemoryHost<'_>| {
        let pulled = StepCall::pulled(&opened.scope(), starting_actor());
        let pulled = json(host.query(&pulled).unwrap().as_str());
        pulled.get("pulledSinceStart") == Some(&Json::Bool(true))
    };
    let pages =
        ["self/probe", "tree/b_00000001", "self/overlay/b_00000001"].map(|of| page(of, &[], 1));

    host.request(&StepCall::subscribe(&opened)).unwrap();
    pull(&mut host, 1);
    assert!(!is_new(&host));
    answer(&mut host, &pages, 2);
    assert!(is_new(&host));

    host.request(&StepCall::unsubscribe(&opened, starting_actor())).unwrap();
    pull(&mut host, 3);
    host.request(&StepCall::subscribe(&opened)).unwrap();
    assert!(!is_new(&host));

    pull(&mut host, 4);
    answer(&mut host, &pages[1..], 5);
    assert!(is_new(&host));
    open(&mut host, false, 6);
    assert_eq!(
        frame(&mut host, &ending("gone", "tree/b_00000001"), 7).0,
        "gone"
    );
    assert!(!is_new(&host));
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

// The account's own scope cannot end, so such a word of it is doubted. A change of it that follows shows it is there, and it is followed again at once.
#[test]
fn a_change_of_a_scope_in_doubt_ends_the_doubt() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = started(&probe, &johns(""));
    pull(&mut host, 1);
    answer(&mut host, &[page("self/probe", &[], 1)], 2);
    open(&mut host, false, 3);

    let (doubted, next) = frame(&mut host, &ending("gone", "self/probe"), 4);
    assert_eq!((doubted.as_str(), next.pull()), ("ignored", Some(504)));
    let one = [card("card0001", "First", 2)];
    let (taken, next) = frame(&mut host, &change(&one, 2, &one), 5);

    assert_eq!(taken, "applied");
    assert_eq!(said(&next), ["sub self/probe"]);
    assert_eq!(cards(&host), ["First"]);
}

// The pull that was to settle the doubt had no answer, and a later one a server too busy for it. Each puts the scope's next off by a longer sleep, which an end that is said again meanwhile leaves as it is.
#[test]
fn a_scope_in_doubt_whose_pull_brought_nothing_sleeps_longer() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = started(&probe, &johns(""));
    pull(&mut host, 1);
    answer(&mut host, &[page("self/probe", &[], 1)], 2);
    open(&mut host, false, 3);
    let gone = r#"{"scope":"self/probe","kind":"gone"}"#.to_string();
    let frame_gone = ending("gone", "self/probe");
    assert_eq!(frame(&mut host, &frame_gone, 10).1.pull(), Some(510));
    assert_eq!(asked(&pull(&mut host, 510)), ["self/probe"]);

    let unanswered = PullerWord::Unanswered {
        moment: at(600),
        live: true,
        drawn: [128, 0, 0, 0, 0, 0, 0, 0],
    };
    assert_eq!(host.hear(&Heard::Puller(unanswered)).pull(), Some(1_100));
    assert_eq!(asked(&pull(&mut host, 1_100)), ["self/probe"]);
    let ended = answer(&mut host, std::slice::from_ref(&gone), 1_200);
    assert_eq!(ended.next().pull(), Some(1_600));
    assert_eq!(asked(&pull(&mut host, 1_600)), ["self/probe"]);

    let busy = r#"{"response":{"status":503,"body":{"as":"John Doe","epoch":"ep-1","error":"busy","serverTime":5000}}}"#;
    let half = [128, 0, 0, 0, 0, 0, 0, 0];
    let busy = StepCall::pull_response(&json(busy), starting_actor(), at(1_700), &[], &[], &half);
    let retried = host.decide_step(&busy, None).unwrap().next().pull().unwrap();
    assert_eq!(asked(&pull(&mut host, retried)), ["self/probe"]);
    let ended = answer(&mut host, &[gone], retried);
    assert_eq!((retried, ended.next().pull()), (2_200, Some(3_700)));
}

// It is followed for half a second, and again for one after the socket was closed: neither is long enough to start its sleeps from the shortest.
#[test]
fn the_time_a_socket_was_closed_counts_for_no_scope_that_was_doubted() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = started(&probe, &johns(""));
    pull(&mut host, 1);
    answer(&mut host, &[page("self/probe", &[], 1)], 2);
    open(&mut host, false, 3);
    let gone = ending("gone", "self/probe");
    assert_eq!(frame(&mut host, &gone, 10).1.pull(), Some(510));
    pull(&mut host, 510);
    answer(&mut host, &[page("self/probe", &[], 1)], 510);

    let moment = at(1_000);
    host.hear(&Heard::Live(LiveWord::Closed { moment }));
    open(&mut host, false, 40_000);
    let (_, next) = frame(&mut host, &gone, 41_000);

    assert_eq!(next.pull(), Some(42_000));
}

// Another tab over the same store heard that the tree ended, and this one, which followed it too, hears a late change of it.
#[test]
fn a_change_of_a_tree_another_tab_saw_end_brings_nothing_back() {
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

    let this_tab = host.instance();
    frame(&mut host, &ending("gone", "tree/b_00000001"), 4);
    let ended = host.query(&StepCall::device()).unwrap();
    let late = change(&[], 2, &[]).replace("self/probe", "tree/b_00000001");
    let late = Frame::new("1", late.into_bytes(), None, this_tab, at(5));
    let decided = host.decide(&Call::new(Request::Frame(Box::new(late)))).unwrap();

    assert_eq!(
        decided.answer().unwrap().canonical().as_str(),
        r#""outside""#
    );
    assert_eq!(decided.next().pull(), Some(300_002));
    assert_eq!(host.query(&StepCall::device()).unwrap(), ended);
}

// A socket may still tell of a tree this tab has closed. Its end is no word on a tree nobody has open.
#[test]
fn a_message_of_a_tree_outside_the_set_says_nothing() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = started(&probe, &johns(""));
    pull(&mut host, 1);
    answer(&mut host, &[page("self/probe", &[], 1)], 2);
    open(&mut host, false, 3);
    let before = host.query(&StepCall::device()).unwrap();

    let (taken, next) = frame(&mut host, &ending("gone", "tree/b_00000001"), 4);

    assert_eq!((taken.as_str(), next.pull()), ("outside", Some(300_002)));
    assert_eq!(host.query(&StepCall::device()).unwrap(), before);
}

// A tree made on another device is known here by its record, which the socket brings.
#[test]
fn a_tree_whose_record_the_socket_brings_is_pulled_at_once() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = started(&probe, &johns(""));
    pull(&mut host, 1);
    answer(&mut host, &[page("self/probe", &[], 1)], 2);
    open(&mut host, false, 3);

    let board = r#"{"born":"1000:0:r_cccccccccccc","f":{"title":["Board","1000:0:r_cccccccccccc"]},"id":"b_00000001",
        "life":["alive","1000:0:r_cccccccccccc"],"rc":1000,"ru":1000,"seq":2,"t":"board"}"#;
    let board = [board.to_string()];
    let (taken, next) = frame(&mut host, &change(&board, 2, &board), 4);

    assert_eq!(taken, "applied");
    assert!(next.pull().is_some_and(|due| due <= 4));
    assert_eq!(
        asked(&pull(&mut host, 4)),
        ["tree/b_00000001", "self/overlay/b_00000001"]
    );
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

    let moment = at(23);
    let back = host.hear(&Heard::Presence(PresenceWord::Front { moment }));
    assert_eq!((back.pull(), back.live()), (Some(23), true));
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
    let (taken, _) = frame_under(&mut host, nobody.clone(), late, 4);
    assert_eq!(taken, "outside");

    let moment = at(5);
    host.hear(&Heard::Puller(PullerWord::Wake { moment }));
    let pulled = pull(&mut host, 5);
    assert_eq!(
        asked(&pulled),
        ["self/probe", "tree/b_00000001", "self/overlay/b_00000001"]
    );
    assert_eq!(said(pulled.next()), Vec::<String>::new());
    assert!(!pulled.next().live());

    // Read whole, his scopes are followed over a socket of his own and not over this one.
    let pages = ["self/probe", "tree/b_00000001", "self/overlay/b_00000001"];
    let read = answer(&mut host, &pages.map(|scope| page(scope, &[], 1)), 5);
    assert_eq!(said(read.next()), Vec::<String>::new());
    assert!(!read.next().live());

    // One asked for before he signed in opens only now, and is to be closed like the first.
    let moment = at(6);
    assert!(host.hear(&Heard::Live(LiveWord::Closed { moment })).live());
    let late = host.hear(&Heard::Live(LiveWord::Opened {
        binding: nobody,
        missed: false,
        moment: at(6),
    }));
    assert_eq!((said(&late), late.live()), (Vec::new(), false));

    let moment = at(6);
    assert!(host.hear(&Heard::Live(LiveWord::Closed { moment })).live());
    assert_eq!(
        said(&open(&mut host, false, 7)),
        ["sub self/probe tree/b_00000001 self/overlay/b_00000001"]
    );
}

// What was doubted of John's own scope says nothing of Jane's, which has the same name.
#[test]
fn a_doubt_does_not_outlive_the_person_it_was_of() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = started(&probe, &johns(""));
    pull(&mut host, 1);
    answer(&mut host, &[page("self/probe", &[], 1)], 2);
    open(&mut host, false, 3);
    let (doubted, _) = frame(&mut host, &ending("gone", "self/probe"), 4);
    assert_eq!(doubted, "ignored");

    let ids = [
        "rp_000000000000000000000000000000a2",
        "rp_000000000000000000000000000000c1",
    ];
    let ids = ids.map(|id| ReplicaId::new(id).unwrap());
    host.request(&StepCall::sign_out(
        &json(r#"{"op":"signOut","choice":"keep"}"#),
        &ids[..1],
    ))
    .unwrap();
    let jane = json(r#"{"account":"Jane Roe","decisions":{"probe":"add"}}"#);
    host.request(&StepCall::sign_in(&jane, &ids[1..])).unwrap();
    let moment = at(5);
    host.hear(&Heard::Puller(PullerWord::Wake { moment }));

    assert_eq!(asked(&pull(&mut host, 5)), ["self/probe"]);
    answer_as(
        &mut host,
        "Jane Roe",
        "ep-1",
        &[page("self/probe", &[], 1)],
        6,
    );
    host.hear(&Heard::Live(LiveWord::Closed { moment: at(7) }));
    open(&mut host, false, 7);

    let gone = ending("gone", "self/probe").replace("John Doe", "Jane Roe");
    assert_eq!(frame(&mut host, &gone, 8).1.pull(), Some(508));
}

// The server tells the end of the account's own scope twice, and as the page of a pull too. The first word begins the doubt, and each leaves one pull to come.
#[test]
fn an_end_nobody_believes_is_doubted_once_whichever_way_it_comes() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = started(&probe, &johns(""));
    pull(&mut host, 1);
    let page = r#"{"scope":"self/probe","kind":"gone"}"#.to_string();

    let by_page = answer(&mut host, &[page], 2);
    assert_eq!(by_page.next().pull(), Some(502));
    let opened = open(&mut host, false, 3);
    assert_eq!(said(&opened), Vec::<String>::new());
    let (_, by_frame) = frame(&mut host, &ending("gone", "self/probe"), 100);
    assert_eq!(by_frame.pull(), Some(502));
}

// A tree is in doubt, and then its record says it was deleted. Nothing asks for it any more.
#[test]
fn a_tree_in_doubt_whose_record_died_is_not_pulled() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = started(&probe, &johns(""));
    let board = |life: &str, seq: u64| {
        format!(
            r#"{{"born":"1000:0:r_cccccccccccc","id":"b_00000001","life":["{life}","{seq}000:0:r_cccccccccccc"],"rc":1000,"ru":1000,"seq":{seq},"t":"board"}}"#
        )
    };
    pull(&mut host, 1);
    answer(&mut host, &[page("self/probe", &[board("alive", 1)], 1)], 2);
    pull(&mut host, 3);
    let both = ["tree/b_00000001", "self/overlay/b_00000001"];
    answer(&mut host, &both.map(|scope| page(scope, &[], 1)), 4);
    open(&mut host, false, 5);

    let not_found = ending("not-found", "tree/b_00000001");
    assert_eq!(frame(&mut host, &not_found, 100).1.pull(), Some(600));
    let dead = [board("dead", 2)];
    frame(&mut host, &change(&dead, 2, &dead), 200);

    assert_eq!(asked(&pull(&mut host, 200)), Vec::<String>::new());
    assert_eq!(asked(&pull(&mut host, 600)), Vec::<String>::new());
}

// Closing a tree leaves nothing to pull, and still asks for a run of the puller, which has the socket let go of it.
#[test]
fn a_tree_that_is_closed_is_let_go_of_by_the_socket_with_the_next_run() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = started(&probe, &johns(""));
    host.request(&StepCall::subscribe(&tree("b_00000001"))).unwrap();
    pull(&mut host, 1);
    let scopes = ["self/probe", "tree/b_00000001", "self/overlay/b_00000001"];
    answer(&mut host, &scopes.map(|scope| page(scope, &[], 1)), 2);
    open(&mut host, false, 3);

    let close = StepCall::unsubscribe(&tree("b_00000001"), starting_actor());
    let closed = host.decide_step(&close, None).unwrap();
    assert!(closed.next().pull().is_some_and(|due| due <= 3));
    let run = pull(&mut host, 3);

    assert_eq!(asked(&run), Vec::<String>::new());
    assert_eq!(
        said(run.next()),
        ["unsub tree/b_00000001 self/overlay/b_00000001"]
    );
}

// John's delete of one tree can still be undone, and so can his revival of another he deleted. Neither tree is given up on the server's word while its record lives on either side of what is held.
#[test]
fn a_tree_whose_record_is_alive_on_one_side_of_a_held_change_does_not_end() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = started(&probe, &johns(""));
    for id in ["b_00000001", "b_00000002"] {
        host.request(&StepCall::subscribe(&tree(id))).unwrap();
    }
    let boards = ["b_00000001", "b_00000002"].map(|id| {
        format!(
            r#"{{"born":"1000:0:r_cccccccccccc","id":"{id}","life":["alive","1000:0:r_cccccccccccc"],"rc":1000,"ru":1000,"seq":1,"t":"board"}}"#
        )
    });
    pull(&mut host, 1);
    answer(&mut host, &[page("self/probe", &boards, 1)], 2);

    let changes = [
        r#""opts":{"hold":true},"changes":[{"op":"delete","t":"board","id":"b_00000001"}]"#,
        r#""opts":{},"changes":[{"op":"delete","t":"board","id":"b_00000002"}]"#,
        r#""opts":{"hold":true},"changes":[{"op":"revive","t":"board","id":"b_00000002"}]"#,
    ];
    for (order, change) in changes.iter().enumerate() {
        let step = json(&format!(
            r#"{{"op":"commit","scope":"self/probe",{change}}}"#
        ));
        let binding = host.query(&StepCall::binding()).unwrap();
        let binding = json(binding.as_str());
        let minted = [GestureId::new(&format!("g{order}"))];
        let commit = StepCall::commit(&step, &binding, starting_actor(), at(2), &minted, &[]);
        host.request(&commit).unwrap();
    }

    let trees = asked(&pull(&mut host, 3));
    answer(
        &mut host,
        &trees.iter().map(|scope| page(scope, &[], 1)).collect::<Vec<String>>(),
        4,
    );
    open(&mut host, false, 5);

    let words = ["tree/b_00000001", "tree/b_00000002"].map(|scope| ending("not-found", scope));
    let taken = words.map(|word| frame(&mut host, &word, 6).0);

    assert_eq!(taken, ["ignored", "ignored"]);
}

// The device holds one of the two cards the second change wrote. The third does not follow on what it holds.
#[test]
fn a_change_over_a_half_read_one_is_left_to_a_pull() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = started(&probe, &johns(""));
    let cards_there = ["card0001", "card0002", "card0003"].map(|id| card(id, "Big task", 2));
    let whole = page("self/probe", &cards_there[..1], 2);
    let end = json(&whole).get("cursor").unwrap().as_str().unwrap().to_string();
    let key = CursorKey::new("card", RecordId::named("card0001"));
    let halfway = Cursor::live("ep-1", Seq::new(2).unwrap(), Some(key)).encode();
    pull(&mut host, 1);
    answer(&mut host, &[whole.replace(&end, &halfway)], 2);
    open(&mut host, false, 3);

    let (taken, _) = frame(&mut host, &change(&cards_there[2..], 3, &cards_there), 4);

    assert_eq!(taken, "pull");
    assert_eq!(cards(&host), ["Big task"]);
}

// The server would end a tree it holds no record of.
#[test]
fn a_tree_whose_record_is_still_to_be_sent_is_not_followed() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let queued = r#","outbox":[{"localId":"g1/0","gestureId":"g1","lineage":"John Doe","scope":"self/probe","state":"ready",
        "commitOrder":1,"releaseAt":0,"stamp":"1000:0:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","gestureId":"g1",
        "d":[{"t":"board","id":"b_00000001","born":"1000:0:r_aaaaaaaaaaaa","life":["alive","1000:0:r_aaaaaaaaaaaa"]}]}}]"#;
    let mut host = started(&probe, &johns(queued));

    assert_eq!(asked(&pull(&mut host, 1)), ["self/probe"]);
    answer(&mut host, &[page("self/probe", &[], 1)], 2);

    assert_eq!(said(&open(&mut host, false, 3)), ["sub self/probe"]);
}

// The address answers for another product's registry: nothing is asked of it, over a socket neither.
#[test]
fn a_replica_whose_server_serves_another_registry_keeps_no_socket() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = started(&probe, &johns(""));
    pull(&mut host, 1);
    answer(&mut host, &[page("self/probe", &[], 1)], 2);
    assert!(open(&mut host, false, 3).live());

    let another = r#"{"as":"John Doe","epoch":"ep-1","minSchema":1,"registry":"another","schema":1,"serverTime":5000}"#;
    let step = json(&format!(
        r#"{{"response":{{"status":200,"body":{another}}}}}"#
    ));
    let hello = StepCall::hello(&step, starting_actor(), &at(4), &[0; 8]);
    let stopped = host.decide_step(&hello, None).unwrap();

    assert!(!stopped.next().live());
}

// A push had no answer, and its next is some way off. Somebody who comes to the app does not wait for it.
#[test]
fn a_return_to_the_front_asks_the_server_for_the_push_at_once() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = started(&probe, &johns(""));
    let unanswered = SenderWord::Unanswered {
        moment: at(100),
        live: false,
        drawn: [128, 0, 0, 0, 0, 0, 0, 0],
    };
    assert_eq!(
        host.hear(&Heard::Sender(unanswered)).ask(),
        Some(ServerAsk::Push { at: 600 })
    );

    host.hear(&Heard::Presence(PresenceWord::Behind));
    let back = host.hear(&Heard::Presence(PresenceWord::Front { moment: at(200) }));

    assert_eq!(back.ask(), Some(ServerAsk::Push { at: 200 }));
}

// The server was restored, which a pull tells: the replica has another id from then on, and the socket was opened under the one before. What was doubted before says nothing of the restored scope.
#[test]
fn a_socket_and_a_doubt_do_not_outlive_a_restored_server() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = started(&probe, &johns(""));
    pull(&mut host, 1);
    answer(&mut host, &[page("self/probe", &[], 1)], 2);
    open(&mut host, false, 3);
    let gone = ending("gone", "self/probe");
    assert_eq!(frame(&mut host, &gone, 4).1.pull(), Some(504));
    pull(&mut host, 504);

    let anew = Cursor::live("ep-2", Seq::new(1).unwrap(), None).encode();
    let page = page("self/probe", &[], 1);
    let before = json(&page).get("cursor").unwrap().as_str().unwrap().to_string();
    let anew = [page.replace(&before, &anew)];
    let renewed = answer_as(&mut host, "John Doe", "ep-2", &anew, 505);
    assert_eq!(
        (said(renewed.next()), renewed.next().live()),
        (Vec::new(), false)
    );

    pull(&mut host, 506);
    answer_as(&mut host, "John Doe", "ep-2", &anew, 507);
    let moment = at(600);
    assert!(host.hear(&Heard::Live(LiveWord::Closed { moment })).live());
    assert_eq!(said(&open(&mut host, false, 600)), ["sub self/probe"]);
    assert_eq!(frame(&mut host, &gone, 700).1.pull(), Some(1_200));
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

    let ended = host.hear(&Heard::Live(LiveWord::Ended { moment: at(5) }));
    assert_eq!((ended.pull(), ended.live()), (None, false));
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
