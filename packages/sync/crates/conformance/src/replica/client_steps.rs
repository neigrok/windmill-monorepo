use sync_core::id::ScopeRef;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::stamp::Actor;
use sync_replica::decisions::seed_device::SeedDevice;
use sync_replica::decisions::subscribe::Subscribe;
use sync_replica::instance::open::OpenScope;
use sync_replica::queries::device::DeviceQuery;
use sync_replica::queries::subscriptions::SubscriptionsQuery;
use sync_replica::queries::view::ViewQuery;
use sync_replica::views::view::ViewKind;

use crate::corpus::CorpusFile;
use crate::errors::{CorpusError, HostError};
use crate::names::EntryName;

// The runner's table: one call by the name the replica knows it by, with the arguments of the corpus's step of that name, and whether its host hands it the instance it holds. Each call is written here once, for every host.
pub struct StepCall {
    name: &'static str,
    args: Json,
    takes_instance: bool,
}

impl StepCall {
    // The request for a vector's given state: its device, written whole into a store that holds nothing.
    pub fn seed_device(device: &Json) -> Self {
        Self {
            name: SeedDevice::NAME,
            args: ObjectBuilder::new().json("device", device.clone()).object(),
            takes_instance: false,
        }
    }

    // The query for the device the store holds, in the corpus's canonical form, read from its bodies and from nothing else.
    pub fn device() -> Self {
        Self {
            name: DeviceQuery::NAME,
            args: ObjectBuilder::new().object(),
            takes_instance: false,
        }
    }

    // The query for a scope's records in the active replica, with the names of those the view shows. Its arguments are the step's: the scope, and whether the held entries are drawn.
    pub fn view(scope: &ScopeRef, kind: ViewKind) -> Self {
        let with_held = match kind {
            ViewKind::Drawn => true,
            ViewKind::Stored => false,
        };
        let args =
            ObjectBuilder::new().str("scope", &scope.to_string()).bool("withHeld", with_held);

        Self {
            name: ViewQuery::NAME,
            args: args.object(),
            takes_instance: false,
        }
    }

    // The same query for the records named alone, each `[type, id]` as a view's `visible` names one. No step of the corpus asks it: it is what a decision reads of a scope, held by the proof.
    pub fn named_records(scope: &ScopeRef, kind: ViewKind, names: &[Json]) -> Self {
        let with_held = match kind {
            ViewKind::Drawn => true,
            ViewKind::Stored => false,
        };
        let args = ObjectBuilder::new()
            .str("scope", &scope.to_string())
            .bool("withHeld", with_held)
            .json("names", Json::Array(names.into()));

        Self {
            name: ViewQuery::NAME,
            args: args.object(),
            takes_instance: false,
        }
    }

    // The request by which a product opens a scope in the host's one tab: one more holder of it. It answers as the corpus's step does, `gone` of a scope known gone and otherwise nothing.
    pub fn subscribe(scope: &OpenScope) -> Self {
        Self {
            name: Subscribe::NAME,
            args: ObjectBuilder::new().str("scope", &scope.scope().to_string()).object(),
            takes_instance: true,
        }
    }

    // The query for the scopes the active replica is subscribed to, with what the host's tab holds open, by their names.
    pub fn subscriptions() -> Self {
        Self {
            name: SubscriptionsQuery::NAME,
            args: ObjectBuilder::new().object(),
            takes_instance: true,
        }
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    pub fn args(&self) -> &Json {
        &self.args
    }

    pub fn takes_instance(&self) -> bool {
        self.takes_instance
    }
}

// The actor a vector's engine instance starts with where the vector names none, as the corpus's README has it.
pub fn starting_actor() -> Actor {
    match Actor::new("r_aaaaaaaaaaaa") {
        Ok(actor) => actor,
        Err(_) => unreachable!("the corpus's starting actor is an actor"),
    }
}

// The client-step runner's port: a host that holds one vector's store and the instance of its one tab, and carries a call in whichever form of the replica's calls it makes. It knows no call by its name.
pub trait StepHost {
    // A request decided inside one transaction, its writes applied and its instance adopted. What it answered whoever asked, and null where it answers nothing.
    fn request(&mut self, call: &StepCall) -> Result<Canonical, HostError>;

    // A query answered inside one read transaction.
    fn query(&self, call: &StepCall) -> Result<Canonical, HostError>;
}

// Where the runner gets its hosts: a new one for each vector, whose store holds nothing.
pub trait StepHosts {
    fn open(&self) -> Box<dyn StepHost + '_>;
}

// The client-step runner, as far as it is built: it gives each vector a host of its own and seeds its device, and runs no step yet.
pub struct StepRunner<'h> {
    hosts: &'h dyn StepHosts,
}

impl<'h> StepRunner<'h> {
    pub fn new(hosts: &'h dyn StepHosts) -> Self {
        Self { hosts }
    }

    // Each vector of a file of client steps: the device it starts from, seeded into its host and read back from the store.
    pub fn seeded_devices(
        &self,
        file: &CorpusFile,
    ) -> Result<Vec<(EntryName, Canonical)>, CorpusError> {
        let mut seeded = Vec::new();
        for vector in file.vectors()? {
            let failed = |error: HostError| CorpusError::HostFailed {
                path: file.path().clone(),
                vector: vector.name().clone(),
                error,
            };
            if vector.input().get("steps").and_then(Json::as_array).is_none() {
                return Err(file.malformed(vector, "holds no list of steps"));
            }
            let Some(device) = vector.input().get("device") else {
                return Err(file.malformed(vector, "holds no device to start from"));
            };

            let mut host = self.hosts.open();
            host.request(&StepCall::seed_device(device)).map_err(failed)?;
            let read_back = host.query(&StepCall::device()).map_err(failed)?;

            seeded.push((vector.name().clone(), read_back));
        }

        Ok(seeded)
    }
}
