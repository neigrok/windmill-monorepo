use std::collections::BTreeSet;
use std::future::poll_fn;
use std::hint;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::Poll;
use std::time::{Duration, Instant};

use sync_core::limits::LIVE_QUEUE_BYTES;
use sync_probe::tables::ProbeTables;
use sync_server::live::hub::LiveLimits;
use sync_server::live::outbox::CloseReason;
use sync_server::ports::principal::SessionId;
use sync_server::ports::store::Store;

use crate::database::with_database;
use crate::{Connection, LiveServer, Race};

// Jane asks for John's open tree while he renames it, then closes it. She ends without it, told so once, and
// hears no change but the one made while it was open.
async fn a_tree_closes_under_a_sub<S>(server: &Arc<LiveServer<S>>, rounds: u32)
where
    S: Store<ProductStorage: ProbeTables> + 'static,
{
    let mut race = Race::new();
    let mut seen = BTreeSet::new();
    server.create_tree("John Doe", "b_20000000").await;

    for _ in 0..rounds {
        server.show_tree("John Doe", "b_20000000", "public").await;
        let mut jane = server.connect("Jane Doe").await;

        let john = Arc::clone(server);
        let closes = async move {
            let renamed = john.rename_tree("John Doe", "b_20000000", "Big task").await;
            john.show_tree("John Doe", "b_20000000", "private").await;
            renamed
        };
        let scopes = ["tree/b_20000000".to_string()];
        let (renamed, ()) = race.run(closes, jane.follow(server.store(), &scopes)).await;

        let frames = jane.drain();
        let change = format!("change tree/b_20000000 {renamed}");
        let ended = "not-found tree/b_20000000".to_string();
        assert!(
            [vec![ended.clone()], vec![change, ended]].contains(&frames),
            "{frames:?}"
        );
        assert_eq!(server.hub().metrics().subscriptions(), 0);
        seen.insert(frames.len());
    }
    assert_eq!(seen, BTreeSet::from([1, 2]), "both orders are met");
}

// John and Jane ask for his open tree and their overlays of it while he renames it, then deletes it. He is
// told it is gone and she that there is none, each scope once, whatever else they heard before. The tree's
// end comes first only to one whose `sub` was answered for the overlay before the death and for the tree after.
async fn a_tree_dies_under_a_sub<S>(server: &Arc<LiveServer<S>>, rounds: u32)
where
    S: Store<ProductStorage: ProbeTables> + 'static,
{
    let mut race = Race::new();
    let mut seen = BTreeSet::new();

    for round in 0..rounds {
        let tree = format!("b_{round:08x}");
        server.create_tree("John Doe", &tree).await;
        server.show_tree("John Doe", &tree, "public").await;
        for name in ["Jane Doe", "John Doe"] {
            server.mark_tree(name, &tree).await;
        }
        let mut john = server.connect("John Doe").await;
        let mut jane = server.connect("Jane Doe").await;

        let owner = Arc::clone(server);
        let dying = tree.clone();
        let dies = async move {
            let renamed = owner.rename_tree("John Doe", &dying, "Big task").await;
            owner.kill_tree("John Doe", &dying).await;
            renamed
        };
        let scopes = [format!("self/overlay/{tree}"), format!("tree/{tree}")];
        let asks = async {
            john.follow(server.store(), &scopes).await;
            jane.follow(server.store(), &scopes).await;
        };
        let (renamed, ()) = race.run(dies, asks).await;

        let change = format!("change tree/{tree} {renamed}");
        for (connection, op) in [(&mut john, "gone"), (&mut jane, "not-found")] {
            let frames = connection.drain();
            let ended = vec![
                format!("{op} self/overlay/{tree}"),
                format!("{op} tree/{tree}"),
            ];
            let heard = vec![change.clone(), ended[0].clone(), ended[1].clone()];
            let halfway = vec![ended[1].clone(), ended[0].clone()];
            assert!([ended, heard, halfway].contains(&frames), "{frames:?}");
            seen.insert((op, frames.len()));
        }
        assert_eq!(server.hub().metrics().subscriptions(), 0);
    }
    let both = [("gone", 2), ("gone", 3), ("not-found", 2), ("not-found", 3)];
    assert_eq!(seen, BTreeSet::from(both), "both orders are met");
}

// John and Jane ask for a tree while he creates it. Whoever is not told there is none follows it, so hears
// its first change; Jane never is, for it is private.
async fn a_tree_is_created_under_a_sub<S>(server: &Arc<LiveServer<S>>, rounds: u32)
where
    S: Store<ProductStorage: ProbeTables> + 'static,
{
    let mut race = Race::new();
    let mut seen = BTreeSet::new();

    for round in 0..rounds {
        let tree = format!("b_1{round:07x}");
        let mut john = server.connect("John Doe").await;
        let mut jane = server.connect("Jane Doe").await;

        let owner = Arc::clone(server);
        let created = tree.clone();
        let creates = async move { owner.create_tree("John Doe", &created).await };
        let scopes = [format!("tree/{tree}")];
        let asks = async {
            john.follow(server.store(), &scopes).await;
            jane.follow(server.store(), &scopes).await;
        };
        race.run(creates, asks).await;
        server.rename_tree("John Doe", &tree, "Big task").await;

        let frames = john.drain();
        let absent = format!("not-found tree/{tree}");
        let change = format!("change tree/{tree} 1");
        assert!(
            [vec![absent.clone()], vec![change]].contains(&frames),
            "{frames:?}"
        );
        seen.insert(frames == [absent.clone()]);
        assert_eq!(jane.drain(), [absent]);
    }
    assert_eq!(seen, BTreeSet::from([false, true]), "both orders are met");
}

// John commits into a queue of two frames that his socket reads slower, from later each round. It hears each
// change in turn, from the first one, until it closes, and nothing after that.
async fn a_queue_overflows_under_its_reader<S>(server: &Arc<LiveServer<S>>, rounds: u32)
where
    S: Store<ProductStorage: ProbeTables> + 'static,
{
    let mut race = Race::new();
    let mut heard = BTreeSet::new();

    for _ in 0..rounds {
        let mut john = server.connect("John Doe").await;
        john.follow(server.store(), &["self/probe".to_string()]).await;
        let committed = Arc::new(AtomicBool::new(false));

        let owner = Arc::clone(server);
        let finished = Arc::clone(&committed);
        let commits = async move {
            let first = owner.score_day("2001-01-01").await;
            for _ in 1..6 {
                owner.score_day("2001-01-01").await;
            }
            finished.store(true, Ordering::SeqCst);
            first
        };
        let pace = race.took() / 4;
        let reads = async { john.read_until(&committed, pace) };
        let (first, mut frames) = race.run(commits, reads).await;

        let closes = frames.pop_if(|frame| frame == "slow-reader").is_some();
        let expected: Vec<String> =
            (first..).take(frames.len()).map(|seq| format!("change self/probe {seq}")).collect();
        assert_eq!(frames, expected);
        assert!(
            closes || frames.len() == 6,
            "a socket stays open and hears {frames:?}"
        );
        assert_eq!(john.read_until(&committed, pace).is_empty(), !closes);
        heard.insert((closes, frames.len()));

        drop(john);
        let metrics = server.hub().metrics();
        assert_eq!((metrics.sockets(), metrics.subscriptions()), (0, 0));
    }
    assert!(
        heard.len() > 2,
        "a queue fills at any time of its reading: {heard:?}"
    );
}

// John's session is revoked while he commits and his socket reads and asks. Once the revocation returned,
// the socket gives no frame, whoever is in the middle of sending it one.
async fn a_session_is_revoked_under_its_socket<S>(server: &Arc<LiveServer<S>>, rounds: u32)
where
    S: Store<ProductStorage: ProbeTables> + 'static,
{
    let mut race = Race::new();
    let mut heard = BTreeSet::new();

    for _ in 0..rounds {
        let mut john = server.connect("John Doe").await;
        john.follow(server.store(), &["self/probe".to_string()]).await;
        let revoked = Arc::new(AtomicBool::new(false));

        let reads = Arc::clone(&revoked);
        let Connection {
            mut inbox,
            subscriber,
            mut outbox,
        } = john;
        let reader = tokio::task::spawn_blocking(move || {
            let mut frames = Vec::new();
            loop {
                let is_revoked = reads.load(Ordering::SeqCst);
                match outbox.take() {
                    Ok(None) => assert!(!is_revoked, "a revoked socket is open"),
                    Ok(Some(_)) => {
                        assert!(!is_revoked, "a revoked socket sends");
                        frames.push(1);
                    }
                    Err(reason) => {
                        assert_eq!(reason, CloseReason::SessionRevoked);
                        return frames.len();
                    }
                }
            }
        });

        let owner = Arc::clone(server);
        let commits = async move {
            for _ in 0..3 {
                owner.score_day("2001-01-01").await;
            }
        };
        let revokes = async {
            server.hub().revoke(&SessionId::new("John-Doe"));
            revoked.store(true, Ordering::SeqCst);
        };
        race.run(commits, revokes).await;
        heard.insert(reader.await.unwrap());

        inbox.receive(br#"{"op":"sub","scopes":["self/absent"]}"#);
        let running = subscriber.unwrap().carry_out_next(server.store()).await;
        assert!(running.is_none(), "a revoked socket carries out a request");
        let metrics = server.hub().metrics();
        assert_eq!((metrics.sockets(), metrics.subscriptions()), (0, 0));
    }
    assert!(
        heard.len() > 1,
        "a revocation lands between the changes: {heard:?}"
    );
}

// John's session is revoked while his socket's door writes to him, or reads from him every other round, from
// later in the poll each round. Once the revocation returned, no poll of the connection is under way and none
// begins: a read flushes what a write left.
async fn a_session_is_revoked_under_a_poll_of_its_connection<S>(
    server: &Arc<LiveServer<S>>,
    rounds: u64,
) where
    S: Store<ProductStorage: ProbeTables> + 'static,
{
    for round in 0..rounds {
        let mut john = server.connect("John Doe").await;
        let is_begun = Arc::new(AtomicBool::new(false));
        let is_revoked = Arc::new(AtomicBool::new(false));

        let begins = Arc::clone(&is_begun);
        let revoked = Arc::clone(&is_revoked);
        let poll = poll_fn(move |context| {
            let was_revoked = revoked.load(Ordering::SeqCst);
            begins.store(true, Ordering::SeqCst);
            Race::spin(Instant::now() + Duration::from_micros(5));
            let is_late = was_revoked || revoked.load(Ordering::SeqCst);
            assert!(
                !is_late,
                "a connection is polled after its session is revoked"
            );

            context.waker().wake_by_ref();
            Poll::<()>::Pending
        });
        let polled = match round % 2 {
            0 => tokio::spawn(async move { john.outbox.while_open(poll).await }),
            _ => tokio::spawn(async move { john.inbox.while_open(poll).await }),
        };

        while !is_begun.load(Ordering::SeqCst) {
            hint::spin_loop();
        }
        Race::spin(Instant::now() + Duration::from_micros(round % 16));
        server.hub().revoke(&SessionId::new("John-Doe"));
        is_revoked.store(true, Ordering::SeqCst);

        assert_eq!(polled.await.unwrap(), Err(CloseReason::SessionRevoked));
    }
}

// Two of John's requests commit into one scope at once. His socket hears every change of both, each seq one
// after the last.
async fn two_requests_commit_into_one_scope<S>(server: &Arc<LiveServer<S>>, rounds: u32)
where
    S: Store<ProductStorage: ProbeTables> + 'static,
{
    let mut race = Race::new();
    let mut john = server.connect("John Doe").await;
    john.follow(server.store(), &["self/probe".to_string()]).await;

    for _ in 0..rounds {
        let commits = |day: &'static str| {
            let owner = Arc::clone(server);
            async move {
                let mut seqs = Vec::new();
                for _ in 0..4 {
                    seqs.push(owner.score_day(day).await);
                }
                seqs
            }
        };
        let (firsts, seconds) = race.run(commits("2001-01-01"), commits("2002-02-02")).await;

        let first = firsts[0].min(seconds[0]);
        let mut committed = [firsts, seconds].concat();
        committed.sort_unstable();
        assert_eq!(committed, (first..first + 8).collect::<Vec<u64>>());

        let changes: Vec<String> =
            committed.iter().map(|seq| format!("change self/probe {seq}")).collect();
        assert_eq!(john.drain(), changes);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_sub_racing_a_tree_that_closes_ends_without_it() {
    a_tree_closes_under_a_sub(&Arc::new(LiveServer::in_memory(LiveLimits::new())), 1_000).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_sub_racing_a_death_is_told_of_it_once_per_scope() {
    a_tree_dies_under_a_sub(&Arc::new(LiveServer::in_memory(LiveLimits::new())), 500).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_sub_racing_a_creation_is_refused_or_hears_the_trees_first_change() {
    a_tree_is_created_under_a_sub(&Arc::new(LiveServer::in_memory(LiveLimits::new())), 1_000).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_publication_racing_a_close_sends_nothing_after_it() {
    let limits = LiveLimits::new().with_queue(2, LIVE_QUEUE_BYTES);
    a_queue_overflows_under_its_reader(&Arc::new(LiveServer::in_memory(limits)), 500).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_publication_racing_a_revocation_sends_nothing_once_it_returned() {
    a_session_is_revoked_under_its_socket(&Arc::new(LiveServer::in_memory(LiveLimits::new())), 500)
        .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_read_or_a_write_racing_a_revocation_is_not_polled_once_it_returned() {
    let server = Arc::new(LiveServer::in_memory(LiveLimits::new()));
    a_session_is_revoked_under_a_poll_of_its_connection(&server, 1_000).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn two_commits_racing_into_one_scope_are_heard_in_the_order_of_their_seqs() {
    two_requests_commit_into_one_scope(&Arc::new(LiveServer::in_memory(LiveLimits::new())), 500)
        .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn every_race_of_a_live_socket_ends_over_postgres_as_it_does_in_memory() {
    with_database("live_races", async |options, _| {
        let server = Arc::new(LiveServer::in_postgres(options, LiveLimits::new()).await);

        a_tree_closes_under_a_sub(&server, 100).await;
        a_tree_dies_under_a_sub(&server, 60).await;
        a_tree_is_created_under_a_sub(&server, 100).await;
        a_session_is_revoked_under_its_socket(&server, 60).await;
        two_requests_commit_into_one_scope(&server, 60).await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_publication_racing_a_close_sends_nothing_after_it_over_postgres() {
    with_database("live_close", async |options, _| {
        let limits = LiveLimits::new().with_queue(2, LIVE_QUEUE_BYTES);
        let server = Arc::new(LiveServer::in_postgres(options, limits).await);

        a_queue_overflows_under_its_reader(&server, 60).await;
    })
    .await;
}
