use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

use crate::errors::LatencyError;
use crate::latency::contender::Contender;

// A build the head is compared against: the tree it merges into, or the commit named as the anchor that bounds drift.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    Base,
    Anchor,
}

impl Role {
    pub fn all() -> [Self; 2] {
        [Self::Base, Self::Anchor]
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Base => "base",
            Self::Anchor => "anchor",
        }
    }

    // A base may lack what the change brings, a scenario or a protocol; the anchor bounds drift only if it runs them all.
    pub fn may_be_absent(self) -> bool {
        match self {
            Self::Base => true,
            Self::Anchor => false,
        }
    }
}

// A build named to run beside the head: the commit it was built from, and what runs its rounds.
pub struct Rival<C> {
    commit: String,
    entry: Entry<C>,
}

impl<C> Rival<C> {
    pub fn new(commit: String, entry: Entry<C>) -> Self {
        Self { commit, entry }
    }

    pub fn commit(&self) -> &str {
        &self.commit
    }

    pub fn entry(&self) -> &Entry<C> {
        &self.entry
    }

    pub fn entry_mut(&mut self) -> &mut Entry<C> {
        &mut self.entry
    }

    pub fn into_entry(self) -> Entry<C> {
        self.entry
    }
}

// A build's answer to running a scenario: a contender running it, or why there is none.
pub enum Entry<C> {
    Running(C),
    Absent(Absence),
}

// Why a named build runs none of a scenario's rounds.
#[derive(Clone, Debug)]
pub enum Absence {
    NoScenario,
    OtherProtocol { said: String },
}

impl Absence {
    pub fn reason(&self) -> String {
        match self {
            Self::NoScenario => "it has no such scenario".to_string(),
            Self::OtherProtocol { said } => {
                format!("it speaks another worker protocol, saying {said:?}")
            }
        }
    }
}

// Who takes a turn in a round: the head, or one of its rivals.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Side {
    Head,
    Rival(Role),
}

// The head against one rival: the rival's least p99 and the median round's ratio, or why it ran no rounds.
pub struct Comparison {
    role: Role,
    commit: String,
    outcome: Outcome,
}

// What comparing the head with one rival found.
pub enum Outcome {
    Measured { p99: Duration, median_ratio: f64 },
    Absent(Absence),
}

impl Comparison {
    // A head fails past this many times a rival's p99 in the median round: a doubled cost does, noise does not.
    const PAST_RIVAL: f64 = 1.5;

    // From the p99s the head and the rival answered in the same rounds, one ratio a round.
    fn new(
        role: Role,
        commit: String,
        head_rounds: &[Duration],
        rival_rounds: &[Duration],
    ) -> Self {
        let p99 = rival_rounds.iter().fold(Duration::MAX, |least, p99| least.min(*p99));

        let mut ratios: Vec<f64> = head_rounds
            .iter()
            .zip(rival_rounds)
            .map(|(head, rival)| head.as_secs_f64() / rival.as_secs_f64())
            .collect();
        ratios.sort_by(f64::total_cmp);
        let Some(median_ratio) = ratios.get(ratios.len() / 2).copied() else {
            unreachable!("a comparison is of every round, and there are some");
        };

        Self {
            role,
            commit,
            outcome: Outcome::Measured { p99, median_ratio },
        }
    }

    fn absent(role: Role, commit: String, absence: Absence) -> Self {
        Self {
            role,
            commit,
            outcome: Outcome::Absent(absence),
        }
    }

    pub fn role(&self) -> Role {
        self.role
    }

    pub fn commit(&self) -> &str {
        &self.commit
    }

    pub fn outcome(&self) -> &Outcome {
        &self.outcome
    }

    fn check(&self, scenario: &'static str) -> Result<(), LatencyError> {
        match &self.outcome {
            Outcome::Measured { median_ratio, .. } => {
                if *median_ratio > Self::PAST_RIVAL {
                    return Err(LatencyError::PastRival {
                        scenario,
                        rival: self.role,
                        commit: self.commit.clone(),
                        median_ratio: *median_ratio,
                        limit: Self::PAST_RIVAL,
                        rounds: Rounds::COUNT,
                    });
                }

                Ok(())
            }
            Outcome::Absent(absence) => {
                if self.role.may_be_absent() {
                    return Ok(());
                }

                Err(LatencyError::AbsentRival {
                    scenario,
                    rival: self.role,
                    commit: self.commit.clone(),
                    absence: absence.clone(),
                })
            }
        }
    }
}

// One scenario's rounds: the head's least p99, and its comparison with each build named beside it.
pub struct Rounds {
    scenario: &'static str,
    budget: Duration,
    head_p99: Duration,
    comparisons: Vec<Comparison>,
}

impl Rounds {
    // Odd, so a median is one round's ratio; fixed, so every run is judged by one rule.
    const COUNT: usize = 9;
    // §12.5: on the reference machine a p99 fails at twice its budget.
    const PAST_BUDGET: u32 = 2;

    // Each round runs the head and every running rival, each first in turn: all see one load, none always opens warm.
    pub async fn new<C: Contender>(
        scenario: &'static str,
        budget: Duration,
        head: &mut C,
        rivals: &mut BTreeMap<Role, Rival<C>>,
    ) -> Result<Self, LatencyError> {
        let mut contenders = BTreeMap::from([(Side::Head, head)]);
        for (role, rival) in rivals.iter_mut() {
            if let Entry::Running(contender) = rival.entry_mut() {
                contenders.insert(Side::Rival(*role), contender);
            }
        }

        let mut order: VecDeque<Side> = contenders.keys().copied().collect();
        let mut head_rounds = Vec::with_capacity(Self::COUNT);
        let mut rival_rounds: BTreeMap<Role, Vec<Duration>> = BTreeMap::new();
        for _ in 0..Self::COUNT {
            for side in &order {
                let Some(contender) = contenders.get_mut(side) else {
                    unreachable!("the order holds only sides with a contender");
                };
                let p99 = contender.round().await?;
                match side {
                    Side::Head => head_rounds.push(p99),
                    Side::Rival(role) => rival_rounds.entry(*role).or_default().push(p99),
                }
            }
            order.rotate_left(1);
        }

        let head_p99 = head_rounds.iter().fold(Duration::MAX, |least, p99| least.min(*p99));

        let mut comparisons = Vec::with_capacity(rivals.len());
        for (role, rival) in rivals.iter() {
            let commit = rival.commit().to_string();
            let comparison = match rival.entry() {
                Entry::Running(_) => {
                    let Some(rounds) = rival_rounds.get(role) else {
                        unreachable!("a running rival takes a turn in every round");
                    };
                    Comparison::new(*role, commit, &head_rounds, rounds)
                }
                Entry::Absent(absence) => Comparison::absent(*role, commit, absence.clone()),
            };
            comparisons.push(comparison);
        }

        Ok(Self {
            scenario,
            budget,
            head_p99,
            comparisons,
        })
    }

    pub fn scenario(&self) -> &'static str {
        self.scenario
    }

    pub fn head_p99(&self) -> Duration {
        self.head_p99
    }

    pub fn comparisons(&self) -> &[Comparison] {
        &self.comparisons
    }

    pub fn rounds(&self) -> usize {
        Self::COUNT
    }

    // On the reference machine alone: the head's least p99 within twice its budget.
    pub fn check_budget(&self) -> Result<(), LatencyError> {
        let past_budget = self.budget * Self::PAST_BUDGET;
        if self.head_p99 > past_budget {
            return Err(LatencyError::PastBudget {
                scenario: self.scenario,
                p99: self.head_p99,
                limit: past_budget,
                budget: self.budget,
            });
        }

        Ok(())
    }

    // On the runner that ran them all: the head within 1.5 times each rival in the median round, and no anchor absent.
    pub fn check_rivals(&self) -> Result<(), LatencyError> {
        for comparison in &self.comparisons {
            comparison.check(self.scenario)?;
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::collections::{BTreeMap, VecDeque};
    use std::time::Duration;

    use super::{Absence, Entry, Outcome, Rival, Role, Rounds};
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

    // A contender noting the turn, counted across every side, at which each of its rounds ran.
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

    // A scripted head's rounds beside a scripted base at 1111111 and anchor at 2222222, where each is given.
    async fn scripted(head: &[u64], base: Option<&[u64]>, anchor: Option<&[u64]>) -> Rounds {
        let mut head = Local::new(Scripted::new(head));
        let base = base.map(|base| {
            let base = Local::new(Scripted::new(base));
            (
                Role::Base,
                Rival::new("1111111".to_string(), Entry::Running(base)),
            )
        });
        let anchor = anchor.map(|anchor| {
            let anchor = Local::new(Scripted::new(anchor));
            (
                Role::Anchor,
                Rival::new("2222222".to_string(), Entry::Running(anchor)),
            )
        });
        let mut rivals: BTreeMap<Role, Rival<_>> = base.into_iter().chain(anchor).collect();

        Rounds::new(Scripted::NAME, Scripted::BUDGET, &mut head, &mut rivals).await.unwrap()
    }

    // Rounds read as the head's least p99, each comparison's median ratio, and what the check against rivals says.
    fn read(rounds: &Rounds) -> (Duration, Vec<Option<f64>>, Result<(), String>) {
        let median_ratios = rounds
            .comparisons()
            .iter()
            .map(|comparison| match comparison.outcome() {
                Outcome::Measured { median_ratio, .. } => {
                    Some((median_ratio * 100.0).round() / 100.0)
                }
                Outcome::Absent(_) => None,
            })
            .collect();
        let checked = rounds.check_rivals().map_err(|error| error.to_string());
        (rounds.head_p99(), median_ratios, checked)
    }

    #[tokio::test(flavor = "current_thread")]
    async fn the_head_and_its_rivals_take_turns_going_first() {
        let next_turn = Cell::new(0);
        let mut head = Turns::new(&next_turn);
        let base = Rival::new(
            "1111111".to_string(),
            Entry::Running(Turns::new(&next_turn)),
        );
        let anchor = Rival::new(
            "2222222".to_string(),
            Entry::Running(Turns::new(&next_turn)),
        );
        let mut rivals = BTreeMap::from([(Role::Base, base), (Role::Anchor, anchor)]);

        let rounds =
            Rounds::new(Scripted::NAME, Scripted::BUDGET, &mut head, &mut rivals).await.unwrap();

        let rivals_taken: Vec<Vec<usize>> = rivals
            .into_values()
            .map(|rival| match rival.into_entry() {
                Entry::Running(turns) => turns.taken,
                Entry::Absent(_) => Vec::new(),
            })
            .collect();
        assert_eq!(
            (head.taken, rivals_taken, rounds.rounds()),
            (
                vec![0, 5, 7, 9, 14, 16, 18, 23, 25],
                vec![
                    vec![1, 3, 8, 10, 12, 17, 19, 21, 26],
                    vec![2, 4, 6, 11, 13, 15, 20, 22, 24],
                ],
                9
            )
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_head_is_judged_by_the_median_of_nine_paired_ratios() {
        let within = scripted(
            &[160, 160, 160, 160, 140, 140, 140, 140, 140],
            Some(&[100, 100, 100, 100, 100, 100, 100, 100, 100]),
            None,
        )
        .await;

        let past = scripted(
            &[160, 160, 160, 160, 160, 140, 140, 140, 140],
            Some(&[100, 100, 100, 100, 100, 100, 100, 100, 100]),
            None,
        )
        .await;

        assert_eq!(
            [read(&within), read(&past)],
            [
                (Duration::from_micros(140), vec![Some(1.4)], Ok(())),
                (
                    Duration::from_micros(140),
                    vec![Some(1.6)],
                    Err("a scripted scenario takes 1.60 times the base 1111111's p99 in the median of 9 paired rounds, past 1.5"
                        .to_string()),
                ),
            ]
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_base_slowed_in_some_rounds_does_not_hide_a_doubled_head() {
        let doubled = scripted(
            &[160, 160, 160, 160, 160, 160, 160, 160, 160],
            Some(&[80, 320, 80, 320, 80, 320, 80, 320, 80]),
            None,
        )
        .await;

        assert_eq!(
            read(&doubled),
            (
                Duration::from_micros(160),
                vec![Some(2.0)],
                Err("a scripted scenario takes 2.00 times the base 1111111's p99 in the median of 9 paired rounds, past 1.5"
                    .to_string()),
            )
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn either_rival_fails_alone_naming_itself_and_its_commit() {
        let past_base = scripted(
            &[160, 160, 160, 160, 160, 160, 160, 160, 160],
            Some(&[100, 100, 100, 100, 100, 100, 100, 100, 100]),
            Some(&[140, 140, 140, 140, 140, 140, 140, 140, 140]),
        )
        .await;

        let past_anchor = scripted(
            &[160, 160, 160, 160, 160, 160, 160, 160, 160],
            Some(&[140, 140, 140, 140, 140, 140, 140, 140, 140]),
            Some(&[100, 100, 100, 100, 100, 100, 100, 100, 100]),
        )
        .await;

        assert_eq!(
            [read(&past_base), read(&past_anchor)],
            [
                (
                    Duration::from_micros(160),
                    vec![Some(1.6), Some(1.14)],
                    Err("a scripted scenario takes 1.60 times the base 1111111's p99 in the median of 9 paired rounds, past 1.5"
                        .to_string()),
                ),
                (
                    Duration::from_micros(160),
                    vec![Some(1.14), Some(1.6)],
                    Err("a scripted scenario takes 1.60 times the anchor 2222222's p99 in the median of 9 paired rounds, past 1.5"
                        .to_string()),
                ),
            ]
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn an_absent_anchor_fails_where_an_absent_base_passes() {
        let mut head = Local::new(Scripted::new(&[
            120, 120, 120, 120, 120, 120, 120, 120, 120,
        ]));
        let base = Rival::new("1111111".to_string(), Entry::Absent(Absence::NoScenario));
        let anchor = Local::new(Scripted::new(&[
            100, 100, 100, 100, 100, 100, 100, 100, 100,
        ]));
        let anchor = Rival::new("2222222".to_string(), Entry::Running(anchor));
        let mut rivals = BTreeMap::from([(Role::Base, base), (Role::Anchor, anchor)]);
        let base_absent =
            Rounds::new(Scripted::NAME, Scripted::BUDGET, &mut head, &mut rivals).await.unwrap();

        let mut head = Local::new(Scripted::new(&[
            120, 120, 120, 120, 120, 120, 120, 120, 120,
        ]));
        let base = Local::new(Scripted::new(&[
            100, 100, 100, 100, 100, 100, 100, 100, 100,
        ]));
        let base = Rival::new("1111111".to_string(), Entry::Running(base));
        let absence = Absence::OtherProtocol {
            said: "ready v2 scripted".to_string(),
        };
        let anchor = Rival::new("2222222".to_string(), Entry::Absent(absence));
        let mut rivals = BTreeMap::from([(Role::Base, base), (Role::Anchor, anchor)]);
        let anchor_absent =
            Rounds::new(Scripted::NAME, Scripted::BUDGET, &mut head, &mut rivals).await.unwrap();

        assert_eq!(
            [read(&base_absent), read(&anchor_absent)],
            [
                (Duration::from_micros(120), vec![None, Some(1.2)], Ok(())),
                (
                    Duration::from_micros(120),
                    vec![Some(1.2), None],
                    Err("a scripted scenario: the anchor 2222222 runs none of its rounds, as it speaks another worker protocol, saying \"ready v2 scripted\"; only a base may run none, and a change that adds or renames a scenario or changes the worker protocol moves the anchor to itself"
                        .to_string()),
                ),
            ]
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn with_no_rival_running_only_the_reference_check_holds_the_budget() {
        let within = scripted(&[250, 250, 250, 250, 190, 250, 250, 250, 250], None, None).await;

        let past = scripted(&[250, 250, 250, 250, 250, 250, 250, 250, 210], None, None).await;

        let mut head = Local::new(Scripted::new(&[
            250, 250, 250, 250, 250, 250, 250, 250, 250,
        ]));
        let absence = Absence::OtherProtocol {
            said: "ready push".to_string(),
        };
        let base = Rival::new("1111111".to_string(), Entry::Absent(absence));
        let mut rivals = BTreeMap::from([(Role::Base, base)]);
        let declined =
            Rounds::new(Scripted::NAME, Scripted::BUDGET, &mut head, &mut rivals).await.unwrap();

        let budgets_checked = [&within, &past, &declined]
            .map(|rounds| rounds.check_budget().map_err(|error| error.to_string()));
        assert_eq!(
            [read(&within), read(&past), read(&declined)],
            [
                (Duration::from_micros(190), vec![], Ok(())),
                (Duration::from_micros(210), vec![], Ok(())),
                (Duration::from_micros(250), vec![None], Ok(())),
            ]
        );
        assert_eq!(
            budgets_checked,
            [
                Ok(()),
                Err("a scripted scenario takes 210.0µs at p99, past 200.0µs for its budget of 100.0µs".to_string()),
                Err("a scripted scenario takes 250.0µs at p99, past 200.0µs for its budget of 100.0µs".to_string()),
            ]
        );
    }
}
