use std::future::Future;
use std::time::Duration;

use crate::errors::LatencyError;

// A latency budget of sync-server.md §12.5: what one run does, timed alone.
pub trait Scenario {
    const KEY: &str;
    const NAME: &str;
    const BUDGET: Duration;
    const RUNS: usize;

    // One more run, with whatever readies it or follows it left out of the time it answers.
    fn time_once(&mut self) -> impl Future<Output = Result<Duration, LatencyError>>;

    // Its connections end and what it made is gone.
    fn close(self) -> impl Future<Output = Result<(), LatencyError>>;
}

// The times of one round of runs, sorted, and the quantiles read from them.
pub struct Samples {
    durations: Vec<Duration>,
}

impl Samples {
    pub fn new(mut durations: Vec<Duration>) -> Self {
        durations.sort();
        Self { durations }
    }

    // The nearest-rank quantile: the least time at least `percent` of the runs took no longer than.
    pub fn quantile(&self, percent: usize) -> Duration {
        let rank = (self.durations.len() * percent).div_ceil(100);
        let index = rank.saturating_sub(1);
        self.durations.get(index).copied().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::Samples;

    #[test]
    fn a_quantile_is_the_least_time_that_many_runs_took_no_longer_than() {
        let samples = Samples::new((1..=200).rev().map(Duration::from_micros).collect());

        let read = [
            samples.quantile(1),
            samples.quantile(50),
            samples.quantile(99),
            samples.quantile(100),
        ];

        assert_eq!(
            read,
            [
                Duration::from_micros(2),
                Duration::from_micros(100),
                Duration::from_micros(198),
                Duration::from_micros(200),
            ]
        );
    }
}
