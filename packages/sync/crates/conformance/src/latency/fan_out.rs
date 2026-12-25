use std::sync::Arc;
use std::time::{Duration, Instant};

use sync_core::clock::EpochMs;
use sync_core::id::{AccountId, ProductName, TreeId};
use sync_core::json::Json;
use sync_core::row::Row;
use sync_memory::clock::MemoryClock;
use sync_memory::store::MemoryStore;
use sync_memory::tables::{AccountTable, Tables};
use sync_probe::binding::ProbeBinding;
use sync_probe::memory::MemoryProbeTables;
use sync_server::live::hub::{LiveHub, LiveLimits};
use sync_server::ports::clock::Clock;
use sync_server::ports::publisher::{Frame, Publisher};
use sync_server::ports::store::{Batch, Epoch, ScopeHead};

use crate::errors::LatencyError;
use crate::families::live::LiveDevice;
use crate::latency::scenario::Scenario;

// One change of John Doe's public tree published on the live hub and taken from a thousand readers' sockets.
pub struct FanOut {
    hub: Arc<LiveHub>,
    readers: Vec<LiveDevice>,
    tree: ScopeHead,
    epoch: Epoch,
    rows: Box<str>,
}

impl FanOut {
    pub const READERS: usize = 1_000;

    pub async fn new() -> Result<Self, LatencyError> {
        let probe = ProbeBinding::new()?;
        let registry = Arc::clone(probe.registry());
        let john = AccountId::new("John Doe")?;
        let product = ScopeHead::product(john.clone(), ProductName::new("probe")?);
        let board = registry.type_id("board").ok_or(LatencyError::Undeclared("board"))?;
        let tree = ScopeHead::tree(
            TreeId::new("b_00000001")?,
            john,
            product.key().clone(),
            board,
        )?;
        let tree = tree.with_open(true);

        let tag = Row::decode(
            &registry,
            &Json::parse(
                br#"{"t": "tag", "id": "tag000001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"],
                     "born": "1000:0:r_aaaaaaaaaaaa", "f": {"label": ["Big task", "1000:0:r_aaaaaaaaaaaa"]},
                     "seq": 1, "rc": 1000, "ru": 1000}"#,
            )?,
        )?;
        let rows = tag.page_form().canonical().as_str().into();

        let epoch = Epoch::new("Epoch one")?;
        let mut batch = Batch::new();
        batch.put_scope(tree.clone());
        let mut tables = Tables::new(
            epoch.clone(),
            AccountTable::default(),
            MemoryProbeTables::default(),
        );
        tables.apply(&batch);
        let store = MemoryStore::new(registry, tables)?;

        let wall = Arc::new(MemoryClock::new(EpochMs::ZERO));
        let limits = LiveLimits::new().with_sockets(Self::READERS);
        let hub = Arc::new(LiveHub::new(wall as Arc<dyn Clock>).with_limits(limits));
        let followed = Json::String("tree/b_00000001".into());
        let mut readers = Vec::new();
        for reader in 1..=Self::READERS {
            let account = AccountId::new(&format!("Jane Doe {reader:04}"))?;
            let mut device =
                LiveDevice::open(&store, &hub, &account).await.map_err(LatencyError::Unopened)?;
            device.follow(&store, &[&followed]).await;
            readers.push(device);
        }

        Ok(Self {
            hub,
            readers,
            tree,
            epoch,
            rows,
        })
    }
}

impl Scenario for FanOut {
    const KEY: &str = "fan-out";
    const NAME: &str = "one frame to 1,000 followers";
    const BUDGET: Duration = Duration::from_millis(2);
    const RUNS: usize = 1_000;

    async fn time_once(&mut self) -> Result<Duration, LatencyError> {
        self.tree = self.tree.clone().with_seq(self.tree.seq().next());
        let frames = [Frame::Change {
            head: self.tree.clone(),
            epoch: self.epoch.clone(),
            rows: Some(self.rows.clone()),
        }];

        let started = Instant::now();
        self.hub.publish(&frames);
        let written =
            self.readers.iter_mut().filter_map(|reader| reader.take().ok().flatten()).count();
        let elapsed = started.elapsed();

        if written != self.readers.len() {
            return Err(LatencyError::Unexpected {
                scenario: Self::NAME,
                answer: format!(
                    "{written} of {} readers were sent the change",
                    self.readers.len()
                ),
            });
        }
        Ok(elapsed)
    }

    async fn close(self) -> Result<(), LatencyError> {
        Ok(())
    }
}
