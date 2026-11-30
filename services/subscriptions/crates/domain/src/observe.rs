use std::error::Error;
use std::fmt;

use crate::subscription::{
    Binding, BoundBy, LeftWith, Lineage, OfferKind, Period, Renewal, State, Status, Subscription,
};
use crate::values::{
    AccountId, Instant, Money, PeriodId, Span, StoreTransactionId, SubscriptionId, closed_names,
};

// D-5: one store's whole statement about one subscription, stamped with the store's own time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observation {
    pub lineage: Lineage,
    pub observed_at: Instant,
    pub ownership: Ownership,
    pub status: Status,
    pub periods: Vec<ObservedPeriod>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObservedPeriod {
    pub transaction: StoreTransactionId,
    pub span: Span,
    pub price: Money,
    pub offer_kind: Option<OfferKind>,
    pub refunded_at: Option<Instant>,
}

// The observation's account hint, which the caller resolves against the erased accounts before observe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AccountHint {
    Absent,
    Live(AccountId),
    Erased,
}

// A claim door's caller (§4), as the caller resolved it against the erased accounts, and when it claimed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Claim {
    pub claimant: Claimant,
    pub at: Instant,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Claimant {
    Live(AccountId),
    Erased,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Accounts {
    pub hint: AccountHint,
    pub claim: Option<Claim>,
}

impl Observation {
    pub fn mint_ids(
        self,
        subscription_id: SubscriptionId,
        period_id: impl FnMut(&ObservedPeriod) -> PeriodId,
    ) -> MintedObservation {
        let period_ids = self.periods.iter().map(period_id).collect();
        MintedObservation {
            observation: self,
            subscription_id,
            period_ids,
        }
    }
}

// An observation with the ids its new records take, minted by the caller so observe stays deterministic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MintedObservation {
    observation: Observation,
    subscription_id: SubscriptionId,
    period_ids: Vec<PeriodId>,
}

// What the ledger holds for one lineage.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ledger {
    pub subscription: Option<Subscription>,
    pub periods: Vec<Period>,
}

// What one observation changes, persisted whole in one transaction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub subscription: Subscription,
    pub periods: Vec<PeriodChange>,
    pub events: Vec<Event>,
    pub hint_for_store: Option<AccountId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PeriodChange {
    Written(Period),
    Restated(Period),
}

// D-6. The ledger stamps `seq` and `recordedAt` when it appends the event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub kind: EventKind,
    pub occurred_at: Instant,
    pub subscription_id: SubscriptionId,
    pub account_id: Option<AccountId>,
}

// INV-13: the period events are the only ones that carry a period.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EventKind {
    Started,
    Renewed,
    RenewalTurnedOff,
    RenewalTurnedOn,
    PaymentFailed,
    PaymentRecovered,
    PauseScheduled,
    Paused,
    Resumed,
    PlanChangeScheduled,
    PlanChanged,
    PeriodExtended,
    Updated,
    Expired,
    Revoked,
    RevocationReversed,
    Bound,
    Unbound,
    PeriodRecorded(Period),
    PeriodRefunded(Period),
    PeriodRefundReversed(Period),
}

impl EventKind {
    pub fn name(&self) -> &'static str {
        match self {
            EventKind::Started => "started",
            EventKind::Renewed => "renewed",
            EventKind::RenewalTurnedOff => "renewal_turned_off",
            EventKind::RenewalTurnedOn => "renewal_turned_on",
            EventKind::PaymentFailed => "payment_failed",
            EventKind::PaymentRecovered => "payment_recovered",
            EventKind::PauseScheduled => "pause_scheduled",
            EventKind::Paused => "paused",
            EventKind::Resumed => "resumed",
            EventKind::PlanChangeScheduled => "plan_change_scheduled",
            EventKind::PlanChanged => "plan_changed",
            EventKind::PeriodExtended => "period_extended",
            EventKind::Updated => "updated",
            EventKind::Expired => "expired",
            EventKind::Revoked => "revoked",
            EventKind::RevocationReversed => "revocation_reversed",
            EventKind::Bound => "bound",
            EventKind::Unbound => "unbound",
            EventKind::PeriodRecorded(_) => "period_recorded",
            EventKind::PeriodRefunded(_) => "period_refunded",
            EventKind::PeriodRefundReversed(_) => "period_refund_reversed",
        }
    }

    pub fn period(&self) -> Option<&Period> {
        match self {
            EventKind::PeriodRecorded(period)
            | EventKind::PeriodRefunded(period)
            | EventKind::PeriodRefundReversed(period) => Some(period),
            _ => None,
        }
    }
}

closed_names! {
    pub enum Ownership {
        Purchased = "purchased",
        Shared = "shared",
    }

    pub enum Refusal {
        BoundToAnotherAccount = "bound_to_another_account",
        AccountErased = "account_erased",
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

impl Error for Refusal {}

// §3.4: the domain's one write. Every store, door and sweep reaches the ledger through it.
pub fn observe(
    ledger: Ledger,
    observation: MintedObservation,
    accounts: Accounts,
) -> Result<Change, Refusal> {
    let MintedObservation {
        observation:
            Observation {
                lineage,
                observed_at,
                ownership,
                status,
                periods: stated_periods,
            },
        subscription_id,
        period_ids,
    } = observation;
    let Ledger {
        subscription: held,
        periods: held_periods,
    } = ledger;
    assert!(
        held.as_ref().is_none_or(|held| held.lineage == lineage),
        "observe was handed the ledger of another lineage"
    );

    let cancellation = held
        .as_ref()
        .and_then(Cancellation::held_by)
        .max(Cancellation::stated_by(observed_at, &status.renewal));
    let cancel_requested_at = cancellation.and_then(|cancellation| cancellation.requested_at);
    let follows_cancellation = |mut status: Status| {
        status.renewal.cancel_requested_at = cancel_requested_at;
        status
    };
    let status = follows_cancellation(status.charging_only_while_renewing());
    let supersedes = held.as_ref().is_none_or(|held| {
        (observed_at, &status) > (held.observed_at, &follows_cancellation(held.status.clone()))
    });
    let bought_again_at = held
        .as_ref()
        .filter(|held| supersedes && status.is_bought_again_after(&held.status))
        .map(|_| status.current_period.start);
    let mut subscription = match held.clone() {
        None => Subscription {
            id: subscription_id,
            lineage,
            binding: None,
            status,
            observed_at,
            cancellation_observed_at: None,
        },
        Some(held) if supersedes => Subscription {
            status,
            observed_at,
            ..held
        },
        Some(held) => Subscription {
            status: follows_cancellation(held.status.clone()),
            ..held
        },
    };
    subscription.cancellation_observed_at =
        cancellation.map(|cancellation| cancellation.observed_at);

    let held_binding = held.as_ref().and_then(|held| held.binding.clone());
    subscription.binding = bind(
        held_binding.clone(),
        ownership,
        &accounts,
        subscription.status.started_at,
        bought_again_at,
    )?;
    let first_bound = held_binding.is_none() && subscription.binding.is_some();

    let moved_from = match (&held_binding, &subscription.binding) {
        (Some(before), Some(after)) if before.account_id != after.account_id => {
            Some(&before.account_id)
        }
        _ => None,
    };
    let stated_periods = stated_periods.into_iter().zip(period_ids).collect();
    let (period_changes, period_events) = record_periods(
        &held_periods,
        stated_periods,
        observed_at,
        first_bound,
        moved_from,
    );

    let lifecycle = lifecycle_events(
        held.as_ref().map(|held| &held.status),
        &subscription.status,
        observed_at,
    );
    let (ending, going_on): (Vec<_>, Vec<_>) = lifecycle
        .into_iter()
        .partition(|(kind, _)| matches!(kind, EventKind::Expired | EventKind::Revoked));
    let account_id = subscription.account_id().cloned();
    let event = |(kind, occurred_at): (EventKind, Instant), account_id: Option<AccountId>| Event {
        kind,
        occurred_at,
        subscription_id: subscription.id.clone(),
        account_id,
    };
    let binding_events = match (&held_binding, &subscription.binding) {
        (Some(before), Some(after)) if before.account_id != after.account_id => vec![
            event(
                (EventKind::Unbound, after.bound_at),
                Some(before.account_id.clone()),
            ),
            event(
                (EventKind::Bound, after.bound_at),
                Some(after.account_id.clone()),
            ),
        ],
        (None, Some(after)) => vec![event(
            (EventKind::Bound, after.bound_at),
            Some(after.account_id.clone()),
        )],
        _ => Vec::new(),
    };
    let told_under =
        |kind: &EventKind| match kind.period().and_then(|period| period.left_with.as_ref()) {
            None => account_id.clone(),
            Some(LeftWith::Account(paid_by)) => Some(paid_by.clone()),
            Some(LeftWith::NoOne) => None,
        };
    let events = going_on
        .into_iter()
        .map(|moment| event(moment, account_id.clone()))
        .chain(binding_events)
        .chain(period_events.into_iter().map(|moment| {
            let account_id = told_under(&moment.0);
            event(moment, account_id)
        }))
        .chain(
            ending
                .into_iter()
                .map(|moment| event(moment, account_id.clone())),
        )
        .collect();

    let hint_for_store = subscription
        .binding
        .as_ref()
        .filter(|binding| first_bound && binding.bound_by == BoundBy::Claim)
        .map(|binding| binding.account_id.clone());
    Ok(Change {
        subscription,
        periods: period_changes,
        events,
        hint_for_store,
    })
}

// cancelRequestedAt follows the newest statement of renewal on, or off since a stated instant; off since when unsaid states none.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Cancellation {
    observed_at: Instant,
    renewing: bool,
    requested_at: Option<Instant>,
}

impl Cancellation {
    fn stated_by(observed_at: Instant, renewal: &Renewal) -> Option<Cancellation> {
        match (renewal.auto_renew, renewal.cancel_requested_at) {
            (true, _) => Some(Cancellation {
                observed_at,
                renewing: true,
                requested_at: None,
            }),
            (false, Some(requested_at)) => Some(Cancellation {
                observed_at,
                renewing: false,
                requested_at: Some(requested_at),
            }),
            (false, None) => None,
        }
    }

    fn held_by(subscription: &Subscription) -> Option<Cancellation> {
        let requested_at = subscription.status.renewal.cancel_requested_at;
        subscription
            .cancellation_observed_at
            .map(|observed_at| Cancellation {
                observed_at,
                renewing: requested_at.is_none(),
                requested_at,
            })
    }
}

// §4: a hint binds a purchase its buyer owns, a new purchase moves an ended lineage (R-11), a claim binds the rest;
// an erased account claims nothing.
fn bind(
    held: Option<Binding>,
    ownership: Ownership,
    accounts: &Accounts,
    started_at: Instant,
    bought_again_at: Option<Instant>,
) -> Result<Option<Binding>, Refusal> {
    let payer = match (&accounts.hint, ownership) {
        (AccountHint::Live(account_id), Ownership::Purchased) => Some(account_id),
        _ => None,
    };
    let binding = match (held, payer, bought_again_at) {
        (Some(held), Some(payer), Some(bought_at)) if held.account_id != *payer => Some(Binding {
            account_id: payer.clone(),
            bound_at: bought_at,
            bound_by: BoundBy::Purchase,
        }),
        (Some(held), _, _) => Some(held),
        (None, Some(payer), _) => Some(Binding {
            account_id: payer.clone(),
            bound_at: started_at,
            bound_by: BoundBy::Purchase,
        }),
        (None, None, _) => None,
    };
    let Some(claim) = &accounts.claim else {
        return Ok(binding);
    };
    let Claimant::Live(claimant) = &claim.claimant else {
        return Err(Refusal::AccountErased);
    };
    match (binding, &accounts.hint) {
        (Some(binding), _) if binding.account_id == *claimant => Ok(Some(binding)),
        (Some(_), _) => Err(Refusal::BoundToAnotherAccount),
        (None, AccountHint::Live(hinted)) if hinted != claimant => {
            Err(Refusal::BoundToAnotherAccount)
        }
        (None, _) if ownership == Ownership::Shared => Ok(None),
        (None, _) => Ok(Some(Binding {
            account_id: claimant.clone(),
            bound_at: claim.at,
            bound_by: BoundBy::Claim,
        })),
    }
}

// INV-7 and INV-13: write what the ledger lacks, restate what a statement supersedes, leave the periods a move takes
// from an account with that account (R-11), one event per period. A first binding records again only the periods that
// follow it: one left with an account or with no one stays theirs.
fn record_periods(
    held: &[Period],
    stated: Vec<(ObservedPeriod, PeriodId)>,
    observed_at: Instant,
    first_bound: bool,
    moved_from: Option<&AccountId>,
) -> (Vec<PeriodChange>, Vec<(EventKind, Instant)>) {
    let mut periods = held.to_vec();
    let mut changes = Vec::new();
    for (stated, id) in stated {
        match periods
            .iter_mut()
            .find(|period| period.transaction == stated.transaction)
        {
            None => {
                let period = Period {
                    id,
                    transaction: stated.transaction,
                    span: stated.span,
                    price: stated.price,
                    offer_kind: stated.offer_kind,
                    refunded_at: stated.refunded_at,
                    observed_at,
                    left_with: None,
                };
                changes.push(PeriodChange::Written(period.clone()));
                periods.push(period);
            }
            Some(period)
                if (observed_at, stated.refunded_at) > (period.observed_at, period.refunded_at) =>
            {
                period.refunded_at = stated.refunded_at;
                period.observed_at = observed_at;
                changes.push(PeriodChange::Restated(period.clone()));
            }
            Some(_) => {}
        }
    }
    if let Some(moved_from) = moved_from {
        let left_behind = periods.iter_mut().filter(|period| {
            period.left_with.is_none() && held.iter().any(|before| before.id == period.id)
        });
        for period in left_behind {
            period.left_with = Some(LeftWith::Account(moved_from.clone()));
            let restated = changes.iter_mut().find_map(|change| match change {
                PeriodChange::Restated(restated) if restated.id == period.id => Some(restated),
                _ => None,
            });
            match restated {
                Some(restated) => restated.left_with = period.left_with.clone(),
                None => changes.push(PeriodChange::Restated(period.clone())),
            }
        }
    }

    let mut events = Vec::new();
    periods.sort_by(|one, other| {
        (one.span.start, &one.transaction).cmp(&(other.span.start, &other.transaction))
    });
    for period in periods {
        let before = held
            .iter()
            .find(|held| held.transaction == period.transaction);
        let event = match (before.map(|before| before.refunded_at), period.refunded_at) {
            (None, _) => Some((EventKind::PeriodRecorded(period), observed_at)),
            _ if first_bound && period.left_with.is_none() => {
                Some((EventKind::PeriodRecorded(period), observed_at))
            }
            (Some(earlier), Some(refunded_at)) if earlier != Some(refunded_at) => {
                Some((EventKind::PeriodRefunded(period), refunded_at))
            }
            (Some(Some(_)), None) => Some((EventKind::PeriodRefundReversed(period), observed_at)),
            _ => None,
        };
        events.extend(event);
    }
    (changes, events)
}

// §3.4: the state events of a change of status, in story order; a lineage bought (again) is told from a fresh start.
fn lifecycle_events(
    held: Option<&Status>,
    after: &Status,
    observed_at: Instant,
) -> Vec<(EventKind, Instant)> {
    let freshly_started = Status {
        state: State::Active {
            pause_scheduled_for: None,
        },
        renewal: Renewal {
            auto_renew: true,
            next_product_id: None,
            cancel_requested_at: None,
            ..after.renewal.clone()
        },
        ..after.clone()
    };
    let mut events = Vec::new();
    let before = match held {
        Some(before) if !after.is_bought_again_after(before) => before,
        _ => {
            let purchased_at = match held {
                None => after.started_at,
                Some(_) => after.current_period.start,
            };
            events.push((EventKind::Started, purchased_at));
            &freshly_started
        }
    };

    let (was, is) = (&before.state, &after.state);
    let enters = |kind: fn(&State) -> bool| kind(is) && !kind(was);
    let leaves = |kind: fn(&State) -> bool| kind(was) && !kind(is);
    let new_period = after.current_period.start > before.current_period.start;
    let ended_at = is.ending().map_or(observed_at, |ending| ending.at);
    let story = [
        (
            leaves(State::is_revoked),
            EventKind::RevocationReversed,
            observed_at,
        ),
        (
            was.in_payment_trouble() && is.is_active(),
            EventKind::PaymentRecovered,
            observed_at,
        ),
        (
            was.is_paused() && is.is_active(),
            EventKind::Resumed,
            observed_at,
        ),
        (
            was.is_active() && new_period,
            EventKind::Renewed,
            observed_at,
        ),
        (
            after.product_id != before.product_id,
            EventKind::PlanChanged,
            observed_at,
        ),
        (
            after.current_period.start == before.current_period.start
                && after.current_period.end > before.current_period.end,
            EventKind::PeriodExtended,
            observed_at,
        ),
        (
            enters(State::in_payment_trouble),
            EventKind::PaymentFailed,
            is.payment_failed_at().unwrap_or(observed_at),
        ),
        (
            before.renewal.auto_renew && !after.renewal.auto_renew,
            EventKind::RenewalTurnedOff,
            after.renewal.cancel_requested_at.unwrap_or(observed_at),
        ),
        (
            !before.renewal.auto_renew && after.renewal.auto_renew,
            EventKind::RenewalTurnedOn,
            observed_at,
        ),
        (
            after.renewal.next_product_id.is_some()
                && after.renewal.next_product_id != before.renewal.next_product_id,
            EventKind::PlanChangeScheduled,
            observed_at,
        ),
        (
            is.pause_scheduled_for().is_some()
                && is.pause_scheduled_for() != was.pause_scheduled_for(),
            EventKind::PauseScheduled,
            observed_at,
        ),
        (
            enters(State::is_paused),
            EventKind::Paused,
            is.paused_at().unwrap_or(observed_at),
        ),
        (enters(State::is_expired), EventKind::Expired, ended_at),
        (enters(State::is_revoked), EventKind::Revoked, ended_at),
    ];
    events.extend(
        story
            .into_iter()
            .filter(|(happened, ..)| *happened)
            .map(|(_, kind, at)| (kind, at)),
    );

    let shown = |status: &Status| {
        (
            status.state.clone(),
            status.started_at,
            status.current_period,
            status.renewal.clone(),
            status.offer.clone(),
        )
    };
    if events.is_empty() && shown(before) != shown(after) {
        events.push((EventKind::Updated, observed_at));
    }
    events
}

// §4 INV-9: an operator transfer moves a subscription's binding to `target` at `at`, recording `unbound` under the
// previous account (when bound) and `bound` under `target` with `BoundBy::Claim`. Periods held under the previous
// account stay attributed to it (`LeftWith::Account`) and are not re-recorded under `target` (INV-13, §6.3); binding
// an unbound subscription records the periods that follow its binding under `target`. Returns `None` when the lineage
// is absent or already bound to `target`.
pub fn transfer(ledger: Ledger, target: AccountId, at: Instant) -> Option<Change> {
    let Ledger {
        subscription,
        mut periods,
    } = ledger;
    let mut subscription = subscription?;
    if subscription.account_id() == Some(&target) {
        return None;
    }

    let previous = subscription
        .binding
        .as_ref()
        .map(|binding| binding.account_id.clone());
    subscription.binding = Some(Binding {
        account_id: target.clone(),
        bound_at: at,
        bound_by: BoundBy::Claim,
    });

    let mut period_changes = Vec::new();
    let mut events = Vec::new();
    match previous {
        Some(old_account) => {
            for period in periods
                .into_iter()
                .filter(|period| period.left_with.is_none())
            {
                period_changes.push(PeriodChange::Restated(Period {
                    left_with: Some(LeftWith::Account(old_account.clone())),
                    ..period
                }));
            }
            events.push(Event {
                kind: EventKind::Unbound,
                occurred_at: at,
                subscription_id: subscription.id.clone(),
                account_id: Some(old_account),
            });
            events.push(Event {
                kind: EventKind::Bound,
                occurred_at: at,
                subscription_id: subscription.id.clone(),
                account_id: Some(target.clone()),
            });
        }
        None => {
            events.push(Event {
                kind: EventKind::Bound,
                occurred_at: at,
                subscription_id: subscription.id.clone(),
                account_id: Some(target.clone()),
            });
            periods.sort_by(|one, other| {
                (one.span.start, &one.transaction).cmp(&(other.span.start, &other.transaction))
            });
            for period in periods
                .into_iter()
                .filter(|period| period.left_with.is_none())
            {
                events.push(Event {
                    kind: EventKind::PeriodRecorded(period),
                    occurred_at: at,
                    subscription_id: subscription.id.clone(),
                    account_id: Some(target.clone()),
                });
            }
        }
    }

    Some(Change {
        subscription,
        periods: period_changes,
        events,
        hint_for_store: Some(target),
    })
}
