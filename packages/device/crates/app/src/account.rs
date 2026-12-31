use std::sync::PoisonError;

use device_account::account_desk::{AccountDesk, Standstill, Unfinished};
use device_account::arrival::{ArrivalStep, Arriving};
use device_account::person::Person;
use device_account::phone_file::PhoneFile;
use device_account::phone_stores::{PhoneStores, SignedIn};
use device_account::questions::DeletionQuestion;
use device_kit::day::EpochMillis;
use device_kit::errors::StoreError;
use device_kit::service_call::{CallFault, ServiceAnswer};
use sync_core::id::{AccountId, ProductName};
use sync_replica::account_change::change::SignOutAnswer;
use sync_replica::decisions::lifecycle::sign_in::SignInChoice;
use sync_replica::sender::server_answer::ServerAnswer;
use sync_replica_sqlite::entropy::SystemEntropy;

use crate::device::Device;
use crate::door::{Asks, Question, Unanswered};
use crate::report::{CallName, Cause, Report};
use crate::store_on_phone::StoreOnPhone;
use crate::talk::phone_at_talk::PhoneAtTalk;
use crate::turn::{Lane, Turn};

// How far a change of account came.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Progress {
    Stands(Standstill),
    // These do not open, so what they hold is not known, and nothing was changed in any.
    Shut(Vec<StoreOnPhone>),
    // A store failed on the way, or the change went round. Every store holds what it held or what was asked of it, and the change is taken up again from there.
    Failed,
}

impl Device {
    // A person signs in, whose credential the phone has just saved. The credentials are the accounts whose own the phone keeps.
    pub fn begin_sign_in(&self, person: Person, credentials: &[AccountId]) -> (Progress, Turn) {
        let call = CallName::new("account.begin_sign_in");
        self.change_account(call, credentials, |desk, _| desk.begin(person))
    }

    // What a process before this one, or a service out of reach, left undone. Whatever waits for an answer is asked again.
    pub fn resume_account(&self, credentials: &[AccountId]) -> (Progress, Turn) {
        let call = CallName::new("account.resume");
        self.change_account(call, credentials, |desk, _| desk.resume())
    }

    // The phone deleted the credential it was told to.
    pub fn go_on_with_account(&self, credentials: &[AccountId]) -> (Progress, Turn) {
        let call = CallName::new("account.go_on");
        self.change_account(call, credentials, |_, _| ())
    }

    pub fn hear_first_hellos(
        &self,
        account: &AccountId,
        answers: &[(Lane, Option<ServerAnswer>)],
        credentials: &[AccountId],
    ) -> (Progress, Turn) {
        let call = CallName::new("account.hear_first_hellos");
        let answers = answers.iter().map(|(lane, answer)| (lane.product_name(), answer.clone()));
        let answers: Vec<(ProductName, Option<ServerAnswer>)> = answers.collect();
        self.change_account(call, credentials, |desk, stores| {
            desk.welcomed(stores, account, &answers);
        })
    }

    pub fn answer_join_question(
        &self,
        choice: SignInChoice,
        credentials: &[AccountId],
    ) -> (Progress, Turn) {
        let call = CallName::new("account.answer_join_question");
        self.change_account(call, credentials, |desk, _| desk.chosen(choice))
    }

    pub fn cancel_sign_in(
        &self,
        account: AccountId,
        credentials: &[AccountId],
    ) -> (Progress, Turn) {
        let call = CallName::new("account.cancel_sign_in");
        self.change_account(call, credentials, |desk, _| desk.cancel(account))
    }

    // A person asks to leave. What the services may still take goes first, and then the person is asked.
    pub fn begin_sign_out(
        &self,
        account: AccountId,
        credentials: &[AccountId],
    ) -> (Progress, Turn) {
        let call = CallName::new("account.begin_sign_out");
        self.change_account(call, credentials, |desk, _| desk.begin_sign_out(account))
    }

    // The phone waited for the services as long as it may.
    pub fn stop_sending(&self, credentials: &[AccountId]) -> (Progress, Turn) {
        let call = CallName::new("account.stop_sending");
        self.change_account(call, credentials, |desk, _| desk.stop_sending())
    }

    // Whoever stays instead says so by `resume_account`.
    pub fn answer_sign_out(
        &self,
        answer: SignOutAnswer,
        credentials: &[AccountId],
    ) -> (Progress, Turn) {
        let call = CallName::new("account.answer_sign_out");
        self.change_account(call, credentials, |desk, _| desk.chosen_to_leave(answer))
    }

    // The person of the account deletes it. Everything of it leaves the phone once its service said that it is closed, and nothing before.
    pub fn begin_closing(&self, account: AccountId, credentials: &[AccountId]) -> (Progress, Turn) {
        let call = CallName::new("account.begin_closing");
        self.change_account(call, credentials, |desk, _| desk.begin_closing(account))
    }

    // What came of the call that a deletion waits for, with what there is to report of it.
    pub fn hear_closing(
        &self,
        answer: ServiceAnswer<'_>,
        credentials: &[AccountId],
    ) -> (Progress, Turn, Option<CallFault>) {
        let call = CallName::new("account.hear_closing");
        let mut fault = None;

        let (progress, turn) = self.change_account(call, credentials, |desk, _| {
            fault = desk.closing_answered(answer);
        });
        (progress, turn, fault)
    }

    // Until when a sign-in brings back the account that was deleted here last, or none where there is nothing to tell.
    pub fn closed_until(&self) -> (Option<EpochMillis>, Turn) {
        let desk = self.account.lock().unwrap_or_else(PoisonError::into_inner);
        let heard = desk.heard_closed();
        drop(desk);
        if heard.is_some() {
            return (heard, Turn::default());
        }

        let call = CallName::new("account.closed_until");
        let (until, turn) = self.phone.ask(call, PhoneFile::closed_until);

        (until.flatten(), turn)
    }

    // The person has read it.
    pub fn forget_closed_until(&self) -> Turn {
        let call = CallName::new("account.forget_closed_until");
        self.phone.ask(call, PhoneFile::forget_closed_until).1
    }

    // Nothing of the lane's product is shown outside the app any more.
    pub fn clear_showings(&self, lane: Lane, credentials: &[AccountId]) -> (Progress, Turn) {
        let call = CallName::new("account.clear_showings");
        self.change_account(call, credentials, |desk, _| {
            desk.cleared(lane.product_name())
        })
    }

    // Who is signed in, or none where a store does not say.
    pub fn signed_in(&self) -> (Option<SignedIn>, Turn) {
        self.read_stores(CallName::new("account.signed_in"), |stores| {
            let desk = self.account.lock().unwrap_or_else(PoisonError::into_inner);
            desk.signed_in(stores)
        })
    }

    // What goes from this phone with the account, or none where a store does not say.
    pub fn deletion_question(&self) -> (Option<DeletionQuestion>, Turn) {
        self.read_stores(CallName::new("account.deletion_question"), |stores| {
            stores.deletion_question()
        })
    }

    // Whether the account has all that was made on this phone, or none where a store does not say.
    pub fn is_backed_up(&self) -> (Option<bool>, Turn) {
        self.read_stores(CallName::new("account.is_backed_up"), |stores| {
            stores.is_backed_up()
        })
    }

    // Whether a service takes only a newer app, or none where a store does not say.
    pub fn needs_update(&self) -> (Option<bool>, Turn) {
        self.read_stores(CallName::new("account.needs_update"), |stores| {
            stores.needs_update()
        })
    }

    // What the last sign-in brings back and how far it came, or none where nothing comes or a store does not say.
    pub fn look_at_arrival(&self) -> (Option<(Vec<Arriving>, ArrivalStep)>, Turn) {
        let now = self.moment();

        let (looked, turn) = self.read_stores(CallName::new("account.look_at_arrival"), |stores| {
            let mut desk = self.account.lock().unwrap_or_else(PoisonError::into_inner);
            desk.look_at_arrival(stores, &now)
        });
        (looked.flatten(), turn)
    }

    pub(crate) fn read_stores<T>(
        &self,
        call: CallName,
        read: impl FnOnce(&PhoneStores<'_>) -> Result<T, StoreError>,
    ) -> (Option<T>, Turn) {
        let mut question = Question::new(read);

        match self.pass_stores(call, &mut question) {
            Ok(()) => (Some(question.into_answer()), Turn::default()),
            Err(told) => (None, told),
        }
    }

    // The one way under all questions of the stores.
    fn pass_stores(
        &self,
        call: CallName,
        question: &mut dyn for<'s> Asks<PhoneStores<'s>>,
    ) -> Result<(), Turn> {
        let roadmap = self.roadmap.held_open()?;
        let journal = self.journal.held_open()?;
        let gym = self.gym.held_open()?;
        let phone = self.phone.held_open()?;

        let answered = self.entry.run(call, || {
            let beside = vec![journal.store(), gym.store()];
            question.ask(&PhoneStores::new(
                &self.app_version,
                &self.place,
                &phone,
                roadmap.store(),
                beside,
            ))
        });
        match answered {
            Ok(Ok(())) => Ok(()),
            Ok(Err(error)) => Err(Unanswered::failed(call, &error).turn()),
            Err(report) => Err(Turn::default().with_report(report)),
        }
    }

    // Says a thing to the desk and lets it go on.
    fn change_account(
        &self,
        call: CallName,
        credentials: &[AccountId],
        say: impl FnOnce(&mut AccountDesk, &PhoneStores<'_>),
    ) -> (Progress, Turn) {
        self.carry_change(call, credentials, Box::new(say))
    }

    // The one way of every change. All three stores open first: one that does not is told of, and holds up the change and nothing else.
    #[expect(
        clippy::type_complexity,
        reason = "an alias would hide what is said and to whom"
    )]
    fn carry_change(
        &self,
        call: CallName,
        credentials: &[AccountId],
        say: Box<dyn FnOnce(&mut AccountDesk, &PhoneStores<'_>) + '_>,
    ) -> (Progress, Turn) {
        let roadmap = self.roadmap.held_open();
        let journal = self.journal.held_open();
        let gym = self.gym.held_open();
        let (roadmap, journal, gym) = match (roadmap, journal, gym) {
            (Ok(roadmap), Ok(journal), Ok(gym)) => (roadmap, journal, gym),
            (roadmap, journal, gym) => {
                let shut = [
                    (Lane::Roadmap, roadmap.err()),
                    (Lane::Journal, journal.err()),
                    (Lane::Gym, gym.err()),
                ];
                let shut = shut.into_iter().filter_map(|(lane, told)| Some((lane, told?)));
                let (lanes, told): (Vec<Lane>, Vec<Turn>) = shut.unzip();
                let turn = told.into_iter().fold(Turn::default(), Turn::followed_by);
                let stores = lanes.into_iter().map(StoreOnPhone::Product).collect();
                return (Progress::Shut(stores), turn);
            }
        };

        // An answered sign-out or a deletion may stand in it, so nothing goes on before it is read.
        let phone = match self.phone.held_open() {
            Ok(phone) => phone,
            Err(told) => return (Progress::Shut(vec![StoreOnPhone::Phone]), told),
        };

        let went_on = self.entry.run(call, || {
            let mut desk = self.account.lock().unwrap_or_else(PoisonError::into_inner);
            let stores = PhoneStores::new(
                &self.app_version,
                &self.place,
                &phone,
                roadmap.store(),
                vec![journal.store(), gym.store()],
            );
            say(&mut desk, &stores);

            // Whatever Coach and Talk still wrote for whoever leaves is written first, so it goes out with the rest of theirs.
            let ended = match desk.changes_hands(&stores, credentials) {
                Ok(false) => Turn::default(),
                Ok(true) | Err(_) => {
                    let mut coach = self.coach.lock().unwrap_or_else(PoisonError::into_inner);
                    let ended = coach.change_seat();
                    drop(coach);

                    let phone = PhoneAtTalk::new(self);
                    let mut talk = self.talk.lock().unwrap_or_else(PoisonError::into_inner);
                    talk.change_seat(&phone);
                    ended.followed_by(phone.into_turn())
                }
            };
            let went_on = desk.go_on(&stores, credentials);

            // A phone whose change is over knows whose events come from now on, and whose the answers about AI are.
            let seated = match &went_on {
                Ok(Standstill::Rests) => stores.signed_in().and_then(|signed_in| {
                    let account = signed_in.account();
                    let mut ai = self.ai.lock().unwrap_or_else(PoisonError::into_inner);
                    ai.seat(&phone, account)?;
                    self.forget_pass();
                    phone.events().seat(account, &SystemEntropy)
                }),
                Ok(_) | Err(_) => Ok(()),
            };
            (went_on, seated, ended, desk.take_told())
        });
        let (progress, turn) = match went_on {
            Ok((went_on, seated, ended, words)) => {
                let unseated = seated
                    .err()
                    .map(|error| Unanswered::failed(CallName::new("account.seat"), &error).turn())
                    .unwrap_or_default();
                let told = words.into_iter().fold(ended.followed_by(unseated), |turn, word| {
                    turn.with_report(Report::new(call, Cause::word(word)))
                });
                match went_on {
                    Ok(standstill) => (Progress::Stands(standstill), told),
                    Err(Unfinished::Failed(error)) => {
                        let failed = Unanswered::failed(call, &error).turn();
                        (Progress::Failed, told.followed_by(failed))
                    }
                    Err(Unfinished::GoesRound(last)) => {
                        let change = CallName::new(last.change());
                        let round = Report::new(change, Cause::word(last.step()));
                        (Progress::Failed, told.with_report(round))
                    }
                }
            }
            Err(report) => (Progress::Failed, Turn::default().with_report(report)),
        };

        // Whatever was asked of a store may have ended its holds or changed its hands, so all of it is read again.
        let stores = [
            (Lane::Roadmap, roadmap.store()),
            (Lane::Journal, journal.store()),
            (Lane::Gym, gym.store()),
        ];
        let touched = stores.into_iter().filter(|(_, store)| store.is_kicked());
        let turn = touched.fold(turn, |turn, (lane, _)| {
            turn.followed_by(Turn::written(lane))
        });
        (progress, turn)
    }
}
