use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use device_account::account_desk::{FirstHello, Standstill};
use device_account::arrival::{ArrivalStep, Arriving};
use device_account::closing::NotClosed;
use device_account::person::Person;
use device_account::phone_stores::SignedIn;
use device_account::questions::{CountedWork, DeletionQuestion, UnsentCount};
use device_account::welcome::Waiting;
use device_app::account::Progress;
use device_app::report::{CallName, Cause, Report};
use device_app::turn::{Lane, Turn};
use device_kit::day::EpochMillis;
use device_kit::service_call::ServiceAnswer;
use sync_core::id::{AccountId, ProductName};
use sync_core::limits::{REQUEST_TIMEOUT, SIGNOUT_FLUSH};
use sync_replica::account_change::change::SignOutAnswer;
use sync_replica::decisions::lifecycle::sign_in::SignInChoice;
use sync_replica::sender::server_answer::ServerAnswer;

use crate::device::Device;
use crate::door_call::DoorCall;
use crate::events::ApiFailure;
use crate::store_on_phone::StoreOnPhoneIo;
use crate::sync::{LaneIo, MomentIo, RequestOut};
use crate::turn::TurnOut;

// Every call names the accounts whose credential the phone keeps, and carries the one change of account as far as it goes without the phone.
#[uniffi::export]
impl Device {
    // The credential of the account was just saved. The name and the address are what the person's own pages show.
    pub fn begin_sign_in(
        &self,
        account: String,
        name: &str,
        email: &str,
        credentials: Vec<String>,
    ) -> AccountTurnOut {
        let call = CallName::new("account.begin_sign_in");

        AccountTurnOut::for_account(call, &account, |account| {
            let person = Person::new(account, name, email);
            self.0.begin_sign_in(person, &known(&credentials))
        })
    }

    // Asked as the app starts, before a store asks anything of its service, and where a change of account waits.
    pub fn resume_account(&self, credentials: Vec<String>) -> AccountTurnOut {
        AccountTurnOut::from(self.0.resume_account(&known(&credentials)))
    }

    pub fn go_on_with_account(&self, credentials: Vec<String>) -> AccountTurnOut {
        AccountTurnOut::from(self.0.go_on_with_account(&known(&credentials)))
    }

    // What came of the first hellos to the account, all of them together.
    pub fn hear_first_hellos(
        &self,
        account: String,
        answers: Vec<HelloAnswerIn>,
        credentials: Vec<String>,
    ) -> AccountTurnOut {
        let call = CallName::new("account.hear_first_hellos");
        let answers = answers.into_iter().map(HelloAnswerIn::into_heard);
        let answers: Vec<(Lane, Option<ServerAnswer>)> = answers.collect();

        AccountTurnOut::for_account(call, &account, |account| {
            self.0.hear_first_hellos(&account, &answers, &known(&credentials))
        })
    }

    pub fn answer_join_question(
        &self,
        choice: JoinChoice,
        credentials: Vec<String>,
    ) -> AccountTurnOut {
        let choice = SignInChoice::from(choice);

        AccountTurnOut::from(self.0.answer_join_question(choice, &known(&credentials)))
    }

    pub fn cancel_sign_in(&self, account: String, credentials: Vec<String>) -> AccountTurnOut {
        let call = CallName::new("account.cancel_sign_in");

        AccountTurnOut::for_account(call, &account, |account| {
            self.0.cancel_sign_in(account, &known(&credentials))
        })
    }

    pub fn begin_sign_out(&self, account: String, credentials: Vec<String>) -> AccountTurnOut {
        let call = CallName::new("account.begin_sign_out");

        AccountTurnOut::for_account(call, &account, |account| {
            self.0.begin_sign_out(account, &known(&credentials))
        })
    }

    // The phone waited for the services as long as `Sends` said.
    pub fn stop_sending(&self, credentials: Vec<String>) -> AccountTurnOut {
        AccountTurnOut::from(self.0.stop_sending(&known(&credentials)))
    }

    // Whoever stays instead says so by `resume_account`.
    pub fn answer_sign_out(&self, answer: LeaveAnswer, credentials: Vec<String>) -> AccountTurnOut {
        let answer = SignOutAnswer::from(answer);

        AccountTurnOut::from(self.0.answer_sign_out(answer, &known(&credentials)))
    }

    // Read while the page of a deletion stands, since the services take more meanwhile. None where a store does not say.
    pub fn deletion_question(&self) -> DeletionQuestionTurnOut {
        let (question, turn) = self.0.deletion_question();

        DeletionQuestionTurnOut {
            question: question.map(DeletionQuestionOut::from),
            turn: TurnOut::from(&turn),
        }
    }

    // The person of the account deletes it. Nothing of it leaves the phone before its service said that it is closed.
    pub fn begin_closing(&self, account: String, credentials: Vec<String>) -> AccountTurnOut {
        let call = CallName::new("account.begin_closing");

        AccountTurnOut::for_account(call, &account, |account| {
            self.0.begin_closing(account, &known(&credentials))
        })
    }

    // What came of the call that a deletion waits for, or neither status nor body where no answer came.
    pub fn hear_closing(
        &self,
        status: Option<u16>,
        body: Vec<u8>,
        credentials: Vec<String>,
    ) -> ClosingTurnOut {
        let answer = ServiceAnswer::new(status.map(|status| (status, body.as_slice())));
        let (progress, turn, fault) = self.0.hear_closing(answer, &known(&credentials));

        ClosingTurnOut {
            account_turn: AccountTurnOut::from((progress, turn)),
            failure: fault.map(ApiFailure::from),
        }
    }

    // Until when a sign-in brings back the account that was deleted here last.
    pub fn closed_until(&self) -> ClosedUntilTurnOut {
        let (until, turn) = self.0.closed_until();

        ClosedUntilTurnOut {
            epoch_millis: until.map(EpochMillis::millis),
            turn: TurnOut::from(&turn),
        }
    }

    // The person has read it.
    pub fn forget_closed_until(&self) -> TurnOut {
        TurnOut::from(&self.0.forget_closed_until())
    }

    // Nothing of the lane's product is shown outside the app any more.
    pub fn clear_showings(&self, lane: LaneIo, credentials: Vec<String>) -> AccountTurnOut {
        AccountTurnOut::from(self.0.clear_showings(lane.into(), &known(&credentials)))
    }

    // None where a store does not say.
    pub fn signed_in(&self) -> SignedInTurnOut {
        let (signed_in, turn) = self.0.signed_in();

        SignedInTurnOut {
            signed_in: signed_in.map(SignedInOut::from),
            turn: TurnOut::from(&turn),
        }
    }

    // None where a store does not say.
    pub fn is_backed_up(&self) -> BackedUpTurnOut {
        let (is_backed_up, turn) = self.0.is_backed_up();

        BackedUpTurnOut {
            is_backed_up,
            turn: TurnOut::from(&turn),
        }
    }

    // Asked again and again after a sign-in, until it says none.
    pub fn look_at_arrival(&self) -> ArrivalTurnOut {
        let (looked, turn) = self.0.look_at_arrival();

        ArrivalTurnOut {
            arrival: looked.map(|(rows, step)| ArrivalOut::new(&rows, &step)),
            turn: TurnOut::from(&turn),
        }
    }

    // None where a store does not say.
    pub fn needs_update(&self) -> NeedsUpdateTurnOut {
        let (needs_update, turn) = self.0.needs_update();

        NeedsUpdateTurnOut {
            needs_update,
            turn: TurnOut::from(&turn),
        }
    }
}

// Whether what was typed is the address of the account that a person deletes.
#[uniffi::export]
pub fn confirms_deletion(typed: String, email: String) -> bool {
    DeletionQuestion::is_confirmed(&typed, &email)
}

#[derive(uniffi::Record)]
#[uniffi(name = "DeletionQuestionTurn")]
pub struct DeletionQuestionTurnOut {
    pub question: Option<DeletionQuestionOut>,
    pub turn: TurnOut,
}

// What goes from this phone with the account, and no sign-in brings back.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "DeletionQuestion")]
pub struct DeletionQuestionOut {
    pub unsent: Vec<UnsentCountOut>,
    // A damaged file was set aside here, and it may hold what somebody else has not sent.
    pub has_set_aside: bool,
}

impl From<DeletionQuestion> for DeletionQuestionOut {
    fn from(question: DeletionQuestion) -> Self {
        DeletionQuestionOut {
            unsent: question.unsent().iter().map(UnsentCountOut::from).collect(),
            has_set_aside: question.has_set_aside(),
        }
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "ClosingTurn")]
pub struct ClosingTurnOut {
    pub account_turn: AccountTurnOut,
    // What there is to report of the answer.
    pub failure: Option<ApiFailure>,
}

#[derive(uniffi::Record)]
#[uniffi(name = "ClosedUntilTurn")]
pub struct ClosedUntilTurnOut {
    // None where no account was deleted here, somebody signed in since, or its person has read it.
    pub epoch_millis: Option<i64>,
    pub turn: TurnOut,
}

#[derive(uniffi::Record)]
#[uniffi(name = "BackedUpTurn")]
pub struct BackedUpTurnOut {
    // Whether the account has all that was made on this phone.
    pub is_backed_up: Option<bool>,
    pub turn: TurnOut,
}

#[derive(uniffi::Record)]
#[uniffi(name = "NeedsUpdateTurn")]
pub struct NeedsUpdateTurnOut {
    // Whether a service takes only a newer app.
    pub needs_update: Option<bool>,
    pub turn: TurnOut,
}

#[derive(uniffi::Record)]
#[uniffi(name = "ArrivalTurn")]
pub struct ArrivalTurnOut {
    pub arrival: Option<ArrivalOut>,
    pub turn: TurnOut,
}

// What a sign-in brings back, as far as it came.
#[derive(uniffi::Record)]
#[uniffi(name = "Arrival")]
pub struct ArrivalOut {
    pub rows: Vec<ArrivingOut>,
    pub step: ArrivalStepOut,
}

impl ArrivalOut {
    fn new(rows: &[Arriving], step: &ArrivalStep) -> ArrivalOut {
        ArrivalOut {
            rows: rows.iter().map(ArrivingOut::from).collect(),
            step: ArrivalStepOut::from(step),
        }
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "Arriving")]
pub struct ArrivingOut {
    pub lane: LaneIo,
    pub landed: u64,
    pub total: u64,
    pub is_whole: bool,
}

impl From<&Arriving> for ArrivingOut {
    fn from(arriving: &Arriving) -> Self {
        ArrivingOut {
            lane: Lane::serving(arriving.product()).into(),
            landed: arriving.landed(),
            total: arriving.total(),
            is_whole: arriving.is_whole(),
        }
    }
}

// Each names the room that opens first.
#[derive(uniffi::Enum)]
#[uniffi(name = "ArrivalStep")]
pub enum ArrivalStepOut {
    Waits { opening: LaneIo },
    Opens { opening: LaneIo },
    // Every room that is counted is whole.
    Whole { opening: LaneIo },
}

impl From<&ArrivalStep> for ArrivalStepOut {
    fn from(step: &ArrivalStep) -> Self {
        let lane = |product: &ProductName| Lane::serving(product).into();

        match step {
            ArrivalStep::Waits(product) => ArrivalStepOut::Waits {
                opening: lane(product),
            },
            ArrivalStep::Opens(product) => ArrivalStepOut::Opens {
                opening: lane(product),
            },
            ArrivalStep::Whole(product) => ArrivalStepOut::Whole {
                opening: lane(product),
            },
        }
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "SignedInTurn")]
pub struct SignedInTurnOut {
    pub signed_in: Option<SignedInOut>,
    pub turn: TurnOut,
}

// Who is signed in on the phone, by the name and the address that their own pages show.
#[derive(uniffi::Enum)]
#[uniffi(name = "SignedIn")]
pub enum SignedInOut {
    Nobody,
    Account {
        account: String,
        name: String,
        email: String,
    },
    // The account signs in again before anything of it goes on.
    Paused {
        account: String,
        name: String,
        email: String,
    },
}

impl From<SignedIn> for SignedInOut {
    fn from(signed_in: SignedIn) -> Self {
        match signed_in {
            SignedIn::Nobody => SignedInOut::Nobody,
            SignedIn::Account(person) => SignedInOut::Account {
                account: person.account().as_str().to_owned(),
                name: person.name().to_owned(),
                email: person.email().to_owned(),
            },
            SignedIn::Paused(person) => SignedInOut::Paused {
                account: person.account().as_str().to_owned(),
                name: person.name().to_owned(),
                email: person.email().to_owned(),
            },
        }
    }
}

// An account that has no name of one never signed in here.
pub(crate) fn known(credentials: &[String]) -> Vec<AccountId> {
    credentials.iter().filter_map(|account| AccountId::new(account).ok()).collect()
}

#[derive(uniffi::Record)]
#[uniffi(name = "AccountTurn")]
pub struct AccountTurnOut {
    pub progress: ProgressOut,
    pub turn: TurnOut,
}

impl From<(Progress, Turn)> for AccountTurnOut {
    fn from((progress, turn): (Progress, Turn)) -> Self {
        AccountTurnOut {
            progress: ProgressOut::from(progress),
            turn: TurnOut::from(&turn),
        }
    }
}

impl AccountTurnOut {
    // An account whose name the server gave in a form it never gives changes nothing.
    fn for_account(
        call: CallName,
        account: &str,
        change: impl FnOnce(AccountId) -> (Progress, Turn),
    ) -> AccountTurnOut {
        let Ok(account) = AccountId::new(account) else {
            let unread = Report::new(call, Cause::word("account.unreadable_name"));
            return AccountTurnOut::from((Progress::Failed, Turn::default().with_report(unread)));
        };

        AccountTurnOut::from(change(account))
    }
}

// How far a change of account came, and what the phone or its person does next.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "AccountProgress")]
pub enum ProgressOut {
    // Nothing is left to do.
    Rests,
    // The phone asks all of these side by side, each for so long at most, and says what came by `hear_first_hellos`.
    Greets {
        hellos: Vec<FirstHelloOut>,
        longest_millis: u64,
    },
    // The phone deletes the credential it keeps of the account, and goes on.
    Forgets {
        account: String,
    },
    // The person adds the work of `asked` to the account, discards it, or turns away. That of `joining` joins it either way.
    Asks {
        asked: Vec<CountedWorkOut>,
        joining: Vec<CountedWorkOut>,
    },
    // The services take what the stores still hold. The phone goes on after each step of a store, and stops the sending so long after the first such word.
    Sends {
        longest_millis: u64,
    },
    // The person keeps or discards what waits, or stays.
    AsksToLeave {
        unsent: Vec<UnsentCountOut>,
    },
    // The phone takes down whatever it shows of the product outside the app, and says so.
    Clears {
        lane: LaneIo,
    },
    // The sign-in stays begun, and is taken up again by `resume_account`.
    Waits {
        waiting: AccountWaiting,
    },
    // Somebody else is signed in, who signs out first by their own word.
    Taken {
        account: String,
    },
    // The phone makes the call with the session of the account and says what came by `hear_closing`, whoever stops waiting: nothing takes such a call back.
    Calls {
        account: String,
        call: Arc<DoorCall>,
    },
    // A deletion did not come to its end, and nothing of the account is touched. `resume_account` looks for the account again, as the phone does by itself where no answer came, and `begin_closing` asks anew.
    NotClosed {
        why: NotClosedOut,
        is_unanswered: bool,
    },
    // These do not open, so what they hold is not known, and nothing was changed in any.
    Shut {
        stores: Vec<StoreOnPhoneIo>,
    },
    // It is taken up again from where it stands.
    Failed,
}

impl From<Progress> for ProgressOut {
    fn from(progress: Progress) -> Self {
        let standstill = match progress {
            Progress::Stands(standstill) => standstill,
            Progress::Shut(stores) => {
                let stores = stores.into_iter().map(StoreOnPhoneIo::from).collect();
                return ProgressOut::Shut { stores };
            }
            Progress::Failed => return ProgressOut::Failed,
        };

        match standstill {
            Standstill::Rests => ProgressOut::Rests,
            Standstill::Greets(hellos) => ProgressOut::Greets {
                hellos: hellos.iter().map(FirstHelloOut::from).collect(),
                longest_millis: millis(REQUEST_TIMEOUT),
            },
            Standstill::Forgets(account) => ProgressOut::Forgets {
                account: account.as_str().to_owned(),
            },
            Standstill::Asks(question) => ProgressOut::Asks {
                asked: question.asked().iter().map(CountedWorkOut::from).collect(),
                joining: question.joining().iter().map(CountedWorkOut::from).collect(),
            },
            Standstill::Sends => ProgressOut::Sends {
                longest_millis: millis(SIGNOUT_FLUSH),
            },
            Standstill::AsksToLeave(question) => ProgressOut::AsksToLeave {
                unsent: question.unsent().iter().map(UnsentCountOut::from).collect(),
            },
            Standstill::Clears(product) => ProgressOut::Clears {
                lane: Lane::serving(&product).into(),
            },
            Standstill::Waits(waiting) => ProgressOut::Waits {
                waiting: waiting.into(),
            },
            Standstill::Taken(account) => ProgressOut::Taken {
                account: account.as_str().to_owned(),
            },
            Standstill::Calls { account, call } => ProgressOut::Calls {
                account: account.as_str().to_owned(),
                call: Arc::new(DoorCall::from(&call)),
            },
            Standstill::NotClosed(why) => ProgressOut::NotClosed {
                why: why.into(),
                is_unanswered: why.is_unanswered(),
            },
        }
    }
}

// Why an account that a person deleted is not known to be closed.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "NotClosed")]
pub enum NotClosedOut {
    // The service was reached, and cannot do it now.
    NotNow,
    NoAnswer,
    NewerAppAlone,
    // The session has ended, and the account may be closed. Signing in shows it, and brings it back.
    Unconfirmed,
}

impl From<NotClosed> for NotClosedOut {
    fn from(why: NotClosed) -> Self {
        match why {
            NotClosed::NotNow => NotClosedOut::NotNow,
            NotClosed::NoAnswer => NotClosedOut::NoAnswer,
            NotClosed::NewerAppAlone => NotClosedOut::NewerAppAlone,
            NotClosed::Unconfirmed => NotClosedOut::Unconfirmed,
        }
    }
}

fn millis(longest: Duration) -> u64 {
    u64::try_from(longest.as_millis()).unwrap_or(u64::MAX)
}

// A hello to the service of one store, as an account that is not signed in here yet.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "FirstHello")]
pub struct FirstHelloOut {
    pub lane: LaneIo,
    pub account: String,
    pub request: RequestOut,
}

impl From<&FirstHello> for FirstHelloOut {
    fn from(hello: &FirstHello) -> Self {
        let lane = Lane::serving(hello.product());

        FirstHelloOut {
            lane: lane.into(),
            account: hello.account().as_str().to_owned(),
            request: RequestOut::new(lane, &hello.request()),
        }
    }
}

// What came of one first hello, and none where no answer came whole.
#[derive(uniffi::Record)]
#[uniffi(name = "HelloAnswer")]
pub struct HelloAnswerIn {
    pub lane: LaneIo,
    pub answer: Option<TimedAnswerIn>,
}

// An answer, between the two readings of the clocks around it.
#[derive(uniffi::Record)]
#[uniffi(name = "TimedAnswer")]
pub struct TimedAnswerIn {
    pub status: u16,
    pub body: Vec<u8>,
    pub sent_at: MomentIo,
    pub came_at: MomentIo,
}

impl HelloAnswerIn {
    fn into_heard(self) -> (Lane, Option<ServerAnswer>) {
        let answer = self.answer.map(|answer| {
            let sent_at = answer.sent_at.into();
            let came_at = answer.came_at.into();
            ServerAnswer::new(answer.status, &answer.body, sent_at, came_at)
        });

        (self.lane.into(), answer)
    }
}

// What one store holds that a person made while nobody was signed in.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "CountedWork")]
pub struct CountedWorkOut {
    pub lane: LaneIo,
    // How many records it makes or changes, by the name of their type.
    pub records: HashMap<String, u64>,
    // How many texts were typed and are in no record.
    pub drafts: u64,
}

impl From<&CountedWork> for CountedWorkOut {
    fn from(work: &CountedWork) -> Self {
        let records = work.records().iter();

        CountedWorkOut {
            lane: Lane::serving(work.product()).into(),
            records: records.map(|(name, count)| (name.to_string(), *count)).collect(),
            drafts: work.drafts() as u64,
        }
    }
}

// What one store holds that its service may not have.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "UnsentCount")]
pub struct UnsentCountOut {
    pub lane: LaneIo,
    pub changes: u64,
    // How many the service refused, whose words stand nowhere else.
    pub refused: u64,
    pub drafts: u64,
}

impl From<&UnsentCount> for UnsentCountOut {
    fn from(unsent: &UnsentCount) -> Self {
        UnsentCountOut {
            lane: Lane::serving(unsent.product()).into(),
            changes: unsent.changes(),
            refused: unsent.refused(),
            drafts: unsent.drafts() as u64,
        }
    }
}

// Why a sign-in does not go on by itself.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Enum)]
pub enum AccountWaiting {
    // A service that has to be asked did not answer.
    Service,
    // One serves a newer app alone.
    Update,
    // The credential is worth nothing any more: the person signs in again.
    Credential,
}

impl From<Waiting> for AccountWaiting {
    fn from(waiting: Waiting) -> Self {
        match waiting {
            Waiting::Service => AccountWaiting::Service,
            Waiting::Update => AccountWaiting::Update,
            Waiting::Credential => AccountWaiting::Credential,
        }
    }
}

#[derive(uniffi::Enum)]
pub enum JoinChoice {
    Add,
    Discard,
}

impl From<JoinChoice> for SignInChoice {
    fn from(choice: JoinChoice) -> Self {
        match choice {
            JoinChoice::Add => SignInChoice::Add,
            JoinChoice::Discard => SignInChoice::Discard,
        }
    }
}

#[derive(uniffi::Enum)]
pub enum LeaveAnswer {
    Keep,
    Discard,
}

impl From<LeaveAnswer> for SignOutAnswer {
    fn from(answer: LeaveAnswer) -> Self {
        match answer {
            LeaveAnswer::Keep => SignOutAnswer::Keep,
            LeaveAnswer::Discard => SignOutAnswer::Discard,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    fn greeted(progress: &ProgressOut) -> Vec<(LaneIo, String, String)> {
        let ProgressOut::Greets { hellos, .. } = progress else {
            panic!("nobody is greeted: {progress:?}");
        };
        let said = hellos.iter().map(|hello| {
            (
                hello.lane,
                hello.request.path.clone(),
                hello.account.clone(),
            )
        });
        said.collect()
    }

    #[test]
    fn a_sign_in_greets_each_service_and_joins_a_phone_that_holds_nothing() {
        let folder = Folder::new("joins");
        let device = folder.device();
        let credentials = vec!["John Doe".to_owned()];

        let john = "John Doe".to_owned();
        let begun = device.begin_sign_in(john, "John", "john@example.com", credentials.clone());
        let doors = [
            (LaneIo::Roadmap, "/roadmap/v1/sync/hello"),
            (LaneIo::Journal, "/journal/v1/sync/hello"),
            (LaneIo::Gym, "/gym/v1/sync/hello"),
        ];
        let doors = doors.map(|(lane, path)| (lane, path.to_owned(), "John Doe".to_owned()));
        assert_eq!(greeted(&begun.progress), doors);

        let answers = doors.map(|(lane, _, _)| HelloAnswerIn { lane, answer: None });
        let joined =
            device.hear_first_hellos("John Doe".to_owned(), answers.into(), credentials.clone());
        assert_eq!(joined.progress, ProgressOut::Rests);

        let left = device.begin_sign_out("John Doe".to_owned(), credentials);
        let nothing = |lane| UnsentCountOut {
            lane,
            changes: 0,
            refused: 0,
            drafts: 0,
        };
        let unsent = [LaneIo::Roadmap, LaneIo::Journal, LaneIo::Gym].map(nothing).into();
        assert_eq!(left.progress, ProgressOut::AsksToLeave { unsent });
    }

    #[test]
    fn an_account_that_has_no_name_of_one_changes_nothing_and_is_told() {
        let folder = Folder::new("unnamed");
        let device = folder.device();

        let begun = device.begin_sign_in("John/Doe".to_owned(), "", "", vec![]);
        assert_eq!(begun.progress, ProgressOut::Failed);
        assert_eq!(begun.turn.reports.len(), 1);
        assert_eq!(begun.turn.reports[0].call, "account.begin_sign_in");
        assert_eq!(device.resume_account(vec![]).progress, ProgressOut::Rests);
    }
}
