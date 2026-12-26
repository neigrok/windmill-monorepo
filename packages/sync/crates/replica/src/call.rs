use sync_core::declarations::registry::Registry;
use sync_core::json::Json;

use crate::decisions::seed_device::SeedDevice;
use crate::decisions::subscribe::Subscribe;
use crate::errors::FrameFault;
use crate::heard::peer::PeerPost;
use crate::instance::value::Instance;
use crate::queries::binding::BindingQuery;
use crate::queries::device::DeviceQuery;
use crate::queries::head::HeadQuery;
use crate::queries::subscriptions::SubscriptionsQuery;
use crate::queries::view::ViewQuery;

// What `decide` is asked for, of a closed list. A request that is one client step of the corpus has that step's name, and holds the instance where its decision takes one.
#[derive(Debug)]
pub enum Request {
    SeedDevice(SeedDevice),
    Subscribe(Subscribe),
}

impl Request {
    pub fn name(&self) -> &'static str {
        match self {
            Self::SeedDevice(_) => SeedDevice::NAME,
            Self::Subscribe(_) => Subscribe::NAME,
        }
    }

    // A request by its name, from the arguments of the corpus's step of that name and the instance its host holds for it. One that reads the instance is handed it and no other is, and what it cannot read is a fault of the call's shape, at its place.
    pub fn decode(
        registry: &Registry,
        name: &str,
        args: &Json,
        instance: Option<Instance>,
    ) -> Result<Self, FrameFault> {
        match (name, instance) {
            (SeedDevice::NAME, None) => {
                let seed_device = SeedDevice::decode(registry, args)?;
                Ok(Self::SeedDevice(seed_device))
            }
            (Subscribe::NAME, Some(instance)) => {
                let subscribe = Subscribe::decode(args, instance)?;
                Ok(Self::Subscribe(subscribe))
            }
            (SeedDevice::NAME, Some(_)) => Err(FrameFault::shape(
                "args",
                "the arguments of a request that reads no instance",
            )),
            (Subscribe::NAME, None) => Err(FrameFault::shape(
                "args.instance",
                "the instance its host holds",
            )),
            (_, Some(_) | None) => {
                Err(FrameFault::shape("request", "a request of the closed list"))
            }
        }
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

// What `read` is asked for, of a closed list. A query that is one client step of the corpus has that step's name, and holds the instance where its answer takes one.
#[derive(Debug)]
pub enum Query {
    Device(DeviceQuery),
    View(ViewQuery),
    Subscriptions(SubscriptionsQuery),
    Binding(BindingQuery),
    Head(HeadQuery),
}

impl Query {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Device(_) => DeviceQuery::NAME,
            Self::View(_) => ViewQuery::NAME,
            Self::Subscriptions(_) => SubscriptionsQuery::NAME,
            Self::Binding(_) => BindingQuery::NAME,
            Self::Head(_) => HeadQuery::NAME,
        }
    }

    // A query by its name, from its arguments and the instance its host holds for it, as a request is.
    pub fn decode(name: &str, args: &Json, instance: Option<Instance>) -> Result<Self, FrameFault> {
        match (name, instance) {
            (DeviceQuery::NAME, None) => {
                let device = DeviceQuery::decode(args)?;
                Ok(Self::Device(device))
            }
            (ViewQuery::NAME, None) => {
                let view = ViewQuery::decode(args)?;
                Ok(Self::View(view))
            }
            (SubscriptionsQuery::NAME, Some(instance)) => {
                let subscriptions = SubscriptionsQuery::decode(args, instance)?;
                Ok(Self::Subscriptions(subscriptions))
            }
            (BindingQuery::NAME, None) => {
                let binding = BindingQuery::decode(args)?;
                Ok(Self::Binding(binding))
            }
            (HeadQuery::NAME, Some(instance)) => {
                let head = HeadQuery::decode(args, instance)?;
                Ok(Self::Head(head))
            }
            (DeviceQuery::NAME | ViewQuery::NAME | BindingQuery::NAME, Some(_)) => Err(
                FrameFault::shape("args", "the arguments of a query that reads no instance"),
            ),
            (SubscriptionsQuery::NAME | HeadQuery::NAME, None) => Err(FrameFault::shape(
                "args.instance",
                "the instance its host holds",
            )),
            (_, Some(_) | None) => Err(FrameFault::shape("query", "a query of the closed list")),
        }
    }
}

// What `prepare` is told, of a closed list: so far what another tab of the store posted.
#[derive(Debug)]
pub enum Heard {
    Peer(PeerPost),
}
