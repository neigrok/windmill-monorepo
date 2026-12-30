use device_kit::day::EpochMillis;
use device_kit::service_call::{CallFault, ServiceAnswer};
use sync_core::id::AccountId;
use sync_core::json::{Json, ObjectBuilder};

use crate::account_call::AccountCall;
use crate::sign_in_methods::SignInMethods;

// What the phone's file holds of the deletion of an account, from before its service is asked until nothing of it is left here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeptClosing {
    Nothing,
    // The service may have been asked, and what came of it is not known.
    Asked(AccountId),
    // The service closed it, and the phone keeps nothing of it.
    Closed(AccountId),
    // It says nothing this build can read, so nothing goes by it.
    Unreadable,
}

impl KeptClosing {
    // The form it is kept in, which holds no session and nothing a person wrote. There is none of a deletion that nobody asked for.
    pub(crate) fn to_json(&self) -> Option<Json> {
        let (account, stage) = match self {
            KeptClosing::Asked(account) => (account, "asked"),
            KeptClosing::Closed(account) => (account, "closed"),
            KeptClosing::Nothing | KeptClosing::Unreadable => return None,
        };

        let kept = ObjectBuilder::new().str("account", account.as_str());
        Some(kept.str("stage", stage).object())
    }

    pub(crate) fn parse(kept: &[u8]) -> KeptClosing {
        let read = || {
            let kept = Json::parse(kept).ok()?;
            let kept = kept.as_object().filter(|kept| kept.holds_only(&["account", "stage"]))?;
            let account = AccountId::new(kept.get("account")?.as_str()?).ok()?;
            match kept.get("stage")?.as_str()? {
                "asked" => Some(KeptClosing::Asked(account)),
                "closed" => Some(KeptClosing::Closed(account)),
                _ => None,
            }
        };

        read().unwrap_or(KeptClosing::Unreadable)
    }
}

// Why an account that a person deleted is not known to be closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotClosed {
    // The service was reached, and cannot do it now.
    NotNow,
    NoAnswer,
    NewerAppAlone,
    // The service knows of no close, or the phone has no session to ask with: the account is open, or was erased, or may be closed. Signing in shows it, and brings a closed one back.
    Unconfirmed,
}

impl NotClosed {
    // Whether the same question may be answered another time, by the phone's own asking.
    pub fn is_unanswered(self) -> bool {
        match self {
            NotClosed::NotNow | NotClosed::NoAnswer => true,
            NotClosed::NewerAppAlone | NotClosed::Unconfirmed => false,
        }
    }
}

// How far a deletion came.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClosingStep {
    // The service is asked for the account.
    Looks,
    // The service is asked to close it.
    Closes,
    // It is closed, and a sign-in brings it back until then.
    ClosedUntil(EpochMillis),
    // The service showed it, which it does of an open one alone.
    Open,
    Unknown(NotClosed),
}

// The deletion of one account, as its service is asked for it. Only the service's word that it is closed ends it so: whatever else comes, nothing of the account is touched.
#[derive(Clone, Debug)]
pub struct Closing {
    account: AccountId,
    step: ClosingStep,
    has_session: bool,
}

impl Closing {
    // A person asks for it now.
    pub fn new(account: AccountId) -> Closing {
        Closing {
            account,
            step: ClosingStep::Closes,
            has_session: true,
        }
    }

    // It was asked for before, and nobody heard what came of it. No deletion begins by itself, so the account is looked for first.
    pub fn found(account: AccountId) -> Closing {
        Closing {
            account,
            step: ClosingStep::Looks,
            has_session: true,
        }
    }

    // It was asked for before, and the phone has no session left to look with. The service says so of an account that is closing to whoever asks, and closes no open one.
    pub fn found_without_session(account: AccountId) -> Closing {
        Closing {
            account,
            step: ClosingStep::Closes,
            has_session: false,
        }
    }

    // The phone has no session left to ask with, which says no more of the account than one that is refused.
    pub fn unconfirmed(account: AccountId) -> Closing {
        Closing {
            account,
            step: ClosingStep::Unknown(NotClosed::Unconfirmed),
            has_session: false,
        }
    }

    pub fn account(&self) -> &AccountId {
        &self.account
    }

    pub fn step(&self) -> ClosingStep {
        self.step
    }

    // Whether it asks with a session of the account.
    pub fn has_session(&self) -> bool {
        self.has_session
    }

    // The call it waits for, where it waits for one.
    pub fn call(&self) -> Option<AccountCall> {
        match self.step {
            ClosingStep::Looks => Some(AccountCall::ReadMethods),
            ClosingStep::Closes => Some(AccountCall::CloseAccount(self.account.clone())),
            ClosingStep::ClosedUntil(_) | ClosingStep::Open | ClosingStep::Unknown(_) => None,
        }
    }

    // What came of that call, of which there may be something to report. An answer to no call is let go of.
    pub fn hear(&mut self, answer: ServiceAnswer<'_>) -> Option<CallFault> {
        let why = match answer.status() {
            None => NotClosed::NoAnswer,
            Some(401) => NotClosed::Unconfirmed,
            Some(426) => NotClosed::NewerAppAlone,
            Some(_) => NotClosed::NotNow,
        };

        let (step, is_expected) = match self.step {
            ClosingStep::Looks => match (SignInMethods::heard(answer), why) {
                (Ok(_), _) => (ClosingStep::Open, true),
                // The session has ended, so asking again closes nothing that is open, and an account that is closing is answered as the first time.
                (Err(_), NotClosed::Unconfirmed) => (ClosingStep::Closes, true),
                (Err(_), NotClosed::NotNow | NotClosed::NoAnswer | NotClosed::NewerAppAlone) => {
                    (ClosingStep::Unknown(why), false)
                }
            },
            // A refusal proves nothing: it may come from before the service, and after an answer that was lost.
            ClosingStep::Closes => match Closing::closed_until(answer) {
                Some(until) => (ClosingStep::ClosedUntil(until), true),
                // Whoever asks without a session is told so of every account that is not closing.
                None if !self.has_session && why == NotClosed::Unconfirmed => {
                    (ClosingStep::Unknown(why), true)
                }
                None => (ClosingStep::Unknown(why), false),
            },
            ClosingStep::ClosedUntil(_) | ClosingStep::Open | ClosingStep::Unknown(_) => {
                return None;
            }
        };

        self.step = step;
        (!is_expected).then(|| answer.fault())
    }

    fn closed_until(answer: ServiceAnswer<'_>) -> Option<EpochMillis> {
        let until = answer.done(200)?.get("closesMs")?.as_number()?.safe_count()?;

        i64::try_from(until).ok().map(EpochMillis::new)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn john() -> AccountId {
        AccountId::new("John Doe").unwrap()
    }

    // Where the deletion stands once the answer came, and what is reported.
    fn heard(closing: &Closing, answer: Option<(u16, &str)>) -> (ClosingStep, Option<CallFault>) {
        let mut closing = closing.clone();
        let answer = answer.map(|(status, body)| (status, body.as_bytes()));
        let fault = closing.hear(ServiceAnswer::new(answer));
        (closing.step(), fault)
    }

    #[test]
    fn an_account_is_closed_by_the_word_of_its_service_and_by_nothing_else() {
        let closing = Closing::new(john());
        let call = closing.call().unwrap().request();
        assert_eq!(call.path(), "/v1/me");
        assert_eq!(call.body().unwrap(), r#"{"account":"John Doe"}"#);

        let closed = r#"{"closesMs":1800000000000,"closingOn":"2027-01-15T08:00:00Z"}"#;
        let until = ClosingStep::ClosedUntil(EpochMillis::new(1_800_000_000_000));
        assert_eq!(heard(&closing, Some((200, closed))), (until, None));

        let unknown = ClosingStep::Unknown;
        let answers = [
            (
                Some((200, "<html>")),
                unknown(NotClosed::NotNow),
                CallFault::Unreadable,
            ),
            (
                Some((200, "{}")),
                unknown(NotClosed::NotNow),
                CallFault::Unreadable,
            ),
            (
                Some((204, "")),
                unknown(NotClosed::NotNow),
                CallFault::Unreadable,
            ),
            (
                Some((400, closed)),
                unknown(NotClosed::NotNow),
                CallFault::Refused,
            ),
            (
                Some((401, closed)),
                unknown(NotClosed::Unconfirmed),
                CallFault::Refused,
            ),
            (
                Some((404, "{}")),
                unknown(NotClosed::NotNow),
                CallFault::Refused,
            ),
            (
                Some((409, closed)),
                unknown(NotClosed::NotNow),
                CallFault::Refused,
            ),
            (
                Some((426, "{}")),
                unknown(NotClosed::NewerAppAlone),
                CallFault::Refused,
            ),
            (
                Some((503, closed)),
                unknown(NotClosed::NotNow),
                CallFault::Refused,
            ),
            (None, unknown(NotClosed::NoAnswer), CallFault::NoAnswer),
        ];
        for (answer, step, fault) in answers {
            assert_eq!(heard(&closing, answer), (step, Some(fault)), "{answer:?}");
        }
    }

    #[test]
    fn a_deletion_that_was_asked_for_before_looks_for_the_account_and_deletes_no_open_one() {
        let found = Closing::found(john());
        assert_eq!(found.call(), Some(AccountCall::ReadMethods));

        let open = r#"{"signInMethods":[{"kind":"email","email":"john@example.com"}]}"#;
        assert_eq!(heard(&found, Some((200, open))), (ClosingStep::Open, None));

        let unknown = ClosingStep::Unknown;
        let answers = [
            (
                Some((200, "<html>")),
                unknown(NotClosed::NotNow),
                CallFault::Unreadable,
            ),
            (
                Some((426, open)),
                unknown(NotClosed::NewerAppAlone),
                CallFault::Refused,
            ),
            (
                Some((503, open)),
                unknown(NotClosed::NotNow),
                CallFault::Refused,
            ),
            (None, unknown(NotClosed::NoAnswer), CallFault::NoAnswer),
        ];
        for (answer, step, fault) in answers {
            assert_eq!(heard(&found, answer), (step, Some(fault)), "{answer:?}");
        }

        // The session has ended, with the account or without it.
        assert_eq!(
            heard(&found, Some((401, "{}"))),
            (ClosingStep::Closes, None)
        );
    }

    // Every phone that was set up from another asks so where a deletion was under way, so the answer to an account that is not closing is no fault.
    #[test]
    fn a_deletion_asked_again_without_a_session_is_confirmed_or_stays_unknown() {
        let found = Closing::found_without_session(john());
        assert_eq!(found.call(), Some(AccountCall::CloseAccount(john())));

        let closed = r#"{"closesMs":1800000000000,"closingOn":"2027-01-15T08:00:00Z"}"#;
        let until = ClosingStep::ClosedUntil(EpochMillis::new(1_800_000_000_000));
        assert_eq!(heard(&found, Some((200, closed))), (until, None));

        let unknown = ClosingStep::Unknown;
        assert_eq!(
            heard(&found, Some((401, "{}"))),
            (unknown(NotClosed::Unconfirmed), None)
        );
        assert_eq!(
            heard(&found, Some((503, "{}"))),
            (unknown(NotClosed::NotNow), Some(CallFault::Refused))
        );
        assert_eq!(
            heard(&found, None),
            (unknown(NotClosed::NoAnswer), Some(CallFault::NoAnswer))
        );
    }

    #[test]
    fn what_is_kept_of_a_deletion_is_read_back_or_not_gone_by() {
        for kept in [KeptClosing::Asked(john()), KeptClosing::Closed(john())] {
            let text = sync_core::jcs::Canonical::new(&kept.to_json().unwrap()).into_string();
            assert_eq!(KeptClosing::parse(text.as_bytes()), kept, "{text}");
        }

        let unread = [
            "",
            "closed",
            r#"{"account":"John Doe"}"#,
            r#"{"account":"","stage":"closed"}"#,
            r#"{"account":"John Doe","stage":"paused"}"#,
            r#"{"account":"John Doe","stage":"closed","until":"tomorrow"}"#,
        ];
        for text in unread {
            assert_eq!(
                KeptClosing::parse(text.as_bytes()),
                KeptClosing::Unreadable,
                "{text}"
            );
        }
    }
}
