use sync_core::id::ScopeRef;

use crate::decisions::seed_device::SeedDevice;
use crate::views::view::ViewKind;

// What `decide` is asked for, of a closed list. A request that is one client step of the corpus has that step's name.
#[derive(Debug)]
pub enum Request {
    SeedDevice(SeedDevice),
}

impl Request {
    pub fn name(&self) -> &'static str {
        match self {
            Self::SeedDevice(_) => SeedDevice::NAME,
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

// What `read` is asked for, of a closed list. A query that is one client step of the corpus has that step's name.
#[derive(Debug)]
pub enum Query {
    // The whole store as the corpus's canonical device.
    Device,
    // A scope's records in the active replica, as drawn or as stored.
    View { scope: ScopeRef, kind: ViewKind },
}

impl Query {
    pub const DEVICE: &'static str = "device";
    pub const VIEW: &'static str = "view";

    pub fn name(&self) -> &'static str {
        match self {
            Self::Device => Self::DEVICE,
            Self::View { .. } => Self::VIEW,
        }
    }
}
