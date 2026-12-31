use std::collections::{BTreeMap, BTreeSet};

use device_kit::errors::StoreError;
use device_kit::store::{DataPlace, ProductStore};
use device_kit::syncing::awaits::Awaits;
use sync_core::id::{AccountId, ProductName, ReplicaId, ScopeRef};
use sync_replica::account_change::standing::StoreStanding;
use sync_replica::account_change::stores::{AccountStores, RememberedBy, StandingStore, StoreName};
use sync_replica::decisions::lifecycle::sign_in::SignInAnswer;
use sync_replica::decisions::lifecycle::sign_out::SignOutChoice;
use sync_replica::errors::FrameFault;
use sync_replica::lineage::signed_out_work::SignedOutWork;
use sync_replica::lineage::unsent_work::UnsentWork;
use sync_replica::model::device_meta::CleanupToken;
use sync_replica::model::replica_meta::Binding;
use sync_replica::outcome::DecidedAnswer;
use sync_replica::queries::arguments::{ScopePart, ScopeType};
use sync_replica::queries::binding::BindingQuery;
use sync_replica::queries::kept_work::KeptWorkQuery;
use sync_replica::queries::standing::StandingQuery;
use sync_replica::store::key::Handle;
use sync_replica_sqlite::asked::AskedRequest;
use sync_replica_sqlite::entropy::{Entropy, SystemEntropy};
use sync_replica_sqlite::errors::{CallError, TurnError};
use sync_replica_sqlite::function::{LentStore, ReadingFunction};

use crate::arrival::Landed;
use crate::person::Person;
use crate::phone_file::PhoneFile;
use crate::questions::{DeletionQuestion, UnsentCount};

#[derive(Clone)]
struct ReadStanding;

impl ReadingFunction for ReadStanding {
    type Answer = StoreStanding;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<StoreStanding, TurnError> {
        store.read(&StandingQuery)
    }
}

#[derive(Clone)]
struct ReadBinding;

impl ReadingFunction for ReadBinding {
    type Answer = Option<Binding>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Option<Binding>, TurnError> {
        store.read(&BindingQuery)
    }
}

#[derive(Clone)]
struct ReadKeptWork;

impl ReadingFunction for ReadKeptWork {
    type Answer = bool;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<bool, TurnError> {
        store.read(&KeptWorkQuery)
    }
}

// How much of a product is here, by the records that its service counts.
#[derive(Clone)]
struct ReadLanded {
    product: ProductName,
}

impl ReadingFunction for ReadLanded {
    type Answer = Landed;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Landed, TurnError> {
        let registry = store.registry();
        let product = registry.product_id(self.product.as_str());
        let headline = product.and_then(|product| registry.headline_type(product));
        let Some(headline) = headline.map(|headline| headline.name().to_owned()) else {
            return Ok(Landed::default());
        };

        let scope = ScopeRef::new(&format!("self/{}", self.product.as_str()));
        let scope = scope.map_err(|_| FrameFault::shape("scope", "the product's"))?;
        let counted = ScopeType::new(registry, scope.clone(), &headline)?;
        let drawn = store.drawn(ScopePart::OneType(counted))?;
        let records = drawn.records().iter().filter(|record| record.is_visible()).count();

        Ok(Landed::new(
            u64::try_from(records).unwrap_or(u64::MAX),
            store.is_whole(&scope)?,
        ))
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

// Who is signed in on a phone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignedIn {
    Nobody,
    Account(Person),
    // The account signs in again before its stores send or take anything.
    Paused(Person),
}

impl SignedIn {
    pub fn account(&self) -> Option<&AccountId> {
        match self {
            SignedIn::Nobody => None,
            SignedIn::Account(person) | SignedIn::Paused(person) => Some(person.account()),
        }
    }

    // The account whose services answer this phone.
    pub fn served_account(&self) -> Option<&AccountId> {
        match self {
            SignedIn::Nobody | SignedIn::Paused(_) => None,
            SignedIn::Account(person) => Some(person.account()),
        }
    }
}

// The stores of a phone that one account holds together, by the names of their products, the seat first: it alone remembers a sign-in under way. The phone's own file, beside them, holds an answered sign-out or a deletion until it ends.
pub struct PhoneStores<'s> {
    app_version: &'s str,
    place: &'s DataPlace,
    phone: &'s PhoneFile,
    seat: &'s ProductStore,
    beside: Vec<&'s ProductStore>,
}

impl<'s> PhoneStores<'s> {
    pub fn new(
        app_version: &'s str,
        place: &'s DataPlace,
        phone: &'s PhoneFile,
        seat: &'s ProductStore,
        beside: Vec<&'s ProductStore>,
    ) -> PhoneStores<'s> {
        PhoneStores {
            app_version,
            place,
            phone,
            seat,
            beside,
        }
    }

    pub fn phone(&self) -> &'s PhoneFile {
        self.phone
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

    // Who the phone is signed in as. One store whose service takes the credential no more is enough to be paused.
    pub fn signed_in(&self) -> Result<SignedIn, StoreError> {
        let seat = self.seat.read(ReadStanding)?.into_parts().0;
        let Some(account) = seat.account().cloned() else {
            return Ok(SignedIn::Nobody);
        };

        let mut is_paused = seat.is_paused();
        for store in &self.beside {
            is_paused |= store.read(ReadStanding)?.into_parts().0.is_paused();
        }
        // Where the phone's file lost their name they are signed in all the same.
        let shown = self.phone.person()?.filter(|person| *person.account() == account);
        let person = shown.unwrap_or_else(|| Person::new(account, "", ""));
        Ok(match is_paused {
            true => SignedIn::Paused(person),
            false => SignedIn::Account(person),
        })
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

    // Whether any service may be asked for whoever the stores are of.
    pub fn let_ask(&self, may_ask: bool) {
        for store in [self.seat].into_iter().chain(self.beside.iter().copied()) {
            store.let_ask(may_ask);
        }
    }

    // Whether its service is still asked to take what it holds.
    pub fn owes(&self, name: &StoreName) -> Result<bool, StoreError> {
        self.store(name).owes(self.app_version)
    }

    // What a deletion of the account would cost beside what its services have. Nothing is held still for it, so what they take meanwhile is not in the next.
    pub fn deletion_question(&self) -> Result<DeletionQuestion, StoreError> {
        let mut unsent = vec![];
        let mut has_set_aside = false;
        for store in [self.seat].into_iter().chain(self.beside.iter().copied()) {
            let work = self.unsent_work(&StoreName::new(store.product().as_str()))?;
            unsent.push(UnsentCount::new(store.product(), &work, store.drafts()?));
            has_set_aside |= self.place.has_set_aside(store.product().as_str())?;
        }

        Ok(DeletionQuestion::new(unsent, has_set_aside))
    }

    // What the store holds of its account's that the service may not have.
    pub fn unsent_work(&self, name: &StoreName) -> Result<UnsentWork, StoreError> {
        let count = || AskedRequest::SignOut {
            choice: None,
            cleanup: None,
        };

        let counted = self.store(name).ask_account(count)?;
        match counted.decided().answer() {
            Some(DecidedAnswer::SignedOut(counted)) => Ok(counted.work().clone()),
            Some(_) | None => unreachable!("a store that is asked of a sign-out answers so"),
        }
    }

    // Whether the services have all that was made here. A text that is only typed is no record yet, and is not asked for.
    pub fn is_backed_up(&self) -> Result<bool, StoreError> {
        for store in [self.seat].into_iter().chain(self.beside.iter().copied()) {
            let unsent = self.unsent_work(&StoreName::new(store.product().as_str()))?;
            if unsent.queued() + unsent.refused() > 0 {
                return Ok(false);
            }
        }

        Ok(true)
    }

    // Whether an account that signed out left changes here, which are there again once it signs in.
    pub fn is_work_kept(&self) -> Result<bool, StoreError> {
        for store in [self.seat].into_iter().chain(self.beside.iter().copied()) {
            if store.read(ReadKeptWork)?.into_parts().0 {
                return Ok(true);
            }
        }

        Ok(false)
    }

    // Whether a service takes only a newer app than this one. It is asked for nothing more by this version.
    pub fn needs_update(&self) -> Result<bool, StoreError> {
        for store in [self.seat].into_iter().chain(self.beside.iter().copied()) {
            if store.awaits(self.app_version)? == Awaits::Update {
                return Ok(true);
            }
        }

        Ok(false)
    }

    pub fn landed(&self, product: &ProductName) -> Result<Landed, StoreError> {
        let read = ReadLanded {
            product: product.clone(),
        };

        Ok(self.store(&StoreName::new(product.as_str())).read(read)?.into_parts().0)
    }

    // Whether anything of a product can still come by itself.
    pub fn can_come(&self, product: &ProductName) -> Result<bool, StoreError> {
        let store = self.store(&StoreName::new(product.as_str()));

        Ok(store.awaits(self.app_version)? == Awaits::Answers)
    }

    // Whether the account left it: where it did not, the store holds other work than a Discard names. Whoever leaves owes the phone a clean-up, by a name of its own.
    pub fn sign_out(&self, name: &StoreName, choice: &SignOutChoice) -> Result<bool, StoreError> {
        let Some(drawn) = SystemEntropy.draw(16) else {
            let lacking = TurnError::LacksDraws {
                call: "signOut",
                draws: 16,
            };
            return Err(StoreError::Call(CallError::Failed(lacking)));
        };
        let token: String = drawn.iter().map(|byte| format!("{byte:02x}")).collect();
        let sign_out = || AskedRequest::SignOut {
            choice: Some(choice.clone()),
            cleanup: Some(CleanupToken::new(&token)),
        };

        let left = self.store(name).change_account(sign_out)?;
        match left.decided().answer() {
            Some(DecidedAnswer::SignedOut(left)) => Ok(left.is_complete()),
            Some(_) | None => unreachable!("a store whose account leaves answers so"),
        }
    }

    // Nothing of who left stays in the store's log, nor, once the seat is clean, in the phone's own file.
    pub fn clear(&self, name: &StoreName, token: &CleanupToken) -> Result<(), StoreError> {
        let store = self.store(name);
        store.empty_log()?;
        if store.product() == self.seat.product() {
            self.phone.forget_person()?;
        }

        let cleared = || AskedRequest::ClearCleanup(token.clone());
        store.ask_account(cleared).map(|_| ())
    }

    // A deleted account leaves the store with all of its work, whatever that is by now, and in one write: the app may never be opened again to do the rest. What was answered under its seat goes first, since nothing names the seat afterwards.
    pub fn discard_all(&self, name: &StoreName) -> Result<(), StoreError> {
        let binding = self.store(name).read(ReadBinding)?.into_parts().0;
        if let Some(binding) = binding {
            self.phone.forget_seat(binding.handle().as_str())?;
        }

        self.sign_out(name, &SignOutChoice::Discard(None)).map(|_| ())
    }

    // What a deleted account left in the store as it signed out before goes too.
    pub fn discard_unsent(&self, name: &StoreName, replica: &ReplicaId) -> Result<(), StoreError> {
        self.phone.forget_seat(Handle::new(replica).as_str())?;

        let discard = || AskedRequest::DiscardUnsent(*replica);
        self.store(name).ask_account(discard).map(|_| ())
    }

    // Whether any store was set aside on this phone, none of which is there any more.
    pub fn delete_set_aside(&self) -> Result<bool, StoreError> {
        self.place.delete_set_aside()
    }

    // Nothing that was removed stays in the log of any store.
    pub fn empty_logs(&self) -> Result<(), StoreError> {
        for store in [self.seat].into_iter().chain(self.beside.iter().copied()) {
            store.empty_log()?;
        }

        Ok(())
    }
}
