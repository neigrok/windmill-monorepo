use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::live::hub::LiveLimits;
use crate::live::metrics::LiveMetrics;
use crate::live::outbox::CloseReason;
use crate::live::socket::{Socket, SocketId};
use crate::ports::principal::{Principal, SessionId, Sessions};

// Every open socket of the process and why each other one closed, and by session every socket that may yet
// be writing to its client, closed or not.
#[derive(Default)]
pub struct Roster {
    members: Mutex<Members>,
}

struct Members {
    next: SocketId,
    sockets: HashMap<SocketId, Arc<Socket>>,
    sessions: HashMap<SessionId, BTreeMap<SocketId, Arc<Socket>>>,
    closes: BTreeMap<&'static str, u64>,
}

impl Default for Members {
    fn default() -> Self {
        Self {
            next: SocketId::new(1),
            sockets: HashMap::new(),
            sessions: HashMap::new(),
            closes: BTreeMap::new(),
        }
    }
}

impl Roster {
    pub fn new() -> Self {
        Self::default()
    }

    // A new socket, found by its sessions from here on; none once the process holds all it may.
    pub fn enter(
        self: &Arc<Self>,
        principal: Principal,
        limits: LiveLimits,
    ) -> Option<Arc<Socket>> {
        let mut members = self.members();
        if members.sockets.len() >= limits.sockets() {
            return None;
        }

        let id = members.next;
        members.next = id.next();
        let socket = Arc::new(Socket::new(id, principal, Arc::clone(self), limits));
        members.sockets.insert(id, Arc::clone(&socket));

        for session in socket.principal().sessions().map(Sessions::ids).unwrap_or_default() {
            let opened = members.sessions.entry(session.clone()).or_default();
            opened.insert(id, Arc::clone(&socket));
        }
        Some(socket)
    }

    // A socket closes: it counts no more, though its sessions still find it.
    pub fn leave(&self, socket: &Socket, reason: CloseReason) {
        let mut members = self.members();
        if members.sockets.remove(&socket.id()).is_some() {
            *members.closes.entry(reason.name()).or_default() += 1;
        }
    }

    // A socket no write of can begin any more: its sessions find it no more either.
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
    }

    pub fn find_by_session(&self, session: &SessionId) -> Vec<Arc<Socket>> {
        let members = self.members();
        members.sessions.get(session).into_iter().flat_map(BTreeMap::values).cloned().collect()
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
    use crate::ports::principal::Session;

    #[test]
    fn a_session_finds_a_closed_socket_until_its_writer_is_gone_and_is_then_forgotten() {
        let roster = Arc::new(Roster::new());
        let john = AccountId::new("John Doe").unwrap();
        let session = SessionId::new("phone");
        let expires_at = EpochMs::new(9_000).unwrap();
        let session_of_john = Session::new(session.clone(), john, expires_at);
        let principal = Principal::Account(Sessions::new(session_of_john));
        let found = || roster.find_by_session(&session).len();

        let first = roster.enter(principal.clone(), LiveLimits::new()).unwrap();
        let second = roster.enter(principal, LiveLimits::new()).unwrap();
        first.close(CloseReason::Departed);
        let after_close = (found(), roster.metrics().sockets());
        first.forget();
        let after_writer = found();
        second.close(CloseReason::Departed);
        second.forget();

        assert_eq!((after_close, after_writer, found()), ((2, 1), 1, 0));
        assert!(roster.members().sessions.is_empty());
    }
}
