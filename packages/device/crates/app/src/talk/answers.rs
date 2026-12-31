use device_account::plan::Plan;
use device_ai::doors::DoorFault;
use device_ai::live::LiveCode;
use device_ai::refusals::PassRefusal;
use device_ai::wire::allowance::Allowance;
use device_ai::wire::whole_answer::AnswerFault;
use device_kit::service_call::ServiceAnswer;

use crate::talk::refusal::TalkRefusal;

// What the account's service said of the person's plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanAnswer {
    WindmillOne,
    NoWindmillOne,
    // Their session has ended.
    SignedOut,
    Busy,
    // It said what is no plan.
    Broken,
    NoAnswer,
}

impl PlanAnswer {
    pub fn new(answer: ServiceAnswer<'_>) -> PlanAnswer {
        match (Plan::heard(answer), answer.status()) {
            (Ok(plan), _) if plan.has_windmill_one() => PlanAnswer::WindmillOne,
            (Ok(_), _) => PlanAnswer::NoWindmillOne,
            (Err(_), None) => PlanAnswer::NoAnswer,
            (Err(_), Some(401)) => PlanAnswer::SignedOut,
            (Err(_), Some(429 | 500..=599)) => PlanAnswer::Busy,
            (Err(_), Some(_)) => PlanAnswer::Broken,
        }
    }
}

// What the AI service said is left to the person, or why it said nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AllowanceAnswer {
    Told(Allowance),
    NoPass(PassRefusal),
    Failed(AnswerFault),
}

impl AllowanceAnswer {
    pub fn without_pass(fault: DoorFault) -> AllowanceAnswer {
        match fault {
            DoorFault::Refused(refusal) => AllowanceAnswer::NoPass(refusal),
            DoorFault::Lost => AllowanceAnswer::Failed(AnswerFault::Lost),
        }
    }

    fn pays_for_speech(self) -> bool {
        match self {
            AllowanceAnswer::Told(allowance) => allowance.writes_down_speech(),
            AllowanceAnswer::NoPass(_) | AllowanceAnswer::Failed(_) => false,
        }
    }
}

// Why a press comes to no take, and the code that said so.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CheckRefusal {
    pub why: TalkRefusal,
    pub code: Option<&'static str>,
    // Whether we are to hear of it, and have not yet.
    pub is_reported: bool,
}

impl CheckRefusal {
    pub fn new(why: TalkRefusal) -> CheckRefusal {
        CheckRefusal {
            why,
            code: None,
            is_reported: false,
        }
    }

    fn coded(why: TalkRefusal, code: &'static str) -> CheckRefusal {
        CheckRefusal {
            why,
            code: Some(code),
            is_reported: why == TalkRefusal::Defect,
        }
    }

    // A read of the AI service's that brought no allowance. The door of the passes tells its own defects.
    pub fn unread(answer: AllowanceAnswer) -> Option<CheckRefusal> {
        match answer {
            AllowanceAnswer::Told(_) => None,
            AllowanceAnswer::NoPass(refusal) => {
                let refused =
                    CheckRefusal::coded(TalkRefusal::at_pass_door(refusal), refusal.code());
                Some(CheckRefusal {
                    is_reported: refused.is_reported && !refusal.is_defect(),
                    ..refused
                })
            }
            AllowanceAnswer::Failed(AnswerFault::Refused(refusal)) => {
                let why = TalkRefusal::at_live_door(refusal, None);
                Some(CheckRefusal::coded(why, refusal.code()))
            }
            AllowanceAnswer::Failed(AnswerFault::Unreadable) => {
                let code = LiveCode::Unreadable.code();
                Some(CheckRefusal::coded(TalkRefusal::Defect, code))
            }
            AllowanceAnswer::Failed(AnswerFault::Lost) => {
                Some(CheckRefusal::new(TalkRefusal::Busy))
            }
        }
    }
}

// What both services answered.
#[derive(Clone, Copy, Debug)]
pub struct CheckAnswers {
    pub plan: PlanAnswer,
    pub allowance: AllowanceAnswer,
}

impl CheckAnswers {
    // Whether the same person's next press may listen from the touch on.
    pub fn lets_in(&self) -> bool {
        let is_unpaid = self.refused_allowance().is_some_and(|refusal| refusal.why.is_unpaid());

        self.plan == PlanAnswer::WindmillOne && self.allowance.pays_for_speech() && !is_unpaid
    }

    // The first reason that holds, in the order a person is told them, or none.
    pub fn refusal(&self, is_connected: bool, is_turned_on: bool) -> Option<CheckRefusal> {
        let at_pass_door = match self.allowance {
            AllowanceAnswer::NoPass(refusal) => Some(TalkRefusal::at_pass_door(refusal)),
            AllowanceAnswer::Told(_) | AllowanceAnswer::Failed(_) => None,
        };
        let unread = CheckRefusal::unread(self.allowance);

        if !is_connected || self.plan == PlanAnswer::NoAnswer {
            return Some(CheckRefusal::new(TalkRefusal::Offline));
        }
        if at_pass_door == Some(TalkRefusal::UpdateRequired) {
            return unread;
        }
        if self.plan == PlanAnswer::SignedOut {
            return Some(CheckRefusal::new(TalkRefusal::SignedOut));
        }
        if at_pass_door == Some(TalkRefusal::SignedOut) {
            return unread;
        }

        self.refused_plan()
            .or(unread)
            .or_else(|| self.refused_allowance())
            .or_else(|| (!is_turned_on).then(|| CheckRefusal::new(TalkRefusal::NotTurnedOn)))
    }

    // A plan that nobody could read stops nobody whose allowance pays for Talk. Else no sentence is said that would promise something of it.
    fn refused_plan(&self) -> Option<CheckRefusal> {
        let is_funded = self.allowance.pays_for_speech();
        let is_told = matches!(self.allowance, AllowanceAnswer::Told(_));

        match self.plan {
            PlanAnswer::NoWindmillOne => Some(CheckRefusal::new(TalkRefusal::NoWindmillOne)),
            PlanAnswer::WindmillOne if is_told && !is_funded => {
                Some(CheckRefusal::new(TalkRefusal::NotFunded))
            }
            PlanAnswer::Busy if is_told && !is_funded => Some(CheckRefusal::new(TalkRefusal::Busy)),
            PlanAnswer::Broken if is_told && !is_funded => Some(CheckRefusal {
                is_reported: true,
                ..CheckRefusal::new(TalkRefusal::Defect)
            }),
            PlanAnswer::WindmillOne
            | PlanAnswer::Busy
            | PlanAnswer::Broken
            | PlanAnswer::SignedOut
            | PlanAnswer::NoAnswer => None,
        }
    }

    fn refused_allowance(&self) -> Option<CheckRefusal> {
        let AllowanceAnswer::Told(allowance) = self.allowance else {
            return None;
        };
        let refusal = allowance.refusal()?;
        let why = TalkRefusal::at_live_door(refusal, Some(allowance));

        Some(CheckRefusal::coded(why, refusal.code()))
    }
}

#[cfg(test)]
mod tests {
    use device_ai::refusals::CallRefusal;
    use device_ai::wire::whole_answer::WholeAnswer;
    use sync_core::jcs::Canonical;
    use sync_core::json::Json;

    use super::*;

    fn body(name: &str) -> String {
        let wire = include_str!("../../../../../api-contract/ai/wire/fixtures.json");
        let wire = Json::parse(wire.as_bytes()).unwrap();
        let allowance = wire.get("allowances").unwrap().get(name).unwrap();

        Canonical::new(allowance).into_string()
    }

    fn told(body: &str) -> AllowanceAnswer {
        AllowanceAnswer::Told(WholeAnswer::new(200, body.as_bytes()).allowance().unwrap())
    }

    // Windmill One pays for speech, and nothing of it is left.
    fn used_up() -> AllowanceAnswer {
        told(&body("one_owner").replace(r#""code":"ok""#, r#""code":"subject_exhausted""#))
    }

    fn row(plan: PlanAnswer, allowance: AllowanceAnswer) -> String {
        let answers = CheckAnswers { plan, allowance };
        let lets_in = if answers.lets_in() { ", let in" } else { "" };
        let Some(refusal) = answers.refusal(true, true) else {
            return format!("may talk{lets_in}");
        };

        let code = refusal.code.unwrap_or("none");
        let is_reported = if refusal.is_reported {
            ", reported"
        } else {
            ""
        };
        format!("{}, {code}{is_reported}{lets_in}", refusal.why.name())
    }

    #[test]
    fn a_plan_that_was_not_read_says_so_by_its_status() {
        let contract =
            include_bytes!("../../../../../api-contract/subscriptions/subscription.json");
        let contract = Json::parse(contract).unwrap();
        let example = |place: &str| {
            let mut examples = contract.get("examples").unwrap().as_array().unwrap().iter();
            let named = |example: &&Json| example.get("name").unwrap().as_str() == Some(place);
            Canonical::new(examples.find(named).unwrap().get("body").unwrap()).into_string()
        };
        let answers = [
            Some((200, example("active"))),
            Some((200, example("never_subscribed_line_open"))),
            Some((200, String::from("<html>"))),
            Some((302, String::new())),
            Some((401, String::from("{}"))),
            Some((429, String::from("{}"))),
            Some((502, String::from("<html>"))),
            None,
        ];

        let read = answers.map(|answer| {
            let answer = answer.as_ref().map(|(status, body)| (*status, body.as_bytes()));
            PlanAnswer::new(ServiceAnswer::new(answer))
        });
        assert_eq!(
            read,
            [
                PlanAnswer::WindmillOne,
                PlanAnswer::NoWindmillOne,
                PlanAnswer::Broken,
                PlanAnswer::Broken,
                PlanAnswer::SignedOut,
                PlanAnswer::Busy,
                PlanAnswer::Busy,
                PlanAnswer::NoAnswer,
            ]
        );
    }

    #[test]
    fn a_plan_and_what_is_left_of_it_say_together_who_may_talk() {
        let plans = [
            PlanAnswer::WindmillOne,
            PlanAnswer::NoWindmillOne,
            PlanAnswer::Busy,
            PlanAnswer::Broken,
            PlanAnswer::SignedOut,
            PlanAnswer::NoAnswer,
        ];
        let rows = |allowance: AllowanceAnswer| plans.map(|plan| row(plan, allowance));

        assert_eq!(
            rows(told(&body("one_owner"))),
            [
                "may talk, let in",
                "noWindmillOne, none",
                "may talk",
                "may talk",
                "signedOut, none",
                "offline, none",
            ]
        );
        assert_eq!(
            rows(used_up()),
            [
                "allowanceUsed, subject_exhausted",
                "noWindmillOne, none",
                "allowanceUsed, subject_exhausted",
                "allowanceUsed, subject_exhausted",
                "signedOut, none",
                "offline, none",
            ]
        );
        assert_eq!(
            rows(told(&body("one_without_grant"))),
            [
                "notFunded, none",
                "noWindmillOne, none",
                "busy, none",
                "defect, none, reported",
                "signedOut, none",
                "offline, none",
            ]
        );
        assert_eq!(
            rows(AllowanceAnswer::Failed(AnswerFault::Lost)),
            [
                "busy, none",
                "noWindmillOne, none",
                "busy, none",
                "busy, none",
                "signedOut, none",
                "offline, none",
            ]
        );
        assert_eq!(
            rows(AllowanceAnswer::NoPass(PassRefusal::ClientUpdateRequired)),
            [
                "updateRequired, client-update-required",
                "updateRequired, client-update-required",
                "updateRequired, client-update-required",
                "updateRequired, client-update-required",
                "updateRequired, client-update-required",
                "offline, none",
            ]
        );
        assert_eq!(
            rows(AllowanceAnswer::NoPass(PassRefusal::Unauthenticated)),
            [
                "signedOut, unauthenticated",
                "signedOut, unauthenticated",
                "signedOut, unauthenticated",
                "signedOut, unauthenticated",
                "signedOut, none",
                "offline, none",
            ]
        );
    }

    #[test]
    fn a_door_that_refused_says_why_and_a_defect_is_reported_once() {
        let refused = [
            AllowanceAnswer::NoPass(PassRefusal::NotFound),
            AllowanceAnswer::NoPass(PassRefusal::RateLimited),
            AllowanceAnswer::NoPass(PassRefusal::InvalidRequest),
            AllowanceAnswer::NoPass(PassRefusal::DeviceBound),
            AllowanceAnswer::Failed(AnswerFault::Refused(CallRefusal::Paused)),
            AllowanceAnswer::Failed(AnswerFault::Refused(CallRefusal::PassSignature)),
            AllowanceAnswer::Failed(AnswerFault::Unreadable),
        ];
        let rows = refused.map(|allowance| row(PlanAnswer::WindmillOne, allowance));

        // The pass's own door has reported its wrong request already.
        assert_eq!(
            rows,
            [
                "off, not-found",
                "busy, rate_limited",
                "defect, invalid_request",
                "defect, device_bound, reported",
                "off, paused",
                "defect, pass_signature, reported",
                "defect, invalid-answer, reported",
            ]
        );
    }

    #[test]
    fn a_phone_without_a_connection_and_a_talk_that_is_off_are_told_before_and_after_the_plan() {
        let answers = CheckAnswers {
            plan: PlanAnswer::WindmillOne,
            allowance: told(&body("one_owner")),
        };

        let offline = CheckRefusal::new(TalkRefusal::Offline);
        assert_eq!(answers.refusal(false, true), Some(offline));
        let turned_off = CheckRefusal::new(TalkRefusal::NotTurnedOn);
        assert_eq!(answers.refusal(true, false), Some(turned_off));
        assert_eq!(answers.refusal(true, true), None);

        // Nobody is asked to turn on what they could not use.
        let spent = CheckAnswers {
            allowance: used_up(),
            ..answers
        };
        let why = spent.refusal(true, false).map(|refusal| refusal.why);
        assert_eq!(why, Some(TalkRefusal::AllowanceUsed { returns_at: None }));
    }
}
