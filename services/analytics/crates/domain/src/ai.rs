use crate::{Answer, Metric, NanoUsd, Pool, Provider, Sample, UnixMillis};

// What the AI service's budgets door answers (spec §3.1): the shared budgets of every period its ledger keeps, each
// provider's fuse and the background hour, with every amount as the AI service computes it (P-3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedLedger {
    budgets: Vec<Budget>,
    fuses: Vec<Fuse>,
    background_hour: BackgroundHour,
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
    start: UnixMillis,
    end: UnixMillis,
}

impl Period {
    // None unless it starts at or after the epoch and before its end, as the AI service's own periods do.
    pub fn new(start: UnixMillis, end: UnixMillis) -> Option<Self> {
        (start.0 >= 0 && start < end).then_some(Self { start, end })
    }

    pub fn end(self) -> UnixMillis {
        self.end
    }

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

// What background calls settled and assumed over the trailing hour together with what those in flight hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackgroundHour {
    used: NanoUsd,
}

impl BackgroundHour {
    // None when `spent` and `held` together pass 64 bits.
    pub fn new(spent: NanoUsd, held: NanoUsd) -> Option<Self> {
        Some(Self {
            used: spent.checked_add(held)?,
        })
    }
}

impl SharedLedger {
    // None unless the fuses name each provider once, as the AI service keeps one fuse for each.
    pub fn new(
        budgets: Vec<Budget>,
        fuses: Vec<Fuse>,
        background_hour: BackgroundHour,
    ) -> Option<Self> {
        let named_once = |provider| {
            fuses
                .iter()
                .filter(|fuse| fuse.provider == provider)
                .count()
                == 1
        };
        let one_each =
            fuses.len() == Provider::ALL.len() && Provider::ALL.into_iter().all(named_once);
        one_each.then_some(Self {
            budgets,
            fuses,
            background_hour,
        })
    }

    // What a reading at `at` reads. Each pool reads from its one budget whose period contains `at`. Two leave the pool
    // unread, since the door names no pool beyond its kind; none means the pool is not drawn on in its current period,
    // so it reads as nothing spent or held and no limit or reset known.
    pub fn answer(&self, at: UnixMillis) -> Answer {
        let mut samples = Vec::new();
        let mut ambiguous = Vec::new();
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
                _ => ambiguous.push(pool),
            }
        }
        for fuse in &self.fuses {
            samples.extend([
                Sample::flag(Metric::FusePaused(fuse.provider), fuse.paused),
                Sample::money(Metric::FuseSpent(fuse.provider), fuse.spent),
            ]);
        }
        samples.push(Sample::money(
            Metric::BackgroundHourUsed,
            self.background_hour.used,
        ));
        Answer {
            samples,
            ambiguous,
            ..Answer::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{BackgroundHour, Budget, Fuse, Period, SharedLedger};
    use crate::{Answer, Metric, NanoUsd, Pool, Provider, Sample, UnixMillis};

    fn usd(amount: &str) -> NanoUsd {
        NanoUsd::parse(amount).unwrap()
    }

    fn period(start: i64, end: i64) -> Option<Period> {
        Period::new(UnixMillis(start), UnixMillis(end))
    }

    fn budget(pool: Pool, start: i64, end: i64, spent: &str) -> Budget {
        Budget {
            pool,
            period: period(start, end).unwrap(),
            limit: usd("5"),
            spent: usd(spent),
            held: usd("0.25"),
        }
    }

    fn fuse(provider: Provider, spent: &str, paused: bool) -> Fuse {
        Fuse {
            provider,
            spent: usd(spent),
            paused,
        }
    }

    fn ledger(budgets: Vec<Budget>) -> SharedLedger {
        SharedLedger::new(
            budgets,
            vec![
                fuse(Provider::Anthropic, "20.000000001", true),
                fuse(Provider::OpenAi, "0", false),
            ],
            BackgroundHour::new(usd("0.4"), usd("0.16015")).unwrap(),
        )
        .unwrap()
    }

    fn fuses_and_hour() -> [Sample; 5] {
        [
            Sample::flag(Metric::FusePaused(Provider::Anthropic), true),
            Sample::money(Metric::FuseSpent(Provider::Anthropic), usd("20.000000001")),
            Sample::flag(Metric::FusePaused(Provider::OpenAi), false),
            Sample::money(Metric::FuseSpent(Provider::OpenAi), usd("0")),
            Sample::money(Metric::BackgroundHourUsed, usd("0.56015")),
        ]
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

        let answer = ledger.answer(UnixMillis(day + 1));

        let mut samples = vec![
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
                UnixMillis(31 * day),
            ),
        ];
        samples.extend(fuses_and_hour());
        assert_eq!(
            answer,
            Answer {
                samples,
                ..Answer::default()
            }
        );
    }

    #[test]
    fn a_period_holds_its_start_and_not_its_end() {
        let day = 86_400_000;
        let ledger = ledger(vec![
            budget(Pool::FreeDay, 0, day, "4.5"),
            budget(Pool::FreeDay, day, 2 * day, "1"),
        ]);
        let spent_at = |at: i64| ledger.answer(UnixMillis(at)).samples[0];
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
    fn a_pool_with_two_budgets_in_the_period_holding_the_instant_keeps_no_sample_and_the_rest_read_as_usual()
     {
        let day = 86_400_000;
        let ledger = ledger(vec![
            budget(Pool::FreeDay, day, 2 * day, "1"),
            budget(Pool::FreeDay, day, 2 * day, "1"),
            budget(Pool::FreeMonth, 0, 31 * day, "3"),
            budget(Pool::BackgroundDay, day, 2 * day, "1"),
            budget(Pool::BackgroundDay, 0, 2 * day, "2"),
        ]);
        let untouched = |pool| {
            [
                Sample::money(Metric::PoolSpent(pool), NanoUsd::ZERO),
                Sample::money(Metric::PoolHeld(pool), NanoUsd::ZERO),
            ]
        };
        let free_month = [
            Sample::money(Metric::PoolSpent(Pool::FreeMonth), usd("3")),
            Sample::money(Metric::PoolHeld(Pool::FreeMonth), usd("0.25")),
            Sample::money(Metric::PoolLimit(Pool::FreeMonth), usd("5")),
            Sample::instant(Metric::PoolResetsAt(Pool::FreeMonth), UnixMillis(31 * day)),
        ];

        let both = ledger.answer(UnixMillis(day));
        let one = ledger.answer(UnixMillis(day - 1));

        assert_eq!(
            both,
            Answer {
                samples: [
                    free_month.as_slice(),
                    &untouched(Pool::BackgroundMonth),
                    &fuses_and_hour()
                ]
                .concat(),
                ambiguous: vec![Pool::FreeDay, Pool::BackgroundDay],
                ..Answer::default()
            }
        );
        assert_eq!(
            one,
            Answer {
                samples: [
                    untouched(Pool::FreeDay).as_slice(),
                    &free_month,
                    &[
                        Sample::money(Metric::PoolSpent(Pool::BackgroundDay), usd("2")),
                        Sample::money(Metric::PoolHeld(Pool::BackgroundDay), usd("0.25")),
                        Sample::money(Metric::PoolLimit(Pool::BackgroundDay), usd("5")),
                        Sample::instant(
                            Metric::PoolResetsAt(Pool::BackgroundDay),
                            UnixMillis(2 * day)
                        ),
                    ],
                    &untouched(Pool::BackgroundMonth),
                    &fuses_and_hour()
                ]
                .concat(),
                ..Answer::default()
            }
        );
    }

    #[test]
    fn a_period_starts_at_or_after_the_epoch_and_before_its_end() {
        assert_eq!(
            [
                period(0, 1),
                period(-1, 1),
                period(5, 5),
                period(6, 5),
                period(i64::MIN, 0)
            ]
            .map(|period| period.is_some()),
            [true, false, false, false, false]
        );
    }

    #[test]
    fn the_ledger_keeps_one_fuse_for_each_provider_and_a_background_hour_within_64_bits() {
        let hour = BackgroundHour::new(usd("0"), usd("0")).unwrap();
        let anthropic = fuse(Provider::Anthropic, "1", false);
        let openai = fuse(Provider::OpenAi, "2", true);
        let fuses = |fuses: &[Fuse]| SharedLedger::new(vec![], fuses.to_vec(), hour).is_some();

        assert_eq!(
            [
                fuses(&[anthropic, openai]),
                fuses(&[openai, anthropic]),
                fuses(&[]),
                fuses(&[anthropic]),
                fuses(&[anthropic, anthropic]),
                fuses(&[anthropic, openai, openai]),
            ],
            [true, true, false, false, false, false]
        );
        assert_eq!(
            [
                BackgroundHour::new(usd("9223372036.854775806"), usd("0.000000001")),
                BackgroundHour::new(usd("9223372036.854775807"), usd("0.000000001")),
            ]
            .map(|hour| hour.is_some()),
            [true, false]
        );
    }
}
