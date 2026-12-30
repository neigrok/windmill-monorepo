use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::hash::{BuildHasher, RandomState};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use sync_core::id::{AccountId, ScopeKey};
use sync_core::limits::{
    ByteCount, LIVE_ANONYMOUS_SOCKETS, LIVE_CLIENT_SOCKETS, LIVE_FOLLOWED_BYTES, LIVE_QUEUE_BYTES,
    LIVE_QUEUE_FRAMES, LIVE_READS, LIVE_REQUEST_BYTES, LIVE_ROOM_BYTES, LIVE_SILENCE, LIVE_SOCKETS,
    LIVE_SUBSCRIPTIONS,
};
use tokio::sync::{Semaphore, SemaphorePermit};

use crate::access::Reader;
use crate::client::Client;
use crate::envelope::SentCredentials;
use crate::errors::{CredentialsFault, LiveRefusal};
use crate::live::audience::Audience;
use crate::live::frame::LiveFrame;
use crate::live::inbox::Inbox;
use crate::live::metrics::LiveMetrics;
use crate::live::outbox::{CloseReason, Outbox};
use crate::live::roster::Roster;
use crate::live::socket::Socket;
use crate::live::subscriber::Subscriber;
use crate::ports::clock::Clock;
use crate::ports::principal::{Credentials, Principal, SessionId};
use crate::ports::publisher::{Frame, Publisher};
use crate::ports::store::{Epoch, ScopeHead};

// The hub's bounds, which a test shrinks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiveLimits {
    sockets: usize,
    client_sockets: usize,
    anonymous_sockets: usize,
    silence: Duration,
    subscriptions: usize,
    followed_bytes: ByteCount,
    request_bytes: ByteCount,
    queue_frames: usize,
    queue_bytes: ByteCount,
    room_bytes: ByteCount,
    reads: usize,
}

impl LiveLimits {
    pub fn new() -> Self {
        Self {
            sockets: LIVE_SOCKETS,
            client_sockets: LIVE_CLIENT_SOCKETS,
            anonymous_sockets: LIVE_ANONYMOUS_SOCKETS,
            silence: LIVE_SILENCE,
            subscriptions: LIVE_SUBSCRIPTIONS,
            followed_bytes: LIVE_FOLLOWED_BYTES,
            request_bytes: LIVE_REQUEST_BYTES,
            queue_frames: LIVE_QUEUE_FRAMES,
            queue_bytes: LIVE_QUEUE_BYTES,
            room_bytes: LIVE_ROOM_BYTES,
            reads: LIVE_READS,
        }
    }

    pub fn with_sockets(self, sockets: usize) -> Self {
        Self { sockets, ..self }
    }

    // What one client may hold, and the anonymous ones together.
    pub fn with_client_sockets(self, client_sockets: usize, anonymous_sockets: usize) -> Self {
        Self {
            client_sockets,
            anonymous_sockets,
            ..self
        }
    }

    pub fn with_silence(self, silence: Duration) -> Self {
        Self { silence, ..self }
    }

    pub fn with_subscriptions(self, subscriptions: usize) -> Self {
        Self {
            subscriptions,
            ..self
        }
    }

    // What the scopes that all sockets follow may take together.
    pub fn with_followed_bytes(self, followed_bytes: ByteCount) -> Self {
        Self {
            followed_bytes,
            ..self
        }
    }

    pub fn with_request_bytes(self, request_bytes: ByteCount) -> Self {
        Self {
            request_bytes,
            ..self
        }
    }

    pub fn with_queue(self, frames: usize, bytes: ByteCount) -> Self {
        Self {
            queue_frames: frames,
            queue_bytes: bytes,
            ..self
        }
    }

    // What may wait in all sockets together.
    pub fn with_room_bytes(self, room_bytes: ByteCount) -> Self {
        Self { room_bytes, ..self }
    }

    // How many sockets' `sub`s are read for at once.
    pub fn with_reads(self, reads: usize) -> Self {
        Self { reads, ..self }
    }

    pub fn sockets(&self) -> usize {
        self.sockets
    }

    pub fn client_sockets(&self) -> usize {
        self.client_sockets
    }

    pub fn anonymous_sockets(&self) -> usize {
        self.anonymous_sockets
    }

    pub fn silence(&self) -> Duration {
        self.silence
    }

    pub fn subscriptions(&self) -> usize {
        self.subscriptions
    }

    pub fn followed_bytes(&self) -> ByteCount {
        self.followed_bytes
    }

    pub fn request_bytes(&self) -> ByteCount {
        self.request_bytes
    }

    pub fn queue_frames(&self) -> usize {
        self.queue_frames
    }

    pub fn queue_bytes(&self) -> ByteCount {
        self.queue_bytes
    }

    pub fn room_bytes(&self) -> ByteCount {
        self.room_bytes
    }

    pub fn reads(&self) -> usize {
        self.reads
    }
}

impl Default for LiveLimits {
    fn default() -> Self {
        Self::new()
    }
}

// Admissions publish under their gates, so no lock outlasts one memory step: a shard's, then a socket's or roster's.
pub struct LiveHub {
    // Trees, as they give the memory of an audience that is gone back; a hash table keeps the most it ever took.
    shards: Box<[Mutex<BTreeMap<ScopeKey, Audience>>]>,
    keys: RandomState,
    roster: Arc<Roster>,
    reads: Semaphore,
    clock: Arc<dyn Clock>,
    limits: LiveLimits,
}

impl LiveHub {
    pub const SHARDS: usize = 256;

    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            shards: (0..Self::SHARDS).map(|_| Mutex::new(BTreeMap::new())).collect(),
            keys: RandomState::new(),
            roster: Arc::new(Roster::new()),
            reads: Semaphore::new(LIVE_READS),
            clock,
            limits: LiveLimits::new(),
        }
    }

    pub fn with_limits(self, limits: LiveLimits) -> Self {
        Self {
            reads: Semaphore::new(limits.reads()),
            limits,
            ..self
        }
    }

    // A socket counted as its client's, found by every revocation from here on, silent until proven.
    pub fn register(
        self: &Arc<Self>,
        principal: Principal,
        client: Client,
    ) -> Result<Registered, LiveRefusal> {
        let socket = self.roster.enter(principal, client, self.limits)?;
        Ok(Registered::new(Arc::clone(self), socket))
    }

    // On return no poll that may write a text runs or begins again; the service deletes the session first.
    pub fn revoke(&self, session: &SessionId) {
        let sockets = self.roster.find_by_session(session);
        for socket in &sockets {
            socket.close(CloseReason::SessionRevoked);
        }
        for socket in &sockets {
            socket.finish_poll();
        }
    }

    // Ends the account's sockets as `revoke` does, once erasure closed it; a later one finds the erasure as proven.
    pub fn erase(&self, account: &AccountId) {
        let sockets = self.roster.find_by_account(account);
        for socket in &sockets {
            socket.close(CloseReason::AccountErased);
        }
        for socket in &sockets {
            socket.finish_poll();
        }
    }

    // Ends the account's sockets as `revoke` does, once its product hides an owner from it or shows them again.
    pub fn change_access(&self, account: &AccountId) {
        let sockets = self.roster.find_by_account(account);
        for socket in &sockets {
            socket.close(CloseReason::AccessChanged);
        }
        for socket in &sockets {
            socket.finish_poll();
        }
    }

    pub fn metrics(&self) -> LiveMetrics {
        self.roster.metrics()
    }

    // A `sub`'s turn to read, in asking order: many at once would take the doors' connections from everyone else.
    pub(crate) async fn read_turn(&self) -> SemaphorePermit<'_> {
        let Ok(turn) = self.reads.acquire().await else {
            unreachable!("the turns to read are never closed");
        };
        turn
    }

    // Room for the scopes its sockets have just begun to follow.
    pub(crate) fn make_room_to_follow(&self) {
        self.roster.make_room_to_follow(self.limits.followed_bytes());
    }

    pub(crate) fn ask(&self, scope: &ScopeKey, socket: &Arc<Socket>) {
        let access_scope = scope.access_scope();
        let mut shard = self.shard(&access_scope);
        let audience =
            shard.entry(access_scope).or_insert_with_key(|scope| Audience::new(scope.clone()));
        audience.ask(scope, socket);
    }

    // `trees` are the heads the socket's `sub` read after it asked, and `reader` its principal as that read found them.
    pub(crate) fn decide(
        &self,
        scope: &ScopeKey,
        reference: &Arc<str>,
        trees: &[ScopeHead],
        reader: Reader<'_>,
        socket: &Socket,
    ) {
        let access_scope = scope.access_scope();
        let tree = trees.iter().find(|tree| *tree.key() == access_scope);

        if let Entry::Occupied(mut held) = self.shard(&access_scope).entry(access_scope) {
            held.get_mut().decide(scope, reference, tree, reader, socket);
            if held.get().is_empty() {
                held.remove();
            }
        }
    }

    pub(crate) fn leave(&self, scope: &ScopeKey, socket: &Socket) {
        let access_scope = scope.access_scope();
        if let Entry::Occupied(mut held) = self.shard(&access_scope).entry(access_scope) {
            held.get_mut().leave(scope, socket.id());
            if held.get().is_empty() {
                held.remove();
            }
        }
    }

    fn learn(&self, head: &ScopeHead) {
        if let Some(audience) = self.shard(head.key()).get_mut(head.key()) {
            audience.learn(head);
        }
    }

    // A change no one follows is never written: whoever asks after this look reads it in the store.
    fn change(&self, head: &ScopeHead, epoch: &Epoch, rows: Option<&str>) {
        let access_scope = head.key().access_scope();
        if !self.shard(&access_scope).contains_key(&access_scope) {
            return;
        }

        let change = LiveFrame::change(head, epoch, rows);
        if let Entry::Occupied(mut held) = self.shard(&access_scope).entry(access_scope) {
            held.get_mut().change(head, change, self.roster.room());
            if held.get().is_empty() {
                held.remove();
            }
        }
        self.roster.make_room(self.limits.room_bytes());
    }

    fn end(&self, scope: &ScopeKey) {
        let access_scope = scope.access_scope();
        if let Entry::Occupied(mut held) = self.shard(&access_scope).entry(access_scope) {
            held.get_mut().end(scope);
            if held.get().is_empty() {
                held.remove();
            }
        }
    }

    // An access decision reads a tree for the tree and for its overlays, so they share their tree's shard.
    fn shard(&self, access_scope: &ScopeKey) -> MutexGuard<'_, BTreeMap<ScopeKey, Audience>> {
        let Ok(shard) = usize::try_from(self.keys.hash_one(access_scope) % Self::SHARDS as u64)
        else {
            unreachable!("a remainder below SHARDS fits a usize");
        };
        self.shards[shard].lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Publisher for LiveHub {
    // A publication's deaths are known before its first frame, so a dying scope's change reaches the owner alone.
    fn publish(&self, frames: &[Frame]) {
        for frame in frames {
            match frame {
                Frame::Death { head } => self.learn(head),
                Frame::Birth { .. } | Frame::Change { .. } | Frame::Erased { .. } => {}
            }
        }

        for frame in frames {
            match frame {
                Frame::Birth { head } => self.learn(head),
                Frame::Change { head, epoch, rows } => self.change(head, epoch, rows.as_deref()),
                Frame::Death { head } => self.end(head.key()),
                Frame::Erased { account } => self.erase(account),
            }
        }
    }
}

// A socket awaiting proof again, the only way to a live one; a revoked session resolves no more or has closed it.
pub struct Registered {
    inbox: Inbox,
    subscriber: Subscriber,
    outbox: Outbox,
}

impl Registered {
    pub(crate) fn new(hub: Arc<LiveHub>, socket: Arc<Socket>) -> Self {
        let clock = Arc::clone(&hub.clock);
        Self {
            inbox: Inbox::new(Arc::clone(&socket), Arc::clone(&clock)),
            subscriber: Subscriber::new(hub, Arc::clone(&socket)),
            outbox: Outbox::new(socket, clock),
        }
    }

    // The socket's three parts; none when what was sent resolves to anyone else than it was registered for.
    pub async fn prove<C: Credentials>(
        self,
        sent: &SentCredentials,
        credentials: &C,
    ) -> Result<Option<(Inbox, Subscriber, Outbox)>, CredentialsFault> {
        let proven = sent.resolve(credentials).await?;
        if !proven.is_some_and(|proven| proven.is_same(self.subscriber.principal())) {
            return Ok(None);
        }

        Ok(Some((self.inbox, self.subscriber, self.outbox)))
    }
}

#[cfg(test)]
mod tests {
    use std::slice;

    use sync_core::clock::EpochMs;
    use sync_core::declarations::registry::Registry;
    use sync_core::id::{AccountId, ProductName, TreeId};
    use sync_core::json::Json;
    use sync_core::seq::Seq;

    use super::*;
    use crate::live::room::HeldFrame;
    use crate::live::socket::Followed;
    use crate::ports::principal::{Session, Sessions};

    struct StoppedClock;

    impl Clock for StoppedClock {
        fn now(&self) -> EpochMs {
            EpochMs::ZERO
        }
    }

    #[test]
    fn a_hub_bounds_its_sockets_as_the_design_says_unless_its_limits_say_other() {
        let designed = LiveLimits::default()
            .with_sockets(128)
            .with_client_sockets(8, 64)
            .with_silence(Duration::from_secs(70))
            .with_subscriptions(4_096)
            .with_followed_bytes(ByteCount::new(4_194_304))
            .with_request_bytes(ByteCount::new(1_048_576))
            .with_queue(256, ByteCount::new(1_048_576))
            .with_room_bytes(ByteCount::new(4_194_304))
            .with_reads(1);

        assert_eq!(LiveLimits::new(), designed);
    }

    #[test]
    fn a_change_is_written_and_held_once_for_every_socket_that_hears_it_until_the_last_has_read_it()
    {
        let hub = Arc::new(LiveHub::new(Arc::new(StoppedClock)));
        let john = AccountId::new("John Doe").unwrap();
        let head = ScopeHead::product(john.clone(), ProductName::new("probe").unwrap());
        let sockets: Vec<Arc<Socket>> = ["phone", "laptop"]
            .map(|device| {
                let session = Session::new(
                    SessionId::new(device),
                    john.clone(),
                    EpochMs::new(9_000).unwrap(),
                );
                let principal = Principal::Account(Sessions::new(session));
                let client = Client::Account(john.clone());
                hub.roster.enter(principal, client, hub.limits).unwrap()
            })
            .into();
        for socket in &sockets {
            assert_eq!(socket.follow(head.key()), Followed::Begun);
            hub.ask(head.key(), socket);
            hub.decide(
                head.key(),
                &"self/probe".into(),
                &[],
                socket.reader(),
                socket,
            );
        }

        hub.publish(&[Frame::Change {
            head: head.with_seq(Seq::new(1).unwrap()),
            epoch: Epoch::new("Epoch one").unwrap(),
            rows: None,
        }]);
        let mut heard: Vec<Arc<HeldFrame>> = Vec::new();
        let mut held = vec![hub.metrics().held_bytes()];
        for socket in &sockets {
            heard.push(socket.take(EpochMs::ZERO).unwrap().unwrap());
            held.push(hub.metrics().held_bytes());
        }

        assert!(Arc::ptr_eq(&heard[0], &heard[1]));
        let size = heard[0].size();
        drop(heard);
        held.push(hub.metrics().held_bytes());
        assert_eq!(held, [size, size, size, 0]);
    }

    #[test]
    fn a_session_finds_no_socket_once_its_parts_are_let_go_of() {
        let hub = Arc::new(LiveHub::new(Arc::new(StoppedClock)));
        let phone = SessionId::new("phone");
        let john = AccountId::new("John Doe").unwrap();
        let session = Session::new(phone.clone(), john.clone(), EpochMs::new(9_000).unwrap());

        let principal = Principal::Account(Sessions::new(session));
        let registered = hub.register(principal, Client::Account(john)).unwrap();
        let found = hub.roster.find_by_session(&phone).len();
        drop(registered);

        assert_eq!((found, hub.roster.find_by_session(&phone).len()), (1, 0));
    }

    // Jane's socket on John's tree hears `not-found`, and her own socket stays open.
    #[test]
    fn an_erasure_closes_every_socket_of_the_account_and_its_trees_death_reaches_the_others() {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let product = ScopeKey::parse("acct:John Doe/probe").unwrap();
        let tree = TreeId::new("b_00000001").unwrap();
        let tree = ScopeHead::tree(tree, john.clone(), product, registry.governor().unwrap());
        let tree = tree.unwrap().with_open(true);

        let hub = Arc::new(LiveHub::new(Arc::new(StoppedClock)));
        let principal = |account: &AccountId, device: &str| {
            let session = Session::new(
                SessionId::new(device),
                account.clone(),
                EpochMs::new(9_000).unwrap(),
            );
            Principal::Account(Sessions::new(session))
        };
        let johns = Client::Account(john.clone());
        let janes = Client::Account(jane.clone());
        let johns_phone =
            hub.roster.enter(principal(&john, "phone"), johns.clone(), hub.limits).unwrap();
        let opening = hub.register(principal(&john, "laptop"), johns).unwrap();
        let johns_laptop = hub.roster.find_by_session(&SessionId::new("laptop"));
        let janes_phone = hub.roster.enter(principal(&jane, "phone"), janes, hub.limits).unwrap();
        let reference: Arc<str> = tree.key().place().reference().to_string().into();
        for socket in [&johns_phone, &janes_phone] {
            socket.follow(tree.key());
            hub.ask(tree.key(), socket);
            hub.decide(
                tree.key(),
                &reference,
                slice::from_ref(&tree),
                socket.reader(),
                socket,
            );
        }

        hub.publish(&[Frame::Erased {
            account: john.clone(),
        }]);
        let closed = [&johns_phone, &janes_phone].map(|socket| socket.closed(EpochMs::ZERO));
        let still_opening: Vec<Option<CloseReason>> =
            johns_laptop.iter().map(|socket| socket.closed(EpochMs::ZERO)).collect();
        hub.publish(&[Frame::Death {
            head: tree.killed(EpochMs::ZERO),
        }]);
        let heard = janes_phone.take(EpochMs::ZERO).unwrap().unwrap();

        assert_eq!(closed, [Some(CloseReason::AccountErased), None]);
        assert_eq!(still_opening, [Some(CloseReason::AccountErased)]);
        assert_eq!(
            *heard.frame(),
            LiveFrame::NotFound("tree/b_00000001".into())
        );
        drop(opening);
    }

    // The scopes that have an audience.
    fn audiences(hub: &LiveHub) -> Vec<String> {
        let shards = hub.shards.iter().map(|shard| shard.lock().unwrap());
        let mut held: Vec<String> = shards
            .flat_map(|shard| shard.keys().map(ScopeKey::to_string).collect::<Vec<_>>())
            .collect();
        held.sort();
        held
    }

    #[test]
    fn an_audience_is_forgotten_with_its_last_follower_however_it_goes() {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let tree = |id: &str| {
            let product = ScopeKey::parse("acct:John Doe/probe").unwrap();
            let governor = registry.governor().unwrap();
            let tree = TreeId::new(id).unwrap();
            ScopeHead::tree(tree, john.clone(), product, governor).unwrap().with_open(true)
        };
        let [left, closed, dead, refused, unheard, dropped] = [
            "b_00000001",
            "b_00000002",
            "b_00000003",
            "b_00000004",
            "b_00000005",
            "b_00000006",
        ]
        .map(tree);

        let hub = Arc::new(LiveHub::new(Arc::new(StoppedClock)));
        let follow = |heads: &[&ScopeHead]| {
            let john = Client::Account(john.clone());
            let socket = hub.roster.enter(Principal::Anonymous, john, hub.limits).unwrap();
            for head in heads {
                let reference: Arc<str> = head.key().place().reference().to_string().into();
                let read = (*head).clone().with_open(*head != &refused);
                socket.follow(head.key());
                hub.ask(head.key(), &socket);
                hub.decide(head.key(), &reference, &[read], socket.reader(), &socket);
            }
            socket
        };
        let socket = follow(&[&left, &closed, &dead, &refused, &unheard]);
        let subscriber = Subscriber::new(Arc::clone(&hub), follow(&[&dropped]));
        let followed = audiences(&hub);

        hub.leave(left.key(), &socket);
        let private = closed.with_open(false).with_seq(Seq::new(1).unwrap());
        let epoch = Epoch::new("Epoch one").unwrap();
        hub.publish(&[
            Frame::Change {
                head: private,
                epoch: epoch.clone(),
                rows: None,
            },
            Frame::Death {
                head: dead.killed(EpochMs::ZERO),
            },
        ]);
        let kept = audiences(&hub);

        drop(subscriber);
        socket.close(CloseReason::Departed);
        hub.publish(&[Frame::Change {
            head: unheard,
            epoch,
            rows: None,
        }]);

        assert_eq!(
            followed,
            [
                "tree:b_00000001",
                "tree:b_00000002",
                "tree:b_00000003",
                "tree:b_00000005",
                "tree:b_00000006",
            ]
        );
        assert_eq!(kept, ["tree:b_00000005", "tree:b_00000006"]);
        assert_eq!(audiences(&hub), [""; 0]);
    }
}
