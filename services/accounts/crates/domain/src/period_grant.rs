use std::future::Future;
use std::time::Duration;

use uuid::Uuid;

use crate::account::AccountId;
use crate::clock::EpochMillis;
use crate::debt::Debt;
use crate::ledger::{Period, PeriodChange};
use crate::version::Version;

// Which event of the ledger last stated a period.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeriodStatement {
    pub epoch: String,
    pub seq: i64,
}

impl PeriodStatement {
    // No order holds between two ledgers, so what another one states counts as later.
    pub fn is_after(&self, other: &Self) -> bool {
        self.epoch != other.epoch || self.seq > other.seq
    }
}

// A period as one event of the ledger tells of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToldPeriod<'p> {
    pub change: PeriodChange,
    pub period: &'p Period,
    pub occurred_at: EpochMillis,
    // Whom the event names, erased here since or not.
    pub account: Option<AccountId>,
    pub statement: PeriodStatement,
}

// What an event makes of a grant that stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Restatement {
    Moved(Box<PeriodGrant>),
    // The grant was brought to this event before, or to a later one.
    Known,
    // The period was recorded before, under another account.
    Conflict,
}

// What the AI service holds for a period.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Held {
    Funded,
    Closed { at: EpochMillis },
    // It knows of none, and there is nothing to close.
    Nothing,
    // It holds another grant under the same id, and keeps that one.
    Conflict,
}

impl Held {
    pub fn name(self) -> &'static str {
        match self {
            Self::Funded => "funded",
            Self::Closed { .. } => "closed",
            Self::Nothing => "unchanged",
            Self::Conflict => "conflict",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Known {
    pub held: Held,
    pub at: EpochMillis,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrantStep {
    Fund,
    // After a grant that was funded before, and may have been closed since.
    Reopen,
    Close { at: EpochMillis },
}

impl GrantStep {
    pub fn name(self) -> &'static str {
        match self {
            Self::Fund => "fund",
            Self::Reopen => "reopen",
            Self::Close { .. } => "close",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GrantAnswer {
    Done,
    Replayed,
    Conflict,
    NotFound,
    // It would answer the same again, but the next grant may fare better.
    Refused,
    Unanswered(String),
}

impl GrantAnswer {
    pub fn word(&self) -> &str {
        match self {
            Self::Done => "ok",
            Self::Replayed => "replay",
            Self::Conflict => "conflict",
            Self::NotFound => "not_found",
            Self::Refused => "refused",
            Self::Unanswered(word) => word,
        }
    }
}

// The AI service's own door for grants, which takes each step twice as once.
pub trait GrantsDoor: Send + Sync {
    fn bring(
        &self,
        step: GrantStep,
        grant: &PeriodGrant,
    ) -> impl Future<Output = GrantAnswer> + Send;
}

// The allowance that one paid period funds in the AI service.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeriodGrant {
    period: Uuid,
    // None once its account was erased.
    account: Option<AccountId>,
    start: EpochMillis,
    end: EpochMillis,
    recorded_seq: i64,
    refunded_at: Option<EpochMillis>,
    erased_at: Option<EpochMillis>,
    statement: PeriodStatement,
    // None where the AI service holds what the grant wants.
    debt: Option<Debt>,
    // None from the moment a step begins until its answer is written.
    known: Option<Known>,
    version: Version,
}

impl PeriodGrant {
    // Every answer is asked again after this, while the period runs: the AI service may have been restored since.
    pub const ASKED_AGAIN_AFTER: Duration = Duration::from_secs(24 * 60 * 60);
    // Longer than its steps may take, so a grant whose teller died comes due again.
    const LEASE: Duration = Duration::from_secs(60);

    // None for a period that funds nothing: one that nobody paid for, or that was paid back.
    pub fn new(account: AccountId, told: &ToldPeriod, now: EpochMillis) -> Option<Self> {
        let is_begun = match told.change {
            PeriodChange::Recorded | PeriodChange::RefundReversed => true,
            PeriodChange::Refunded => false,
        };
        let is_paid = told.period.has_price && told.period.refunded_at.is_none();

        (is_begun && is_paid).then(|| Self {
            period: told.period.id,
            account: Some(account),
            start: told.period.start,
            end: told.period.end,
            recorded_seq: told.statement.seq,
            refunded_at: None,
            erased_at: None,
            statement: told.statement.clone(),
            debt: Some(Debt::new(now)),
            known: None,
            version: Version::NEW,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn stored(
        period: Uuid,
        account: Option<AccountId>,
        start: EpochMillis,
        end: EpochMillis,
        recorded_seq: i64,
        refunded_at: Option<EpochMillis>,
        erased_at: Option<EpochMillis>,
        statement: PeriodStatement,
        debt: Option<Debt>,
        known: Option<Known>,
        version: Version,
    ) -> Self {
        Self {
            period,
            account,
            start,
            end,
            recorded_seq,
            refunded_at,
            erased_at,
            statement,
            debt,
            known,
            version,
        }
    }

    pub fn period(&self) -> Uuid {
        self.period
    }

    pub fn account(&self) -> Option<AccountId> {
        self.account
    }

    pub fn start(&self) -> EpochMillis {
        self.start
    }

    pub fn end(&self) -> EpochMillis {
        self.end
    }

    pub fn recorded_seq(&self) -> i64 {
        self.recorded_seq
    }

    pub fn refunded_at(&self) -> Option<EpochMillis> {
        self.refunded_at
    }

    pub fn erased_at(&self) -> Option<EpochMillis> {
        self.erased_at
    }

    pub fn statement(&self) -> &PeriodStatement {
        &self.statement
    }

    pub fn debt(&self) -> Option<&Debt> {
        self.debt.as_ref()
    }

    pub fn known(&self) -> Option<Known> {
        self.known
    }

    pub fn version(&self) -> Version {
        self.version
    }

    // When it is to end before or with its period: at its refund or its account's erasure. None while it runs its course.
    pub fn closes_at(&self) -> Option<EpochMillis> {
        let ends = [self.refunded_at, self.erased_at];
        ends.into_iter().flatten().min().map(|at| at.min(self.end))
    }

    // A conflict counts: asked again at once, it would answer the same.
    pub fn is_settled(&self) -> bool {
        let Some(known) = self.known else {
            return false;
        };

        match (self.closes_at(), known.held) {
            (None, Held::Funded | Held::Conflict) => true,
            (None, Held::Closed { .. } | Held::Nothing) => false,
            (Some(wanted), Held::Closed { at }) => at <= wanted,
            (Some(_), Held::Nothing) => true,
            (Some(_), Held::Funded | Held::Conflict) => false,
        }
    }

    // Nothing is left to do for an account that is gone.
    pub fn is_over(&self) -> bool {
        self.account.is_none() && self.is_settled()
    }

    // A recording never reopens or reshapes a grant.
    pub fn restated(&self, told: &ToldPeriod, now: EpochMillis) -> Restatement {
        if !told.statement.is_after(&self.statement) {
            return Restatement::Known;
        }
        let refunded_at = match told.change {
            PeriodChange::Recorded => {
                let holder = self.account.zip(told.account);
                if holder.is_some_and(|(held, named)| held != named) {
                    return Restatement::Conflict;
                }
                self.refunded_at
            }
            PeriodChange::Refunded => Some(told.period.refunded_at.unwrap_or(told.occurred_at)),
            PeriodChange::RefundReversed => None,
        };

        let restated = Self {
            refunded_at,
            statement: told.statement.clone(),
            ..self.clone()
        };
        if restated.closes_at() == self.closes_at() {
            return Restatement::Moved(Box::new(restated));
        }

        let debt = (!restated.is_settled()).then(|| Debt::new(now));
        Restatement::Moved(Box::new(Self { debt, ..restated }))
    }

    // Under way: what the AI service holds is not known until it answers.
    pub fn claimed(self, now: EpochMillis) -> Self {
        let debt = self.debt.unwrap_or(Debt::new(now));
        Self {
            debt: Some(debt.held_until(now.after(Self::LEASE))),
            known: None,
            ..self
        }
    }

    pub fn first_step(&self) -> GrantStep {
        match self.closes_at() {
            Some(at) => GrantStep::Close { at },
            None => GrantStep::Fund,
        }
    }

    pub fn step_after(step: GrantStep, answer: &GrantAnswer) -> Option<GrantStep> {
        (step == GrantStep::Fund && *answer == GrantAnswer::Replayed).then_some(GrantStep::Reopen)
    }

    // The grant after a step was answered. It may have come to want something else meanwhile, and is then due at once.
    pub fn answered(self, step: GrantStep, answer: &GrantAnswer, now: EpochMillis) -> Self {
        let held = match (step, answer) {
            (GrantStep::Close { at }, GrantAnswer::Done) => Some(Held::Closed { at }),
            (GrantStep::Close { .. }, GrantAnswer::NotFound) => Some(Held::Nothing),
            (GrantStep::Fund | GrantStep::Reopen, GrantAnswer::Done) => Some(Held::Funded),
            (GrantStep::Fund | GrantStep::Reopen, GrantAnswer::Conflict) => Some(Held::Conflict),
            (GrantStep::Close { .. }, GrantAnswer::Replayed | GrantAnswer::Conflict) => None,
            (
                GrantStep::Fund | GrantStep::Reopen,
                GrantAnswer::Replayed | GrantAnswer::NotFound,
            ) => None,
            (_, GrantAnswer::Refused | GrantAnswer::Unanswered(_)) => None,
        };
        let debt = self.debt.unwrap_or(Debt::new(now));
        let answered = Self {
            known: held.map(|held| Known { held, at: now }),
            ..self
        };

        let debt = match (held, answered.is_settled()) {
            (None, _) => Some(debt.after_attempt(now)),
            (Some(_), true) => None,
            (Some(_), false) => Some(debt.due_at_once()),
        };
        Self { debt, ..answered }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 24 * 60 * 60 * 1_000;

    fn period() -> Period {
        Period {
            id: Uuid::from_u128(7),
            start: EpochMillis::new(0),
            end: EpochMillis::new(30 * DAY),
            has_price: true,
            refunded_at: None,
        }
    }

    fn stated(seq: i64) -> PeriodStatement {
        PeriodStatement {
            epoch: "first".to_owned(),
            seq,
        }
    }

    fn told(change: PeriodChange, period: &Period, day: i64, seq: i64) -> ToldPeriod<'_> {
        ToldPeriod {
            change,
            period,
            occurred_at: EpochMillis::new(day * DAY),
            account: Some(AccountId::new(Uuid::from_u128(1))),
            statement: stated(seq),
        }
    }

    fn grant() -> PeriodGrant {
        let account = AccountId::new(Uuid::from_u128(1));
        let period = period();
        let recorded = told(PeriodChange::Recorded, &period, 0, 1);
        PeriodGrant::new(account, &recorded, EpochMillis::new(0)).unwrap()
    }

    fn moved(grant: &PeriodGrant, told: &ToldPeriod) -> PeriodGrant {
        let Restatement::Moved(moved) = grant.restated(told, told.occurred_at) else {
            panic!("the event moves the grant");
        };
        *moved
    }

    #[test]
    fn a_refund_closes_the_grant_and_its_reversal_funds_it_again() {
        let day = |day: i64| EpochMillis::new(day * DAY);
        let whole = period();
        let refund = Period {
            refunded_at: Some(day(3)),
            ..period()
        };

        let funded = grant().claimed(day(0)).answered(GrantStep::Fund, &GrantAnswer::Done, day(0));
        let refunded = moved(&funded, &told(PeriodChange::Refunded, &refund, 4, 2));
        let step = refunded.first_step();
        let closed = refunded.clone().claimed(day(4)).answered(step, &GrantAnswer::Done, day(4));
        let recorded = moved(&closed, &told(PeriodChange::Recorded, &whole, 5, 3));
        let reversed = moved(&closed, &told(PeriodChange::RefundReversed, &whole, 5, 3));

        assert_eq!(funded.debt(), None);
        assert_eq!(refunded.debt(), Some(&Debt::new(day(4))));
        assert_eq!(step, GrantStep::Close { at: day(3) });
        assert_eq!((closed.debt(), recorded.debt()), (None, None));
        assert_eq!(
            (reversed.first_step(), reversed.debt()),
            (GrantStep::Fund, Some(&Debt::new(day(5))))
        );
        assert_eq!(
            PeriodGrant::step_after(GrantStep::Fund, &GrantAnswer::Replayed),
            Some(GrantStep::Reopen)
        );
    }

    #[test]
    fn an_answer_that_a_refund_overtook_leaves_the_grant_due_at_once() {
        let now = EpochMillis::new(DAY);
        let refund = Period {
            refunded_at: Some(now),
            ..period()
        };

        let refunded = moved(
            &grant().claimed(now),
            &told(PeriodChange::Refunded, &refund, 1, 2),
        );
        let answered = refunded.answered(GrantStep::Fund, &GrantAnswer::Done, now);

        assert_eq!(answered.known().map(|known| known.held), Some(Held::Funded));
        assert_eq!(answered.debt(), Some(&Debt::new(now)));
        assert_eq!(answered.first_step(), GrantStep::Close { at: now });
    }

    #[test]
    fn a_silent_service_leaves_the_grant_owed_and_an_erased_accounts_is_over_once_it_is_closed() {
        let now = EpochMillis::new(DAY);
        let silence = GrantAnswer::Unanswered("timeout".to_owned());
        let erased = PeriodGrant {
            account: None,
            erased_at: Some(now),
            ..grant()
        };

        let silent = grant().claimed(now).answered(GrantStep::Fund, &silence, now);
        let step = erased.first_step();
        let unknown = erased.clone().answered(step, &GrantAnswer::NotFound, now);
        let refused = erased.answered(step, &GrantAnswer::Refused, now);

        let debt = silent.debt().unwrap();
        assert_eq!(
            (debt.attempts(), debt.next_at()),
            (1, Some(EpochMillis::new(DAY + 60_000)))
        );
        assert!(unknown.is_over());
        assert!(!refused.is_over());
    }
}
