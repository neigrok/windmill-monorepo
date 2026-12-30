use device_kit::service_call::{CallFault, ServiceAnswer};
use sync_core::json::Json;

// Where Windmill One is sold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shop {
    GooglePlay,
    AppStore,
    Web,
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

// One purchase of Windmill One, as the account's service tells it.
struct Subscription<'a> {
    shop: Shop,
    state: &'a str,
    renews: bool,
}

impl PlanCharge {
    // What the account answered about its plan. A shop that this build does not know may charge too, so nothing is guessed at.
    pub fn heard(answer: ServiceAnswer<'_>) -> Result<PlanCharge, CallFault> {
        let read = answer.done(200).and_then(|plan| PlanCharge::parse(&plan));

        read.ok_or_else(|| answer.fault())
    }

    fn parse(plan: &Json) -> Option<PlanCharge> {
        let governing = Some(plan.get("governing")?).filter(|governing| **governing != Json::Null);
        let others = plan.get("others")?.as_array()?;

        let mut charging = Vec::new();
        for held in governing.into_iter().chain(others) {
            let subscription = Subscription::parse(held)?;
            if subscription.is_charged() && !charging.contains(&subscription.shop) {
                charging.push(subscription.shop);
            }
        }
        if !charging.is_empty() {
            return Some(PlanCharge::GoesOn(charging));
        }

        let cancelled = governing
            .and_then(Subscription::parse)
            .filter(|subscription| subscription.state == "active");
        Some(cancelled.map_or(PlanCharge::Nothing, |subscription| {
            PlanCharge::RunsOut(subscription.shop)
        }))
    }
}

impl Subscription<'_> {
    fn parse(held: &Json) -> Option<Subscription<'_>> {
        Some(Subscription {
            shop: Shop::parse(held.get("store")?.as_str()?)?,
            state: held.get("state")?.as_str()?,
            renews: held.get("autoRenew")?.as_bool()?,
        })
    }

    // One that waits for a payment, or is paused, is charged again as well. So is one in a state that this build does not know.
    fn is_charged(&self) -> bool {
        self.renews && !matches!(self.state, "expired" | "revoked")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(status: u16, body: &str) -> Result<PlanCharge, CallFault> {
        PlanCharge::heard(ServiceAnswer::new(Some((status, body.as_bytes()))))
    }

    fn held(store: &str, state: &str, renews: bool) -> String {
        format!(r#"{{"store":"{store}","state":"{state}","autoRenew":{renews}}}"#)
    }

    #[test]
    fn each_plan_that_the_service_can_tell_of_says_what_goes_on_being_charged() {
        let document = include_bytes!("../../../../api-contract/subscriptions/subscription.json");
        let contract = Json::parse(document).unwrap();
        let examples = contract.get("examples").unwrap().as_array().unwrap();

        let read = examples.iter().map(|example| {
            let name = example.get("name").unwrap().as_str().unwrap();
            let charge = PlanCharge::parse(example.get("body").unwrap()).unwrap();
            format!("{name}: {charge:?}")
        });
        assert_eq!(
            read.collect::<Vec<String>>(),
            [
                "active: GoesOn([AppStore])",
                "cancelled_access_continues: RunsOut(AppStore)",
                "grace: GoesOn([AppStore])",
                "on_hold: GoesOn([AppStore])",
                "expired_line_open: Nothing",
                "revoked_line_open: Nothing",
                "never_subscribed_line_open: Nothing",
                "never_subscribed_line_closed: Nothing",
                "owner_line_open: Nothing",
                "charged_twice: GoesOn([AppStore])",
                "sandbox_active_production_expired: GoesOn([AppStore])",
            ]
        );
    }

    #[test]
    fn each_shop_that_charges_is_named_once_and_none_that_was_cancelled() {
        let plan = |governing: &str, others: &[String]| {
            let others = others.join(",");
            heard(
                200,
                &format!(r#"{{"governing":{governing},"others":[{others}]}}"#),
            )
        };
        let google = held("play_store", "active", true);
        let apple = held("app_store", "paused", true);
        let web = held("paddle", "on_hold", true);
        let cancelled = held("app_store", "active", false);

        let all = plan(&google, &[apple.clone(), google.clone(), web.clone()]);
        let shops = vec![Shop::GooglePlay, Shop::AppStore, Shop::Web];
        assert_eq!(all, Ok(PlanCharge::GoesOn(shops)));
        assert_eq!(
            plan(&cancelled, std::slice::from_ref(&web)),
            Ok(PlanCharge::GoesOn(vec![Shop::Web]))
        );
        assert_eq!(
            plan(&held("paddle", "active", false), &[cancelled]),
            Ok(PlanCharge::RunsOut(Shop::Web))
        );
        let ended = [
            held("app_store", "revoked", true),
            held("paddle", "expired", true),
        ];
        assert_eq!(plan("null", &ended), Ok(PlanCharge::Nothing));
        assert_eq!(
            plan(&held("play_store", "in_a_new_state", true), &[]),
            Ok(PlanCharge::GoesOn(vec![Shop::GooglePlay]))
        );
    }

    #[test]
    fn a_plan_that_cannot_be_read_whole_is_not_guessed_at() {
        let unread = Err(CallFault::Unreadable);
        assert_eq!(heard(200, "<html>"), unread);
        assert_eq!(heard(200, r#"{"governing":null}"#), unread);
        assert_eq!(heard(200, r#"{"others":[]}"#), unread);
        let apple = held("app_store", "active", true);
        let elsewhere = held("another_shop", "active", true);
        assert_eq!(
            heard(
                200,
                &format!(r#"{{"governing":{apple},"others":[{elsewhere}]}}"#)
            ),
            unread
        );

        assert_eq!(heard(401, "{}"), Err(CallFault::Refused));
        let none = PlanCharge::heard(ServiceAnswer::new(None));
        assert_eq!(none, Err(CallFault::NoAnswer));
    }
}
