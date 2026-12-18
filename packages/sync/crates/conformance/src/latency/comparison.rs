use std::time::Duration;

use crate::errors::LatencyError;
use crate::latency::contender::Contender;

// One scenario's rounds, a head's and its base's back to back in each, so a round's ratio sees one load on both.
pub struct Comparison {
    scenario: &'static str,
    budget: Duration,
    head_p99: Duration,
    base: Base,
}

// What a head's rounds were compared against: a base's least p99 and median ratio, or why there is none.
pub enum Base {
    Measured { p99: Duration, median_ratio: f64 },
    Absent(Absence),
}

// Why a head's rounds run alone.
pub enum Absence {
    Unnamed,
    NoScenario,
    OtherProtocol { said: String },
}

impl Comparison {
    // Odd, so the median is one round's ratio; fixed, so every run is judged by one rule.
    const ROUNDS: usize = 9;
    // §12.5: a p99 fails at twice its budget.
    const PAST_BUDGET: u32 = 2;
    // A head fails past this many times its base's p99 in the median round: a doubled cost does, noise does not.
    const PAST_BASE: f64 = 1.5;

    // Head first in even rounds and base first in odd ones, so neither side always opens a round warm.
    pub async fn new<H: Contender, B: Contender>(
        scenario: &'static str,
        budget: Duration,
        head: &mut H,
        base: &mut B,
    ) -> Result<Self, LatencyError> {
        let mut head_p99 = Duration::MAX;
        let mut base_p99 = Duration::MAX;
        let mut ratios = Vec::with_capacity(Self::ROUNDS);
        for round in 0..Self::ROUNDS {
            let head_round;
            let base_round;
            if round.is_multiple_of(2) {
                head_round = head.round().await?;
                base_round = base.round().await?;
            } else {
                base_round = base.round().await?;
                head_round = head.round().await?;
            }

            head_p99 = head_p99.min(head_round);
            base_p99 = base_p99.min(base_round);
            ratios.push(head_round.as_secs_f64() / base_round.as_secs_f64());
        }

        ratios.sort_by(f64::total_cmp);
        let Some(median_ratio) = ratios.get(Self::ROUNDS / 2).copied() else {
            unreachable!("every round gives a ratio");
        };

        Ok(Self {
            scenario,
            budget,
            head_p99,
            base: Base::Measured {
                p99: base_p99,
                median_ratio,
            },
        })
    }

    pub async fn alone<H: Contender>(
        scenario: &'static str,
        budget: Duration,
        head: &mut H,
        absence: Absence,
    ) -> Result<Self, LatencyError> {
        let mut head_p99 = Duration::MAX;
        for _ in 0..Self::ROUNDS {
            let head_round = head.round().await?;
            head_p99 = head_p99.min(head_round);
        }

        Ok(Self {
            scenario,
            budget,
            head_p99,
            base: Base::Absent(absence),
        })
    }

    pub fn scenario(&self) -> &'static str {
        self.scenario
    }

    pub fn head_p99(&self) -> Duration {
        self.head_p99
    }

    pub fn base(&self) -> &Base {
        &self.base
    }

    pub fn rounds(&self) -> usize {
        Self::ROUNDS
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

        let Base::Measured { median_ratio, .. } = self.base else {
            return Ok(());
        };
        if median_ratio > Self::PAST_BASE {
            return Err(LatencyError::PastBase {
                scenario: self.scenario,
                median_ratio,
                limit: Self::PAST_BASE,
                rounds: Self::ROUNDS,
            });
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::collections::VecDeque;
    use std::time::Duration;

    use super::{Absence, Base, Comparison};
    use crate::errors::LatencyError;
    use crate::latency::contender::{Contender, Local};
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

    // A contender noting the turn, counted across both sides, at which each of its rounds ran.
    struct Turns<'a> {
        next_turn: &'a Cell<usize>,
        taken: Vec<usize>,
    }

    impl<'a> Turns<'a> {
        fn new(next_turn: &'a Cell<usize>) -> Self {
            Self {
                next_turn,
                taken: Vec::new(),
            }
        }
    }

    impl Contender for Turns<'_> {
        async fn round(&mut self) -> Result<Duration, LatencyError> {
            let turn = self.next_turn.get();
            self.taken.push(turn);
            self.next_turn.set(turn + 1);
            Ok(Duration::from_micros(100))
        }
    }

    // A comparison read as its head's least p99, its median ratio and what its check says.
    async fn compared(
        head: &[u64],
        base: Option<&[u64]>,
    ) -> (Duration, Option<f64>, Result<(), String>) {
        let mut head = Local::new(Scripted::new(head));
        let comparison = match base {
            Some(base) => {
                let mut base = Local::new(Scripted::new(base));
                Comparison::new(Scripted::NAME, Scripted::BUDGET, &mut head, &mut base).await
            }
            None => {
                Comparison::alone(
                    Scripted::NAME,
                    Scripted::BUDGET,
                    &mut head,
                    Absence::Unnamed,
                )
                .await
            }
        };
        let comparison = comparison.unwrap();

        let median_ratio = match comparison.base() {
            Base::Measured { median_ratio, .. } => Some((median_ratio * 100.0).round() / 100.0),
            Base::Absent(_) => None,
        };
        let checked = comparison.check().map_err(|error| error.to_string());
        (comparison.head_p99(), median_ratio, checked)
    }

    #[tokio::test(flavor = "current_thread")]
    async fn nine_rounds_alternate_which_build_goes_first() {
        let next_turn = Cell::new(0);
        let mut head = Turns::new(&next_turn);
        let mut base = Turns::new(&next_turn);

        let comparison =
            Comparison::new(Scripted::NAME, Scripted::BUDGET, &mut head, &mut base).await.unwrap();

        assert_eq!(
            (head.taken, base.taken, comparison.rounds()),
            (
                vec![0, 3, 4, 7, 8, 11, 12, 15, 16],
                vec![1, 2, 5, 6, 9, 10, 13, 14, 17],
                9
            )
        );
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
            [within, past],
            [
                (Duration::from_micros(140), Some(1.4), Ok(())),
                (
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
            doubled,
            (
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
            [within, past],
            [
                (Duration::from_micros(190), None, Ok(())),
                (
                    Duration::from_micros(210),
                    None,
                    Err("a scripted scenario takes 210.0µs at p99, past 200.0µs for its budget of 100.0µs"
                        .to_string()),
                ),
            ]
        );
    }
}
