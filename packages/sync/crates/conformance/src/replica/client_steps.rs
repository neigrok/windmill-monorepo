use sync_core::id::ScopeRef;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_replica::instance::open::OpenScope;
use sync_replica::views::view::ViewKind;

use crate::corpus::CorpusFile;
use crate::errors::{CorpusError, HostError};
use crate::names::EntryName;

// The client-step runner's port: a host that holds one vector's store, whichever form of the replica's calls it makes.
pub trait StepHost {
    // A vector's given state: its device, written whole into a store that holds nothing.
    fn seed_device(&mut self, device: &Json) -> Result<(), HostError>;

    // The device the store holds, in the corpus's canonical form, read from its bodies and from nothing else.
    fn read_device(&self) -> Result<Canonical, HostError>;

    // A scope's records in the active replica, as drawn or as stored, with the names of those the view shows.
    fn read_view(&self, scope: &ScopeRef, kind: ViewKind) -> Result<Canonical, HostError>;

    // A product opens a scope in the host's one tab: one more holder of it. Answers as the corpus's step does, `gone` of a scope known gone and otherwise nothing.
    fn subscribe(&mut self, scope: &OpenScope) -> Result<Canonical, HostError>;

    // The scopes the active replica is subscribed to, with what the host's tab holds open, by their names.
    fn read_subscriptions(&self) -> Result<Canonical, HostError>;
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
            host.seed_device(device).map_err(failed)?;
            let read_back = host.read_device().map_err(failed)?;

            seeded.push((vector.name().clone(), read_back));
        }

        Ok(seeded)
    }
}
