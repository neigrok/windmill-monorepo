use sync_server::errors::StoreFault;
use sync_server::ports::product::{Committed, Projection};

use crate::tables::{ProbeTables, ProbeWrite};

// The probe keeps no read model: its tables hold only what its commands write.
#[derive(Default)]
pub struct ProbeProjection;

impl ProbeProjection {
    pub fn new() -> Self {
        Self
    }
}

impl<T: ProbeTables> Projection<T> for ProbeProjection {
    type Writes = Vec<ProbeWrite>;

    fn project(&self, _committed: &Committed) -> Vec<ProbeWrite> {
        Vec::new()
    }

    async fn write(&self, writes: Vec<ProbeWrite>, storage: &mut T) -> Result<(), StoreFault> {
        storage.write(&writes).await
    }
}
