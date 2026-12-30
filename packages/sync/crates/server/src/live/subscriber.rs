use std::collections::BTreeSet;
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
use crate::ports::product::{Elsewhere, HiddenOwners};
use crate::ports::store::{ReadTransaction, ScopeHead, Store};

// Let go of, even mid-`sub`, it ends the socket and all it follows, as its client could not tell what that is.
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

    // Carries out requests in turn until the socket closes; a long `sub` waits here, so it runs beside reads.
    pub async fn run<S: Store, E: Elsewhere<S::Read>>(self, store: &S, elsewhere: &E) {
        let mut running = Some(self);
        while let Some(subscriber) = running {
            running = subscriber.carry_out_next(store, elsewhere).await;
        }
    }

    // Carries out the next request in order and gives itself back, or ends with the socket.
    pub async fn carry_out_next<S: Store, E: Elsewhere<S::Read>>(
        self,
        store: &S,
        elsewhere: &E,
    ) -> Option<Self> {
        match self.socket.next_request().await? {
            LiveRequest::Sub(scopes) => self.subscribe(store, elsewhere, &scopes).await,
            LiveRequest::Unsub(scopes) => self.unsubscribe(store.registry(), &scopes),
        }
        Some(self)
    }

    // As many scopes at a time as a pull may name, each time in a snapshot of their own.
    async fn subscribe<S: Store, E: Elsewhere<S::Read>>(
        &self,
        store: &S,
        elsewhere: &E,
        scopes: &[Arc<str>],
    ) {
        for scopes in scopes.chunks(PULL_MAX_SCOPES) {
            self.socket.room(scopes.len()).await;

            let asked = Asked::new(self, store.registry(), scopes);
            if let Err(fault) = asked.decide(store, elsewhere).await {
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

// One `sub`'s scopes, followed from here, none decided; only this reads their trees, after awaiting changes.
struct Asked<'s> {
    subscriber: &'s Subscriber,
    scopes: Vec<(Arc<str>, Option<ScopeKey>)>,
}

impl<'s> Asked<'s> {
    // A scope followed already reads to its client by what the hub knows, so it asks nothing.
    fn new(subscriber: &'s Subscriber, registry: &Registry, references: &[Arc<str>]) -> Self {
        let socket = &subscriber.socket;
        let mut scopes = Vec::with_capacity(references.len());

        for reference in references {
            let target = Target::new(registry, reference, socket.reader());
            let key = target.map(|target| target.key().clone());
            if let Some(key) = &key {
                match socket.follow(key) {
                    Followed::Begun => subscriber.hub.ask(key, socket),
                    Followed::Already => continue,
                    Followed::Closed => break,
                }
            }
            scopes.push((Arc::clone(reference), key));
        }
        subscriber.hub.make_room_to_follow();

        Self { subscriber, scopes }
    }

    // Each scope as a pull would answer it, by one snapshot: let in, or answered and left, in order.
    async fn decide<S: Store, E: Elsewhere<S::Read>>(
        self,
        store: &S,
        elsewhere: &E,
    ) -> Result<(), StoreFault> {
        let Subscriber { hub, socket } = self.subscriber;
        let found = self.find_trees(store, elsewhere).await;
        let (trees, hidden) = found.inspect_err(|_| socket.close(CloseReason::Unavailable))?;
        let reader = socket.reader().with_hidden(&hidden);

        for (reference, key) in &self.scopes {
            match key {
                Some(key) => hub.decide(key, reference, &trees, reader, socket),
                None => {
                    socket.push(LiveFrame::NotFound(Arc::clone(reference)));
                }
            }
        }
        Ok(())
    }

    // The heads of the trees that say who reads these scopes, and whose of them its reader is not shown, in its turn.
    async fn find_trees<S: Store, E: Elsewhere<S::Read>>(
        &self,
        store: &S,
        elsewhere: &E,
    ) -> Result<(Vec<ScopeHead>, HiddenOwners), StoreFault> {
        let keys = self.scopes.iter().filter_map(|(_, key)| key.as_ref());
        if keys.clone().all(|key| key.place().tree().is_none()) {
            return Ok((Vec::new(), HiddenOwners::default()));
        }

        let _turn = self.subscriber.hub.read_turn().await;
        let trees: BTreeSet<ScopeKey> =
            keys.filter_map(|key| key.place().tree().map(ScopeKey::tree)).collect();
        let trees: Vec<ScopeKey> = trees.into_iter().collect();

        let mut snapshot = store.read().await?;
        let heads = snapshot.find_scopes(&trees).await?;
        let reader = self.subscriber.socket.reader();
        let hidden = HiddenOwners::find(elsewhere, reader, &heads, &mut snapshot).await?;
        Ok((heads, hidden))
    }
}
