use std::future::Future;

use uuid::Uuid;

use crate::account::AccountId;
use crate::clock::EpochMillis;
use crate::membership::{Entitlement, Environment, Store};
use crate::version::Version;

// A stretch of time paid for or granted, by the ledger's own id for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Period {
    pub id: Uuid,
    pub start: EpochMillis,
    pub end: EpochMillis,
    // Whether it was bought for more than nothing.
    pub has_price: bool,
    pub refunded_at: Option<EpochMillis>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeriodChange {
    Recorded,
    Refunded,
    RefundReversed,
}

// What is told of a subscription's life beside its periods, by the name it is recorded under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Milestone {
    Started,
    Renewed,
    RenewalTurnedOff,
    PaymentFailed,
    Expired,
    Revoked,
}

impl Milestone {
    pub const ALL: [Self; 6] = [
        Self::Started,
        Self::Renewed,
        Self::RenewalTurnedOff,
        Self::PaymentFailed,
        Self::Expired,
        Self::Revoked,
    ];

    pub fn recorded_as(self) -> &'static str {
        match self {
            Self::Started => "subscription_started",
            Self::Renewed => "subscription_renewed",
            Self::RenewalTurnedOff => "subscription_renewal_turned_off",
            Self::PaymentFailed => "subscription_payment_failed",
            Self::Expired => "subscription_expired",
            Self::Revoked => "subscription_revoked",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LedgerEvent {
    Milestone(Milestone),
    Period(PeriodChange, Period),
    // It changes the entitlement alone, as one this service does not know yet does.
    Other,
}

// The offer a subscription was begun or renewed under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offer {
    None,
    Named(&'static str),
    Unknown,
}

impl Offer {
    const NAMES: [&str; 5] = [
        "free_trial",
        "introductory",
        "promotional",
        "offer_code",
        "win_back",
    ];

    pub fn new(name: Option<&str>) -> Self {
        let Some(name) = name else {
            return Self::None;
        };
        let known = Self::NAMES.into_iter().find(|known| *known == name);
        known.map_or(Self::Unknown, Self::Named)
    }

    pub fn word(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Named(name) => name,
            Self::Unknown => "unknown",
        }
    }
}

// One event of the ledger, and the entitlement it left its account with, where it names one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LedgerEntry {
    pub seq: i64,
    pub event: LedgerEvent,
    pub occurred_at: EpochMillis,
    pub subscription: Uuid,
    // None for a store this service does not know yet.
    pub store: Option<Store>,
    pub environment: Environment,
    pub offer: Offer,
    pub entitlement: Option<Entitlement>,
}

impl LedgerEntry {
    pub fn account(&self) -> Option<AccountId> {
        self.entitlement.as_ref().map(Entitlement::account)
    }
}

// The ledger's events after some seq, in their order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LedgerPage {
    // Another epoch is another ledger: one restored from a backup.
    pub epoch: String,
    pub entries: Vec<LedgerEntry>,
    pub latest_seq: i64,
    // What it said that this service does not know yet, each as `field=word`.
    pub unknown_words: Vec<String>,
}

// How far the copy has read, one row that each page moves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LedgerCursor {
    // None before the first page.
    epoch: Option<String>,
    seq: i64,
    version: Version,
}

impl LedgerCursor {
    pub fn stored(epoch: Option<String>, seq: i64, version: Version) -> Self {
        Self {
            epoch,
            seq,
            version,
        }
    }

    pub fn epoch(&self) -> Option<&str> {
        self.epoch.as_deref()
    }

    pub fn seq(&self) -> i64 {
        self.seq
    }

    pub fn version(&self) -> Version {
        self.version
    }

    // Why the page is of a ledger that was restored since, or None.
    pub fn restored_by(&self, page: &LedgerPage) -> Option<&'static str> {
        let epoch = self.epoch.as_deref()?;
        if page.epoch != epoch {
            return Some("another epoch");
        }
        (page.latest_seq < self.seq).then_some("it ends before the copy")
    }

    pub fn at_start(&self) -> Self {
        Self {
            epoch: None,
            seq: 0,
            version: self.version,
        }
    }

    // Where the copy stands after the page. None where the page does not go on from here.
    pub fn past(&self, page: &LedgerPage) -> Option<Self> {
        let is_same = self.epoch.as_deref().is_none_or(|epoch| epoch == page.epoch);
        let goes_on = page.entries.first().is_none_or(|entry| entry.seq > self.seq);

        (is_same && goes_on).then(|| Self {
            epoch: Some(page.epoch.clone()),
            seq: page.entries.last().map_or(self.seq, |entry| entry.seq),
            version: self.version,
        })
    }

    pub fn has_read_all(&self, page: &LedgerPage) -> bool {
        self.seq >= page.latest_seq
    }
}

// A purchase as Apple signed it: three parts in base64url with dots between.
#[derive(Clone, PartialEq, Eq)]
pub struct SignedTransaction(String);

impl SignedTransaction {
    const MOST_BYTES: usize = 32 * 1024;

    pub fn parse(text: &str) -> Option<Self> {
        let parts: Vec<&str> = text.split('.').collect();
        let is_whole = text.len() <= Self::MOST_BYTES
            && parts.len() == 3
            && parts.iter().all(|part| {
                !part.is_empty()
                    && part
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
            });
        is_whole.then(|| Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// Why a purchase someone claims is not made theirs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClaimRefusal {
    Invalid,
    AnothersPurchase,
    AccountErased,
    // The ledger or the store is away for now.
    Away(&'static str),
    // No answer that the two of us agreed on.
    Unanswered(String),
}

// The ledger did not answer, by a word for what kept it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LedgerFault(pub String);

impl LedgerFault {
    pub fn malformed() -> Self {
        Self("malformed".to_owned())
    }
}

// The subscriptions service, which alone hears from the stores.
pub trait SubscriptionLedger: Send + Sync {
    fn read(
        &self,
        after: i64,
        most: i64,
    ) -> impl Future<Output = Result<LedgerPage, LedgerFault>> + Send;

    // The event that shows the purchase as theirs. Claimed again, it answers alike.
    fn claim(
        &self,
        account: AccountId,
        transaction: &SignedTransaction,
    ) -> impl Future<Output = Result<i64, ClaimRefusal>> + Send;

    // Done alike where it was done before.
    fn unbind(&self, account: AccountId) -> impl Future<Output = Result<(), LedgerFault>> + Send;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cursor_goes_on_along_one_ledger_and_knows_another_by_its_epoch_or_its_end() {
        let page = |epoch: &str, seqs: &[i64], latest_seq: i64| LedgerPage {
            epoch: epoch.to_owned(),
            entries: seqs
                .iter()
                .map(|seq| LedgerEntry {
                    seq: *seq,
                    event: LedgerEvent::Other,
                    occurred_at: EpochMillis::new(0),
                    subscription: Uuid::from_u128(1),
                    store: Some(Store::AppStore),
                    environment: Environment::Production,
                    offer: Offer::None,
                    entitlement: None,
                })
                .collect(),
            latest_seq,
            unknown_words: Vec::new(),
        };
        let at = |epoch: Option<&str>, seq: i64| {
            LedgerCursor::stored(epoch.map(str::to_owned), seq, Version::new(1))
        };

        assert_eq!(
            at(None, 0).past(&page("first", &[1, 3], 9)),
            Some(at(Some("first"), 3))
        );
        assert_eq!(
            at(Some("first"), 3).past(&page("first", &[], 3)),
            Some(at(Some("first"), 3))
        );
        assert_eq!(at(Some("first"), 3).past(&page("first", &[3, 4], 9)), None);
        assert_eq!(at(Some("first"), 3).past(&page("second", &[4], 9)), None);

        assert_eq!(at(None, 0).restored_by(&page("first", &[], 0)), None);
        assert_eq!(
            at(Some("first"), 3).restored_by(&page("first", &[4], 4)),
            None
        );
        assert_eq!(
            at(Some("first"), 3).restored_by(&page("second", &[4], 9)),
            Some("another epoch")
        );
        assert_eq!(
            at(Some("first"), 3).restored_by(&page("first", &[], 2)),
            Some("it ends before the copy")
        );
    }

    #[test]
    fn a_purchase_is_three_parts_of_base64url() {
        let is_whole = |text: &str| SignedTransaction::parse(text).is_some();
        let long = format!("a.b.{}", "c".repeat(32 * 1024));

        assert!(is_whole("a.b-_9.c"));
        assert!(
            !["", "a.b", "a..c", "a.b.c.d", "a.b.c=", "a.b. c", &long].into_iter().any(is_whole)
        );
    }
}
