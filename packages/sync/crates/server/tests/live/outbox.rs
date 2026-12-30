use std::future::{self, poll_fn};
use std::net::Ipv4Addr;
use std::ops::Range;
use std::pin::pin;
use std::slice;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::task::Poll;
use std::thread;
use std::time::Duration;

use sync_core::clock::EpochMs;
use sync_core::id::{AccountId, ProductName, ScopeKey, TreeId};
use sync_core::limits::ByteCount;
use sync_core::seq::Seq;
use sync_memory::credentials::MemoryCredentials;
use sync_probe::binding::ProbeBinding;
use sync_server::actions::open_live::{OpenLive, Upgrade};
use sync_server::client::{Client, ClientAddress};
use sync_server::envelope::Received;
use sync_server::live::hub::{LiveHub, LiveLimits};
use sync_server::live::inbox::Inbox;
use sync_server::live::outbox::{CloseReason, Outbox};
use sync_server::live::subscriber::Subscriber;
use sync_server::ports::clock::Clock;
use sync_server::ports::principal::{Principal, Session, SessionId, Sessions};
use sync_server::ports::product::NothingElsewhere;
use sync_server::ports::publisher::{Frame, Publisher};
use sync_server::ports::store::{Epoch, ScopeHead};
use tokio::runtime::Handle;
use tokio::time::{self, Instant};

use crate::world::{Paused, PausedStore};

// The wall as tokio's clock moves it, from 0.
struct TokioWall(Instant);

impl Clock for TokioWall {
    fn now(&self) -> EpochMs {
        EpochMs::new(self.0.elapsed().as_millis().try_into().unwrap()).unwrap()
    }
}

// A person's phone live on a hub, John Doe's on one of its own, its session expiring at 60 000.
struct Phone {
    hub: Arc<LiveHub>,
    store: Arc<PausedStore>,
    inbox: Inbox,
    subscriber: Subscriber,
    outbox: Outbox,
}

impl Phone {
    async fn new() -> Self {
        let hub = LiveHub::new(Arc::new(TokioWall(Instant::now())));
        let store = PausedStore::new(Arc::clone(ProbeBinding::new().unwrap().registry()));
        Self::of("John Doe", Arc::new(hub), Arc::new(store)).await
    }

    async fn of(name: &str, hub: Arc<LiveHub>, store: Arc<PausedStore>) -> Self {
        let expires_at = EpochMs::new(60_000).unwrap();
        let account = AccountId::new(name).unwrap();
        let session = Session::new(SessionId::new("phone"), account, expires_at);
        let credentials = MemoryCredentials::new(Arc::new(TokioWall(Instant::now())));
        let credentials = credentials.with_session("a-phone", session);

        let headers = [("Authorization", b"Bearer a-phone".as_slice())];
        let received = Received::new(Some("6"), &headers, &[]);
        let nearby = ClientAddress::new(Ipv4Addr::new(192, 0, 2, 10).into());
        let open_live = OpenLive::new(&*store, &credentials, &hub);
        let opened = open_live.run(&received, nearby, EpochMs::ZERO).await;
        let Ok(Upgrade::Open(inbox, subscriber, outbox)) = opened else {
            panic!("{name}'s phone is signed in");
        };

        Self {
            hub,
            store,
            inbox,
            subscriber,
            outbox,
        }
    }

    fn change(seq: u64) -> Frame {
        Self::change_of("John Doe", seq)
    }

    fn change_of(name: &str, seq: u64) -> Frame {
        let account = AccountId::new(name).unwrap();
        let probe = ScopeHead::product(account, ProductName::new("probe").unwrap());
        Frame::Change {
            head: probe.with_seq(Seq::new(seq).unwrap()),
            epoch: Epoch::new("Epoch one").unwrap(),
            rows: None,
        }
    }

    fn sub(trees: Range<u32>) -> String {
        let scopes: Vec<String> = trees.map(|tree| format!(r#""tree/b_{tree:08}""#)).collect();
        format!(r#"{{"op":"sub","scopes":[{}]}}"#, scopes.join(","))
    }
}

#[tokio::test(start_paused = true)]
async fn an_outbox_gives_each_frame_as_it_comes_and_closes_the_moment_its_session_expires() {
    let mut phone = Phone::new().await;

    let publishes = async {
        phone.inbox.receive(br#"{"op":"sub","scopes":["self/probe"]}"#);
        for seq in 1..=2 {
            time::sleep(Duration::from_secs(10)).await;
            phone.hub.publish(&[Phone::change(seq)]);
        }
    };
    let begun = Instant::now();
    let mut heard = Vec::new();
    let reads = async {
        loop {
            let sent = phone.outbox.next().await;
            heard.push((
                begun.elapsed().as_secs(),
                sent.as_ref().map(|_| ()).map_err(|end| *end),
            ));
            if sent.is_err() {
                return;
            }
        }
    };
    tokio::join!(
        phone.subscriber.run(&*phone.store, &NothingElsewhere),
        publishes,
        reads
    );

    let expired = CloseReason::SessionExpired {
        at: EpochMs::new(60_000).unwrap(),
    };
    assert_eq!(heard, [(10, Ok(())), (20, Ok(())), (60, Err(expired))]);
    assert_eq!(
        *phone.hub.metrics().closes(),
        [("session-expired", 1)].into()
    );
}

// A frame queued meanwhile changes nothing; the write is polled before the revocation, so only its wake ends it.
#[tokio::test(start_paused = true)]
async fn a_write_its_client_does_not_read_ends_the_moment_its_socket_does_and_not_before() {
    let mut phone = Phone::new().await;
    let written = phone.outbox.while_open(time::sleep(Duration::from_secs(5))).await;

    let begun = Instant::now();
    let writes = async {
        let stuck = phone.outbox.while_open(future::pending::<()>()).await;
        (begun.elapsed().as_secs(), stuck)
    };
    let revokes = async {
        time::sleep(Duration::from_secs(2)).await;
        phone.inbox.receive(br#"{"op":"ping"}"#);
        time::sleep(Duration::from_secs(3)).await;
        phone.hub.revoke(&SessionId::new("phone"));
    };
    let (stuck, ()) = tokio::join!(biased; writes, revokes);

    assert_eq!(written, Ok(()));
    assert_eq!(stuck, (5, Err(CloseReason::SessionRevoked)));
}

// One waits for a request, the other for its answers to be read.
#[tokio::test(start_paused = true)]
async fn a_subscriber_ends_the_moment_its_socket_does_whatever_it_waits_for() {
    let mut ends = Vec::new();

    for asked in [0, 300] {
        let mut phone = Phone::new().await;
        phone.inbox.receive(Phone::sub(0..asked).as_bytes());

        let begun = Instant::now();
        let runs = async {
            let running = phone.subscriber.run(&*phone.store, &NothingElsewhere);
            let ended = time::timeout(Duration::from_secs(10), running).await;
            (begun.elapsed().as_secs(), ended)
        };
        let revokes = async {
            time::sleep(Duration::from_secs(5)).await;
            phone.hub.revoke(&SessionId::new("phone"));
        };
        let (ended, ()) = tokio::join!(biased; runs, revokes);
        ends.push(ended);
    }

    assert_eq!(ends, [(5, Ok(())), (5, Ok(()))]);
}

#[tokio::test(start_paused = true)]
async fn a_write_its_client_does_not_read_ends_the_moment_its_session_expires() {
    let mut phone = Phone::new().await;

    let begun = Instant::now();
    let stuck = phone.outbox.while_open(future::pending::<()>()).await;

    let expired = CloseReason::SessionExpired {
        at: EpochMs::new(60_000).unwrap(),
    };
    assert_eq!((begun.elapsed().as_secs(), stuck), (60, Err(expired)));
}

// The write's poll is held through the publication and a moment longer, on the older socket of the session's two.
#[tokio::test]
async fn a_revocation_waits_out_the_poll_of_a_write_and_the_publication_that_closes_it_does_not() {
    let mut phone = Phone::new().await;
    phone.inbox.receive(br#"{"op":"sub","scopes":["self/probe"]}"#);
    let mut running = pin!(phone.subscriber.run(&*phone.store, &NothingElsewhere));
    tokio::select! {
        biased;
        () = &mut running => panic!("the socket is open"),
        () = future::ready(()) => {}
    }

    let (begins, begun) = mpsc::channel();
    let (publishes, published) = mpsc::channel();
    let has_ended = Arc::new(AtomicBool::new(false));
    let ends = Arc::clone(&has_ended);
    let write = poll_fn(move |_| {
        begins.send(()).unwrap();
        let was_published = published.recv_timeout(Duration::from_secs(10)).is_ok();
        thread::sleep(Duration::from_millis(50));
        ends.store(true, Ordering::SeqCst);
        Poll::Ready(was_published)
    });
    let mut outbox = phone.outbox;
    let runtime = Handle::current();
    let writer = thread::spawn(move || runtime.block_on(outbox.while_open(write)));
    begun.recv().unwrap();

    let john = AccountId::new("John Doe").unwrap();
    let session = Session::new(
        SessionId::new("phone"),
        john.clone(),
        EpochMs::new(60_000).unwrap(),
    );
    let principal = Principal::Account(Sessions::new(session));
    let reconnected = phone.hub.register(principal, Client::Account(john)).unwrap();

    let changes: Vec<Frame> = (1..=257).map(Phone::change).collect();
    phone.hub.publish(&changes);
    publishes.send(()).unwrap();
    phone.hub.revoke(&SessionId::new("phone"));
    let had_ended = has_ended.load(Ordering::SeqCst);

    assert!(
        had_ended,
        "a write is being polled as its revocation returns"
    );
    assert_eq!(writer.join().unwrap(), Ok(true));
    assert_eq!(
        *phone.hub.metrics().closes(),
        [("session-revoked", 1), ("slow-reader", 1)].into()
    );
    drop(reconnected);
}

#[tokio::test(start_paused = true)]
async fn a_sub_with_more_answers_than_the_queue_holds_waits_for_them_to_be_read() {
    let mut phone = Phone::new().await;
    phone.inbox.receive(Phone::sub(0..300).as_bytes());

    let mut answers = Vec::new();
    let reads = async {
        while answers.len() < 300 {
            time::sleep(Duration::from_millis(1)).await;
            answers.push(phone.outbox.next().await.unwrap().as_str().to_string());
        }
    };
    tokio::select! {
        () = phone.subscriber.run(&*phone.store, &NothingElsewhere) => panic!("the socket is open"),
        () = reads => {}
    }

    let refused: Vec<String> = (0..300)
        .map(|tree| format!(r#"{{"as":"John Doe","op":"not-found","scope":"tree/b_{tree:08}"}}"#))
        .collect();
    assert_eq!(answers, refused);
}

// Dropped with nothing asked, as its store is read, and as the answers wait for room in the queue.
#[tokio::test(start_paused = true)]
async fn a_subscriber_its_door_lets_go_of_ends_the_socket_wherever_it_is() {
    let mut ends = Vec::new();

    for (asked, polls) in [(0, 1), (1, 1), (300, 1_000)] {
        let mut phone = Phone::new().await;
        phone.inbox.receive(Phone::sub(0..asked).as_bytes());

        let mut running = Box::pin(phone.subscriber.run(&*phone.store, &NothingElsewhere));
        for _ in 0..polls {
            tokio::select! {
                biased;
                () = &mut running => panic!("the socket is open"),
                () = future::ready(()) => {}
            }
        }
        let queued = phone.hub.metrics().queued_frames();
        drop(running);

        let metrics = phone.hub.metrics();
        ends.push((queued, metrics.sockets(), phone.outbox.take()));
    }

    let departed = Err(CloseReason::Departed);
    assert_eq!(
        ends,
        [
            (0, 0, departed.clone()),
            (0, 0, departed.clone()),
            (256, 0, departed)
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_socket_ends_with_the_first_part_its_door_lets_go_of() {
    let mut unread = Phone::new().await;
    let mut idle = Phone::new().await;
    let mute = Phone::new().await;

    drop(unread.inbox);
    drop(idle.subscriber);
    drop(mute.outbox);

    let sockets = [&unread.hub, &idle.hub, &mute.hub].map(|hub| hub.metrics().sockets());
    assert_eq!(unread.outbox.take(), Err(CloseReason::Departed));
    assert_eq!(idle.outbox.take(), Err(CloseReason::Departed));
    assert_eq!(sockets, [0, 0, 0]);
}

#[tokio::test(start_paused = true)]
async fn a_client_that_floods_its_socket_unread_is_closed_whatever_it_sends() {
    let mut pinging = Phone::new().await;
    let mut asking = Phone::new().await;

    for _ in 0..257 {
        pinging.inbox.receive(br#"{"op":"ping"}"#);
    }
    for _ in 0..1_000 {
        asking.inbox.receive(Phone::sub(0..100).as_bytes());
    }

    let closed = [pinging, asking].map(|mut phone| phone.outbox.take().unwrap_err().name());
    assert_eq!(closed, ["slow-reader", "too-many-requests"]);
}

// Jane reads nothing meanwhile, and is closed as her changes and his fill the room.
#[tokio::test(start_paused = true)]
async fn a_sub_and_an_unsub_take_their_turns_and_a_change_between_is_heard_by_what_is_followed_then()
 {
    let limits = LiveLimits::new().with_room_bytes(ByteCount::new(800));
    let hub = LiveHub::new(Arc::new(TokioWall(Instant::now()))).with_limits(limits);
    let hub = Arc::new(hub);
    let store = Arc::new(PausedStore::new(Arc::clone(
        ProbeBinding::new().unwrap().registry(),
    )));
    let mut john = Phone::of("John Doe", Arc::clone(&hub), Arc::clone(&store)).await;
    let mut jane = Phone::of("Jane Doe", Arc::clone(&hub), Arc::clone(&store)).await;
    jane.inbox.receive(br#"{"op":"sub","scopes":["self/probe"]}"#);
    let janes = jane.subscriber.carry_out_next(&*store, &NothingElsewhere).await.unwrap();

    let mut heard = Vec::new();
    let mut subscriber = john.subscriber;
    for (seq, asked) in [(1, ["sub", "unsub"]), (3, ["sub", "unsub"])] {
        for op in asked {
            let request = format!(r#"{{"op":"{op}","scopes":["self/probe"]}}"#);
            john.inbox.receive(request.as_bytes());
        }

        subscriber = subscriber.carry_out_next(&*store, &NothingElsewhere).await.unwrap();
        hub.publish(&[Phone::change(seq), Phone::change_of("Jane Doe", seq)]);
        subscriber = subscriber.carry_out_next(&*store, &NothingElsewhere).await.unwrap();
        hub.publish(&[
            Phone::change(seq + 1),
            Phone::change_of("Jane Doe", seq + 1),
        ]);

        while let Some(text) = john.outbox.take().unwrap() {
            heard.push(text.as_str().rsplit_once("\"seq\":").unwrap().1.to_string());
        }
    }

    assert_eq!(heard, ["1}", "3}"]);
    assert_eq!(jane.outbox.take().unwrap_err().name(), "no-room");
    drop(janes);
}

// Both ask at once: the second waits until the first's trees are read, then hears what changed meanwhile.
#[tokio::test(start_paused = true)]
async fn subs_read_one_after_another_and_the_one_that_waits_misses_no_change() {
    let registry = Arc::clone(ProbeBinding::new().unwrap().registry());
    let store = Arc::new(PausedStore::new(Arc::clone(&registry)));
    let john = AccountId::new("John Doe").unwrap();
    let product = ScopeKey::parse("acct:John Doe/probe").unwrap();
    let tree = TreeId::new("b_00000001").unwrap();
    let tree = ScopeHead::tree(tree, john, product, registry.governor().unwrap()).unwrap();
    store.commit(slice::from_ref(&tree));

    let hub = Arc::new(LiveHub::new(Arc::new(TokioWall(Instant::now()))));
    let mut subscribers = Vec::new();
    let mut outboxes = Vec::new();
    let mut inboxes = Vec::new();
    for _ in 0..2 {
        let mut phone = Phone::of("John Doe", Arc::clone(&hub), Arc::clone(&store)).await;
        phone.inbox.receive(Phone::sub(1..2).as_bytes());
        inboxes.push(phone.inbox);
        outboxes.push(phone.outbox);
        subscribers.push(Paused::new(async move {
            phone.subscriber.run(&*phone.store, &NothingElsewhere).await;
        }));
    }

    // The first stops as it reads; the second would have read by the end of these steps.
    subscribers[0].step();
    for _ in 0..5 {
        subscribers[1].step();
    }
    hub.publish(&[Frame::Change {
        head: tree.with_seq(Seq::new(1).unwrap()),
        epoch: Epoch::new("Epoch one").unwrap(),
        rows: None,
    }]);
    let mut heard = vec![outboxes[1].take().unwrap().is_some()];
    for subscriber in &mut subscribers {
        for _ in 0..5 {
            subscriber.step();
        }
    }
    heard.extend(outboxes.iter_mut().map(|outbox| outbox.take().unwrap().is_some()));

    assert_eq!(heard, [false, true, true]);
}
