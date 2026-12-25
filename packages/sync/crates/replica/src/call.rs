use crate::decisions::seed_device::SeedDevice;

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

// What `read` is asked for, of a closed list.
#[derive(Debug)]
pub enum Query {
    // The whole store as the corpus's canonical device.
    Device,
}

impl Query {
    pub const ALL: [Self; 1] = [Self::Device];

    pub fn name(&self) -> &'static str {
        match self {
            Self::Device => "device",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|query| query.name() == name)
    }
}
