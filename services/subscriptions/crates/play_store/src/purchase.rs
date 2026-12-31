use std::fmt;

use domain::{
    BillingInterval, EndReason, Ending, Environment, Instant, Lineage, Money, NextCharge,
    Observation, ObservedPeriod, Offer, OfferKind, Ownership, Plan, ProductId, Renewal, Span,
    State, Status, Store, StoreSubscriptionId, StoreTransactionId, Storefront,
};
use serde::Deserialize;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

// Google Play knows the app by its name alone, never by whose account sells it: the account may change hands (§8a).
pub const WINDMILL_PACKAGE: &str = "works.windmill.app";

// §8a: the one subscription Windmill sells on Google Play, a month of Windmill One.
pub const WINDMILL_ONE_MONTHLY: &str = "works.windmill.app.one.monthly";

// Google states no length for a token; the ones it gives have fewer than 200 characters.
const TOKEN_MAX_LENGTH: usize = 1024;

// What Google Play names one purchase by. Whoever holds it can read and end the purchase at a service account of the app,
// so neither Debug nor any error repeats it.
#[derive(Clone, PartialEq, Eq, Hash, Deserialize)]
#[serde(try_from = "String")]
pub struct PurchaseToken(String);

impl PurchaseToken {
    pub fn new(text: &str) -> Option<PurchaseToken> {
        let readable = !text.is_empty()
            && text.len() <= TOKEN_MAX_LENGTH
            && text.bytes().all(|byte| byte.is_ascii_graphic());
        // "." and ".." are steps in a path rather than names in it.
        (readable && text != "." && text != "..").then(|| PurchaseToken(text.to_owned()))
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for PurchaseToken {
    type Error = &'static str;

    fn try_from(text: String) -> Result<PurchaseToken, &'static str> {
        PurchaseToken::new(&text).ok_or("no purchase token")
    }
}

impl fmt::Debug for PurchaseToken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("PurchaseToken(redacted)")
    }
}

// Google's SubscriptionPurchaseV2, the fields read here. It names a purchase and a buyer, so it implements no Debug.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionPurchase {
    pub subscription_state: String,
    pub start_time: Option<String>,
    pub region_code: Option<String>,
    pub linked_purchase_token: Option<PurchaseToken>,
    pub acknowledgement_state: Option<String>,
    // Present, and empty, on a purchase by a tester of the app.
    pub test_purchase: Option<Empty>,
    pub paused_state_context: Option<PausedStateContext>,
    pub canceled_state_context: Option<CanceledStateContext>,
    pub external_account_identifiers: Option<ExternalAccountIdentifiers>,
    pub out_of_app_purchase_context: Option<OutOfAppPurchaseContext>,
    #[serde(default)]
    pub line_items: Vec<LineItem>,
}

#[derive(Clone, Deserialize)]
pub struct Empty {}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PausedStateContext {
    pub auto_resume_time: Option<String>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CanceledStateContext {
    pub user_initiated_cancellation: Option<UserInitiatedCancellation>,
    pub system_initiated_cancellation: Option<Empty>,
    pub developer_initiated_cancellation: Option<Empty>,
    pub replacement_cancellation: Option<Empty>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserInitiatedCancellation {
    pub cancel_time: Option<String>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalAccountIdentifiers {
    pub obfuscated_external_account_id: Option<String>,
}

// Only on a plan bought again in Google Play itself after its end, and only until the purchase is acknowledged.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutOfAppPurchaseContext {
    pub expired_external_account_identifiers: Option<ExternalAccountIdentifiers>,
    pub expired_purchase_token: Option<PurchaseToken>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LineItem {
    pub product_id: String,
    pub expiry_time: Option<String>,
    pub latest_successful_order_id: Option<String>,
    pub auto_renewing_plan: Option<AutoRenewingPlan>,
    pub prepaid_plan: Option<Empty>,
}

// Google leaves out a field that is false.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoRenewingPlan {
    #[serde(default)]
    pub auto_renew_enabled: bool,
    pub recurring_price: Option<Price>,
}

// Google's Money: whole units, written as text, and billionths of one.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Price {
    pub currency_code: String,
    pub units: Option<String>,
    #[serde(default)]
    pub nanos: i64,
}

// Google's Order: one charge, and the stretch it paid for.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Order {
    pub order_id: String,
    pub state: String,
    pub order_history: Option<OrderHistory>,
    #[serde(default)]
    pub line_items: Vec<OrderLineItem>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderHistory {
    pub refund_event: Option<RefundEvent>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RefundEvent {
    pub event_time: Option<String>,
    pub refund_reason: Option<String>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderLineItem {
    pub product_id: String,
    pub total: Option<Price>,
    pub subscription_details: Option<SubscriptionDetails>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionDetails {
    pub service_period_start_time: Option<String>,
    pub service_period_end_time: Option<String>,
    pub offer_phase_details: Option<OfferPhaseDetails>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OfferPhaseDetails {
    pub free_trial_details: Option<Empty>,
    pub introductory_price_details: Option<Empty>,
}

// Why a reading states nothing the ledger can take, as a code a log line may carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unreadable {
    UnknownState,
    UnknownProduct,
    PrepaidPlan,
    Incomplete,
    UnknownValue,
}

impl Unreadable {
    pub fn code(self) -> &'static str {
        match self {
            Unreadable::UnknownState => "play_unknown_state",
            Unreadable::UnknownProduct => "play_unknown_product",
            Unreadable::PrepaidPlan => "play_prepaid_plan",
            Unreadable::Incomplete => "play_incomplete",
            Unreadable::UnknownValue => "play_unknown_value",
        }
    }
}

// Whether money has moved for a purchase. One that waits for its payment, or was given up before one came, has no order,
// entitles no one and is no subscription yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Payment {
    Made,
    Awaited,
    GivenUp,
}

impl SubscriptionPurchase {
    pub fn payment(&self) -> Payment {
        match self.subscription_state.as_str() {
            "SUBSCRIPTION_STATE_PENDING" => Payment::Awaited,
            "SUBSCRIPTION_STATE_PENDING_PURCHASE_CANCELED" => Payment::GivenUp,
            _ => Payment::Made,
        }
    }

    // The order whose stretch is the period in force, which the purchase is read with.
    pub fn latest_order_id(&self) -> Result<&str, Unreadable> {
        self.line_item()?
            .latest_successful_order_id
            .as_deref()
            .ok_or(Unreadable::Incomplete)
    }

    fn line_item(&self) -> Result<&LineItem, Unreadable> {
        let line_item = self
            .line_items
            .iter()
            .find(|line_item| line_item.product_id == WINDMILL_ONE_MONTHLY)
            .ok_or(Unreadable::UnknownProduct)?;
        if line_item.prepaid_plan.is_some() {
            return Err(Unreadable::PrepaidPlan);
        }
        Ok(line_item)
    }
}

impl Order {
    // The period this order paid for (D-4), with its refund once the whole of it was given back.
    pub fn period(&self) -> Result<ObservedPeriod, Unreadable> {
        let line_item = self
            .line_items
            .iter()
            .find(|line_item| line_item.product_id == WINDMILL_ONE_MONTHLY)
            .ok_or(Unreadable::UnknownProduct)?;
        let details = line_item
            .subscription_details
            .as_ref()
            .ok_or(Unreadable::Incomplete)?;
        let offer_kind = match &details.offer_phase_details {
            Some(phase) if phase.free_trial_details.is_some() => Some(OfferKind::FreeTrial),
            Some(phase) if phase.introductory_price_details.is_some() => {
                Some(OfferKind::Introductory)
            }
            Some(_) | None => None,
        };
        let refunded_at = match self.state.as_str() {
            "REFUNDED" => Some(stated_instant(
                self.refund()
                    .and_then(|refund| refund.event_time.as_deref()),
            )?),
            "PROCESSED" | "PARTIALLY_REFUNDED" | "PENDING_REFUND" => None,
            _ => return Err(Unreadable::UnknownValue),
        };
        Ok(ObservedPeriod {
            transaction: StoreTransactionId::new(&*self.order_id),
            span: Span {
                start: stated_instant(details.service_period_start_time.as_deref())?,
                end: stated_instant(details.service_period_end_time.as_deref())?,
            },
            price: line_item
                .total
                .as_ref()
                .ok_or(Unreadable::Incomplete)?
                .money()?,
            offer_kind,
            refunded_at,
        })
    }

    fn refund(&self) -> Option<&RefundEvent> {
        self.order_history.as_ref()?.refund_event.as_ref()
    }

    // Whether money went back or is on its way: all of it, a part, or a refund asked for and not yet made.
    fn gives_money_back(&self) -> bool {
        matches!(
            self.state.as_str(),
            "REFUNDED" | "PARTIALLY_REFUNDED" | "PENDING_REFUND"
        )
    }
}

impl Price {
    fn money(&self) -> Result<Money, Unreadable> {
        let units: u64 = match &self.units {
            Some(units) => units.parse().map_err(|_| Unreadable::UnknownValue)?,
            None => 0,
        };
        let nanos = u64::try_from(self.nanos)
            .ok()
            .filter(|nanos| *nanos < 1_000_000_000)
            .ok_or(Unreadable::UnknownValue)?;
        units
            .checked_mul(1_000_000_000)
            .and_then(|billionths| Money::from_units(billionths + nanos, 9, &self.currency_code))
            .ok_or(Unreadable::UnknownValue)
    }
}

// What one reading of a purchase and its latest order states, which `observation` puts under its lineage (§8a). Google
// stamps no reading, so it carries our own clock's from before it was asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Statement {
    pub environment: Environment,
    pub started_at: Instant,
    // The purchase this one replaced, of the same lineage.
    pub linked: Option<PurchaseToken>,
    // The ended purchase whose plan the person bought again in Google Play itself: of another lineage.
    pub bought_again_after: Option<PurchaseToken>,
    // The account the app named at this purchase, or at the ended one it was bought again after.
    pub account: Option<String>,
    // It runs, and Google waits for a word of ours: without one it gives the money back three days after the purchase.
    pub unacknowledged: bool,
    // Google ended it for another purchase of its lineage, which it does not name.
    pub replaced: bool,
    observed_at: Instant,
    status: Status,
    period: ObservedPeriod,
}

impl Statement {
    pub fn new(
        purchase: &SubscriptionPurchase,
        order: &Order,
        observed_at: Instant,
    ) -> Result<Statement, Unreadable> {
        let line_item = purchase.line_item()?;
        let mut period = order.period()?;
        let expiry = stated_instant(line_item.expiry_time.as_deref())?;
        let started_at = stated_instant(purchase.start_time.as_deref())?;
        let cancellation = purchase.canceled_state_context.as_ref();
        let replaced =
            cancellation.is_some_and(|context| context.replacement_cancellation.is_some());

        let withdrawn = order.gives_money_back() && expiry < period.span.end;
        let ended = || {
            if withdrawn {
                let reason = match order
                    .refund()
                    .and_then(|refund| refund.refund_reason.as_deref())
                {
                    Some("CHARGEBACK") => EndReason::Chargeback,
                    Some(_) | None => EndReason::Refunded,
                };
                return State::Revoked(Ending { at: expiry, reason });
            }
            State::Expired(Ending {
                at: expiry,
                reason: cancellation.map_or(EndReason::Unknown, CanceledStateContext::end_reason),
            })
        };
        // Google says since when it takes no payment in no field, so it is since the end of what was paid for.
        let payment_failed_at = period.span.end;
        let state = match purchase.subscription_state.as_str() {
            "SUBSCRIPTION_STATE_ACTIVE" => State::Active {
                pause_scheduled_for: None,
            },
            // One cancelled while on hold has ended already, though Google still calls it cancelled.
            "SUBSCRIPTION_STATE_CANCELED" if observed_at < expiry => State::Active {
                pause_scheduled_for: None,
            },
            "SUBSCRIPTION_STATE_CANCELED" | "SUBSCRIPTION_STATE_EXPIRED" => ended(),
            "SUBSCRIPTION_STATE_IN_GRACE_PERIOD" => State::Grace {
                payment_failed_at,
                grace_ends_at: expiry,
            },
            "SUBSCRIPTION_STATE_ON_HOLD" => State::OnHold { payment_failed_at },
            "SUBSCRIPTION_STATE_PAUSED" => State::Paused {
                paused_at: period.span.end,
                resumes_at: purchase
                    .paused_state_context
                    .as_ref()
                    .and_then(|context| context.auto_resume_time.as_deref())
                    .and_then(instant),
            },
            _ => return Err(Unreadable::UnknownState),
        };
        if state.is_revoked() {
            period.refunded_at = period.refunded_at.or(Some(expiry));
        }

        let plan = line_item.auto_renewing_plan.as_ref();
        let auto_renew = plan.is_some_and(|plan| plan.auto_renew_enabled)
            && !state.has_ended()
            && purchase.subscription_state != "SUBSCRIPTION_STATE_CANCELED";
        let next_price = plan
            .and_then(|plan| plan.recurring_price.as_ref())
            .and_then(|price| price.money().ok());
        let current_period = match state {
            State::Active { .. } => Span {
                end: expiry,
                ..period.span
            },
            State::Grace { .. }
            | State::OnHold { .. }
            | State::Paused { .. }
            | State::Expired(_)
            | State::Revoked(_) => period.span,
        };
        let status = Status {
            plan: Plan::WindmillOne,
            product_id: ProductId::new(WINDMILL_ONE_MONTHLY),
            billing_interval: BillingInterval::new("P1M"),
            started_at,
            state,
            current_period,
            renewal: Renewal {
                auto_renew,
                next_charge: next_price
                    .filter(|_| auto_renew)
                    .map(|price| NextCharge { at: expiry, price }),
                next_product_id: None,
                cancel_requested_at: cancellation
                    .and_then(|context| context.user_initiated_cancellation.as_ref())
                    .and_then(|cancellation| cancellation.cancel_time.as_deref())
                    .and_then(instant),
            },
            offer: period.offer_kind.map(|kind| Offer {
                kind,
                ends_at: match kind {
                    OfferKind::FreeTrial => Some(period.span.end),
                    // Google does not say how many more periods it holds for.
                    OfferKind::Introductory
                    | OfferKind::Promotional
                    | OfferKind::OfferCode
                    | OfferKind::WinBack => None,
                },
            }),
            price: period.price.clone(),
            storefront: purchase.region_code.as_deref().map(Storefront::new),
        };

        let bought_again = purchase.out_of_app_purchase_context.as_ref();
        let account = [
            purchase.external_account_identifiers.as_ref(),
            bought_again.and_then(|context| context.expired_external_account_identifiers.as_ref()),
        ]
        .into_iter()
        .flatten()
        .find_map(|identifiers| identifiers.obfuscated_external_account_id.clone());
        Ok(Statement {
            environment: match purchase.test_purchase {
                Some(_) => Environment::Sandbox,
                None => Environment::Production,
            },
            started_at,
            linked: purchase.linked_purchase_token.clone(),
            bought_again_after: bought_again
                .and_then(|context| context.expired_purchase_token.clone()),
            account,
            unacknowledged: !status.state.has_ended()
                && purchase.acknowledgement_state.as_deref()
                    != Some("ACKNOWLEDGEMENT_STATE_ACKNOWLEDGED"),
            replaced,
            observed_at,
            status,
            period,
        })
    }

    // D-5: the statement as one of its lineage, which bears the name of its first purchase and began with it. `beside`
    // are the periods other orders of the lineage paid for, as one a refund names.
    pub fn observation(self, lineage: LineageStart, beside: Vec<ObservedPeriod>) -> Observation {
        let mut periods = beside;
        periods.retain(|period| period.transaction != self.period.transaction);
        periods.push(self.period);
        Observation {
            lineage: Lineage {
                store: Store::PlayStore,
                environment: self.environment,
                store_subscription_id: lineage.first_purchase,
            },
            observed_at: self.observed_at,
            ownership: Ownership::Purchased,
            status: Status {
                started_at: lineage.started_at,
                ..self.status
            },
            periods,
        }
    }
}

// Where a lineage began: its first purchase, which names it (D-3), and when.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineageStart {
    pub first_purchase: StoreSubscriptionId,
    pub started_at: Instant,
}

impl CanceledStateContext {
    fn end_reason(&self) -> EndReason {
        if self.replacement_cancellation.is_some() {
            return EndReason::Replaced;
        }
        if self.system_initiated_cancellation.is_some() {
            return EndReason::Billing;
        }
        if self.user_initiated_cancellation.is_some()
            || self.developer_initiated_cancellation.is_some()
        {
            return EndReason::Cancelled;
        }
        EndReason::Unknown
    }
}

fn instant(text: &str) -> Option<Instant> {
    let stated = OffsetDateTime::parse(text, &Rfc3339).ok()?;
    let millis = i64::try_from(stated.unix_timestamp_nanos() / 1_000_000).ok()?;
    Some(Instant::from_epoch_millis(millis))
}

// An instant that decides access or money: one that is missing or not readable refuses the whole reading.
fn stated_instant(text: Option<&str>) -> Result<Instant, Unreadable> {
    let text = text.ok_or(Unreadable::Incomplete)?;
    instant(text).ok_or(Unreadable::UnknownValue)
}
