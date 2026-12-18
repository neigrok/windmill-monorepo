use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::hash::{BuildHasher, RandomState};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use sync_core::id::{AccountId, ScopeKey};
use sync_core::limits::{
    ByteCount, LIVE_ANONYMOUS_SOCKETS, LIVE_CLIENT_SOCKETS, LIVE_QUEUE_BYTES, LIVE_QUEUE_FRAMES,
    LIVE_REQUEST_BYTES, LIVE_SILENCE, LIVE_SOCKETS, LIVE_SUBSCRIPTIONS,
};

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
    request_bytes: ByteCount,
    queue_frames: usize,
    queue_bytes: ByteCount,
}

impl LiveLimits {
    pub fn new() -> Self {
        Self {
            sockets: LIVE_SOCKETS,
            client_sockets: LIVE_CLIENT_SOCKETS,
            anonymous_sockets: LIVE_ANONYMOUS_SOCKETS,
            silence: LIVE_SILENCE,
            subscriptions: LIVE_SUBSCRIPTIONS,
            request_bytes: LIVE_REQUEST_BYTES,
            queue_frames: LIVE_QUEUE_FRAMES,
            queue_bytes: LIVE_QUEUE_BYTES,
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

    pub fn request_bytes(&self) -> ByteCount {
        self.request_bytes
    }

    pub fn queue_frames(&self) -> usize {
        self.queue_frames
    }

    pub fn queue_bytes(&self) -> ByteCount {
        self.queue_bytes
    }
}

impl Default for LiveLimits {
    fn default() -> Self {
        Self::new()
    }
}

// The process's live sockets and who follows what. Admissions publish into it under their gates, so nothing
// they reach waits: a lock guards one step of memory, at most one shard's at a time, and under it or alone a
// socket's state or the roster, always the last taken.
pub struct LiveHub {
    shards: Box<[Mutex<HashMap<ScopeKey, Audience>>]>,
    keys: RandomState,
    roster: Arc<Roster>,
    clock: Arc<dyn Clock>,
    limits: LiveLimits,
}

impl LiveHub {
    pub const SHARDS: usize = 256;

    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            shards: (0..Self::SHARDS).map(|_| Mutex::new(HashMap::new())).collect(),
            keys: RandomState::new(),
            roster: Arc::new(Roster::new()),
            clock,
            limits: LiveLimits::new(),
        }
    }

    pub fn with_limits(self, limits: LiveLimits) -> Self {
        Self { limits, ..self }
    }

    // A socket for this principal, counted as its client's, which every revocation finds from here on though
    // it sends nothing until it is proven.
    pub fn register(
        self: &Arc<Self>,
        principal: Principal,
        client: Client,
    ) -> Result<Registered, LiveRefusal> {
        let socket = self.roster.enter(principal, client, self.limits)?;
        Ok(Registered::new(Arc::clone(self), socket))
    }

    // Ends every socket opened on the session: as this returns, no poll of their connections that may write a
    // text is under way or ever begins again, so no byte of a text follows, and only one that was writing none
    // is sent its close frame. It is never called from within such a poll. The service deletes the session
    // first, so a socket opened meanwhile finds it gone as it is proven.
    pub fn revoke(&self, session: &SessionId) {
        let sockets = self.roster.find_by_session(session);
        for socket in &sockets {
            socket.close(CloseReason::SessionRevoked);
        }
        for socket in &sockets {
            socket.finish_poll();
        }
    }

    // Ends every socket opened for the account as `revoke` ends a session's, once its erasure has closed it: as
    // this returns, no poll that may write a text is under way or ever begins again. A socket registered later
    // finds the erasure as its upgrade is proven.
    pub fn erase(&self, account: &AccountId) {
        let sockets = self.roster.find_by_account(account);
        for socket in &sockets {
            socket.close(CloseReason::AccountErased);
        }
        for socket in &sockets {
            socket.finish_poll();
        }
    }

    pub fn metrics(&self) -> LiveMetrics {
        self.roster.metrics()
    }

    pub(crate) fn ask(&self, scope: &ScopeKey, socket: &Arc<Socket>) {
        let access_scope = scope.access_scope();
        let mut shard = self.shard(&access_scope);
        let audience =
            shard.entry(access_scope).or_insert_with_key(|scope| Audience::new(scope.clone()));
        audience.ask(scope, socket);
    }

    // `trees` are the heads the socket's `sub` read after it asked.
    pub(crate) fn decide(
        &self,
        scope: &ScopeKey,
        reference: &Arc<str>,
        trees: &[ScopeHead],
        socket: &Socket,
    ) {
        let access_scope = scope.access_scope();
        let tree = trees.iter().find(|tree| *tree.key() == access_scope);

        if let Entry::Occupied(mut held) = self.shard(&access_scope).entry(access_scope) {
            held.get_mut().decide(scope, reference, tree, socket);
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
            held.get_mut().change(head, &change);
            if held.get().is_empty() {
                held.remove();
            }
        }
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
    fn shard(&self, access_scope: &ScopeKey) -> MutexGuard<'_, HashMap<ScopeKey, Audience>> {
        let Ok(shard) = usize::try_from(self.keys.hash_one(access_scope) % Self::SHARDS as u64)
        else {
            unreachable!("a remainder below SHARDS fits a usize");
        };
        self.shards[shard].lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Publisher for LiveHub {
    // A publication's deaths are known before its first frame goes out, so a change of a scope that dies with
    // it reaches the tree's owner alone.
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

// A socket in the roster whose credentials are yet to be proven again, the only way to a live one. A session
// revoked before it entered resolves no more, and one revoked since has closed it.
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

    // The socket's three parts, for its door to read into, to run and to write from; none when what the
    // request sent resolves to anyone else than the socket was registered for.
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
    use crate::live::socket::Followed;
    use crate::ports::principal::{Session, Sessions};

    struct StoppedClock;

    impl Clock for StoppedClock {
        fn now(&self) -> EpochMs {
            EpochMs::ZERO
        }
    }

    #[test]
    fn a_hub_bounds_its_sockets_those_of_a_client_and_each_ones_silence_scopes_queue_and_requests()
    {
        let limits = LiveLimits::new();

        assert_eq!((limits.sockets(), limits.subscriptions()), (4_096, 4_096));
        assert_eq!(
            (limits.client_sockets(), limits.anonymous_sockets()),
            (32, 2_048)
        );
        assert_eq!(limits.silence(), Duration::from_secs(70));
        assert_eq!(
            (limits.queue_frames(), limits.queue_bytes().get()),
            (256, 4_194_304)
        );
        assert_eq!(limits.request_bytes().get(), 1_048_576);
    }

    #[test]
    fn a_change_is_written_once_for_every_socket_that_hears_it() {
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
            hub.decide(head.key(), &"self/probe".into(), &[], socket);
        }

        hub.publish(&[Frame::Change {
            head: head.with_seq(Seq::new(1).unwrap()),
            epoch: Epoch::new("Epoch one").unwrap(),
            rows: None,
        }]);
        let heard: Vec<Arc<_>> = sockets
            .iter()
            .map(|socket| match socket.take(EpochMs::ZERO) {
                Ok(Some(LiveFrame::Change(change))) => change,
                sent => panic!("a change is heard, not {sent:?}"),
            })
            .collect();

        assert!(Arc::ptr_eq(&heard[0], &heard[1]));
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

    // John's erasure closes his sockets, the one still being opened too, before his tree's death reaches the
    // others: Jane's socket on his tree hears it as `not-found`, and Jane's own socket stays open.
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
            hub.decide(tree.key(), &reference, slice::from_ref(&tree), socket);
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
        let heard = janes_phone.take(EpochMs::ZERO);

        assert_eq!(closed, [Some(CloseReason::AccountErased), None]);
        assert_eq!(still_opening, [Some(CloseReason::AccountErased)]);
        assert!(
            matches!(heard, Ok(Some(LiveFrame::NotFound(scope))) if &*scope == "tree/b_00000001")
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
                hub.decide(head.key(), &reference, &[read], &socket);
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
