use std::sync::Arc;

use device_account::plan::{Plan, PlanCharge, Price, PurchaseEnd, Shop, Standing};
use device_ai::wire::allowance::Allowance;
use device_gym::coach::profile::GymCoach;
use device_kit::day::EpochMillis;
use device_kit::service_call::ServiceAnswer;

use crate::ai_passes::PassUseIo;
use crate::coach_turn::TurnRefusalOut;
use crate::events::ApiFailure;

// What the account holds of Windmill One.
#[derive(uniffi::Object)]
pub struct WindmillOnePlan(Plan);

#[uniffi::export]
impl WindmillOnePlan {
    // What the person reads of it now. The allowance is theirs as the AI service told it, or none where it told nothing.
    pub fn seen(&self, now_ms: i64, allowance: Option<AiAllowanceIo>) -> SeenPlanOut {
        let now = EpochMillis::new(now_ms);
        let is_free = allowance.is_some_and(|allowance| !allowance.is_windmill_ones);

        SeenPlanOut {
            standing: self.0.standing(now).into(),
            others: self.0.others(now).into_iter().map(StandingOut::from).collect(),
            is_paid_twice: self.0.is_paid_twice(),
            is_on: self.0.has_windmill_one(),
            is_test: self.0.is_test(),
            runs_free: is_free && self.0.waits_for_payment(now),
        }
    }

    // What goes on being charged once the account is deleted. None where a shop that only a newer app knows may charge.
    pub fn charge(&self) -> Option<PlanChargeOut> {
        self.0.charge().map(PlanChargeOut::from)
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "HeardSubscription")]
pub struct HeardSubscriptionOut {
    pub plan: Option<Arc<WindmillOnePlan>>,
    // Whether trying again is of no use before the app is updated, where there is no plan.
    pub needs_newer_app: bool,
    pub failure: Option<ApiFailure>,
}

// What the account answered about its plan, or neither status nor body where no answer came.
#[uniffi::export]
pub fn hear_subscription(status: Option<u16>, body: Vec<u8>) -> HeardSubscriptionOut {
    let answer = ServiceAnswer::new(status.map(|status| (status, body.as_slice())));

    match Plan::heard(answer) {
        Ok(plan) => HeardSubscriptionOut {
            plan: Some(Arc::new(WindmillOnePlan(plan))),
            needs_newer_app: false,
            failure: None,
        },
        Err(fault) => HeardSubscriptionOut {
            plan: None,
            needs_newer_app: answer.needs_newer_app(),
            failure: Some(fault.into()),
        },
    }
}

// Where a person asks what is left of their AI, and the pass it takes. Any use of ours is told the same, so it names Coach in Gym.
#[derive(uniffi::Record)]
#[uniffi(name = "AllowanceRequest")]
pub struct AllowanceRequestOut {
    pub path: String,
    pub usage: PassUseIo,
}

#[uniffi::export]
pub fn allowance_request(account: Option<String>) -> AllowanceRequestOut {
    AllowanceRequestOut {
        path: Allowance::PATH.to_owned(),
        usage: PassUseIo {
            account,
            name: GymCoach::NAME.to_owned(),
            version: GymCoach::VERSION,
        },
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "HeardAllowance")]
pub struct HeardAllowanceOut {
    pub allowance: Option<AiAllowanceIo>,
    // What a question to Coach would be refused with now, by what is left.
    pub refusal: Option<TurnRefusalOut>,
    pub failure: Option<ApiFailure>,
}

// What the AI service answered about what is left to the person, or neither status nor body where no answer came.
#[uniffi::export]
pub fn hear_allowance(status: Option<u16>, body: Vec<u8>) -> HeardAllowanceOut {
    let answer = status.map(|status| (status, body.as_slice()));

    match answer.and_then(|(status, body)| Allowance::heard(status, body)) {
        Some(allowance) => HeardAllowanceOut {
            allowance: Some(allowance.into()),
            refusal: TurnRefusalOut::ahead(allowance),
            failure: None,
        },
        None => HeardAllowanceOut {
            allowance: None,
            refusal: None,
            failure: Some(ServiceAnswer::new(answer).fault().into()),
        },
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "SeenPlan")]
pub struct SeenPlanOut {
    pub standing: StandingOut,
    // How each other purchase stands that is not over.
    pub others: Vec<StandingOut>,
    pub is_paid_twice: bool,
    // Whether what Windmill One gives is on.
    pub is_on: bool,
    // Nobody pays for the purchase.
    pub is_test: bool,
    // AI runs on the free allowance until the shop says that it is paid.
    pub runs_free: bool,
}

#[derive(uniffi::Enum)]
#[uniffi(name = "PlanStanding")]
pub enum StandingOut {
    Free,
    // Windmill One is on, and nothing pays for it.
    Given,
    Renews {
        at_ms: i64,
        price: Option<MoneyIo>,
        shop: ShopOut,
    },
    // The period is over, and the shop has not said yet that the next one is paid.
    Renewing {
        price: Option<MoneyIo>,
        shop: ShopOut,
    },
    Ends {
        at_ms: i64,
        shop: ShopOut,
    },
    PaymentFails {
        shop: ShopOut,
    },
    OnHold {
        shop: ShopOut,
    },
    Paused {
        shop: ShopOut,
    },
    Ended {
        at_ms: i64,
        why: Option<PurchaseEndOut>,
        shop: ShopOut,
    },
    Refunded {
        at_ms: i64,
    },
    // It names a shop or a state that only a newer app knows.
    NewerAppAlone,
}

impl From<Standing> for StandingOut {
    fn from(standing: Standing) -> Self {
        match standing {
            Standing::Free => StandingOut::Free,
            Standing::Given => StandingOut::Given,
            Standing::Renews { at, price, shop } => StandingOut::Renews {
                at_ms: at.millis(),
                price: price.map(MoneyIo::from),
                shop: shop.into(),
            },
            Standing::Renewing { price, shop } => StandingOut::Renewing {
                price: price.map(MoneyIo::from),
                shop: shop.into(),
            },
            Standing::Ends { at, shop } => StandingOut::Ends {
                at_ms: at.millis(),
                shop: shop.into(),
            },
            Standing::PaymentFails { shop } => StandingOut::PaymentFails { shop: shop.into() },
            Standing::OnHold { shop } => StandingOut::OnHold { shop: shop.into() },
            Standing::Paused { shop } => StandingOut::Paused { shop: shop.into() },
            Standing::Ended { at, why, shop } => StandingOut::Ended {
                at_ms: at.millis(),
                why: why.map(PurchaseEndOut::from),
                shop: shop.into(),
            },
            Standing::Refunded { at } => StandingOut::Refunded { at_ms: at.millis() },
            Standing::NewerAppAlone => StandingOut::NewerAppAlone,
        }
    }
}

#[derive(uniffi::Enum)]
#[uniffi(name = "PurchaseEnd")]
pub enum PurchaseEndOut {
    Cancelled,
    Unpaid,
}

impl From<PurchaseEnd> for PurchaseEndOut {
    fn from(end: PurchaseEnd) -> Self {
        match end {
            PurchaseEnd::Cancelled => PurchaseEndOut::Cancelled,
            PurchaseEnd::Unpaid => PurchaseEndOut::Unpaid,
        }
    }
}

#[derive(uniffi::Enum)]
#[uniffi(name = "Shop")]
pub enum ShopOut {
    GooglePlay,
    AppStore,
    Web,
}

impl From<Shop> for ShopOut {
    fn from(shop: Shop) -> Self {
        match shop {
            Shop::GooglePlay => ShopOut::GooglePlay,
            Shop::AppStore => ShopOut::AppStore,
            Shop::Web => ShopOut::Web,
        }
    }
}

// What becomes of a person's payments once their account is deleted, which cancels nothing at a shop.
#[derive(uniffi::Enum)]
#[uniffi(name = "PlanCharge")]
pub enum PlanChargeOut {
    Nothing,
    // Each of these shops charges until the person cancels there.
    GoesOn { shops: Vec<ShopOut> },
    // The person has cancelled already, and the shop charges no more.
    RunsOut { shop: ShopOut },
}

impl From<PlanCharge> for PlanChargeOut {
    fn from(charge: PlanCharge) -> Self {
        match charge {
            PlanCharge::Nothing => PlanChargeOut::Nothing,
            PlanCharge::GoesOn(shops) => PlanChargeOut::GoesOn {
                shops: shops.into_iter().map(ShopOut::from).collect(),
            },
            PlanCharge::RunsOut(shop) => PlanChargeOut::RunsOut { shop: shop.into() },
        }
    }
}

// A decimal number, and the three letters of its currency.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "Money")]
pub struct MoneyIo {
    pub amount: String,
    pub currency: String,
}

impl From<Price> for MoneyIo {
    fn from(price: Price) -> Self {
        MoneyIo {
            amount: price.amount().to_owned(),
            currency: price.currency().to_owned(),
        }
    }
}

// What of a person's AI is left, of all that their period gives.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "AiAllowance")]
pub struct AiAllowanceIo {
    pub is_windmill_ones: bool,
    pub remaining: MoneyIo,
    pub limit: MoneyIo,
}

impl From<Allowance> for AiAllowanceIo {
    fn from(allowance: Allowance) -> Self {
        let dollars = |amount: String| MoneyIo {
            amount,
            currency: "USD".to_owned(),
        };

        AiAllowanceIo {
            is_windmill_ones: allowance.is_windmill_ones(),
            remaining: dollars(allowance.remaining().decimal()),
            limit: dollars(allowance.limit().decimal()),
        }
    }
}

#[cfg(test)]
mod tests {
    use sync_core::jcs::Canonical;
    use sync_core::json::Json;

    use super::*;
    use crate::coach_turn::CoachAccessOut;

    // The answer of the AI service about one of the allowances that its contract shows.
    fn allowance_body(name: &str) -> Vec<u8> {
        let wire = include_str!("../../../../api-contract/ai/wire/fixtures.json");
        let wire = Json::parse(wire.as_bytes()).unwrap();
        let allowance = wire.get("allowances").unwrap().get(name).unwrap();

        Canonical::new(allowance).into_string().into_bytes()
    }

    fn plan(state: &str) -> Arc<WindmillOnePlan> {
        let held = format!(
            r#"{{"store":"play_store","state":"{state}","autoRenew":true,"currentPeriod":{{"start":1000,"end":2000}},"accessUntil":null,"nextChargeAt":null,"nextCharge":null,"endedAt":null,"endReason":null}}"#
        );
        let body = format!(
            r#"{{"windmillOne":true,"environment":"production","governing":{held},"others":[]}}"#
        );

        hear_subscription(Some(200), body.into_bytes()).plan.unwrap()
    }

    #[test]
    fn ai_runs_free_where_the_allowance_says_so_and_a_payment_is_waited_for() {
        let runs_free = |state: &str, now_ms: i64, allowance: Option<&str>| {
            let allowance = allowance
                .map(|name| hear_allowance(Some(200), allowance_body(name)).allowance.unwrap());
            plan(state).seen(now_ms, allowance).runs_free
        };

        assert!(runs_free("grace", 1000, Some("one_without_grant")));
        assert!(runs_free("active", 2000, Some("free")));
        assert!(!runs_free("active", 1999, Some("free")));
        assert!(!runs_free("grace", 1000, Some("one_subscription")));
        assert!(!runs_free("grace", 1000, None));
    }

    #[test]
    fn a_plan_that_only_a_newer_app_reads_is_told_apart_from_one_that_may_come_yet() {
        let unread = |status: Option<u16>, body: &str| {
            let heard = hear_subscription(status, body.as_bytes().to_vec());
            (heard.plan.is_none(), heard.needs_newer_app, heard.failure)
        };

        assert_eq!(unread(None, ""), (true, false, Some(ApiFailure::Transport)));
        assert_eq!(
            unread(Some(503), "{}"),
            (true, false, Some(ApiFailure::Http))
        );
        assert_eq!(
            unread(Some(426), "{}"),
            (true, true, Some(ApiFailure::Http))
        );
        assert_eq!(
            unread(Some(200), "{}"),
            (true, true, Some(ApiFailure::Decode))
        );
    }

    #[test]
    fn what_a_question_would_be_refused_with_is_known_before_it_is_asked() {
        let ahead = |name: &str| {
            let refusal = hear_allowance(Some(200), allowance_body(name)).refusal;
            refusal.map(|refusal| (refusal.why, refusal.returns_at_ms))
        };

        assert_eq!(ahead("free"), None);
        assert_eq!(
            ahead("subject_exhausted"),
            Some((CoachAccessOut::AllowanceUsed, Some(1_801_440_000_000)))
        );
        assert_eq!(
            ahead("free_day_exhausted"),
            Some((CoachAccessOut::DayUsed, Some(1_800_057_600_000)))
        );
        assert_eq!(
            ahead("free_month_exhausted"),
            Some((CoachAccessOut::MonthUsed, Some(1_801_440_000_000)))
        );
        assert_eq!(
            ahead("concurrency_exhausted"),
            Some((CoachAccessOut::PlacesTaken, None))
        );
    }

    #[test]
    fn what_is_left_is_read_from_the_services_own_answer_alone() {
        let heard = |status: Option<u16>, body: Vec<u8>| {
            let heard = hear_allowance(status, body);
            (heard.allowance, heard.failure)
        };
        let dollars = |amount: &str| MoneyIo {
            amount: amount.to_owned(),
            currency: "USD".to_owned(),
        };

        let left = AiAllowanceIo {
            is_windmill_ones: true,
            remaining: dollars("6.700000000"),
            limit: dollars("7.000000000"),
        };
        assert_eq!(
            heard(Some(200), allowance_body("one_subscription")),
            (Some(left), None)
        );
        assert_eq!(
            heard(Some(503), allowance_body("one_subscription")),
            (None, Some(ApiFailure::Http))
        );
        assert_eq!(
            heard(Some(200), b"{}".to_vec()),
            (None, Some(ApiFailure::Decode))
        );
        assert_eq!(heard(None, vec![]), (None, Some(ApiFailure::Transport)));
    }
}
