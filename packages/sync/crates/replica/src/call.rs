use sync_core::declarations::registry::Registry;
use sync_core::json::Json;

use crate::decisions::commit::Commit;
use crate::decisions::commit_act::CommitAct;
use crate::decisions::dismiss::Dismiss;
use crate::decisions::holds::release::Release;
use crate::decisions::holds::release_all::ReleaseAll;
use crate::decisions::holds::release_due::ReleaseDue;
use crate::decisions::holds::undo::Undo;
use crate::decisions::lifecycle::ask_sign_in::AskSignIn;
use crate::decisions::lifecycle::begin_sign_in::BeginSignIn;
use crate::decisions::lifecycle::begin_sign_out::BeginSignOut;
use crate::decisions::lifecycle::cancel_sign_in::CancelSignIn;
use crate::decisions::lifecycle::cancel_sign_out::CancelSignOut;
use crate::decisions::lifecycle::clear_cleanup::ClearCleanup;
use crate::decisions::lifecycle::discard_unsent::DiscardUnsent;
use crate::decisions::lifecycle::end_session::EndSession;
use crate::decisions::lifecycle::engine_start::EngineStart;
use crate::decisions::lifecycle::epoch_change::EpochChange;
use crate::decisions::lifecycle::flush_sign_out::FlushSignOut;
use crate::decisions::lifecycle::hear_session::HearSession;
use crate::decisions::lifecycle::reidentify::Reidentify;
use crate::decisions::lifecycle::sign_in::SignIn;
use crate::decisions::lifecycle::sign_out::SignOut;
use crate::decisions::puller::forget::Forget;
use crate::decisions::puller::frame::Frame;
use crate::decisions::puller::pull::Pull;
use crate::decisions::puller::pull_response::PullResponse;
use crate::decisions::puller::reconcile::Reconcile;
use crate::decisions::seed_device::SeedDevice;
use crate::decisions::sender::hello::Hello;
use crate::decisions::sender::push::Push;
use crate::decisions::sender::push_response::PushResponse;
use crate::decisions::subscribe::Subscribe;
use crate::errors::FrameFault;
use crate::errors::Stopped;
use crate::given::Given;
use crate::heard::live::LiveWord;
use crate::heard::peer::PeerPost;
use crate::heard::presence::PresenceWord;
use crate::heard::puller::PullerWord;
use crate::heard::sender::SenderWord;
use crate::hooks::questions::HookAnswer;
use crate::identity::Minted;
use crate::outcome::Answer;
use crate::queries::anchor_place::AnchorPlaceQuery;
use crate::queries::anon_count::AnonCountQuery;
use crate::queries::basis::Basis;
use crate::queries::binding::BindingQuery;
use crate::queries::cleanup_owed::CleanupOwedQuery;
use crate::queries::device::DeviceQuery;
use crate::queries::device_rows::DeviceRowsQuery;
use crate::queries::due::DueQuery;
use crate::queries::freshness::FreshnessQuery;
use crate::queries::head::HeadQuery;
use crate::queries::last_place::LastPlaceQuery;
use crate::queries::notices::NoticesQuery;
use crate::queries::pending_records::PendingRecordsQuery;
use crate::queries::pulled::PulledQuery;
use crate::queries::queued_commands::QueuedCommandsQuery;
use crate::queries::record_id::RecordIdQuery;
use crate::queries::records::RecordsQuery;
use crate::queries::referring::ReferringQuery;
use crate::queries::room::RoomQuery;
use crate::queries::spent::SpentQuery;
use crate::queries::standing::StandingQuery;
use crate::queries::subscriptions::SubscriptionsQuery;
use crate::queries::typed_query::TypedQuery;
use crate::queries::undo_offers::UndoOffersQuery;
use crate::queries::unsent_writes::UnsentWritesQuery;
use crate::queries::view::ViewQuery;
use crate::store::slice::SliceReader;

// What `decide` is asked for, of a closed list. A request that is one client step of the corpus has that step's name, and holds what it took of what its host gave.
#[derive(Clone, Debug)]
pub enum Request {
    SeedDevice(SeedDevice),
    Subscribe(Box<Subscribe>),
    Commit(Box<Commit>),
    CommitAct(Box<CommitAct>),
    EngineStart(EngineStart),
    Dismiss(Dismiss),
    Release(Release),
    ReleaseAll(ReleaseAll),
    ReleaseDue(ReleaseDue),
    Undo(Undo),
    BeginSignIn(BeginSignIn),
    AskSignIn(AskSignIn),
    SignIn(SignIn),
    SignOut(SignOut),
    BeginSignOut(BeginSignOut),
    FlushSignOut(FlushSignOut),
    CancelSignOut(CancelSignOut),
    ClearCleanup(ClearCleanup),
    CancelSignIn(CancelSignIn),
    HearSession(HearSession),
    EndSession(EndSession),
    DiscardUnsent(DiscardUnsent),
    Reidentify(Box<Reidentify>),
    EpochChange(Box<EpochChange>),
    Push(Box<Push>),
    PushResponse(Box<PushResponse>),
    Hello(Box<Hello>),
    Pull(Box<Pull>),
    PullResponse(Box<PullResponse>),
    Frame(Box<Frame>),
    Reconcile(Box<Reconcile>),
    Forget(Box<Forget>),
}

impl Request {
    pub fn name(&self) -> &'static str {
        match self {
            Self::SeedDevice(_) => SeedDevice::NAME,
            Self::Subscribe(_) => Subscribe::NAME,
            Self::Commit(_) => Commit::NAME,
            Self::CommitAct(_) => CommitAct::NAME,
            Self::EngineStart(_) => EngineStart::NAME,
            Self::Dismiss(_) => Dismiss::NAME,
            Self::Release(_) => Release::NAME,
            Self::ReleaseAll(_) => ReleaseAll::NAME,
            Self::ReleaseDue(_) => ReleaseDue::NAME,
            Self::Undo(_) => Undo::NAME,
            Self::BeginSignIn(_) => BeginSignIn::NAME,
            Self::AskSignIn(_) => AskSignIn::NAME,
            Self::SignIn(_) => SignIn::NAME,
            Self::SignOut(_) => SignOut::NAME,
            Self::BeginSignOut(_) => BeginSignOut::NAME,
            Self::FlushSignOut(_) => FlushSignOut::NAME,
            Self::CancelSignOut(_) => CancelSignOut::NAME,
            Self::ClearCleanup(_) => ClearCleanup::NAME,
            Self::CancelSignIn(_) => CancelSignIn::NAME,
            Self::HearSession(_) => HearSession::NAME,
            Self::EndSession(_) => EndSession::NAME,
            Self::DiscardUnsent(_) => DiscardUnsent::NAME,
            Self::Reidentify(_) => Reidentify::NAME,
            Self::EpochChange(_) => EpochChange::NAME,
            Self::Push(_) => Push::NAME,
            Self::PushResponse(_) => PushResponse::NAME,
            Self::Hello(_) => Hello::NAME,
            Self::Pull(_) => Pull::NAME,
            Self::PullResponse(_) => PullResponse::NAME,
            Self::Frame(_) => Frame::NAME,
            Self::Reconcile(reconcile) => reconcile.name(),
            Self::Forget(_) => Forget::NAME,
        }
    }

    // A request by its name, from the arguments of the corpus's step of that name and what its host gave beside them. The request takes what it reads of that, and what it cannot read is a fault of the call's shape, at its place.
    pub fn decode(
        registry: &Registry,
        name: &str,
        args: &Json,
        mut given: Given,
    ) -> Result<Self, FrameFault> {
        let request = match name {
            SeedDevice::NAME => Self::SeedDevice(SeedDevice::decode(registry, args)?),
            Subscribe::NAME => Self::Subscribe(Box::new(Subscribe::decode(args, &mut given)?)),
            Commit::NAME => {
                let commit = Commit::decode(registry, args, &mut given)?;
                Self::Commit(Box::new(commit))
            }
            CommitAct::NAME => {
                let commit_act = CommitAct::decode(registry, args, &mut given)?;
                Self::CommitAct(Box::new(commit_act))
            }
            EngineStart::NAME => Self::EngineStart(EngineStart::decode(args, &mut given)?),
            Dismiss::NAME => Self::Dismiss(Dismiss::decode(args)?),
            Release::NAME => Self::Release(Release::decode(args)?),
            ReleaseAll::NAME => Self::ReleaseAll(ReleaseAll::decode(args)?),
            ReleaseDue::NAME => Self::ReleaseDue(ReleaseDue::decode(args, &mut given)?),
            Undo::NAME => Self::Undo(Undo::decode(args)?),
            BeginSignIn::NAME => Self::BeginSignIn(BeginSignIn::decode(args)?),
            AskSignIn::NAME => Self::AskSignIn(AskSignIn::decode(args, &mut given)?),
            SignIn::NAME => Self::SignIn(SignIn::decode(args, &mut given)?),
            SignOut::NAME => Self::SignOut(SignOut::decode(args, &mut given)?),
            BeginSignOut::NAME => Self::BeginSignOut(BeginSignOut::decode(args, &mut given)?),
            FlushSignOut::NAME => Self::FlushSignOut(FlushSignOut::decode(args, &mut given)?),
            CancelSignOut::NAME => Self::CancelSignOut(CancelSignOut::decode(args)?),
            ClearCleanup::NAME => Self::ClearCleanup(ClearCleanup::decode(args)?),
            CancelSignIn::NAME => Self::CancelSignIn(CancelSignIn::decode(args)?),
            HearSession::NAME => Self::HearSession(HearSession::decode(args)?),
            EndSession::NAME => Self::EndSession(EndSession::decode(args)?),
            DiscardUnsent::NAME => Self::DiscardUnsent(DiscardUnsent::decode(args)?),
            Reidentify::NAME => Self::Reidentify(Box::new(Reidentify::decode(args, &mut given)?)),
            EpochChange::NAME => {
                Self::EpochChange(Box::new(EpochChange::decode(args, &mut given)?))
            }
            Push::NAME => Self::Push(Box::new(Push::decode(args, &mut given)?)),
            Pull::NAME => Self::Pull(Box::new(Pull::decode(args, &mut given)?)),
            PullResponse::NAME => {
                let response = PullResponse::decode(registry, args, &mut given)?;
                Self::PullResponse(Box::new(response))
            }
            Frame::NAME => Self::Frame(Box::new(Frame::decode(args, &mut given)?)),
            Reconcile::NAME | Reconcile::UNSUBSCRIBE => {
                Self::Reconcile(Box::new(Reconcile::decode(name, args, &mut given)?))
            }
            Forget::NAME => Self::Forget(Box::new(Forget::decode(args, &mut given)?)),
            PushResponse::NAME => {
                Self::PushResponse(Box::new(PushResponse::decode(args, &mut given)?))
            }
            Hello::NAME => Self::Hello(Box::new(Hello::decode(args, &mut given)?)),
            _ => return Err(FrameFault::shape("request", "a request of the closed list")),
        };
        given.finish()?;

        Ok(request)
    }
}

// One request with the arguments its decision may take: whatever a decision reads that no store holds rides here.
#[derive(Clone, Debug)]
pub struct Call {
    request: Request,
}

impl Call {
    pub fn new(request: Request) -> Self {
        Self { request }
    }

    pub fn request(&self) -> &Request {
        &self.request
    }

    // The same call with an id its host minted for it since, which its `Lacks` named. One its request takes none of is spent, and the next evaluation lacks it as the last did.
    pub fn with_minted(self, minted: Minted) -> Self {
        let request = match self.request {
            Request::Commit(commit) => Request::Commit(Box::new(commit.with_minted(minted))),
            Request::CommitAct(act) => Request::CommitAct(Box::new(act.with_minted(minted))),
            Request::EngineStart(start) => Request::EngineStart(start.with_minted(minted)),
            Request::SignIn(sign_in) => Request::SignIn(sign_in.with_minted(minted)),
            Request::SignOut(sign_out) => Request::SignOut(sign_out.with_minted(minted)),
            Request::Reidentify(reidentify) => {
                Request::Reidentify(Box::new(reidentify.with_minted(minted)))
            }
            Request::EpochChange(change) => {
                Request::EpochChange(Box::new(change.with_minted(minted)))
            }
            Request::PushResponse(response) => {
                Request::PushResponse(Box::new(response.with_minted(minted)))
            }
            Request::PullResponse(response) => {
                Request::PullResponse(Box::new(response.with_minted(minted)))
            }
            request @ (Request::SeedDevice(_)
            | Request::Subscribe(_)
            | Request::Dismiss(_)
            | Request::Release(_)
            | Request::ReleaseAll(_)
            | Request::ReleaseDue(_)
            | Request::Undo(_)
            | Request::BeginSignIn(_)
            | Request::AskSignIn(_)
            | Request::BeginSignOut(_)
            | Request::FlushSignOut(_)
            | Request::CancelSignOut(_)
            | Request::ClearCleanup(_)
            | Request::CancelSignIn(_)
            | Request::HearSession(_)
            | Request::EndSession(_)
            | Request::DiscardUnsent(_)
            | Request::Push(_)
            | Request::Hello(_)
            | Request::Pull(_)
            | Request::Frame(_)
            | Request::Reconcile(_)
            | Request::Forget(_)) => request,
        };
        Self::new(request)
    }

    // The same call with what the products answered a question of it since, beside what they answered before. A request that asks none leaves it, and the next evaluation asks as the last did.
    pub fn with_hook_answer(self, answer: HookAnswer) -> Self {
        let request = match self.request {
            Request::AskSignIn(ask) => Request::AskSignIn(ask.with_hook_answer(answer)),
            Request::SignIn(sign_in) => Request::SignIn(sign_in.with_hook_answer(answer)),
            Request::SignOut(sign_out) => Request::SignOut(sign_out.with_hook_answer(answer)),
            Request::PushResponse(response) => {
                Request::PushResponse(Box::new(response.with_hook_answer(answer)))
            }
            request @ (Request::SeedDevice(_)
            | Request::Subscribe(_)
            | Request::Commit(_)
            | Request::CommitAct(_)
            | Request::EngineStart(_)
            | Request::Dismiss(_)
            | Request::Release(_)
            | Request::ReleaseAll(_)
            | Request::ReleaseDue(_)
            | Request::Undo(_)
            | Request::BeginSignIn(_)
            | Request::BeginSignOut(_)
            | Request::FlushSignOut(_)
            | Request::CancelSignOut(_)
            | Request::ClearCleanup(_)
            | Request::CancelSignIn(_)
            | Request::HearSession(_)
            | Request::EndSession(_)
            | Request::DiscardUnsent(_)
            | Request::Reidentify(_)
            | Request::EpochChange(_)
            | Request::Push(_)
            | Request::Hello(_)
            | Request::Pull(_)
            | Request::PullResponse(_)
            | Request::Frame(_)
            | Request::Reconcile(_)
            | Request::Forget(_)) => request,
        };
        Self::new(request)
    }

    // The same call with random bytes its host drew for it since, beside those it had. A request that reads none leaves them.
    pub fn with_draws(self, drawn: &[u8]) -> Self {
        let request = match self.request {
            Request::Commit(commit) => Request::Commit(Box::new(commit.with_draws(drawn))),
            Request::CommitAct(act) => Request::CommitAct(Box::new(act.with_draws(drawn))),
            Request::PushResponse(response) => {
                Request::PushResponse(Box::new(response.with_draws(drawn)))
            }
            Request::PullResponse(response) => {
                Request::PullResponse(Box::new(response.with_draws(drawn)))
            }
            Request::Hello(hello) => Request::Hello(Box::new(hello.with_draws(drawn))),
            Request::Frame(frame) => Request::Frame(Box::new(frame.with_draws(drawn))),
            request @ (Request::SeedDevice(_)
            | Request::Subscribe(_)
            | Request::EngineStart(_)
            | Request::Dismiss(_)
            | Request::Release(_)
            | Request::ReleaseAll(_)
            | Request::ReleaseDue(_)
            | Request::Undo(_)
            | Request::SignIn(_)
            | Request::SignOut(_)
            | Request::BeginSignIn(_)
            | Request::AskSignIn(_)
            | Request::BeginSignOut(_)
            | Request::FlushSignOut(_)
            | Request::CancelSignOut(_)
            | Request::ClearCleanup(_)
            | Request::CancelSignIn(_)
            | Request::HearSession(_)
            | Request::EndSession(_)
            | Request::DiscardUnsent(_)
            | Request::Reidentify(_)
            | Request::EpochChange(_)
            | Request::Push(_)
            | Request::Pull(_)
            | Request::Reconcile(_)
            | Request::Forget(_)) => request,
        };
        Self::new(request)
    }
}

// What `read` is asked for, of a closed list. A query that is one client step of the corpus has that step's name, and holds what it took of what its host gave. The rest are what a product's function reads through: the records it names, the spent ids among them, an id for a record it creates, its product's device rows, the records that name one, a capped type's room, a list's last member, the unsent gestures that write a record and a scope's queued commands. A product's notices are a step of the corpus.
#[derive(Debug)]
pub enum Query {
    Device(DeviceQuery),
    View(ViewQuery),
    Subscriptions(SubscriptionsQuery),
    Binding(BindingQuery),
    Head(HeadQuery),
    Records(RecordsQuery),
    Spent(SpentQuery),
    RecordId(RecordIdQuery),
    DeviceRows(DeviceRowsQuery),
    Referring(ReferringQuery),
    Room(RoomQuery),
    LastPlace(LastPlaceQuery),
    AnchorPlace(AnchorPlaceQuery),
    Pulled(PulledQuery),
    Notices(NoticesQuery),
    UnsentWrites(UnsentWritesQuery),
    QueuedCommands(QueuedCommandsQuery),
    PendingRecords(PendingRecordsQuery),
    UndoOffers(UndoOffersQuery),
    AnonCount(AnonCountQuery),
    CleanupOwed(CleanupOwedQuery),
    Standing(StandingQuery),
    Due(DueQuery),
    Freshness(FreshnessQuery),
}

impl Query {
    // A query by its name, from its arguments and what its host gave beside them, as a request is. A type or a kind of device row it names is held to the registry here, so one the registry does not declare is a fault of the call at its place.
    pub fn decode(
        registry: &Registry,
        name: &str,
        args: &Json,
        mut given: Given,
    ) -> Result<Self, FrameFault> {
        let query = match name {
            DeviceQuery::NAME => Self::Device(DeviceQuery::decode(args)?),
            ViewQuery::NAME => Self::View(ViewQuery::decode(registry, args)?),
            SubscriptionsQuery::NAME => {
                Self::Subscriptions(SubscriptionsQuery::decode(args, &mut given)?)
            }
            BindingQuery::NAME => Self::Binding(BindingQuery::decode(args)?),
            HeadQuery::NAME => Self::Head(HeadQuery::decode(args, &mut given)?),
            RecordsQuery::NAME => Self::Records(RecordsQuery::decode(registry, args)?),
            SpentQuery::NAME => Self::Spent(SpentQuery::decode(args)?),
            RecordIdQuery::NAME => {
                Self::RecordId(RecordIdQuery::decode(registry, args, &mut given)?)
            }
            DeviceRowsQuery::NAME => Self::DeviceRows(DeviceRowsQuery::decode(registry, args)?),
            ReferringQuery::NAME => Self::Referring(ReferringQuery::decode(registry, args)?),
            RoomQuery::NAME => Self::Room(RoomQuery::decode(registry, args)?),
            LastPlaceQuery::NAME => Self::LastPlace(LastPlaceQuery::decode(registry, args)?),
            AnchorPlaceQuery::NAME => Self::AnchorPlace(AnchorPlaceQuery::decode(registry, args)?),
            PulledQuery::NAME => Self::Pulled(PulledQuery::decode(args, &mut given)?),
            NoticesQuery::NAME => Self::Notices(NoticesQuery::decode(registry, args)?),
            UnsentWritesQuery::NAME => Self::UnsentWrites(UnsentWritesQuery::decode(args)?),
            QueuedCommandsQuery::NAME => Self::QueuedCommands(QueuedCommandsQuery::decode(args)?),
            PendingRecordsQuery::NAME => Self::PendingRecords(PendingRecordsQuery::decode(args)?),
            UndoOffersQuery::NAME => Self::UndoOffers(UndoOffersQuery::decode(args)?),
            AnonCountQuery::NAME => Self::AnonCount(AnonCountQuery::decode(args)?),
            CleanupOwedQuery::NAME => Self::CleanupOwed(CleanupOwedQuery::decode(args)?),
            StandingQuery::NAME => Self::Standing(StandingQuery::decode(args)?),
            DueQuery::NAME => Self::Due(DueQuery::decode(args)?),
            FreshnessQuery::NAME => Self::Freshness(FreshnessQuery::decode(args, &mut given)?),
            _ => return Err(FrameFault::shape("query", "a query of the closed list")),
        };
        given.finish()?;

        Ok(query)
    }
}

impl TypedQuery for Query {
    type Answer = Answer;

    fn name(&self) -> &'static str {
        match self {
            Self::Device(_) => DeviceQuery::NAME,
            Self::View(_) => ViewQuery::NAME,
            Self::Subscriptions(_) => SubscriptionsQuery::NAME,
            Self::Binding(_) => BindingQuery::NAME,
            Self::Head(_) => HeadQuery::NAME,
            Self::Records(_) => RecordsQuery::NAME,
            Self::Spent(_) => SpentQuery::NAME,
            Self::RecordId(_) => RecordIdQuery::NAME,
            Self::DeviceRows(_) => DeviceRowsQuery::NAME,
            Self::Referring(_) => ReferringQuery::NAME,
            Self::Room(_) => RoomQuery::NAME,
            Self::LastPlace(_) => LastPlaceQuery::NAME,
            Self::AnchorPlace(_) => AnchorPlaceQuery::NAME,
            Self::Pulled(_) => PulledQuery::NAME,
            Self::Notices(_) => NoticesQuery::NAME,
            Self::UnsentWrites(_) => UnsentWritesQuery::NAME,
            Self::QueuedCommands(_) => QueuedCommandsQuery::NAME,
            Self::PendingRecords(_) => PendingRecordsQuery::NAME,
            Self::UndoOffers(_) => UndoOffersQuery::NAME,
            Self::AnonCount(_) => AnonCountQuery::NAME,
            Self::CleanupOwed(_) => CleanupOwedQuery::NAME,
            Self::Standing(_) => StandingQuery::NAME,
            Self::Due(_) => DueQuery::NAME,
            Self::Freshness(_) => FreshnessQuery::NAME,
        }
    }

    fn basis(&self) -> Basis {
        match self {
            Self::Device(query) => query.basis(),
            Self::View(query) => query.basis(),
            Self::Subscriptions(query) => query.basis(),
            Self::Binding(query) => query.basis(),
            Self::Head(query) => query.basis(),
            Self::Records(query) => query.basis(),
            Self::Spent(query) => query.basis(),
            Self::RecordId(query) => query.basis(),
            Self::DeviceRows(query) => query.basis(),
            Self::Referring(query) => query.basis(),
            Self::Room(query) => query.basis(),
            Self::LastPlace(query) => query.basis(),
            Self::AnchorPlace(query) => query.basis(),
            Self::Pulled(query) => query.basis(),
            Self::Notices(query) => query.basis(),
            Self::UnsentWrites(query) => query.basis(),
            Self::QueuedCommands(query) => query.basis(),
            Self::PendingRecords(query) => query.basis(),
            Self::UndoOffers(query) => query.basis(),
            Self::AnonCount(query) => query.basis(),
            Self::CleanupOwed(query) => query.basis(),
            Self::Standing(query) => query.basis(),
            Self::Due(query) => query.basis(),
            Self::Freshness(query) => query.basis(),
        }
    }

    fn answer(&self, registry: &Registry, reader: &mut SliceReader<'_>) -> Result<Answer, Stopped> {
        match self {
            Self::Device(query) => {
                query.answer(registry, reader).map(|answer| Answer::Device(Box::new(answer)))
            }
            Self::View(query) => query.answer(registry, reader).map(Answer::View),
            Self::Subscriptions(query) => query.answer(registry, reader).map(Answer::Subscriptions),
            Self::Binding(query) => query.answer(registry, reader).map(Answer::Binding),
            Self::Head(query) => {
                query.answer(registry, reader).map(|answer| Answer::Head(Box::new(answer)))
            }
            Self::Records(query) => {
                query.answer(registry, reader).map(|answer| Answer::Records(Box::new(answer)))
            }
            Self::Spent(query) => query.answer(registry, reader).map(Answer::Spent),
            Self::RecordId(query) => query.answer(registry, reader).map(Answer::RecordId),
            Self::DeviceRows(query) => query.answer(registry, reader).map(Answer::DeviceRows),
            Self::Referring(query) => query.answer(registry, reader).map(Answer::View),
            Self::Room(query) => query.answer(registry, reader).map(Answer::Room),
            Self::LastPlace(query) => query.answer(registry, reader).map(Answer::LastPlace),
            Self::AnchorPlace(query) => query.answer(registry, reader).map(Answer::AnchorPlace),
            Self::Pulled(query) => query.answer(registry, reader).map(Answer::Pulled),
            Self::Notices(query) => query.answer(registry, reader).map(Answer::Notices),
            Self::UnsentWrites(query) => query.answer(registry, reader).map(Answer::UnsentWrites),
            Self::QueuedCommands(query) => {
                query.answer(registry, reader).map(Answer::QueuedCommands)
            }
            Self::PendingRecords(query) => {
                query.answer(registry, reader).map(Answer::PendingRecords)
            }
            Self::UndoOffers(query) => query.answer(registry, reader).map(Answer::UndoOffers),
            Self::AnonCount(query) => query.answer(registry, reader).map(Answer::AnonCount),
            Self::CleanupOwed(query) => query.answer(registry, reader).map(Answer::CleanupOwed),
            Self::Due(query) => query.answer(registry, reader).map(Answer::Due),
            Self::Freshness(query) => query.answer(registry, reader).map(Answer::Freshness),
            Self::Standing(query) => {
                query.answer(registry, reader).map(|standing| Answer::Standing(Box::new(standing)))
            }
        }
    }
}

// What `prepare` is told, of a closed list: what another tab of the store posted, what wakes the sender or the puller or lets it sleep, what became of the live socket, and whether a person is there.
#[derive(Debug)]
pub enum Heard {
    Peer(PeerPost),
    Sender(SenderWord),
    Puller(PullerWord),
    Live(LiveWord),
    Presence(PresenceWord),
}
