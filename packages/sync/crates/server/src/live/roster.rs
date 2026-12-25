use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use sync_core::id::AccountId;
use sync_core::limits::ByteCount;

use crate::client::Client;
use crate::errors::LiveRefusal;
use crate::failure_window::FailureWindow;
use crate::live::hub::LiveLimits;
use crate::live::metrics::LiveMetrics;
use crate::live::outbox::CloseReason;
use crate::live::room::LiveRoom;
use crate::live::socket::{Socket, SocketId};
use crate::ports::principal::{Principal, SessionId, Sessions};

// Open sockets and the room they share, the places taken, why others closed, and who may still write, by session and account.
#[derive(Default)]
pub struct Roster {
    members: Mutex<Members>,
    room: Arc<LiveRoom>,
    reports: FailureWindow,
}

struct Members {
    next: SocketId,
    sockets: HashMap<SocketId, Arc<Socket>>,
    // How many connections each client has, those of closed sockets among them until they are gone.
    places: HashMap<Client, usize>,
    sessions: HashMap<SessionId, BTreeMap<SocketId, Arc<Socket>>>,
    accounts: HashMap<AccountId, BTreeMap<SocketId, Arc<Socket>>>,
    closes: BTreeMap<&'static str, u64>,
}

impl Default for Members {
    fn default() -> Self {
        Self {
            next: SocketId::new(1),
            sockets: HashMap::new(),
            places: HashMap::new(),
            sessions: HashMap::new(),
            accounts: HashMap::new(),
            closes: BTreeMap::new(),
        }
    }
}

impl Members {
    // The bound another socket of this client would pass: the process's, the client's or the anonymous'.
    fn refusal(&self, client: &Client, limits: LiveLimits) -> Option<LiveRefusal> {
        if self.places.values().sum::<usize>() >= limits.sockets() {
            return Some(LiveRefusal::Process {
                max: limits.sockets(),
            });
        }
        if self.places.get(client).is_some_and(|taken| *taken >= limits.client_sockets()) {
            return Some(LiveRefusal::Client {
                max: limits.client_sockets(),
            });
        }

        let anonymous = self.places.iter().filter(|(holder, _)| holder.is_anonymous());
        let is_full = client.is_anonymous()
            && anonymous.map(|(_, taken)| taken).sum::<usize>() >= limits.anonymous_sockets();
        is_full.then(|| LiveRefusal::Anonymous {
            max: limits.anonymous_sockets(),
        })
    }
}

impl Roster {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn room(&self) -> &Arc<LiveRoom> {
        &self.room
    }

    // A client's new socket, unless a bound refuses it, which closes none and is reported once a window.
    pub fn enter(
        self: &Arc<Self>,
        principal: Principal,
        client: Client,
        limits: LiveLimits,
    ) -> Result<Arc<Socket>, LiveRefusal> {
        let mut members = self.members();
        if let Some(refusal) = members.refusal(&client, limits) {
            let sockets = members.sockets.len();
            drop(members);
            if self.reports.opens(refusal.name()) {
                match refusal {
                    LiveRefusal::Process { .. } | LiveRefusal::Anonymous { .. } => {
                        tracing::error!(%refusal, sockets, "live sockets have no place for one more");
                    }
                    // One person's to reach alone, so no failure of the service.
                    LiveRefusal::Client { .. } => {
                        tracing::warn!(%refusal, sockets, "a client has no place for one more live socket");
                    }
                }
            }
            return Err(refusal);
        }

        let id = members.next;
        members.next = id.next();
        let socket = Arc::new(Socket::new(id, principal, client, Arc::clone(self), limits));
        members.sockets.insert(id, Arc::clone(&socket));
        *members.places.entry(socket.client().clone()).or_default() += 1;

        for session in socket.principal().sessions().map(Sessions::ids).unwrap_or_default() {
            let opened = members.sessions.entry(session.clone()).or_default();
            opened.insert(id, Arc::clone(&socket));
        }
        if let Some(account) = socket.principal().account() {
            let opened = members.accounts.entry(account.clone()).or_default();
            opened.insert(id, Arc::clone(&socket));
        }
        Ok(socket)
    }

    // A socket closes: it is open no more, though its sessions still find it and its connection keeps its place.
    pub fn leave(&self, socket: &Socket, reason: CloseReason) {
        let mut members = self.members();
        if members.sockets.remove(&socket.id()).is_some() {
            *members.closes.entry(reason.name()).or_default() += 1;
        }
    }

    // A client's connection is gone, with all its buffers held.
    pub fn give_place_back(&self, client: &Client) {
        if let Entry::Occupied(mut taken) = self.members().places.entry(client.clone()) {
            *taken.get_mut() -= 1;
            if *taken.get() == 0 {
                taken.remove();
            }
        }
    }

    // A socket no write of can begin any more: its sessions and its account find it no more either.
    pub fn forget(&self, socket: &Socket) {
        let mut members = self.members();
        for session in socket.principal().sessions().map(Sessions::ids).unwrap_or_default() {
            let Some(opened) = members.sessions.get_mut(session) else {
                continue;
            };
            opened.remove(&socket.id());
            if opened.is_empty() {
                members.sessions.remove(session);
            }
        }

        let Some(account) = socket.principal().account() else {
            return;
        };
        let Some(opened) = members.accounts.get_mut(account) else {
            return;
        };
        opened.remove(&socket.id());
        if opened.is_empty() {
            members.accounts.remove(account);
        }
    }

    // While more waits than `max`, the client whose sockets hold the most loses its fullest; one that keeps up holds none.
    pub fn make_room(&self, max: ByteCount) {
        let max = max.get();
        loop {
            let held = self.room.held();
            if held <= max
                || !self.close_heaviest(Socket::waiting, CloseReason::NoRoom { held, max })
            {
                return;
            }
        }
    }

    // The same for the scopes all sockets follow: the client that follows the most loses the socket that does.
    pub fn make_room_to_follow(&self, max: ByteCount) {
        let max = max.get();
        loop {
            let held = self.open_sockets().iter().map(|socket| socket.followed()).sum();
            let reason = CloseReason::TooMuchFollowed { held, max };
            if held <= max || !self.close_heaviest(Socket::followed, reason) {
                return;
            }
        }
    }

    // Closes the heaviest socket of the client whose sockets weigh the most together, the newest of equals, if any weighs.
    fn close_heaviest(&self, weight: fn(&Socket) -> usize, reason: CloseReason) -> bool {
        let sockets = self.open_sockets();
        let mut weighed = Vec::new();
        let mut by_client: HashMap<&Client, usize> = HashMap::new();
        for socket in &sockets {
            let weight = weight(socket);
            if weight > 0 {
                weighed.push((socket, weight));
                *by_client.entry(socket.client()).or_default() += weight;
            }
        }

        let heaviest = weighed
            .into_iter()
            .max_by_key(|(socket, weight)| (by_client.get(socket.client()), *weight, socket.id()));
        let Some((heaviest, _)) = heaviest else {
            return false;
        };
        heaviest.close(reason);
        if self.reports.opens(reason.name()) {
            let sockets = sockets.len();
            tracing::error!(%reason, sockets, "live sockets hold more than they may together");
        }
        true
    }

    pub fn find_by_session(&self, session: &SessionId) -> Vec<Arc<Socket>> {
        let members = self.members();
        members.sessions.get(session).into_iter().flat_map(BTreeMap::values).cloned().collect()
    }

    pub fn find_by_account(&self, account: &AccountId) -> Vec<Arc<Socket>> {
        let members = self.members();
        members.accounts.get(account).into_iter().flat_map(BTreeMap::values).cloned().collect()
    }

    pub fn metrics(&self) -> LiveMetrics {
        let closes = self.members().closes.clone();

        self.open_sockets().iter().fold(
            LiveMetrics::new(closes, self.room.held()),
            |metrics, socket| {
                let (subscriptions, frames, bytes) = socket.load();
                metrics.with_socket(subscriptions, frames, bytes)
            },
        )
    }

    // As they stand, so none is asked anything under the roster's lock.
    fn open_sockets(&self) -> Vec<Arc<Socket>> {
        self.members().sockets.values().cloned().collect()
    }

    fn members(&self) -> MutexGuard<'_, Members> {
        self.members.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use sync_core::clock::EpochMs;
    use sync_core::id::AccountId;

    use super::*;
    use crate::client::ClientAddress;
    use crate::live::frame::LiveFrame;
    use crate::ports::principal::Session;

    // Five frames fill the room, three of them in John's two sockets: a sixth, Carl's, costs John his fuller one.
    #[test]
    fn past_the_room_the_client_that_holds_the_most_loses_its_fullest_socket_and_none_that_reads() {
        let gone = || LiveFrame::Gone("tree/b_00000001".into());
        let size = gone().size();
        let limits = LiveLimits::new().with_room_bytes(ByteCount::new(5 * size));
        let roster = Arc::new(Roster::new());
        let [johns_phone, johns_laptop, janes_phone, carls_phone] =
            ["John Doe", "John Doe", "Jane Doe", "Carl Doe"].map(|name| {
                let client = Client::Account(AccountId::new(name).unwrap());
                roster.enter(Principal::Anonymous, client, limits).unwrap()
            });
        let open = || {
            let phones = [&johns_phone, &johns_laptop, &janes_phone, &carls_phone];
            phones.map(|socket| socket.closed(EpochMs::ZERO).is_none())
        };

        johns_phone.push(gone());
        for _ in 0..2 {
            johns_laptop.push(gone());
            janes_phone.push(gone());
        }
        let mut met = vec![(roster.room().held(), open())];

        carls_phone.push(gone());
        met.push((roster.room().held(), open()));
        carls_phone.take(EpochMs::ZERO).unwrap();

        for _ in 0..3 {
            janes_phone.push(gone());
        }
        met.push((roster.room().held(), open()));

        assert_eq!(
            met,
            [
                (5 * size, [true, true, true, true]),
                (4 * size, [true, false, true, true]),
                (size, [true, false, false, true]),
            ]
        );
        let no_room = CloseReason::NoRoom {
            held: 6 * size,
            max: 5 * size,
        };
        assert_eq!(johns_laptop.closed(EpochMs::ZERO), Some(no_room));
        assert_eq!(*roster.metrics().closes(), [("no-room", 2)].into());
    }

    #[test]
    fn a_session_finds_a_closed_socket_until_its_writer_is_gone_and_is_then_forgotten() {
        let roster = Arc::new(Roster::new());
        let john = AccountId::new("John Doe").unwrap();
        let session = SessionId::new("phone");
        let expires_at = EpochMs::new(9_000).unwrap();
        let session_of_john = Session::new(session.clone(), john.clone(), expires_at);
        let principal = Principal::Account(Sessions::new(session_of_john));
        let client = Client::Account(john);
        let found = || roster.find_by_session(&session).len();

        let first = roster.enter(principal.clone(), client.clone(), LiveLimits::new()).unwrap();
        let second = roster.enter(principal, client, LiveLimits::new()).unwrap();
        first.close(CloseReason::Departed);
        let after_close = (found(), roster.metrics().sockets());
        first.forget();
        let after_writer = found();
        second.close(CloseReason::Departed);
        second.forget();

        assert_eq!((after_close, after_writer, found()), ((2, 1), 1, 0));
        assert!(roster.members().sessions.is_empty());
        assert!(roster.members().accounts.is_empty());
    }

    #[test]
    fn a_client_past_its_sockets_is_refused_while_another_opens_and_a_connection_gone_gives_one_back()
     {
        let roster = Arc::new(Roster::new());
        let limits = LiveLimits::new().with_sockets(5).with_client_sockets(2, 4);
        let address = |ip: &str| Client::Address(ClientAddress::new(ip.parse().unwrap()));
        let account = |name: &str| Client::Account(AccountId::new(name).unwrap());
        let enter = |client: Client| roster.enter(Principal::Anonymous, client, limits);

        let mut opened = Vec::new();
        let mut refused = Vec::new();
        for client in [
            address("192.0.2.10"),
            address("192.0.2.10"),
            address("192.0.2.10"),
            address("2001:db8:1:2::9"),
            address("2001:db8:1:2:ffff::1"),
            address("2001:db8:1:2::7"),
            address("192.0.2.20"),
            account("John Doe"),
            account("Jane Doe"),
        ] {
            match enter(client) {
                Ok(socket) => opened.push(socket),
                Err(refusal) => refused.push(refusal),
            }
        }
        opened[0].close(CloseReason::Departed);
        let while_closing = enter(address("192.0.2.10")).map(|socket| socket.id());
        opened[0].give_place_back();
        let reopened = enter(address("192.0.2.10")).map(|socket| socket.id());

        let ids: Vec<SocketId> = opened.iter().map(|socket| socket.id()).collect();
        assert_eq!(ids, (1..=5).map(SocketId::new).collect::<Vec<_>>());
        assert_eq!(
            refused,
            [
                LiveRefusal::Client { max: 2 },
                LiveRefusal::Client { max: 2 },
                LiveRefusal::Anonymous { max: 4 },
                LiveRefusal::Process { max: 5 },
            ]
        );
        assert_eq!(while_closing, Err(LiveRefusal::Process { max: 5 }));
        assert_eq!(reopened, Ok(SocketId::new(6)));
    }
}
