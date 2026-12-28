use std::sync::PoisonError;

use device_account::account_desk::{AccountDesk, Standstill};
use device_account::phone_stores::PhoneStores;
use sync_core::id::{AccountId, ProductName};
use sync_replica::decisions::lifecycle::sign_in::SignInChoice;
use sync_replica::sender::server_answer::ServerAnswer;

use crate::device::Device;
use crate::door::{Synced, Unanswered};
use crate::report::CallName;
use crate::turn::{Lane, Turn};

// How far a change of account came.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Progress {
    Stands(Standstill),
    // These stores do not open, so what they hold is not known, and nothing was changed in any.
    Shut(Vec<Lane>),
    // A store failed on the way. Every store holds what it held or what was asked of it, and the change is taken up again from there.
    Failed,
}

impl Device {
    // A person signs in, whose credential the phone has just saved. The credentials are the accounts whose own the phone keeps.
    pub fn begin_sign_in(&self, account: AccountId, credentials: &[AccountId]) -> (Progress, Turn) {
        let call = CallName::new("account.begin_sign_in");
        self.change_account(call, credentials, |desk, _| desk.begin(account))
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
        answers: &[(ProductName, Option<ServerAnswer>)],
        credentials: &[AccountId],
    ) -> (Progress, Turn) {
        let call = CallName::new("account.hear_first_hellos");
        self.change_account(call, credentials, |desk, stores| {
            desk.welcomed(stores, account, answers);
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

    // Says a thing to the desk and lets it go on. All three stores open first: one that does not is told of, and holds up the change and nothing else.
    fn change_account(
        &self,
        call: CallName,
        credentials: &[AccountId],
        say: impl FnOnce(&mut AccountDesk, &PhoneStores<'_>),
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
                return (Progress::Shut(lanes), turn);
            }
        };

        let went_on = self.entry.run(call, || {
            let mut desk = self.account.lock().unwrap_or_else(PoisonError::into_inner);
            let stores = PhoneStores::new(roadmap.store(), vec![journal.store(), gym.store()]);
            say(&mut desk, &stores);
            desk.go_on(&stores, credentials)
        });
        let (progress, turn) = match went_on {
            Ok(Ok(standstill)) => (Progress::Stands(standstill), Turn::default()),
            Ok(Err(error)) => (Progress::Failed, Unanswered::failed(call, &error).turn()),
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
