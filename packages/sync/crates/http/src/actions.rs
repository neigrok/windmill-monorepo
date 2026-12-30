use std::future::Future;
use std::sync::Arc;

use sync_core::clock::EpochMs;
use sync_server::actions::hello::Hello;
use sync_server::actions::open_live::{OpenLive, Upgrade};
use sync_server::actions::pull::{Pull, PullLimits};
use sync_server::actions::push::{Push, PushLimits};
use sync_server::client::ClientAddress;
use sync_server::engine::Engine;
use sync_server::envelope::{Answer, Envelope, Received};
use sync_server::errors::{ActionFault, BindingError, CredentialsFault};
use sync_server::live::hub::LiveHub;
use sync_server::live::subscriber::Subscriber;
use sync_server::ports::inverse::Inverses;
use sync_server::ports::principal::{Credentials, SessionReplicas};
use sync_server::ports::product::{Commands, Elsewhere, Projection, Rules};
use sync_server::ports::runtime::Runtime;
use sync_server::ports::store::Store;

// What the doors ask of the engine: `push` and `pull` run on the engine's threads, everything else where the doors do.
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

    // A live socket for whoever the upgrade is served as, counted as its client's; `address` counts an anonymous one.
    fn open_live(
        &self,
        received: &Received<'_>,
        address: ClientAddress,
    ) -> impl Future<Output = Result<Upgrade, ActionFault>> + Send;

    // Carries out what a live socket's client asks, until the socket closes.
    fn carry_out(&self, subscriber: Subscriber) -> impl Future<Output = ()> + Send;
}

// Hello, upgrades and `sub` read the doors' own store beside the engine's, so no admission's connection blocks them.
pub struct EngineActions<Rd, E, Cr, V> {
    reads: Rd,
    engine: Arc<E>,
    credentials: Arc<Cr>,
    session_replicas: V,
    hub: Arc<LiveHub>,
}

impl<Rd: Store, S: Store, R, C, I, E, P, Rt, Cr, V>
    EngineActions<Rd, Engine<S, R, C, I, E, P, Rt>, Cr, V>
{
    // Both stores read rows under one registry, whichever loads.
    pub fn new(
        reads: Rd,
        engine: Arc<Engine<S, R, C, I, E, P, Rt>>,
        credentials: Arc<Cr>,
        session_replicas: V,
        hub: Arc<LiveHub>,
    ) -> Result<Self, BindingError> {
        let registry = reads.registry();
        let bound = engine.binding().registry();
        if registry.fingerprint() != bound.fingerprint() {
            return Err(BindingError::ForeignRegistry {
                store: registry.name().into(),
                foreign_registry: registry.fingerprint(),
                binding: bound.name().into(),
                registry: bound.fingerprint(),
            });
        }

        Ok(Self {
            reads,
            engine,
            credentials,
            session_replicas,
            hub,
        })
    }
}

impl<Rd, S, R, C, I, E, P, Rt, Cr, V> Actions
    for EngineActions<Rd, Engine<S, R, C, I, E, P, Rt>, Cr, V>
where
    Rd: Store,
    S: Store,
    R: Rules<S::ProductStorage> + 'static,
    C: Commands<S::ProductStorage> + 'static,
    I: Inverses<S::ProductStorage> + 'static,
    E: Elsewhere<S::ProductStorage> + Elsewhere<S::Read> + Elsewhere<Rd::Read> + 'static,
    P: Projection<S::ProductStorage> + 'static,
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
            self.engine.binding().elsewhere(),
            PullLimits::new(),
        );
        pull.run(received, self.server_now()).await
    }

    async fn open_live(
        &self,
        received: &Received<'_>,
        address: ClientAddress,
    ) -> Result<Upgrade, ActionFault> {
        let open_live = OpenLive::new(&self.reads, &*self.credentials, &self.hub);
        open_live.run(received, address, self.server_now()).await
    }

    async fn carry_out(&self, subscriber: Subscriber) {
        subscriber.run(&self.reads, self.engine.binding().elsewhere()).await;
    }
}
