use sync_core::declarations::registry::Registry;
use sync_core::json::Json;

use crate::decisions::commit::Commit;
use crate::decisions::holds::release::Release;
use crate::decisions::holds::release_all::ReleaseAll;
use crate::decisions::holds::release_due::ReleaseDue;
use crate::decisions::holds::undo::Undo;
use crate::decisions::lifecycle::engine_start::EngineStart;
use crate::decisions::seed_device::SeedDevice;
use crate::decisions::subscribe::Subscribe;
use crate::errors::FrameFault;
use crate::given::Given;
use crate::heard::peer::PeerPost;
use crate::queries::binding::BindingQuery;
use crate::queries::device::DeviceQuery;
use crate::queries::head::HeadQuery;
use crate::queries::subscriptions::SubscriptionsQuery;
use crate::queries::undo_offers::UndoOffersQuery;
use crate::queries::view::ViewQuery;

// What `decide` is asked for, of a closed list. A request that is one client step of the corpus has that step's name, and holds what it took of what its host gave.
#[derive(Debug)]
pub enum Request {
    SeedDevice(SeedDevice),
    Subscribe(Subscribe),
    Commit(Box<Commit>),
    EngineStart(EngineStart),
    Release(Release),
    ReleaseAll(ReleaseAll),
    ReleaseDue(ReleaseDue),
    Undo(Undo),
}

impl Request {
    pub fn name(&self) -> &'static str {
        match self {
            Self::SeedDevice(_) => SeedDevice::NAME,
            Self::Subscribe(_) => Subscribe::NAME,
            Self::Commit(_) => Commit::NAME,
            Self::EngineStart(_) => EngineStart::NAME,
            Self::Release(_) => Release::NAME,
            Self::ReleaseAll(_) => ReleaseAll::NAME,
            Self::ReleaseDue(_) => ReleaseDue::NAME,
            Self::Undo(_) => Undo::NAME,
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
            Subscribe::NAME => Self::Subscribe(Subscribe::decode(args, &mut given)?),
            Commit::NAME => {
                let commit = Commit::decode(registry, args, &mut given)?;
                Self::Commit(Box::new(commit))
            }
            EngineStart::NAME => Self::EngineStart(EngineStart::decode(args, &mut given)?),
            Release::NAME => Self::Release(Release::decode(args)?),
            ReleaseAll::NAME => Self::ReleaseAll(ReleaseAll::decode(args)?),
            ReleaseDue::NAME => Self::ReleaseDue(ReleaseDue::decode(args, &mut given)?),
            Undo::NAME => Self::Undo(Undo::decode(args)?),
            _ => return Err(FrameFault::shape("request", "a request of the closed list")),
        };
        given.finish()?;

        Ok(request)
    }
}

// One request with the arguments its decision may take: whatever a decision reads that no store holds rides here.
#[derive(Debug)]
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
}

// What `read` is asked for, of a closed list. A query that is one client step of the corpus has that step's name, and holds what it took of what its host gave.
#[derive(Debug)]
pub enum Query {
    Device(DeviceQuery),
    View(ViewQuery),
    Subscriptions(SubscriptionsQuery),
    Binding(BindingQuery),
    Head(HeadQuery),
    UndoOffers(UndoOffersQuery),
}

impl Query {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Device(_) => DeviceQuery::NAME,
            Self::View(_) => ViewQuery::NAME,
            Self::Subscriptions(_) => SubscriptionsQuery::NAME,
            Self::Binding(_) => BindingQuery::NAME,
            Self::Head(_) => HeadQuery::NAME,
            Self::UndoOffers(_) => UndoOffersQuery::NAME,
        }
    }

    // A query by its name, from its arguments and what its host gave beside them, as a request is.
    pub fn decode(name: &str, args: &Json, mut given: Given) -> Result<Self, FrameFault> {
        let query = match name {
            DeviceQuery::NAME => Self::Device(DeviceQuery::decode(args)?),
            ViewQuery::NAME => Self::View(ViewQuery::decode(args)?),
            SubscriptionsQuery::NAME => {
                Self::Subscriptions(SubscriptionsQuery::decode(args, &mut given)?)
            }
            BindingQuery::NAME => Self::Binding(BindingQuery::decode(args)?),
            HeadQuery::NAME => Self::Head(HeadQuery::decode(args, &mut given)?),
            UndoOffersQuery::NAME => Self::UndoOffers(UndoOffersQuery::decode(args)?),
            _ => return Err(FrameFault::shape("query", "a query of the closed list")),
        };
        given.finish()?;

        Ok(query)
    }
}

// What `prepare` is told, of a closed list: so far what another tab of the store posted.
#[derive(Debug)]
pub enum Heard {
    Peer(PeerPost),
}
