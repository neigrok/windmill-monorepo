use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use sync_core::id::AccountId;

use crate::client::Client;
use crate::errors::LiveRefusal;
use crate::live::hub::LiveLimits;
use crate::live::metrics::LiveMetrics;
use crate::live::outbox::CloseReason;
use crate::live::socket::{Socket, SocketId};
use crate::ports::principal::{Principal, SessionId, Sessions};

// Every open socket of the process, how many each client holds and why each other one closed, and by session
// and by account every socket that may yet be writing to its client, closed or not.
#[derive(Default)]
pub struct Roster {
    members: Mutex<Members>,
}

struct Members {
    next: SocketId,
    sockets: HashMap<SocketId, Arc<Socket>>,
    by_client: HashMap<Client, usize>,
    anonymous: usize,
    sessions: HashMap<SessionId, BTreeMap<SocketId, Arc<Socket>>>,
    accounts: HashMap<AccountId, BTreeMap<SocketId, Arc<Socket>>>,
    closes: BTreeMap<&'static str, u64>,
}

impl Default for Members {
    fn default() -> Self {
        Self {
            next: SocketId::new(1),
            sockets: HashMap::new(),
            by_client: HashMap::new(),
            anonymous: 0,
            sessions: HashMap::new(),
            accounts: HashMap::new(),
            closes: BTreeMap::new(),
        }
    }
}

impl Roster {
    pub fn new() -> Self {
        Self::default()
    }

    // A new socket of this client's, found by its sessions from here on, unless it meets a bound: the
    // process's, its client's, or that of the anonymous together. An open socket is never closed for it.
    pub fn enter(
        self: &Arc<Self>,
        principal: Principal,
        client: Client,
        limits: LiveLimits,
    ) -> Result<Arc<Socket>, LiveRefusal> {
        let mut members = self.members();
        let is_anonymous = match &client {
            Client::Account(_) => false,
            Client::Address(_) => true,
        };

        if members.sockets.len() >= limits.sockets() {
            return Err(LiveRefusal::Process {
                max: limits.sockets(),
            });
        }
        let held = members.by_client.get(&client).copied().unwrap_or_default();
        if held >= limits.client_sockets() {
            return Err(LiveRefusal::Client {
                max: limits.client_sockets(),
            });
        }
        if is_anonymous && members.anonymous >= limits.anonymous_sockets() {
            return Err(LiveRefusal::Anonymous {
                max: limits.anonymous_sockets(),
            });
        }

        let id = members.next;
        members.next = id.next();
        let socket = Arc::new(Socket::new(id, principal, client, Arc::clone(self), limits));
        members.sockets.insert(id, Arc::clone(&socket));
        *members.by_client.entry(socket.client().clone()).or_default() += 1;
        if is_anonymous {
            members.anonymous += 1;
        }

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

    // A socket closes: it counts no more, though its sessions still find it.
    pub fn leave(&self, socket: &Socket, reason: CloseReason) {
        let mut members = self.members();
        if members.sockets.remove(&socket.id()).is_none() {
            return;
        }

        *members.closes.entry(reason.name()).or_default() += 1;
        if let Entry::Occupied(mut held) = members.by_client.entry(socket.client().clone()) {
            *held.get_mut() -= 1;
            if *held.get() == 0 {
                held.remove();
            }
        }
        match socket.client() {
            Client::Account(_) => {}
            Client::Address(_) => members.anonymous -= 1,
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

    pub fn find_by_session(&self, session: &SessionId) -> Vec<Arc<Socket>> {
        let members = self.members();
        members.sessions.get(session).into_iter().flat_map(BTreeMap::values).cloned().collect()
    }

    pub fn find_by_account(&self, account: &AccountId) -> Vec<Arc<Socket>> {
        let members = self.members();
        members.accounts.get(account).into_iter().flat_map(BTreeMap::values).cloned().collect()
    }

    pub fn metrics(&self) -> LiveMetrics {
        let members = self.members();
        let closes = members.closes.clone();
        let sockets: Vec<Arc<Socket>> = members.sockets.values().cloned().collect();
        drop(members);

        sockets.iter().fold(LiveMetrics::new(closes), |metrics, socket| {
            let (subscriptions, frames, bytes) = socket.load();
            metrics.with_socket(subscriptions, frames, bytes)
        })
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
    use crate::ports::principal::Session;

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
    fn a_client_past_its_sockets_is_refused_while_another_opens_and_a_close_gives_one_back() {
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
        assert_eq!(reopened, Ok(SocketId::new(6)));
    }
}
