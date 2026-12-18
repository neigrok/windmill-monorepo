use std::future::Future;
use std::time::Duration;

use crate::errors::LatencyError;
use crate::latency::scenario::{Samples, Scenario};

// One side of a comparison: a build of the library answering one round's p99 of one scenario at a time.
pub trait Contender {
    fn round(&mut self) -> impl Future<Output = Result<Duration, LatencyError>>;
}

// A scenario run in this process, warmed up by a tenth of a round before its first.
pub struct Local<S> {
    scenario: S,
    warm: bool,
}

impl<S: Scenario> Local<S> {
    const WARM_UP_SHARE: usize = 10;

    pub fn new(scenario: S) -> Self {
        Self {
            scenario,
            warm: false,
        }
    }

    pub async fn close(self) -> Result<(), LatencyError> {
        self.scenario.close().await
    }
}

impl<S: Scenario> Contender for Local<S> {
    async fn round(&mut self) -> Result<Duration, LatencyError> {
        if !self.warm {
            for _ in 0..S::RUNS / Self::WARM_UP_SHARE {
                self.scenario.time_once().await?;
            }
            self.warm = true;
        }

        let mut runs = Vec::with_capacity(S::RUNS);
        for _ in 0..S::RUNS {
            runs.push(self.scenario.time_once().await?);
        }

        Ok(Samples::new(runs).quantile(99))
    }
}
