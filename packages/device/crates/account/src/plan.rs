use device_kit::day::EpochMillis;
use device_kit::service_call::{CallFault, ServiceAnswer};
use sync_core::json::Json;

// Where Windmill One is sold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shop {
    GooglePlay,
    AppStore,
    Web,
}

// A sum as its shop takes it: a decimal number, and the three letters of its currency.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Price {
    amount: Box<str>,
    currency: Box<str>,
}

// What an account holds of Windmill One, as its service told it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    has_windmill_one: bool,
    is_production: bool,
    // The purchase that decides, among all that the account has.
    governing: Option<Purchase>,
    // Every other one that is not over.
    others: Vec<Purchase>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Purchase {
    // None where this build does not know the shop.
    shop: Option<Shop>,
    state: PurchaseState,
    renews: bool,
    period_ends_at: EpochMillis,
    access_until: Option<EpochMillis>,
    next_charge_at: Option<EpochMillis>,
    next_price: Option<Price>,
    ended_at: Option<EpochMillis>,
    end: Option<PurchaseEnd>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PurchaseState {
    Active,
    // A payment failed, and the shop tries it again.
    Grace,
    OnHold,
    Paused,
    Expired,
    Revoked,
    // One that this build does not know.
    Unknown,
}

// Why a purchase is over, where its person is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PurchaseEnd {
    Cancelled,
    Unpaid,
}

// How a plan stands, or one purchase of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standing {
    Free,
    // Windmill One is on, and nothing pays for it.
    Given,
    Renews {
        at: EpochMillis,
        price: Option<Price>,
        shop: Shop,
    },
    // The period is over, and the shop has not said yet that the next one is paid.
    Renewing {
        price: Option<Price>,
        shop: Shop,
    },
    Ends {
        at: EpochMillis,
        shop: Shop,
    },
    PaymentFails {
        shop: Shop,
    },
    OnHold {
        shop: Shop,
    },
    Paused {
        shop: Shop,
    },
    Ended {
        at: EpochMillis,
        why: Option<PurchaseEnd>,
        shop: Shop,
    },
    Refunded {
        at: EpochMillis,
    },
    // It names a shop or a state that only a newer build knows.
    NewerAppAlone,
}

// What becomes of a person's payments for Windmill One once their account is deleted, which cancels nothing at a shop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanCharge {
    // There is nothing to pay for, and nobody expects a charge.
    Nothing,
    // Each of these shops charges until the person cancels there.
    GoesOn(Vec<Shop>),
    // The person has cancelled already, and the shop charges no more.
    RunsOut(Shop),
}

impl Shop {
    // By the name that the account's service gives it.
    fn parse(name: &str) -> Option<Shop> {
        match name {
            "play_store" => Some(Shop::GooglePlay),
            "app_store" => Some(Shop::AppStore),
            "paddle" => Some(Shop::Web),
            _ => None,
        }
    }
}

impl Price {
    pub fn amount(&self) -> &str {
        &self.amount
    }

    pub fn currency(&self) -> &str {
        &self.currency
    }

    fn parse(told: &Json) -> Option<Price> {
        let amount = told.get("amount")?.as_str()?;
        let currency = told.get("currency")?.as_str()?;

        let is_digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
        let is_decimal = match amount.split_once('.') {
            Some((whole, fraction)) => is_digits(whole) && is_digits(fraction),
            None => is_digits(amount),
        };
        let is_currency = currency.len() == 3 && currency.bytes().all(|b| b.is_ascii_uppercase());
        (is_decimal && is_currency).then(|| Price {
            amount: amount.into(),
            currency: currency.into(),
        })
    }
}

impl Plan {
    // What the account answered about its plan. A shop or a state that this build does not know is no fault of the answer's, and a wrong form is.
    pub fn heard(answer: ServiceAnswer<'_>) -> Result<Plan, CallFault> {
        let read = answer.done(200).and_then(|told| Plan::parse(&told));

        read.ok_or_else(|| answer.fault())
    }

    // Whether what Windmill One gives is on, which rests on no name that this build has to know.
    pub fn has_windmill_one(&self) -> bool {
        self.has_windmill_one
    }

    pub fn standing(&self, now: EpochMillis) -> Standing {
        if self.others.iter().any(|other| !other.is_known()) {
            return Standing::NewerAppAlone;
        }

        match &self.governing {
            Some(governing) if governing.is_live() || !self.has_windmill_one => {
                governing.standing(now)
            }
            // Whoever has it without a purchase keeps it when theirs is over.
            Some(_) => Standing::Given,
            None if self.has_windmill_one => Standing::Given,
            None => Standing::Free,
        }
    }

    // How the purchases stand that do not decide, each by itself.
    pub fn others(&self, now: EpochMillis) -> Vec<Standing> {
        let live = self.others.iter().filter(|other| other.is_live());

        live.map(|other| other.standing(now)).collect()
    }

    // Whether two purchases take the person's money for the same thing.
    pub fn is_paid_twice(&self) -> bool {
        let mut live = self.governing.iter().chain(&self.others).filter(|held| held.is_live());
        let is_paid = |held: Option<&Purchase>| {
            held.is_some_and(|held| held.state == PurchaseState::Active && held.renews)
        };

        self.is_production && is_paid(live.next()) && is_paid(live.next()) && live.next().is_none()
    }

    // Whether the shop still has to say that the next period is paid. Until then it brings no more AI than the free allowance, but for a test, which nobody pays for.
    pub fn waits_for_payment(&self, now: EpochMillis) -> bool {
        let is_due = matches!(
            self.standing(now),
            Standing::Renewing { .. } | Standing::PaymentFails { .. }
        );

        self.is_production && is_due
    }

    // Whether it stands on a purchase that takes nobody's money.
    pub fn is_test(&self) -> bool {
        !self.is_production && self.governing.as_ref().is_some_and(Purchase::is_live)
    }

    // None where a shop that this build does not know may charge too.
    pub fn charge(&self) -> Option<PlanCharge> {
        let mut charging = Vec::new();
        for held in self.governing.iter().chain(&self.others) {
            let shop = held.shop?;
            if held.is_live() && held.renews && !charging.contains(&shop) {
                charging.push(shop);
            }
        }
        if !charging.is_empty() {
            return Some(PlanCharge::GoesOn(charging));
        }

        let cancelled = self.governing.as_ref().filter(|held| held.state == PurchaseState::Active);
        let shop = cancelled.and_then(|held| held.shop);
        Some(shop.map_or(PlanCharge::Nothing, PlanCharge::RunsOut))
    }

    fn parse(told: &Json) -> Option<Plan> {
        let others = told.get("others")?.as_array()?;

        Some(Plan {
            has_windmill_one: told.get("windmillOne")?.as_bool()?,
            is_production: told.get("environment")?.as_str()? == "production",
            governing: unless_null(told, "governing", Purchase::parse)?,
            others: others.iter().map(Purchase::parse).collect::<Option<Vec<Purchase>>>()?,
        })
    }
}

impl Purchase {
    fn parse(told: &Json) -> Option<Purchase> {
        let text = |name: &str| told.get(name)?.as_str();
        let instant = |told: &Json| told.as_number()?.safe_integer().map(EpochMillis::new);
        let day = |name: &str| unless_null(told, name, instant);

        Some(Purchase {
            shop: Shop::parse(text("store")?),
            state: PurchaseState::parse(text("state")?),
            renews: told.get("autoRenew")?.as_bool()?,
            period_ends_at: instant(told.get("currentPeriod")?.get("end")?)?,
            access_until: day("accessUntil")?,
            next_charge_at: day("nextChargeAt")?,
            next_price: unless_null(told, "nextCharge", Price::parse)?,
            ended_at: day("endedAt")?,
            end: told.get("endReason")?.as_str().and_then(PurchaseEnd::parse),
        })
    }

    // One in a state that this build does not know may be charged as well.
    fn is_live(&self) -> bool {
        match self.state {
            PurchaseState::Active
            | PurchaseState::Grace
            | PurchaseState::OnHold
            | PurchaseState::Paused
            | PurchaseState::Unknown => true,
            PurchaseState::Expired | PurchaseState::Revoked => false,
        }
    }

    fn is_known(&self) -> bool {
        self.shop.is_some() && self.state != PurchaseState::Unknown
    }

    fn standing(&self, now: EpochMillis) -> Standing {
        let Some(shop) = self.shop else {
            return Standing::NewerAppAlone;
        };
        let renews_at = self.next_charge_at.unwrap_or(self.period_ends_at);
        let over_at = self.ended_at.unwrap_or(self.period_ends_at);

        match self.state {
            PurchaseState::Active if !self.renews => Standing::Ends {
                at: self.access_until.unwrap_or(self.period_ends_at),
                shop,
            },
            PurchaseState::Active if renews_at <= now => Standing::Renewing {
                price: self.next_price.clone(),
                shop,
            },
            PurchaseState::Active => Standing::Renews {
                at: renews_at,
                price: self.next_price.clone(),
                shop,
            },
            PurchaseState::Grace => Standing::PaymentFails { shop },
            PurchaseState::OnHold => Standing::OnHold { shop },
            PurchaseState::Paused => Standing::Paused { shop },
            PurchaseState::Expired => Standing::Ended {
                at: over_at,
                why: self.end,
                shop,
            },
            PurchaseState::Revoked => Standing::Refunded { at: over_at },
            PurchaseState::Unknown => Standing::NewerAppAlone,
        }
    }
}

impl PurchaseState {
    fn parse(name: &str) -> PurchaseState {
        match name {
            "active" => PurchaseState::Active,
            "grace" => PurchaseState::Grace,
            "on_hold" => PurchaseState::OnHold,
            "paused" => PurchaseState::Paused,
            "expired" => PurchaseState::Expired,
            "revoked" => PurchaseState::Revoked,
            _ => PurchaseState::Unknown,
        }
    }
}

impl PurchaseEnd {
    // None for the reasons that nobody is told.
    fn parse(name: &str) -> Option<PurchaseEnd> {
        match name {
            "cancelled" => Some(PurchaseEnd::Cancelled),
            "billing" => Some(PurchaseEnd::Unpaid),
            _ => None,
        }
    }
}

// A member that is null where there is nothing to tell. None where it is missing, or is in a wrong form.
fn unless_null<T>(told: &Json, name: &str, read: fn(&Json) -> Option<T>) -> Option<Option<T>> {
    let member = told.get(name)?;
    if *member == Json::Null {
        return Some(None);
    }

    read(member).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(status: u16, body: &str) -> Result<Plan, CallFault> {
        Plan::heard(ServiceAnswer::new(Some((status, body.as_bytes()))))
    }

    // Its period ends at 2,000, and what is told of its shop's own days comes last.
    fn held(store: &str, state: &str, renews: bool, told: &[(&str, &str)]) -> String {
        let names = [
            "accessUntil",
            "nextChargeAt",
            "nextCharge",
            "endedAt",
            "endReason",
        ];
        let days = names.map(|name| {
            let told =
                told.iter().find(|(told, _)| *told == name).map_or("null", |(_, value)| value);
            format!(r#""{name}":{told}"#)
        });

        format!(
            r#"{{"store":"{store}","state":"{state}","autoRenew":{renews},"currentPeriod":{{"start":1000,"end":2000}},{}}}"#,
            days.join(",")
        )
    }

    fn plan(is_on: bool, environment: &str, governing: &str, others: &[String]) -> Plan {
        let others = others.join(",");
        let body = format!(
            r#"{{"windmillOne":{is_on},"environment":"{environment}","governing":{governing},"others":[{others}]}}"#
        );

        heard(200, &body).unwrap()
    }

    #[test]
    fn each_plan_that_the_service_can_tell_of_stands_as_its_person_reads_it() {
        let document = include_bytes!("../../../../api-contract/subscriptions/subscription.json");
        let contract = Json::parse(document).unwrap();
        let examples = contract.get("examples").unwrap().as_array().unwrap();

        let read = examples.iter().map(|example| {
            let name = example.get("name").unwrap().as_str().unwrap();
            let plan = Plan::parse(example.get("body").unwrap()).unwrap();
            let now = EpochMillis::new(1_798_000_000_000);
            let is_on = if plan.has_windmill_one() { "on" } else { "off" };
            let test = if plan.is_test() { ", a test" } else { "" };
            let twice = if plan.is_paid_twice() { ", twice" } else { "" };
            let unpaid = if plan.waits_for_payment(now) {
                ", unpaid"
            } else {
                ""
            };
            let charge = plan.charge().unwrap();
            format!(
                "{name}: {is_on}{test}{twice}{unpaid}, {:?}, {charge:?}",
                plan.standing(now)
            )
        });
        assert_eq!(
            read.collect::<Vec<String>>(),
            [
                "active: on, Renews { at: EpochMillis(1798970400000), price: Some(Price { amount: \"12.00\", currency: \"USD\" }), shop: AppStore }, GoesOn([AppStore])",
                "cancelled_access_continues: on, Ends { at: EpochMillis(1805724000000), shop: AppStore }, RunsOut(AppStore)",
                "grace: on, unpaid, PaymentFails { shop: AppStore }, GoesOn([AppStore])",
                "on_hold: off, OnHold { shop: AppStore }, GoesOn([AppStore])",
                "expired_line_open: off, Ended { at: EpochMillis(1805724000000), why: Some(Cancelled), shop: AppStore }, Nothing",
                "revoked_line_open: off, Refunded { at: EpochMillis(1797780600000) }, Nothing",
                "never_subscribed_line_open: off, Free, Nothing",
                "never_subscribed_line_closed: off, Free, Nothing",
                "owner_line_open: on, Given, Nothing",
                "charged_twice: on, twice, Renews { at: EpochMillis(1799568000000), price: Some(Price { amount: \"12.00\", currency: \"USD\" }), shop: AppStore }, GoesOn([AppStore])",
                "sandbox_active_production_expired: on, a test, Renews { at: EpochMillis(1799766300000), price: Some(Price { amount: \"12.00\", currency: \"USD\" }), shop: AppStore }, GoesOn([AppStore])",
            ]
        );
    }

    #[test]
    fn a_state_that_the_contract_shows_no_plan_in_is_read_as_well() {
        let price = ("nextCharge", r#"{"amount":"12.00","currency":"EUR"}"#);
        let stands =
            |held: String| plan(false, "production", &held, &[]).standing(EpochMillis::new(2000));
        let twelve = Some(Price {
            amount: "12.00".into(),
            currency: "EUR".into(),
        });

        let renewing = held("play_store", "active", true, &[price]);
        assert_eq!(
            stands(renewing.clone()),
            Standing::Renewing {
                price: twelve.clone(),
                shop: Shop::GooglePlay
            }
        );
        assert_eq!(
            plan(true, "production", &renewing, &[]).standing(EpochMillis::new(1999)),
            Standing::Renews {
                at: EpochMillis::new(2000),
                price: twelve,
                shop: Shop::GooglePlay
            }
        );
        assert_eq!(
            stands(held("paddle", "active", false, &[])),
            Standing::Ends {
                at: EpochMillis::new(2000),
                shop: Shop::Web
            }
        );
        assert_eq!(
            stands(held(
                "play_store",
                "active",
                true,
                &[("nextChargeAt", "3000")]
            )),
            Standing::Renews {
                at: EpochMillis::new(3000),
                price: None,
                shop: Shop::GooglePlay
            }
        );
        assert_eq!(
            stands(held(
                "play_store",
                "active",
                false,
                &[("accessUntil", "3000")]
            )),
            Standing::Ends {
                at: EpochMillis::new(3000),
                shop: Shop::GooglePlay
            }
        );
        assert_eq!(
            stands(held("play_store", "paused", true, &[])),
            Standing::Paused {
                shop: Shop::GooglePlay
            }
        );

        let ended = [
            held(
                "play_store",
                "expired",
                false,
                &[("endedAt", "1500"), ("endReason", r#""billing""#)],
            ),
            held(
                "paddle",
                "expired",
                false,
                &[("endReason", r#""replaced""#)],
            ),
            held(
                "app_store",
                "revoked",
                false,
                &[("endReason", r#""chargeback""#)],
            ),
        ];
        assert_eq!(
            ended.map(stands),
            [
                Standing::Ended {
                    at: EpochMillis::new(1500),
                    why: Some(PurchaseEnd::Unpaid),
                    shop: Shop::GooglePlay
                },
                Standing::Ended {
                    at: EpochMillis::new(2000),
                    why: None,
                    shop: Shop::Web
                },
                Standing::Refunded {
                    at: EpochMillis::new(2000)
                },
            ]
        );
    }

    #[test]
    fn whoever_has_windmill_one_without_a_purchase_keeps_it_when_theirs_is_over() {
        let over = [
            held("app_store", "expired", false, &[]),
            held("app_store", "revoked", false, &[]),
        ];
        let stands =
            over.map(|held| plan(true, "production", &held, &[]).standing(EpochMillis::new(3000)));
        assert_eq!(stands, [Standing::Given, Standing::Given]);

        let paused = plan(
            true,
            "production",
            &held("paddle", "paused", true, &[]),
            &[],
        );
        assert_eq!(
            paused.standing(EpochMillis::new(3000)),
            Standing::Paused { shop: Shop::Web }
        );
    }

    #[test]
    fn a_period_that_nobody_has_paid_yet_is_waited_for_and_a_test_never_is() {
        let renews = held("play_store", "active", true, &[]);
        let fails = held("play_store", "grace", true, &[]);
        let waits = |environment: &str, held: &str, now: i64| {
            plan(true, environment, held, &[]).waits_for_payment(EpochMillis::new(now))
        };

        assert!(!waits("production", &renews, 1999));
        assert!(waits("production", &renews, 2000));
        assert!(waits("production", &fails, 1000));
        assert!(!waits("sandbox", &renews, 2000));
        assert!(!waits("sandbox", &fails, 2000));
    }

    #[test]
    fn a_plan_is_a_test_for_as_long_as_its_purchase_goes_on_and_takes_no_money() {
        let is_test = |environment: &str, state: &str| {
            plan(true, environment, &held("app_store", state, true, &[]), &[]).is_test()
        };

        assert!(is_test("sandbox", "active"));
        assert!(!is_test("sandbox", "expired"));
        assert!(!is_test("production", "active"));
    }

    #[test]
    fn a_second_purchase_stands_by_itself_and_only_two_that_go_on_are_paid_twice() {
        let goes_on = |shop: &str| held(shop, "active", true, &[]);
        let runs_out = held("paddle", "active", false, &[]);
        let over = held("paddle", "expired", true, &[]);
        let paid_twice = |environment: &str, others: &[String]| {
            plan(true, environment, &goes_on("play_store"), others).is_paid_twice()
        };

        let both = [goes_on("app_store"), runs_out.clone(), over.clone()];
        assert_eq!(
            plan(true, "production", &goes_on("play_store"), &both).others(EpochMillis::new(1000)),
            [
                Standing::Renews {
                    at: EpochMillis::new(2000),
                    price: None,
                    shop: Shop::AppStore
                },
                Standing::Ends {
                    at: EpochMillis::new(2000),
                    shop: Shop::Web
                },
            ]
        );

        assert!(paid_twice("production", &[goes_on("app_store"), over]));
        assert!(!paid_twice("production", &[]));
        assert!(!paid_twice("production", &[runs_out]));
        assert!(!paid_twice(
            "production",
            &[goes_on("app_store"), goes_on("paddle")]
        ));
        assert!(!paid_twice(
            "production",
            &[held("app_store", "grace", true, &[])]
        ));
        assert!(!paid_twice("sandbox", &[goes_on("app_store")]));
    }

    #[test]
    fn each_shop_that_charges_is_named_once_and_none_that_was_cancelled() {
        let charge = |governing: &str, others: &[String]| {
            plan(true, "production", governing, others).charge().unwrap()
        };
        let google = held("play_store", "active", true, &[]);
        let apple = held("app_store", "paused", true, &[]);
        let web = held("paddle", "on_hold", true, &[]);
        let cancelled = held("app_store", "active", false, &[]);

        let all = charge(&google, &[apple, google.clone(), web.clone()]);
        let shops = vec![Shop::GooglePlay, Shop::AppStore, Shop::Web];
        assert_eq!(all, PlanCharge::GoesOn(shops));
        assert_eq!(
            charge(&cancelled, std::slice::from_ref(&web)),
            PlanCharge::GoesOn(vec![Shop::Web])
        );
        assert_eq!(
            charge(&held("paddle", "active", false, &[]), &[cancelled]),
            PlanCharge::RunsOut(Shop::Web)
        );
        let ended = [
            held("app_store", "revoked", true, &[]),
            held("paddle", "expired", true, &[]),
        ];
        assert_eq!(charge("null", &ended), PlanCharge::Nothing);
    }

    #[test]
    fn a_shop_or_a_state_that_only_a_newer_build_knows_is_not_guessed_at_and_takes_nothing_away() {
        let known = held("app_store", "active", true, &[]);
        let shop = held("another_shop", "active", true, &[]);
        let state = held("play_store", "in_a_new_state", true, &[]);
        let told = |governing: &str, others: &[String]| {
            let plan = plan(true, "production", governing, others);
            (
                plan.has_windmill_one(),
                plan.standing(EpochMillis::new(1000)),
                plan.charge(),
            )
        };

        let charged = Some(PlanCharge::GoesOn(vec![Shop::GooglePlay]));
        assert_eq!(told(&shop, &[]), (true, Standing::NewerAppAlone, None));
        assert_eq!(told(&known, &[shop]), (true, Standing::NewerAppAlone, None));
        assert_eq!(told(&state, &[]), (true, Standing::NewerAppAlone, charged));
    }

    #[test]
    fn an_answer_in_a_wrong_form_is_no_plan() {
        let whole = |held: &str| {
            format!(
                r#"{{"windmillOne":true,"environment":"production","governing":{held},"others":[]}}"#
            )
        };
        let price = |told: &str| whole(&held("app_store", "active", true, &[("nextCharge", told)]));
        assert!(heard(200, &price(r#"{"amount":"1200","currency":"JPY"}"#)).is_ok());

        let wrong = [
            "<html>".to_owned(),
            r#"{"governing":null,"others":[]}"#.to_owned(),
            whole("null").replace(r#","others":[]"#, ""),
            whole(r#"{"store":"app_store","state":"active","autoRenew":true}"#),
            whole(&held(
                "app_store",
                "active",
                true,
                &[("nextChargeAt", r#""soon""#)],
            )),
            whole(&held("app_store", "active", true, &[])).replace(r#""accessUntil":null,"#, ""),
            price(r#"{"amount":"12,00","currency":"EUR"}"#),
            price(r#"{"amount":"12.","currency":"EUR"}"#),
            price(r#"{"amount":"12.00","currency":"euro"}"#),
        ];
        let read = wrong.map(|body| heard(200, &body));
        assert_eq!(read, [const { Err(CallFault::Unreadable) }; 9]);

        assert_eq!(heard(401, "{}"), Err(CallFault::Refused));
        let none = Plan::heard(ServiceAnswer::new(None));
        assert_eq!(none, Err(CallFault::NoAnswer));
    }
}
