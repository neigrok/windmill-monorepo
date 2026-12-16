use std::sync::Arc;

use sync_core::declarations::registry::Registry;
use sync_core::id::ScopeKey;
use sync_core::limits::PULL_MAX_SCOPES;

use crate::errors::StoreFault;
use crate::live::frame::{LiveFrame, LiveRequest};
use crate::live::hub::LiveHub;
use crate::live::outbox::CloseReason;
use crate::live::socket::{Followed, Socket};
use crate::pages::Target;
use crate::ports::principal::Principal;
use crate::ports::store::{ReadTransaction, ScopeHead, Store};

// Carries out what a live socket's client asks for. Let go of, even in the middle of a `sub`, it ends the
// socket, whose client could not tell what it follows, and all that it follows.
pub struct Subscriber {
    hub: Arc<LiveHub>,
    socket: Arc<Socket>,
}

impl Subscriber {
    pub(crate) fn new(hub: Arc<LiveHub>, socket: Arc<Socket>) -> Self {
        Self { hub, socket }
    }

    pub fn principal(&self) -> &Principal {
        self.socket.principal()
    }

    // Carries out every request, one after another, until the socket closes. A long `sub` waits here for its
    // answers to be read, so the door runs this beside its reads and its writes.
    pub async fn run<S: Store>(self, store: &S) {
        let mut running = Some(self);
        while let Some(subscriber) = running {
            running = subscriber.carry_out_next(store).await;
        }
    }

    // Waits for the next request in the order they came, carries it out and gives itself back, or ends with
    // the socket.
    pub async fn carry_out_next<S: Store>(self, store: &S) -> Option<Self> {
        match self.socket.next_request().await? {
            LiveRequest::Sub(scopes) => self.subscribe(store, &scopes).await,
            LiveRequest::Unsub(scopes) => self.unsubscribe(store.registry(), &scopes),
        }
        Some(self)
    }

    // As many scopes at a time as a pull may name, each time in a snapshot of their own.
    async fn subscribe<S: Store>(&self, store: &S, scopes: &[Arc<str>]) {
        for scopes in scopes.chunks(PULL_MAX_SCOPES) {
            self.socket.room(scopes.len()).await;

            let asked = Asked::new(self, store.registry(), scopes);
            if let Err(fault) = asked.decide(store).await {
                tracing::warn!(%fault, "a live socket closes: the trees its sub names were not read");
                return;
            }
        }
    }

    fn unsubscribe(&self, registry: &Registry, scopes: &[Arc<str>]) {
        for reference in scopes {
            let Some(target) = Target::new(registry, reference, self.socket.reader()) else {
                continue;
            };
            if self.socket.unfollow(target.key()) {
                self.hub.leave(target.key(), &self.socket);
            }
        }
    }
}

impl Drop for Subscriber {
    fn drop(&mut self) {
        self.socket.close(CloseReason::Departed);
        for scope in self.socket.take_following() {
            self.hub.leave(&scope, &self.socket);
        }
    }
}

// The scopes of one `sub`, each followed from here on and none decided yet. Only this reads the trees that
// decide them, so nothing is read before its changes are awaited.
struct Asked<'s> {
    subscriber: &'s Subscriber,
    scopes: Vec<(Arc<str>, Option<Target>)>,
}

impl<'s> Asked<'s> {
    // A scope followed already reads to its client by what the hub knows, so it asks nothing.
    fn new(subscriber: &'s Subscriber, registry: &Registry, references: &[Arc<str>]) -> Self {
        let socket = &subscriber.socket;
        let mut scopes = Vec::with_capacity(references.len());

        for reference in references {
            let target = Target::new(registry, reference, socket.reader());
            if let Some(target) = &target {
                match socket.follow(target.key()) {
                    Followed::Begun => subscriber.hub.ask(target.key(), socket),
                    Followed::Already => continue,
                    Followed::Closed => break,
                }
            }
            scopes.push((Arc::clone(reference), target));
        }

        Self { subscriber, scopes }
    }

    // Each scope as a pull would answer it, by one snapshot: let in, or answered and left, in order.
    async fn decide<S: Store>(self, store: &S) -> Result<(), StoreFault> {
        let Subscriber { hub, socket } = self.subscriber;
        let trees =
            self.find_trees(store).await.inspect_err(|_| socket.close(CloseReason::Unavailable))?;

        for (reference, target) in &self.scopes {
            match target {
                Some(target) => hub.decide(target.key(), reference, &trees, socket),
                None => {
                    socket.push(LiveFrame::NotFound(Arc::clone(reference)));
                }
            }
        }
        Ok(())
    }

    // The heads of the trees that say who reads these scopes; none is read for a product's alone.
    async fn find_trees<S: Store>(&self, store: &S) -> Result<Vec<ScopeHead>, StoreFault> {
        let targets = self.scopes.iter().filter_map(|(_, target)| target.as_ref());
        let mut tree_keys: Vec<ScopeKey> = targets.filter_map(Target::tree).cloned().collect();
        tree_keys.sort();
        tree_keys.dedup();

        if tree_keys.is_empty() {
            return Ok(Vec::new());
        }
        store.read().await?.find_scopes(&tree_keys).await
    }
}
