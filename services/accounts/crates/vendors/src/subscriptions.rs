use std::time::Duration;

use domain::account::AccountId;
use domain::clock::EpochMillis;
use domain::ledger::{
    ClaimRefusal, LedgerEntry, LedgerEvent, LedgerFault, LedgerPage, Milestone, Offer, Period,
    PeriodChange, SignedTransaction, SubscriptionLedger,
};
use domain::membership::{Entitlement, Environment, Store};
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::service_client::{ServiceAddress, ServiceClient};

// The subscriptions service's internal doors.
pub struct Subscriptions {
    client: ServiceClient,
}

impl Subscriptions {
    const DEADLINE: Duration = Duration::from_secs(10);
    // A page of 500 events, each with the whole entitlement it left.
    const MOST_PAGE_BYTES: usize = 16 * 1024 * 1024;

    pub fn new(address: ServiceAddress) -> Result<Self, reqwest::Error> {
        Ok(Self {
            client: ServiceClient::new(address)?,
        })
    }
}

impl SubscriptionLedger for Subscriptions {
    async fn read(&self, after: i64, most: i64) -> Result<LedgerPage, LedgerFault> {
        let request = self.client.request(Method::GET, &["v1", "feed"]);
        let request = request.query(&[("after", after), ("limit", most)]).timeout(Self::DEADLINE);

        let (status, page) = ServiceClient::ask(request, Self::MOST_PAGE_BYTES)
            .await
            .map_err(|fault| LedgerFault(fault.to_owned()))?;
        if status != 200 {
            return Err(LedgerFault(status.to_string()));
        }

        let page: PageIn = serde_json::from_value(page).map_err(|_| LedgerFault::malformed())?;
        page.read()
    }

    async fn claim(
        &self,
        account: AccountId,
        transaction: &SignedTransaction,
    ) -> Result<i64, ClaimRefusal> {
        let claim = json!({"accountId": account.uuid(), "signedTransaction": transaction.as_str()});
        let path = ["v1", "app-store", "claims"];
        let request = self.client.request_with(Method::POST, &path, claim.to_string());

        let request = request.timeout(Self::DEADLINE);
        let (status, answer) = ServiceClient::ask(request, ServiceClient::MOST_BYTES)
            .await
            .map_err(|fault| ClaimRefusal::Unanswered(fault.to_owned()))?;
        if let (200, Some(seq)) = (status, answer["seq"].as_i64()) {
            return Ok(seq);
        }

        // One it gave up on itself says so where a code would be.
        let code = answer["code"].as_str().or(answer["error"].as_str());
        Err(match (status, code) {
            (413, _) | (400, Some("invalid_transaction")) => ClaimRefusal::Invalid,
            (409, Some("bound_to_another_account")) => ClaimRefusal::AnothersPurchase,
            (409, Some("account_erased")) => ClaimRefusal::AccountErased,
            (503, Some("unavailable")) => ClaimRefusal::Away("unavailable"),
            (503, Some("store_unavailable")) => ClaimRefusal::Away("store_unavailable"),
            (503, Some("store_api_unavailable")) => ClaimRefusal::Away("store_api_unavailable"),
            (503, Some("timeout")) => ClaimRefusal::Away("timeout"),
            (200, _) => ClaimRefusal::Unanswered("malformed".to_owned()),
            (status, _) => ClaimRefusal::Unanswered(status.to_string()),
        })
    }

    // Only a 204 is its yes: a 404 is of a request that missed the door.
    async fn unbind(&self, account: AccountId) -> Result<(), LedgerFault> {
        let account = account.uuid().to_string();
        let request = self.client.request(Method::DELETE, &["v1", "accounts", &account]);

        let request = request.timeout(Self::DEADLINE);
        match ServiceClient::ask(request, ServiceClient::MOST_BYTES).await {
            Ok((204, _)) => Ok(()),
            Ok((status, _)) => Err(LedgerFault(status.to_string())),
            Err(fault) => Err(LedgerFault(fault.to_owned())),
        }
    }
}

// Every key is always there, so one that is missing is no page of the ledger's. Null says that there is none.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageIn {
    epoch: String,
    entries: Vec<EntryIn>,
    latest_seq: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EntryIn {
    seq: i64,
    r#type: String,
    occurred_at: i64,
    subscription_id: Uuid,
    store: String,
    environment: String,
    #[serde(deserialize_with = "Option::deserialize")]
    offer_kind: Option<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    period: Option<PeriodIn>,
    #[serde(deserialize_with = "Option::deserialize")]
    account_id: Option<Uuid>,
    #[serde(deserialize_with = "Option::deserialize")]
    entitlement: Option<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PeriodIn {
    id: Uuid,
    start: i64,
    end: i64,
    #[serde(deserialize_with = "Option::deserialize")]
    price: Option<PriceIn>,
    #[serde(deserialize_with = "Option::deserialize")]
    refunded_at: Option<i64>,
}

#[derive(Deserialize)]
struct PriceIn {
    amount: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EntitlementIn {
    account_id: Uuid,
    production: HoldingIn,
    sandbox: HoldingIn,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HoldingIn {
    #[serde(deserialize_with = "Option::deserialize")]
    access_until: Option<i64>,
}

impl PageIn {
    fn read(self) -> Result<LedgerPage, LedgerFault> {
        let seqs: Vec<i64> = self.entries.iter().map(|entry| entry.seq).collect();
        let is_ordered = seqs.windows(2).all(|pair| pair[0] < pair[1])
            && seqs.last().is_none_or(|last| *last <= self.latest_seq);
        if self.epoch.is_empty() || !is_ordered {
            return Err(LedgerFault::malformed());
        }

        let unknown_words = self.entries.iter().flat_map(EntryIn::unknown_words).collect();
        let entries = self.entries.into_iter().map(EntryIn::read).collect::<Result<_, _>>()?;
        Ok(LedgerPage {
            epoch: self.epoch,
            entries,
            latest_seq: self.latest_seq,
            unknown_words,
        })
    }
}

impl EntryIn {
    // Those that change no more than the entitlement.
    const OTHER_TYPES: [&str; 12] = [
        "renewal_turned_on",
        "payment_recovered",
        "pause_scheduled",
        "paused",
        "resumed",
        "plan_change_scheduled",
        "plan_changed",
        "period_extended",
        "revocation_reversed",
        "updated",
        "bound",
        "unbound",
    ];
    const LONGEST_WORD: usize = 64;

    fn milestone(&self) -> Option<Milestone> {
        match self.r#type.as_str() {
            "started" => Some(Milestone::Started),
            "renewed" => Some(Milestone::Renewed),
            "renewal_turned_off" => Some(Milestone::RenewalTurnedOff),
            "payment_failed" => Some(Milestone::PaymentFailed),
            "expired" => Some(Milestone::Expired),
            "revoked" => Some(Milestone::Revoked),
            _ => None,
        }
    }

    fn period_change(&self) -> Option<PeriodChange> {
        match self.r#type.as_str() {
            "period_recorded" => Some(PeriodChange::Recorded),
            "period_refunded" => Some(PeriodChange::Refunded),
            "period_refund_reversed" => Some(PeriodChange::RefundReversed),
            _ => None,
        }
    }

    // They go to the log, so one that is no short word is not repeated.
    fn unknown_words(&self) -> Vec<String> {
        let is_known = self.milestone().is_some()
            || self.period_change().is_some()
            || Self::OTHER_TYPES.contains(&self.r#type.as_str());
        let offer = self.offer_kind.as_deref();
        let is_known_store = Store::parse(&self.store).is_some();
        let is_known_offer = Offer::new(offer) != Offer::Unknown;

        let mut named = Vec::new();
        if !is_known {
            named.push(("type", self.r#type.as_str()));
        }
        if !is_known_store {
            named.push(("store", self.store.as_str()));
        }
        if let Some(offer) = offer.filter(|_| !is_known_offer) {
            named.push(("offerKind", offer));
        }

        let is_word = |word: &str| {
            let is_plain =
                |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_';
            (1..=Self::LONGEST_WORD).contains(&word.len()) && word.bytes().all(is_plain)
        };
        let told = |(field, word): (&str, &str)| {
            let word = if is_word(word) { word } else { "(no word)" };
            format!("{field}={word}")
        };
        named.into_iter().map(told).collect()
    }

    // Who has access depends on the environment and the entitlement, so an entry that is unclear in either is refused.
    fn read(self) -> Result<LedgerEntry, LedgerFault> {
        let event = match (self.milestone(), self.period_change(), &self.period) {
            (Some(milestone), _, _) => LedgerEvent::Milestone(milestone),
            (None, Some(change), Some(period)) => LedgerEvent::Period(change, period.read()?),
            (None, Some(_), None) => return Err(LedgerFault::malformed()),
            (None, None, _) => LedgerEvent::Other,
        };

        let environment = Environment::parse(&self.environment);
        let entitlement = match (self.account_id, self.entitlement) {
            (Some(account), Some(statement)) => {
                let said: EntitlementIn = serde_json::from_value(statement.clone())
                    .map_err(|_| LedgerFault::malformed())?;
                if said.account_id != account {
                    return Err(LedgerFault::malformed());
                }
                Some(Entitlement::new(
                    AccountId::new(account),
                    said.production.access_until.map(EpochMillis::new),
                    said.sandbox.access_until.map(EpochMillis::new),
                    statement.to_string(),
                    self.seq,
                ))
            }
            (None, None) => None,
            (Some(_), None) | (None, Some(_)) => return Err(LedgerFault::malformed()),
        };

        Ok(LedgerEntry {
            seq: self.seq,
            event,
            occurred_at: EpochMillis::new(self.occurred_at),
            subscription: self.subscription_id,
            store: Store::parse(&self.store),
            environment: environment.ok_or_else(LedgerFault::malformed)?,
            offer: Offer::new(self.offer_kind.as_deref()),
            entitlement,
        })
    }
}

impl PeriodIn {
    fn read(&self) -> Result<Period, LedgerFault> {
        let amount = self.price.as_ref().map_or("0", |price| price.amount.as_str());
        let (whole, fraction) = amount.split_once('.').unwrap_or((amount, "0"));
        let is_amount = [whole, fraction]
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()));
        if !is_amount || self.end <= self.start {
            return Err(LedgerFault::malformed());
        }

        Ok(Period {
            id: self.id,
            start: EpochMillis::new(self.start),
            end: EpochMillis::new(self.end),
            has_price: amount.bytes().any(|byte| matches!(byte, b'1'..=b'9')),
            refunded_at: self.refunded_at.map(EpochMillis::new),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pages() -> Vec<(String, Value)> {
        let feed: Value = serde_json::from_str(include_str!(
            "../../../../../packages/api-contract/subscriptions/feed.json"
        ))
        .unwrap();
        let examples = feed["examples"].as_array().unwrap();
        let named = |example: &Value| {
            let name = example["name"].as_str().unwrap().to_owned();
            (name, example["body"].clone())
        };
        examples.iter().map(named).collect()
    }

    fn read(page: Value) -> Result<LedgerPage, LedgerFault> {
        serde_json::from_value::<PageIn>(page).map_err(|_| LedgerFault::malformed())?.read()
    }

    #[test]
    fn every_page_of_the_contract_reads_with_no_word_unknown() {
        let mut milestones = Vec::new();
        let mut paid = 0;
        for (name, page) in pages() {
            let page = read(page).unwrap_or_else(|_| panic!("{name} reads"));
            assert_eq!(page.unknown_words, Vec::<String>::new(), "{name}");
            for entry in page.entries {
                match entry.event {
                    LedgerEvent::Milestone(milestone) => milestones.push(milestone.recorded_as()),
                    LedgerEvent::Period(_, period) => paid += usize::from(period.has_price),
                    LedgerEvent::Other => {}
                }
            }
        }

        milestones.sort_unstable();
        milestones.dedup();
        assert!(milestones.contains(&"subscription_started") && paid > 0);
    }

    #[test]
    fn a_page_that_leaves_access_unclear_is_refused_and_a_new_word_is_not() {
        let whole = pages().swap_remove(0).1;
        let changed = |pointer: &str, value: Value| {
            let mut page = whole.clone();
            *page.pointer_mut(pointer).unwrap() = value;
            read(page)
        };
        let without = |key: &str| {
            let mut page = whole.clone();
            page["entries"][0].as_object_mut().unwrap().remove(key);
            read(page)
        };

        assert_eq!(
            changed("/entries/0/environment", json!("staging")),
            Err(LedgerFault::malformed())
        );
        assert_eq!(
            changed("/entries/1/seq", json!(1)),
            Err(LedgerFault::malformed())
        );
        assert_eq!(
            changed("/entries/0/accountId", json!(null)),
            Err(LedgerFault::malformed())
        );
        assert_eq!(
            changed("/entries/0/entitlement/production", json!({"plan": null})),
            Err(LedgerFault::malformed())
        );
        assert_eq!(without("offerKind"), Err(LedgerFault::malformed()));

        let gifted = changed("/entries/0/type", json!("gifted")).unwrap();
        let elsewhere = changed("/entries/0/store", json!("Corner Shop")).unwrap();
        assert_eq!(
            (gifted.unknown_words, &gifted.entries[0].event),
            (vec!["type=gifted".to_owned()], &LedgerEvent::Other)
        );
        assert_eq!(
            (elsewhere.unknown_words, elsewhere.entries[0].store),
            (vec!["store=(no word)".to_owned()], None)
        );
    }
}
