use device_kit::errors::StoreError;
use sync_core::id::AccountId;
use sync_replica::account_change::answered_sign_out::AnsweredSignOut;
use sync_replica::account_change::change::{AccountChange, Question, SignOutAnswer};
use sync_replica::account_change::stores::StoreName;
use sync_replica::model::counted::Counted;

use crate::phone_stores::PhoneStores;
use crate::questions::{SignOutQuestion, UnsentCount};

// A sign-out until its answer is kept in the phone's file, as far as it came in this process. From there on the kept answer goes on by itself, in this process or in another.
#[derive(Clone, Debug)]
pub struct SigningOut {
    account: AccountId,
    // Nothing is held for an Undo any more.
    is_released: bool,
    // The phone waited for its services as long as it may.
    has_waited: bool,
    counted: Vec<(StoreName, Counted)>,
    answer: Option<SignOutAnswer>,
}

impl SigningOut {
    pub fn new(account: AccountId) -> SigningOut {
        SigningOut {
            account,
            is_released: false,
            has_waited: false,
            counted: vec![],
            answer: None,
        }
    }

    // The same person's, asked again of all there is.
    pub fn anew(&self) -> SigningOut {
        SigningOut::new(self.account.clone())
    }

    pub fn change(&self) -> AccountChange {
        let asked = self.counted.iter().map(|(store, _)| store.clone());
        let question = Question::answered(asked.collect());

        AccountChange::SignOut {
            account: self.account.clone(),
            answered: self.answer.map(|answer| (question, answer)),
        }
    }

    // What was held for an Undo goes with the rest, once.
    pub fn release(
        &mut self,
        stores: &PhoneStores<'_>,
        names: &[StoreName],
    ) -> Result<(), StoreError> {
        if self.is_released {
            return Ok(());
        }

        for name in names {
            stores.store(name).release_all()?;
        }
        self.is_released = true;
        Ok(())
    }

    // Whether a service may still take what one of the stores holds.
    pub fn is_sending(
        &self,
        stores: &PhoneStores<'_>,
        names: &[StoreName],
    ) -> Result<bool, StoreError> {
        if self.has_waited {
            return Ok(false);
        }

        for name in names {
            if stores.owes(name)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn stop_waiting(&mut self) {
        self.has_waited = true;
    }

    // The one question of all the stores, which a person is asked even where nothing would be lost.
    pub fn count(
        &mut self,
        stores: &PhoneStores<'_>,
        names: &[StoreName],
    ) -> Result<SignOutQuestion, StoreError> {
        let mut unsent = vec![];
        let mut counted = vec![];
        for name in names {
            let store = stores.store(name);
            let work = stores.unsent_work(name)?;
            unsent.push(UnsentCount::new(store.product(), &work, store.drafts()?));
            counted.push((name.clone(), work.counted().clone()));
        }

        self.counted = counted;
        self.answer = None;
        Ok(SignOutQuestion::new(unsent))
    }

    // An answer to a question that was not put is let go of.
    pub fn choose(&mut self, answer: SignOutAnswer) {
        if !self.counted.is_empty() {
            self.answer = Some(answer);
        }
    }

    // The answer with the work it is of, as it stands now; none where work came that the question did not count. What went to a service meanwhile is no longer of it.
    pub fn answered(
        &self,
        stores: &PhoneStores<'_>,
    ) -> Result<Option<AnsweredSignOut>, StoreError> {
        let Some(answer) = self.answer else {
            return Ok(None);
        };

        let mut standing = vec![];
        for (name, counted) in &self.counted {
            let found = stores.unsent_work(name)?.counted().clone();
            if !found.names().iter().all(|name| counted.names().contains(name)) {
                return Ok(None);
            }
            standing.push((name.clone(), found));
        }
        Ok(Some(AnsweredSignOut::new(
            self.account.clone(),
            answer,
            standing,
        )))
    }
}
