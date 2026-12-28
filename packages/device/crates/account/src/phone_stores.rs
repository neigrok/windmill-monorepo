use std::collections::{BTreeMap, BTreeSet};

use device_kit::errors::StoreError;
use device_kit::store::ProductStore;
use sync_core::id::{AccountId, ProductName};
use sync_replica::account_change::standing::StoreStanding;
use sync_replica::account_change::stores::{AccountStores, RememberedBy, StandingStore, StoreName};
use sync_replica::decisions::lifecycle::sign_in::SignInAnswer;
use sync_replica::decisions::lifecycle::sign_out::SignOutChoice;
use sync_replica::lineage::signed_out_work::SignedOutWork;
use sync_replica::outcome::DecidedAnswer;
use sync_replica::queries::standing::StandingQuery;
use sync_replica_sqlite::asked::AskedRequest;
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{LentStore, ReadingFunction};

#[derive(Clone)]
struct ReadStanding;

impl ReadingFunction for ReadStanding {
    type Answer = StoreStanding;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<StoreStanding, TurnError> {
        store.read(&StandingQuery)
    }
}

// How one store binds to an account.
pub struct Joining {
    account: AccountId,
    is_known: bool,
    answers: BTreeMap<ProductName, SignInAnswer>,
    asks: bool,
}

impl Joining {
    // `is_known` says that the account holds records of the store's product, and `asks` that work the answers do not cover is asked about.
    pub fn new(
        account: AccountId,
        is_known: bool,
        answers: BTreeMap<ProductName, SignInAnswer>,
        asks: bool,
    ) -> Joining {
        Joining {
            account,
            is_known,
            answers,
            asks,
        }
    }
}

// The stores of a phone that one account holds together, by the names of their products, the seat first: it alone remembers a sign-in under way.
pub struct PhoneStores<'s> {
    seat: &'s ProductStore,
    beside: Vec<&'s ProductStore>,
}

impl<'s> PhoneStores<'s> {
    pub fn new(seat: &'s ProductStore, beside: Vec<&'s ProductStore>) -> PhoneStores<'s> {
        PhoneStores { seat, beside }
    }

    // How they stand now, with the accounts whose credential the phone keeps.
    pub fn standing(&self, credentials: &[AccountId]) -> Result<AccountStores, StoreError> {
        let standing = |store: &ProductStore| -> Result<StandingStore, StoreError> {
            let name = StoreName::new(store.product().as_str());
            let standing = store.read(ReadStanding)?.into_parts().0;
            Ok(StandingStore::new(name, standing))
        };
        let seat = standing(self.seat)?;
        let beside = self.beside.iter().map(|store| standing(store));

        Ok(AccountStores::new(
            RememberedBy::TheSeat,
            seat,
            beside.collect::<Result<Vec<StandingStore>, StoreError>>()?,
            credentials.to_vec(),
        ))
    }

    pub fn store(&self, name: &StoreName) -> &'s ProductStore {
        let mut stores = [self.seat].into_iter().chain(self.beside.iter().copied());

        match stores.find(|store| store.product().as_str() == name.as_str()) {
            Some(store) => store,
            None => unreachable!("a step names a store that was read"),
        }
    }

    // All that was made in a store while nobody was signed in, whether the account knows records of its product or not; none where nothing was.
    pub fn signed_out_work(&self, name: &StoreName) -> Result<Option<SignedOutWork>, StoreError> {
        let store = self.store(name);
        let ask = || AskedRequest::AskSignIn {
            holds_records: BTreeSet::from([store.product().clone()]),
        };

        let asked = store.change_account(ask)?;
        let Some(DecidedAnswer::SignedIn(asked)) = asked.decided().answer() else {
            unreachable!("a store that is asked of a sign-in answers so");
        };
        Ok(asked.due().first().cloned())
    }

    pub fn begin_sign_in(&self, name: &StoreName, account: &AccountId) -> Result<(), StoreError> {
        let begin = || AskedRequest::BeginSignIn(account.clone());

        self.store(name).change_account(begin).map(|_| ())
    }

    pub fn cancel_sign_in(&self, name: &StoreName, account: &AccountId) -> Result<(), StoreError> {
        let cancel = || AskedRequest::CancelSignIn(account.clone());

        self.store(name).change_account(cancel).map(|_| ())
    }

    // Whether it bound: where it did not, work came that nobody was asked about.
    pub fn sign_in(&self, name: &StoreName, joining: &Joining) -> Result<bool, StoreError> {
        let store = self.store(name);
        let known = joining.is_known.then(|| store.product().clone());
        let sign_in = || AskedRequest::SignIn {
            account: joining.account.clone(),
            holds_records: known.clone().into_iter().collect(),
            answers: joining.answers.clone(),
            asks: joining.asks,
        };

        let joined = store.change_account(sign_in)?;
        match joined.decided().answer() {
            Some(DecidedAnswer::SignedIn(joined)) => Ok(joined.is_complete()),
            Some(_) | None => unreachable!("a store that is joined to an account answers so"),
        }
    }

    // The account leaves a store, and all it made there stays under its name.
    pub fn leave_with_keep(&self, name: &StoreName) -> Result<(), StoreError> {
        let sign_out = || AskedRequest::SignOut {
            choice: Some(SignOutChoice::Keep),
            cleanup: None,
        };

        self.store(name).change_account(sign_out).map(|_| ())
    }
}
