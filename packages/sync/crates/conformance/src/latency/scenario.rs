use std::future::Future;
use std::time::Duration;

use crate::errors::LatencyError;

// A latency budget of sync-server.md §12.5: one run timed alone, and reference work without the library beside
// it, which says how fast the machine is. Pinned on macOS and on Linux, CI's platform.
pub trait Scenario {
    const NAME: &str;
    const BUDGET: Duration;
    const PINS: Pins;
    const RUNS: usize;

    // One more run, with whatever readies it or follows it left out of the time it answers.
    fn time_once(&mut self) -> impl Future<Output = Result<Duration, LatencyError>>;

    // Its reference work, timed once: no code of the library's, nothing a change of the library could slow.
    fn time_reference(&mut self) -> impl Future<Output = Result<Duration, LatencyError>>;
}

// A scenario's p99 and its reference work's fastest run, as one machine measured them with no other load.
pub struct Pins {
    p99: Duration,
    reference: Duration,
}

impl Pins {
    pub const fn new(p99: Duration, reference: Duration) -> Self {
        Self { p99, reference }
    }
}

// A scenario timed in rounds. Noise only adds time, so the quietest round's p99 stands, scaled to the pins'
// machine by the reference's fastest run; past its limits it gets more rounds, where a doubled cost never settles.
pub struct Measurement {
    name: &'static str,
    budget: Duration,
    pinned_p99: Duration,
    pinned_reference: Duration,
    p99: Duration,
    reference: Duration,
    rounds: usize,
}

impl Measurement {
    const ROUNDS: usize = 5;
    const MOST_ROUNDS: usize = 15;
    const REFERENCE_EVERY: usize = 10;
    // §12.5: CI fails at twice a budget.
    const PAST_BUDGET: u32 = 2;
    // A doubled cost fails past its pin as well, the noise of a round does not.
    const PAST_PIN: f64 = 1.5;

    pub async fn new<S: Scenario>(scenario: &mut S) -> Result<Self, LatencyError> {
        for _ in 0..S::RUNS / Self::REFERENCE_EVERY {
            scenario.time_once().await?;
            scenario.time_reference().await?;
        }

        let mut measurement = Self {
            name: S::NAME,
            budget: S::BUDGET,
            pinned_p99: S::PINS.p99,
            pinned_reference: S::PINS.reference,
            p99: Duration::MAX,
            reference: Duration::MAX,
            rounds: 0,
        };
        loop {
            let mut runs = Vec::with_capacity(S::RUNS);
            for run in 0..S::RUNS {
                runs.push(scenario.time_once().await?);
                if run % Self::REFERENCE_EVERY == 0 {
                    let reference = scenario.time_reference().await?;
                    measurement.reference = measurement.reference.min(reference);
                }
            }

            let round_p99 = Samples::new(runs).quantile(99);
            measurement.p99 = measurement.p99.min(round_p99);
            measurement.rounds += 1;

            let settled = measurement.rounds >= Self::ROUNDS && measurement.check().is_ok();
            if settled || measurement.rounds == Self::MOST_ROUNDS {
                return Ok(measurement);
            }
        }
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    pub fn p99(&self) -> Duration {
        self.p99
    }

    pub fn reference(&self) -> Duration {
        self.reference
    }

    pub fn rounds(&self) -> usize {
        self.rounds
    }

    // The p99 as the pins' machine would have measured it.
    pub fn scaled_p99(&self) -> Duration {
        let pins_machine_speed = self.pinned_reference.as_secs_f64() / self.reference.as_secs_f64();
        self.p99.mul_f64(pins_machine_speed)
    }

    pub fn check(&self) -> Result<(), LatencyError> {
        let scaled_p99 = self.scaled_p99();

        let past_budget = self.budget * Self::PAST_BUDGET;
        if scaled_p99 > past_budget {
            return Err(LatencyError::PastBudget {
                scenario: self.name,
                scaled_p99,
                limit: past_budget,
                budget: self.budget,
                p99: self.p99,
                reference: self.reference,
                pinned_reference: self.pinned_reference,
            });
        }

        let past_pin = self.pinned_p99.mul_f64(Self::PAST_PIN);
        if scaled_p99 > past_pin {
            return Err(LatencyError::PastPin {
                scenario: self.name,
                scaled_p99,
                limit: past_pin,
                pinned_p99: self.pinned_p99,
                p99: self.p99,
                reference: self.reference,
                pinned_reference: self.pinned_reference,
            });
        }

        Ok(())
    }
}

// The times of one round of runs, sorted, and the quantiles a measurement reads from them.
pub struct Samples {
    durations: Vec<Duration>,
}

impl Samples {
    pub fn new(durations: Vec<Duration>) -> Self {
        let mut durations = durations;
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
