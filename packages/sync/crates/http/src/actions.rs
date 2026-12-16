use std::future::Future;
use std::sync::Arc;

use sync_core::clock::EpochMs;
use sync_server::actions::hello::Hello;
use sync_server::actions::pull::{Pull, PullLimits};
use sync_server::actions::push::{Push, PushLimits};
use sync_server::engine::Engine;
use sync_server::envelope::{Answer, Envelope, Received};
use sync_server::errors::{ActionFault, BindingError, CredentialsFault};
use sync_server::ports::inverse::Inverses;
use sync_server::ports::principal::{Credentials, SessionReplicas};
use sync_server::ports::product::{Commands, Elsewhere, Projection, Rules};
use sync_server::ports::runtime::Runtime;
use sync_server::ports::store::Store;

// What the doors ask of the engine behind them. `envelope` and `hello` run where the doors do, `push` and
// `pull` on the engine's threads.
pub trait Actions: Send + Sync + 'static {
    fn server_now(&self) -> EpochMs;

    // Whom a request's head is served as, before its body is read.
    fn envelope(
        &self,
        received: &Received<'_>,
    ) -> impl Future<Output = Result<Envelope, CredentialsFault>> + Send;

    fn hello(
        &self,
        received: &Received<'_>,
    ) -> impl Future<Output = Result<Answer, ActionFault>> + Send;

    fn push(
        &self,
        received: &Received<'_>,
    ) -> impl Future<Output = Result<Answer, ActionFault>> + Send;

    fn pull(
        &self,
        received: &Received<'_>,
    ) -> impl Future<Output = Result<Answer, ActionFault>> + Send;
}

// A service's engine, its sessions, and a store of the doors' own beside the engine's: hello reads through
// it, so no admission's connection is waited for.
pub struct EngineActions<Rd, E, Cr, V> {
    reads: Rd,
    engine: Arc<E>,
    credentials: Arc<Cr>,
    session_replicas: V,
}

impl<Rd: Store, S: Store, R, C, I, E, P, Rt, Cr, V>
    EngineActions<Rd, Engine<S, R, C, I, E, P, Rt>, Cr, V>
{
    // Both stores read rows under one load of the registry.
    pub fn new(
        reads: Rd,
        engine: Arc<Engine<S, R, C, I, E, P, Rt>>,
        credentials: Arc<Cr>,
        session_replicas: V,
    ) -> Result<Self, BindingError> {
        let bound = engine.binding().registry();
        if !Arc::ptr_eq(reads.registry(), bound) {
            return Err(BindingError::ForeignRegistry {
                store: reads.registry().name().into(),
                binding: bound.name().into(),
            });
        }

        Ok(Self {
            reads,
            engine,
            credentials,
            session_replicas,
        })
    }
}

impl<Rd, S, R, C, I, E, P, Rt, Cr, V> Actions
    for EngineActions<Rd, Engine<S, R, C, I, E, P, Rt>, Cr, V>
where
    Rd: Store,
    S: Store,
    R: Rules<S::Write> + 'static,
    C: Commands<S::Write> + 'static,
    I: Inverses<S::Write> + 'static,
    E: Elsewhere<S::Write> + 'static,
    P: Projection<S::Write> + 'static,
    Rt: Runtime + 'static,
    Cr: Credentials + 'static,
    V: SessionReplicas + 'static,
{
    fn server_now(&self) -> EpochMs {
        self.engine.clock().server_now()
    }

    async fn envelope(&self, received: &Received<'_>) -> Result<Envelope, CredentialsFault> {
        received.envelope(self.reads.registry(), &*self.credentials).await
    }

    async fn hello(&self, received: &Received<'_>) -> Result<Answer, ActionFault> {
        let hello = Hello::new(&self.reads, &*self.credentials);
        hello.run(received, self.server_now()).await
    }

    async fn push(&self, received: &Received<'_>) -> Result<Answer, ActionFault> {
        let push = Push::new(
            &*self.engine,
            &*self.credentials,
            &self.session_replicas,
            PushLimits::new(),
        );
        push.run(received, self.server_now()).await
    }

    // Its beforePull commands run through the engine that serves it.
    async fn pull(&self, received: &Received<'_>) -> Result<Answer, ActionFault> {
        let pull = Pull::new(
            self.engine.store(),
            &*self.credentials,
            &*self.engine,
            PullLimits::new(),
        );
        pull.run(received, self.server_now()).await
    }
}
