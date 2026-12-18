use std::collections::BTreeMap;
use std::future::{Future, poll_fn};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use sync_core::declarations::registry::Registry;
use sync_core::id::AccountId;
use sync_core::json::Json;
use sync_memory::state::ServerState;
use sync_memory::store::{MemoryStore, finished};
use sync_probe::memory::MemoryProbeTables;
use sync_server::errors::{CredentialsFault, OpenError, StoreFault};
use sync_server::ports::principal::{Credentials, Session, SessionId, SessionToken};
use sync_server::ports::store::{Batch, Epoch, ScopeHead, Store, WriteTransaction};

// Stops whoever awaits it once, for the test to act in between, until it is polled again.
pub(crate) async fn pause() {
    let mut passed = false;
    poll_fn(|context| {
        if passed {
            return Poll::Ready(());
        }
        passed = true;
        context.waker().wake_by_ref();
        Poll::Pending
    })
    .await;
}

// A future the test runs one pause at a time.
pub(crate) struct Paused<T> {
    future: Pin<Box<dyn Future<Output = T>>>,
}

impl<T> Paused<T> {
    pub(crate) fn new(future: impl Future<Output = T> + 'static) -> Self {
        Self {
            future: Box::pin(future),
        }
    }

    pub(crate) fn step(&mut self) -> Option<T> {
        match self.future.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(output) => Some(output),
            Poll::Pending => None,
        }
    }
}

// A store in memory that pauses before each snapshot it opens and again after it.
pub(crate) struct PausedStore {
    store: MemoryStore<MemoryProbeTables>,
}

impl PausedStore {
    pub(crate) fn new(registry: Arc<Registry>) -> Self {
        let state = br#"{"epoch": "Epoch one", "clock": {"ms": 0, "counter": 0}, "accounts": {}}"#;
        let seeded = ServerState::seeded(&Json::parse(state).unwrap(), registry).unwrap();
        Self {
            store: seeded.into_store(),
        }
    }

    pub(crate) fn commit(&self, heads: &[ScopeHead]) {
        let mut batch = Batch::new();
        for head in heads {
            batch.put_scope(head.clone());
        }

        let store = &self.store;
        let committed = async { store.maintain().await?.commit(batch).await };
        finished(committed).unwrap();
    }
}

impl Store for PausedStore {
    type ProductStorage = <MemoryStore<MemoryProbeTables> as Store>::ProductStorage;
    type Write = <MemoryStore<MemoryProbeTables> as Store>::Write;
    type Read = <MemoryStore<MemoryProbeTables> as Store>::Read;

    fn registry(&self) -> &Arc<Registry> {
        self.store.registry()
    }

    async fn write(&self, account: &AccountId, epoch: &Epoch) -> Result<Self::Write, OpenError> {
        self.store.write(account, epoch).await
    }

    async fn maintain(&self) -> Result<Self::Write, StoreFault> {
        self.store.maintain().await
    }

    async fn read(&self) -> Result<Self::Read, StoreFault> {
        pause().await;
        let snapshot = self.store.read().await;
        pause().await;
        snapshot
    }
}

// The service's sessions, each by a token that is its id, resolved after a pause.
#[derive(Default)]
pub(crate) struct PausedSessions {
    live: Mutex<BTreeMap<SessionId, Session>>,
}

impl PausedSessions {
    pub(crate) fn add(&self, session: Session) {
        self.live.lock().unwrap().insert(session.id().clone(), session);
    }

    pub(crate) fn delete(&self, session: &SessionId) {
        self.live.lock().unwrap().remove(session);
    }
}

impl Credentials for PausedSessions {
    async fn resolve(&self, token: &SessionToken) -> Result<Option<Session>, CredentialsFault> {
        pause().await;
        Ok(self.live.lock().unwrap().get(&SessionId::new(token.as_str())).cloned())
    }
}
