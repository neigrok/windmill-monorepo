use std::collections::{HashSet, VecDeque};
use std::future::Future;
use std::mem;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};

use sync_core::clock::EpochMs;
use sync_core::id::ScopeKey;
use tokio::sync::Notify;

use crate::access::Reader;
use crate::live::frame::{LiveFrame, LiveRequest};
use crate::live::hub::LiveLimits;
use crate::live::outbox::CloseReason;
use crate::live::roster::Roster;
use crate::ports::principal::{Principal, Sessions};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SocketId(u64);

impl SocketId {
    pub fn new(number: u64) -> Self {
        Self(number)
    }

    pub fn next(self) -> Self {
        Self(self.0 + 1)
    }
}

// One live socket between the hub that fills its queue and the door that empties it: whom it is served
// as, the scopes it follows, the requests it has yet to carry out and the frames it has yet to send. It
// closes once, for the first reason given, and from then on holds and takes neither.
pub struct Socket {
    id: SocketId,
    principal: Principal,
    roster: Arc<Roster>,
    limits: LiveLimits,
    state: Mutex<SocketState>,
    // Held for each poll of a write to the client, and taken with no other lock held.
    writing: Mutex<()>,
    woken: Notify,
    requested: Notify,
    drained: Notify,
}

#[derive(Default)]
struct SocketState {
    closed: Option<CloseReason>,
    following: HashSet<ScopeKey>,
    requests: VecDeque<LiveRequest>,
    request_bytes: usize,
    frames: VecDeque<LiveFrame>,
    frame_bytes: usize,
}

// What became of a scope a `sub` names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Followed {
    Begun,
    Already,
    Closed,
}

impl Socket {
    pub fn new(
        id: SocketId,
        principal: Principal,
        roster: Arc<Roster>,
        limits: LiveLimits,
    ) -> Self {
        Self {
            id,
            principal,
            roster,
            limits,
            state: Mutex::new(SocketState::default()),
            writing: Mutex::new(()),
            woken: Notify::new(),
            requested: Notify::new(),
            drained: Notify::new(),
        }
    }

    pub fn id(&self) -> SocketId {
        self.id
    }

    pub fn principal(&self) -> &Principal {
        &self.principal
    }

    pub fn reader(&self) -> Reader<'_> {
        Reader::new(self.principal.account())
    }

    pub fn expires_at(&self) -> Option<EpochMs> {
        self.principal.sessions().map(Sessions::expires_at)
    }

    // How many scopes it follows, and the frames and bytes it holds.
    pub fn load(&self) -> (usize, usize, usize) {
        let state = self.state();
        (state.following.len(), state.frames.len(), state.frame_bytes)
    }

    // Begins to follow a scope, unless it does already. One past the bound closes it.
    pub fn follow(&self, scope: &ScopeKey) -> Followed {
        let max = self.limits.subscriptions();
        let mut state = self.state();
        if state.closed.is_some() {
            return Followed::Closed;
        }
        if state.following.contains(scope) {
            return Followed::Already;
        }
        if state.following.len() >= max {
            self.close_held(state, CloseReason::TooManySubscriptions { max });
            return Followed::Closed;
        }

        state.following.insert(scope.clone());
        Followed::Begun
    }

    // Whether it followed the scope until now.
    pub fn unfollow(&self, scope: &ScopeKey) -> bool {
        self.state().following.remove(scope)
    }

    // The scopes it still followed when it closed, for the audiences it leaves.
    pub fn take_following(&self) -> HashSet<ScopeKey> {
        mem::take(&mut self.state().following)
    }

    // Keeps a request for its turn. One past what may wait closes the socket.
    pub fn push_request(&self, request: LiveRequest) {
        let mut state = self.state();
        if state.closed.is_some() {
            return;
        }

        let bytes = state.request_bytes + request.size();
        let max = self.limits.request_bytes().get();
        if bytes > max {
            self.close_held(state, CloseReason::TooManyRequests { bytes, max });
            return;
        }

        state.requests.push_back(request);
        state.request_bytes = bytes;
        drop(state);
        self.requested.notify_one();
    }

    // The next request in the order they came, as soon as there is one, and none once the socket closes.
    pub async fn next_request(&self) -> Option<LiveRequest> {
        loop {
            {
                let mut state = self.state();
                if state.closed.is_some() {
                    return None;
                }
                if let Some(request) = state.requests.pop_front() {
                    state.request_bytes -= request.size();
                    return Some(request);
                }
            }
            self.requested.notified().await;
        }
    }

    // Queues a frame, and says whether the socket is still open. It never waits: a frame the queue has no
    // room for closes it.
    pub fn push(&self, frame: LiveFrame) -> bool {
        let mut state = self.state();
        if state.closed.is_some() {
            return false;
        }

        let bytes = state.frame_bytes + frame.size();
        if state.frames.len() >= self.limits.queue_frames()
            || bytes > self.limits.queue_bytes().get()
        {
            let reason = CloseReason::SlowReader {
                frames: state.frames.len(),
                bytes: state.frame_bytes,
            };
            self.close_held(state, reason);
            return false;
        }

        let was_empty = state.frames.is_empty();
        state.frames.push_back(frame);
        state.frame_bytes = bytes;
        drop(state);
        if was_empty {
            self.woken.notify_one();
        }
        true
    }

    // The next frame in the order they were queued, none while there is none, or why it sends no more.
    pub fn take(&self, now: EpochMs) -> Result<Option<LiveFrame>, CloseReason> {
        if let Some(reason) = self.closed(now) {
            return Err(reason);
        }

        let mut state = self.state();
        if let Some(reason) = state.closed {
            return Err(reason);
        }
        let Some(frame) = state.frames.pop_front() else {
            return Ok(None);
        };
        state.frame_bytes -= frame.size();
        drop(state);
        self.drained.notify_one();
        Ok(Some(frame))
    }

    // Why it is closed, if it is: one whose session has expired by `now` closes here.
    pub fn closed(&self, now: EpochMs) -> Option<CloseReason> {
        let state = self.state();
        if state.closed.is_some() {
            return state.closed;
        }

        let at = self.expires_at().filter(|at| *at <= now)?;
        let reason = CloseReason::SessionExpired { at };
        self.close_held(state, reason);
        Some(reason)
    }

    pub fn close(&self, reason: CloseReason) {
        let state = self.state();
        if state.closed.is_none() {
            self.close_held(state, reason);
        }
    }

    // Polls a write to its client once, unless the socket is closed by `now`.
    pub fn poll_write<W: Future>(
        &self,
        now: EpochMs,
        write: Pin<&mut W>,
        context: &mut Context<'_>,
    ) -> Result<Poll<W::Output>, CloseReason> {
        let writing = self.writing();
        if let Some(reason) = self.closed(now) {
            return Err(reason);
        }

        let polled = write.poll(context);
        drop(writing);
        Ok(polled)
    }

    // Waits out the poll of a write under way. As this returns on a closed socket, no other begins.
    pub fn finish_write(&self) {
        drop(self.writing());
    }

    // Its writer is gone, so no revocation looks for it any more.
    pub fn forget(&self) {
        self.roster.forget(self);
    }

    // Waits until the queue has room for this many frames, or the socket is closed.
    pub async fn room(&self, frames: usize) {
        loop {
            let drained = self.drained.notified();
            {
                let state = self.state();
                let fits = state.frames.len() + frames <= self.limits.queue_frames();
                if fits || state.frames.is_empty() || state.closed.is_some() {
                    return;
                }
            }
            drained.await;
        }
    }

    pub async fn woken(&self) {
        self.woken.notified().await;
    }

    // The one way a socket ends: what waits in it is freed with its state, then the roster counts it out.
    fn close_held(&self, mut state: MutexGuard<'_, SocketState>, reason: CloseReason) {
        state.closed = Some(reason);
        state.request_bytes = 0;
        state.frame_bytes = 0;
        let unheard = mem::take(&mut state.requests);
        let unsent = mem::take(&mut state.frames);
        drop(state);
        drop((unheard, unsent));

        self.roster.leave(self, reason);
        self.woken.notify_one();
        self.requested.notify_one();
        self.drained.notify_one();
    }

    fn writing(&self) -> MutexGuard<'_, ()> {
        self.writing.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn state(&self) -> MutexGuard<'_, SocketState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use sync_core::limits::ByteCount;

    use super::*;

    #[test]
    fn a_socket_closes_once_at_the_byte_its_queue_has_no_room_for_and_frees_what_it_held() {
        let roster = Arc::new(Roster::new());
        let gone = || LiveFrame::Gone("tree/b_00000001".into());
        let size = gone().size();
        let limits = LiveLimits::new().with_queue(10, ByteCount::new(2 * size));
        let socket = roster.enter(Principal::Anonymous, limits).unwrap();

        let filled = [socket.push(gone()), socket.push(gone())];
        let held = socket.load();
        let passed = socket.push(LiveFrame::Pong);
        socket.close(CloseReason::SessionRevoked);

        let reason = CloseReason::SlowReader {
            frames: 2,
            bytes: 2 * size,
        };
        assert_eq!((filled, held), ([true, true], (0, 2, 2 * size)));
        assert_eq!((passed, socket.load()), (false, (0, 0, 0)));
        assert_eq!(socket.take(EpochMs::ZERO), Err(reason));
        assert!(!socket.push(gone()));
        assert_eq!(*roster.metrics().closes(), [("slow-reader", 1)].into());
    }

    #[tokio::test]
    async fn requests_are_given_in_the_order_they_came_until_they_take_more_than_may_wait() {
        let roster = Arc::new(Roster::new());
        let request = |scope: &str| LiveRequest::Sub(vec![scope.into()]);
        let held: Arc<str> = "tree/b_00000001".into();
        let size = request("tree/b_00000001").size();
        let limits = LiveLimits::new().with_request_bytes(ByteCount::new(2 * size));
        let socket = roster.enter(Principal::Anonymous, limits).unwrap();

        let mut given = Vec::new();
        for round in ["tree/b_00000001", "tree/b_00000003"] {
            socket.push_request(request(round));
            socket.push_request(request("tree/b_00000002"));
            given.push(socket.next_request().await);
            given.push(socket.next_request().await);
        }
        // Two fit, the third closes the socket, and the fourth comes too late.
        for _ in 0..4 {
            socket.push_request(LiveRequest::Unsub(vec![Arc::clone(&held)]));
        }

        let asked = [
            "tree/b_00000001",
            "tree/b_00000002",
            "tree/b_00000003",
            "tree/b_00000002",
        ];
        let reason = CloseReason::TooManyRequests {
            bytes: 3 * size,
            max: 2 * size,
        };
        assert_eq!(given, asked.map(|scope| Some(request(scope))));
        assert_eq!(socket.next_request().await, None);
        assert_eq!(socket.take(EpochMs::ZERO), Err(reason));
        assert_eq!(Arc::strong_count(&held), 1);
    }

    #[test]
    fn a_read_frame_gives_its_bytes_back() {
        let roster = Arc::new(Roster::new());
        let gone = LiveFrame::Gone("tree/b_00000001".into());
        let limits = LiveLimits::new().with_queue(10, ByteCount::new(gone.size()));
        let socket = roster.enter(Principal::Anonymous, limits).unwrap();

        let mut taken = Vec::new();
        for _ in 0..3 {
            socket.push(gone.clone());
            taken.push(socket.take(EpochMs::ZERO));
        }

        let sent = Ok(Some(gone));
        assert_eq!(taken, [sent.clone(), sent.clone(), sent]);
        assert_eq!(socket.load(), (0, 0, 0));
    }
}
