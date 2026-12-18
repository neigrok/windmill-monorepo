use std::time::Duration;

use crate::errors::LatencyError;
use crate::latency::contender::Contender;

// One scenario's rounds, a head's and its base's back to back in each, so a round's ratio sees one load on both.
pub struct Comparison {
    scenario: &'static str,
    budget: Duration,
    head_p99: Duration,
    base_p99: Option<Duration>,
    ratios: Vec<f64>,
}

impl Comparison {
    // Odd, so the median is one round's ratio; fixed, so every run is judged by one rule.
    const ROUNDS: usize = 9;
    // §12.5: a p99 fails at twice its budget.
    const PAST_BUDGET: u32 = 2;
    // A head fails past this many times its base's p99 in the median round: a doubled cost does, noise does not.
    const PAST_BASE: f64 = 1.5;

    pub async fn new<H: Contender, B: Contender>(
        scenario: &'static str,
        budget: Duration,
        head: &mut H,
        mut base: Option<&mut B>,
    ) -> Result<Self, LatencyError> {
        let mut comparison = Self {
            scenario,
            budget,
            head_p99: Duration::MAX,
            base_p99: None,
            ratios: Vec::with_capacity(Self::ROUNDS),
        };

        for round in 0..Self::ROUNDS {
            let head_first = round.is_multiple_of(2);
            let (head_p99, base_p99) = match base.as_deref_mut() {
                None => (head.round().await?, None),
                Some(base) if head_first => {
                    let head_p99 = head.round().await?;
                    (head_p99, Some(base.round().await?))
                }
                Some(base) => {
                    let base_p99 = base.round().await?;
                    (head.round().await?, Some(base_p99))
                }
            };

            comparison.head_p99 = comparison.head_p99.min(head_p99);
            if let Some(base_p99) = base_p99 {
                let least = comparison.base_p99.map_or(base_p99, |least| least.min(base_p99));
                comparison.base_p99 = Some(least);
                comparison.ratios.push(head_p99.as_secs_f64() / base_p99.as_secs_f64());
            }
        }

        Ok(comparison)
    }

    pub fn scenario(&self) -> &'static str {
        self.scenario
    }

    pub fn head_p99(&self) -> Duration {
        self.head_p99
    }

    pub fn base_p99(&self) -> Option<Duration> {
        self.base_p99
    }

    pub fn rounds(&self) -> usize {
        Self::ROUNDS
    }

    // The middle of the rounds' head-over-base ratios; none without a base.
    pub fn median_ratio(&self) -> Option<f64> {
        let mut ratios = self.ratios.clone();
        ratios.sort_by(f64::total_cmp);
        ratios.get(ratios.len() / 2).copied()
    }

    pub fn check(&self) -> Result<(), LatencyError> {
        let past_budget = self.budget * Self::PAST_BUDGET;
        if self.head_p99 > past_budget {
            return Err(LatencyError::PastBudget {
                scenario: self.scenario,
                p99: self.head_p99,
                limit: past_budget,
                budget: self.budget,
            });
        }

        let Some(median_ratio) = self.median_ratio() else {
            return Ok(());
        };
        if median_ratio > Self::PAST_BASE {
            return Err(LatencyError::PastBase {
                scenario: self.scenario,
                median_ratio,
                limit: Self::PAST_BASE,
                rounds: self.ratios.len(),
            });
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::time::Duration;

    use super::Comparison;
    use crate::errors::LatencyError;
    use crate::latency::contender::Local;
    use crate::latency::scenario::Scenario;

    // A scenario whose every run of a round takes that round's time, after a warm-up run.
    struct Scripted {
        runs: VecDeque<Duration>,
    }

    impl Scripted {
        fn new(rounds: &[u64]) -> Self {
            let warm_up = Duration::from_micros(1);
            let mut runs = VecDeque::from([warm_up]);
            for micros in rounds {
                let round = Duration::from_micros(*micros);
                runs.extend((0..Self::RUNS).map(|_| round));
            }

            Self { runs }
        }
    }

    impl Scenario for Scripted {
        const KEY: &str = "scripted";
        const NAME: &str = "a scripted scenario";
        const BUDGET: Duration = Duration::from_micros(100);
        const RUNS: usize = 10;

        async fn time_once(&mut self) -> Result<Duration, LatencyError> {
            Ok(self.runs.pop_front().unwrap_or_default())
        }

        async fn close(self) -> Result<(), LatencyError> {
            Ok(())
        }
    }

    async fn compared(head: &[u64], base: Option<&[u64]>) -> Comparison {
        let mut head = Local::new(Scripted::new(head));
        let mut base = base.map(|base| Local::new(Scripted::new(base)));

        Comparison::new(Scripted::NAME, Scripted::BUDGET, &mut head, base.as_mut()).await.unwrap()
    }

    fn read(comparison: &Comparison) -> (usize, Duration, Option<f64>, Result<(), String>) {
        let median_ratio = comparison.median_ratio().map(|ratio| (ratio * 100.0).round() / 100.0);
        let checked = comparison.check().map_err(|error| error.to_string());
        (
            comparison.rounds(),
            comparison.head_p99(),
            median_ratio,
            checked,
        )
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_head_is_judged_by_the_median_of_nine_paired_ratios() {
        let within = compared(
            &[160, 160, 160, 160, 140, 140, 140, 140, 140],
            Some(&[100, 100, 100, 100, 100, 100, 100, 100, 100]),
        )
        .await;

        let past = compared(
            &[160, 160, 160, 160, 160, 140, 140, 140, 140],
            Some(&[100, 100, 100, 100, 100, 100, 100, 100, 100]),
        )
        .await;

        assert_eq!(
            [read(&within), read(&past)],
            [
                (9, Duration::from_micros(140), Some(1.4), Ok(())),
                (
                    9,
                    Duration::from_micros(140),
                    Some(1.6),
                    Err("a scripted scenario takes 1.60 times its base's p99 in the median of 9 paired rounds, past 1.5"
                        .to_string()),
                ),
            ]
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_base_slowed_in_some_rounds_does_not_hide_a_doubled_head() {
        let doubled = compared(
            &[160, 160, 160, 160, 160, 160, 160, 160, 160],
            Some(&[80, 320, 80, 320, 80, 320, 80, 320, 80]),
        )
        .await;

        assert_eq!(
            read(&doubled),
            (
                9,
                Duration::from_micros(160),
                Some(2.0),
                Err("a scripted scenario takes 2.00 times its base's p99 in the median of 9 paired rounds, past 1.5"
                    .to_string()),
            )
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn with_no_base_only_twice_the_budget_holds_the_least_p99() {
        let within = compared(&[250, 250, 250, 250, 190, 250, 250, 250, 250], None).await;

        let past = compared(&[250, 250, 250, 250, 250, 250, 250, 250, 210], None).await;

        assert_eq!(
            [read(&within), read(&past)],
            [
                (9, Duration::from_micros(190), None, Ok(())),
                (
                    9,
                    Duration::from_micros(210),
                    None,
                    Err("a scripted scenario takes 210.0µs at p99, past 200.0µs for its budget of 100.0µs"
                        .to_string()),
                ),
            ]
        );
    }
}
