use crate::account::AccountId;
use crate::clock::EpochMillis;
use crate::ledger::{LedgerEntry, Milestone};
use crate::membership::Store;
use crate::secrets::Digest;
use crate::telemetry::SessionKey;

// Whose an event is. One of nobody's goes by a key that names no person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EventAuthor {
    Account(AccountId),
    Nobody(String),
}

// Something that happened with no device there to tell of it. It is recorded once under its key, however often it is read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerEvent {
    pub key: String,
    pub name: &'static str,
    pub occurred_at: EpochMillis,
    pub author: EventAuthor,
    // Words of ours, never a person's.
    pub properties: Vec<(&'static str, &'static str)>,
}

impl ServerEvent {
    const KEY_DIGITS: usize = 32;

    // Keyed by what the store said and when, which a ledger that was restored states alike.
    pub fn milestone(
        milestone: Milestone,
        entry: &LedgerEntry,
        account: Option<AccountId>,
    ) -> Self {
        let digest = |text: String| -> String {
            Digest::new(&text).as_str().chars().take(Self::KEY_DIGITS).collect()
        };
        let subscription = entry.subscription;
        let name = milestone.recorded_as();
        let author = match account {
            Some(account) => EventAuthor::Account(account),
            None => {
                let ours = SessionKey::OUR_SUBSCRIPTIONS;
                EventAuthor::Nobody(format!("{ours}{}", digest(subscription.to_string())))
            }
        };

        Self {
            key: digest(format!("{subscription} {name} {}", entry.occurred_at.get())),
            name,
            occurred_at: entry.occurred_at,
            author,
            properties: vec![
                ("store", entry.store.map_or("unknown", Store::name)),
                ("environment", entry.environment.name()),
                ("offer_kind", entry.offer.word()),
            ],
        }
    }
}
