use crate::{Cause, Metric, NanoUsd, Pool, Provider, Sample, UnixMillis};

// What the AI service's budgets door answers (spec §3.1): the shared budgets of every period its ledger keeps, each
// provider's fuse and the background hour, with every amount as the AI service computes it (P-3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedLedger {
    pub budgets: Vec<Budget>,
    pub fuses: Vec<Fuse>,
    pub background_hour: BackgroundHour,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    pub pool: Pool,
    pub period: Period,
    pub limit: NanoUsd,
    pub spent: NanoUsd,
    pub held: NanoUsd,
}

// From its start up to, not including, its end, when the pool resets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Period {
    pub start: UnixMillis,
    pub end: UnixMillis,
}

impl Period {
    pub fn contains(self, at: UnixMillis) -> bool {
        self.start <= at && at < self.end
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fuse {
    pub provider: Provider,
    pub spent: NanoUsd,
    pub paused: bool,
}

// What background calls settled and assumed over the trailing hour, and what those in flight hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackgroundHour {
    pub spent: NanoUsd,
    pub held: NanoUsd,
}

impl SharedLedger {
    // A reading at `at`. Each pool reads from its one budget whose period contains `at`: two fail the reading as
    // ambiguous, since the door names no pool beyond its kind, and none means the pool is not drawn on in its current
    // period, so it reads as nothing spent or held and no limit or reset known.
    pub fn samples(&self, at: UnixMillis) -> Result<Vec<Sample>, Cause> {
        let mut samples = Vec::new();
        for pool in Pool::ALL {
            let current: Vec<&Budget> = self
                .budgets
                .iter()
                .filter(|budget| budget.pool == pool && budget.period.contains(at))
                .collect();
            match current.as_slice() {
                [] => samples.extend([
                    Sample::money(Metric::PoolSpent(pool), NanoUsd::ZERO),
                    Sample::money(Metric::PoolHeld(pool), NanoUsd::ZERO),
                ]),
                [budget] => samples.extend([
                    Sample::money(Metric::PoolSpent(pool), budget.spent),
                    Sample::money(Metric::PoolHeld(pool), budget.held),
                    Sample::money(Metric::PoolLimit(pool), budget.limit),
                    Sample::instant(Metric::PoolResetsAt(pool), budget.period.end),
                ]),
                _ => return Err(Cause::AmbiguousBudget),
            }
        }
        for fuse in &self.fuses {
            samples.extend([
                Sample::flag(Metric::FusePaused(fuse.provider), fuse.paused),
                Sample::money(Metric::FuseSpent(fuse.provider), fuse.spent),
            ]);
        }
        let used = self
            .background_hour
            .spent
            .checked_add(self.background_hour.held)
            .ok_or(Cause::Decode)?;
        samples.push(Sample::money(Metric::BackgroundHourUsed, used));
        Ok(samples)
    }
}

#[cfg(test)]
mod tests {
    use super::{BackgroundHour, Budget, Fuse, Period, SharedLedger};
    use crate::{Cause, Metric, NanoUsd, Pool, Provider, Sample, UnixMillis};

    fn usd(amount: &str) -> NanoUsd {
        NanoUsd::parse(amount).unwrap()
    }

    fn budget(pool: Pool, start: i64, end: i64, spent: &str) -> Budget {
        Budget {
            pool,
            period: Period {
                start: UnixMillis(start),
                end: UnixMillis(end),
            },
            limit: usd("5"),
            spent: usd(spent),
            held: usd("0.25"),
        }
    }

    fn ledger(budgets: Vec<Budget>) -> SharedLedger {
        SharedLedger {
            budgets,
            fuses: vec![Fuse {
                provider: Provider::Anthropic,
                spent: usd("20.000000001"),
                paused: true,
            }],
            background_hour: BackgroundHour {
                spent: usd("0.4"),
                held: usd("0.16015"),
            },
        }
    }

    #[test]
    fn each_pool_reads_from_the_one_budget_whose_period_holds_the_instant_and_a_pool_without_one_reads_as_untouched()
     {
        let day = 86_400_000;
        let ledger = ledger(vec![
            budget(Pool::FreeDay, 0, day, "4.5"),
            budget(Pool::FreeDay, day, 2 * day, "1"),
            budget(Pool::BackgroundMonth, 0, 31 * day, "2"),
        ]);

        let samples = ledger.samples(UnixMillis(day + 1)).unwrap();

        assert_eq!(
            samples,
            [
                Sample::money(Metric::PoolSpent(Pool::FreeDay), usd("1")),
                Sample::money(Metric::PoolHeld(Pool::FreeDay), usd("0.25")),
                Sample::money(Metric::PoolLimit(Pool::FreeDay), usd("5")),
                Sample::instant(Metric::PoolResetsAt(Pool::FreeDay), UnixMillis(2 * day)),
                Sample::money(Metric::PoolSpent(Pool::FreeMonth), NanoUsd::ZERO),
                Sample::money(Metric::PoolHeld(Pool::FreeMonth), NanoUsd::ZERO),
                Sample::money(Metric::PoolSpent(Pool::BackgroundDay), NanoUsd::ZERO),
                Sample::money(Metric::PoolHeld(Pool::BackgroundDay), NanoUsd::ZERO),
                Sample::money(Metric::PoolSpent(Pool::BackgroundMonth), usd("2")),
                Sample::money(Metric::PoolHeld(Pool::BackgroundMonth), usd("0.25")),
                Sample::money(Metric::PoolLimit(Pool::BackgroundMonth), usd("5")),
                Sample::instant(
                    Metric::PoolResetsAt(Pool::BackgroundMonth),
                    UnixMillis(31 * day)
                ),
                Sample::flag(Metric::FusePaused(Provider::Anthropic), true),
                Sample::money(Metric::FuseSpent(Provider::Anthropic), usd("20.000000001")),
                Sample::money(Metric::BackgroundHourUsed, usd("0.56015")),
            ]
        );
    }

    #[test]
    fn a_period_holds_its_start_and_not_its_end() {
        let day = 86_400_000;
        let ledger = ledger(vec![
            budget(Pool::FreeDay, 0, day, "4.5"),
            budget(Pool::FreeDay, day, 2 * day, "1"),
        ]);
        let spent_at = |at: i64| ledger.samples(UnixMillis(at)).unwrap()[0];
        let spent = |amount| Sample::money(Metric::PoolSpent(Pool::FreeDay), usd(amount));

        assert_eq!(
            [
                spent_at(0),
                spent_at(day - 1),
                spent_at(day),
                spent_at(2 * day - 1),
                spent_at(2 * day),
                spent_at(-1)
            ],
            [
                spent("4.5"),
                spent("4.5"),
                spent("1"),
                spent("1"),
                spent("0"),
                spent("0")
            ]
        );
    }

    #[test]
    fn two_budgets_of_one_pool_whose_periods_hold_the_instant_fail_the_reading_as_ambiguous() {
        let day = 86_400_000;
        let overlapping = ledger(vec![
            budget(Pool::FreeMonth, 0, 31 * day, "1"),
            budget(Pool::BackgroundDay, day, 2 * day, "1"),
            budget(Pool::BackgroundDay, 0, 2 * day, "2"),
        ]);
        let repeated = ledger(vec![
            budget(Pool::FreeDay, day, 2 * day, "1"),
            budget(Pool::FreeDay, day, 2 * day, "1"),
        ]);

        assert_eq!(
            overlapping.samples(UnixMillis(day)),
            Err(Cause::AmbiguousBudget)
        );
        assert!(overlapping.samples(UnixMillis(day - 1)).is_ok());
        assert_eq!(
            repeated.samples(UnixMillis(day)),
            Err(Cause::AmbiguousBudget)
        );
        assert!(repeated.samples(UnixMillis(2 * day)).is_ok());
    }

    #[test]
    fn a_background_hour_past_64_bits_fails_the_reading_as_decode() {
        let mut ledger = ledger(vec![]);
        ledger.background_hour = BackgroundHour {
            spent: usd("9223372036.854775807"),
            held: usd("0.000000001"),
        };

        assert_eq!(ledger.samples(UnixMillis(0)), Err(Cause::Decode));
    }
}
