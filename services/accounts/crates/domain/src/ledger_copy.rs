use std::collections::{HashMap, HashSet};

use uuid::Uuid;

use crate::account::AccountId;
use crate::clock::EpochMillis;
use crate::ledger::{LedgerEntry, LedgerEvent};
use crate::membership::{Entitlement, Environment};
use crate::period_grant::{PeriodGrant, PeriodStatement, Restatement, ToldPeriod};
use crate::server_event::ServerEvent;

// What the events of a page come to here: who holds what, which paid periods fund an allowance, and what is told of them.
#[derive(Debug, Default)]
pub struct LedgerCopy {
    entitlements: HashMap<AccountId, Entitlement>,
    grants: HashMap<Uuid, PeriodGrant>,
    events: Vec<ServerEvent>,
    // How many periods were stated again under another account, which changes nothing.
    conflicts: usize,
}

impl LedgerCopy {
    // `standing` are the accounts not erased here, of all that the page and its grants name.
    pub fn new(
        entries: &[LedgerEntry],
        epoch: &str,
        standing: &HashSet<AccountId>,
        grants: Vec<PeriodGrant>,
        now: EpochMillis,
    ) -> Self {
        let mut copy = Self::default();
        let mut known: HashMap<Uuid, PeriodGrant> =
            grants.into_iter().map(|grant| (grant.period(), grant)).collect();

        for entry in entries {
            let account = entry.account().filter(|account| standing.contains(account));
            if let (Some(account), Some(entitlement)) = (account, &entry.entitlement) {
                copy.entitlements.insert(account, entitlement.clone());
            }

            match &entry.event {
                LedgerEvent::Milestone(milestone) => {
                    copy.events.push(ServerEvent::milestone(*milestone, entry, account));
                }
                LedgerEvent::Period(change, period)
                    if entry.environment == Environment::Production =>
                {
                    let told = ToldPeriod {
                        change: *change,
                        period,
                        occurred_at: entry.occurred_at,
                        account: entry.account(),
                        statement: PeriodStatement {
                            epoch: epoch.to_owned(),
                            seq: entry.seq,
                        },
                    };
                    let moved = match (known.get(&period.id), account) {
                        (Some(grant), _) => match grant.restated(&told, now) {
                            Restatement::Moved(grant) => Some(*grant),
                            Restatement::Known => None,
                            Restatement::Conflict => {
                                copy.conflicts += 1;
                                None
                            }
                        },
                        (None, Some(account)) => PeriodGrant::new(account, &told, now),
                        (None, None) => None,
                    };
                    if let Some(grant) = moved {
                        known.insert(period.id, grant.clone());
                        copy.grants.insert(period.id, grant);
                    }
                }
                // What was bought in the sandbox funds nothing.
                LedgerEvent::Period(..) | LedgerEvent::Other => {}
            }
        }
        copy
    }

    pub fn conflicts(&self) -> usize {
        self.conflicts
    }

    pub fn into_parts(self) -> (Vec<Entitlement>, Vec<PeriodGrant>, Vec<ServerEvent>) {
        (
            self.entitlements.into_values().collect(),
            self.grants.into_values().collect(),
            self.events,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::{Milestone, Offer, Period, PeriodChange};
    use crate::membership::Store;
    use crate::period_grant::GrantStep;
    use crate::server_event::EventAuthor;

    struct Stated {
        seq: i64,
        account: Option<u128>,
        environment: Environment,
        event: LedgerEvent,
    }

    fn entry(stated: Stated) -> LedgerEntry {
        LedgerEntry {
            seq: stated.seq,
            event: stated.event,
            occurred_at: EpochMillis::new(stated.seq * 1_000),
            subscription: Uuid::from_u128(50),
            store: Some(Store::AppStore),
            environment: stated.environment,
            offer: Offer::None,
            entitlement: stated.account.map(|account| {
                Entitlement::new(
                    AccountId::new(Uuid::from_u128(account)),
                    Some(EpochMillis::new(stated.seq)),
                    None,
                    "{}".to_owned(),
                    stated.seq,
                )
            }),
        }
    }

    fn period(id: u128, change: PeriodChange, refunded_at: Option<i64>) -> LedgerEvent {
        LedgerEvent::Period(
            change,
            Period {
                id: Uuid::from_u128(id),
                start: EpochMillis::new(0),
                end: EpochMillis::new(9_000_000),
                has_price: true,
                refunded_at: refunded_at.map(EpochMillis::new),
            },
        )
    }

    #[test]
    fn a_page_leaves_each_account_and_each_period_as_their_last_events_state_them() {
        let john = AccountId::new(Uuid::from_u128(1));
        let standing = HashSet::from([john]);
        let production = Environment::Production;
        let stated = |seq, account, environment, event| {
            entry(Stated {
                seq,
                account,
                environment,
                event,
            })
        };
        let entries = [
            stated(
                1,
                Some(1),
                production,
                LedgerEvent::Milestone(Milestone::Started),
            ),
            stated(
                2,
                Some(1),
                production,
                period(70, PeriodChange::Recorded, None),
            ),
            stated(
                3,
                Some(1),
                production,
                period(71, PeriodChange::Recorded, None),
            ),
            stated(
                4,
                Some(1),
                production,
                period(71, PeriodChange::Refunded, Some(4_000)),
            ),
            stated(
                5,
                Some(1),
                Environment::Sandbox,
                period(72, PeriodChange::Recorded, None),
            ),
            // An account that was erased here since.
            stated(
                6,
                Some(2),
                production,
                period(73, PeriodChange::Recorded, None),
            ),
            stated(
                7,
                Some(2),
                production,
                LedgerEvent::Milestone(Milestone::Renewed),
            ),
            // A period bought back before it was ever told of.
            stated(
                8,
                None,
                production,
                period(74, PeriodChange::Refunded, Some(8_000)),
            ),
        ];

        let now = EpochMillis::new(9_000);
        let copy = LedgerCopy::new(&entries, "first", &standing, Vec::new(), now);
        let (entitlements, mut grants, events) = copy.into_parts();

        let held: Vec<(AccountId, Option<EpochMillis>)> = entitlements
            .iter()
            .map(|entitlement| (entitlement.account(), entitlement.production_until()))
            .collect();
        assert_eq!(held, [(john, Some(EpochMillis::new(5)))]);

        grants.sort_by_key(PeriodGrant::period);
        let wanted: Vec<(u128, GrantStep)> =
            grants.iter().map(|grant| (grant.period().as_u128(), grant.first_step())).collect();
        let refund = GrantStep::Close {
            at: EpochMillis::new(4_000),
        };
        assert_eq!(wanted, [(70, GrantStep::Fund), (71, refund)]);

        let told: Vec<(&str, bool)> = events
            .iter()
            .map(|event| (event.name, event.author == EventAuthor::Account(john)))
            .collect();
        assert_eq!(
            told,
            [
                ("subscription_started", true),
                ("subscription_renewed", false)
            ]
        );
    }

    #[test]
    fn a_ledger_read_again_changes_no_grant_and_another_accounts_claim_to_one_is_a_conflict() {
        let john = AccountId::new(Uuid::from_u128(1));
        let jane = AccountId::new(Uuid::from_u128(2));
        let standing = HashSet::from([john, jane]);
        let now = EpochMillis::new(9_000);
        let recorded = |seq, account| {
            entry(Stated {
                seq,
                account: Some(account),
                environment: Environment::Production,
                event: period(70, PeriodChange::Recorded, None),
            })
        };
        let copied = |entries: &[LedgerEntry], epoch: &str, grants: Vec<PeriodGrant>| {
            let copy = LedgerCopy::new(entries, epoch, &standing, grants, now);
            (copy.conflicts(), copy.into_parts().1)
        };

        let (_, first) = copied(&[recorded(2, 1)], "first", Vec::new());
        let (again, unmoved) = copied(&[recorded(2, 1)], "first", first.clone());
        let (restored, restated) = copied(&[recorded(1, 1)], "second", first.clone());
        let (conflicts, kept) = copied(&[recorded(3, 2)], "first", first.clone());

        assert_eq!((again, unmoved.len()), (0, 0));
        assert_eq!((restored, restated[0].statement().seq), (0, 1));
        assert_eq!(restated[0].debt(), first[0].debt());
        assert_eq!((conflicts, kept.len()), (1, 0));
    }
}
