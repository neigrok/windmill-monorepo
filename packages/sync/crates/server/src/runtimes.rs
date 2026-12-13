use std::future::{Future, ready};
use std::panic;

use tokio::task;

use crate::errors::{AdapterReport, StoreFault, TransientCause};
use crate::ports::runtime::{Compute, Runtime};

// The work done where it is asked for, as a test or a single-threaded tool runs it.
#[derive(Default)]
pub struct InlineRuntime;

impl InlineRuntime {
    pub fn new() -> Self {
        Self
    }
}

impl Runtime for InlineRuntime {
    fn compute<W: Compute>(
        &self,
        work: W,
    ) -> impl Future<Output = Result<W::Output, StoreFault>> + Send {
        ready(Ok(work.compute()))
    }
}

// The work done on the engine runtime's blocking pool, so no admission's I/O waits behind it.
#[derive(Default)]
pub struct TokioRuntime;

impl TokioRuntime {
    pub const ADAPTER: &str = "tokio";

    pub fn new() -> Self {
        Self
    }
}

impl Runtime for TokioRuntime {
    async fn compute<W: Compute>(&self, work: W) -> Result<W::Output, StoreFault> {
        let finished = task::spawn_blocking(move || work.compute()).await;

        match finished {
            Ok(output) => Ok(output),
            Err(error) if error.is_panic() => panic::resume_unwind(error.into_panic()),
            Err(error) => {
                let report = AdapterReport::new(Self::ADAPTER, &error.to_string());
                Err(StoreFault::Transient(TransientCause::Shutdown(report)))
            }
        }
    }
}
