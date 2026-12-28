use std::collections::BTreeMap;

use device_kit::errors::StoreError;
use device_kit::syncing::orders::{AskId, Question as Asking, Request};
use sync_core::id::{AccountId, ProductName};
use sync_replica::account_change::change::{AccountChange, Question};
use sync_replica::account_change::step::{AccountStep, Leaving};
use sync_replica::account_change::stores::StoreName;
use sync_replica::decisions::lifecycle::sign_in::{SignInAnswer, SignInChoice};
use sync_replica::lineage::signed_out_work::SignedOutWork;
use sync_replica::model::session::SignInAs;
use sync_replica::sender::server_answer::ServerAnswer;

use crate::join_question::{CountedWork, JoinQuestion};
use crate::phone_stores::{Joining, PhoneStores};
use crate::welcome::{Waiting, Welcome};

// A hello to the service of one product, as an account that is not signed in yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FirstHello {
    product: ProductName,
    request: Request,
}

impl FirstHello {
    pub fn new(product: ProductName, account: AccountId, schema: u64) -> FirstHello {
        let request = Request::new(AskId::new(0), Asking::Hello, account, schema);

        FirstHello { product, request }
    }

    pub fn product(&self) -> &ProductName {
        &self.product
    }

    pub fn request(&self) -> &Request {
        &self.request
    }
}

// What the stores cannot give themselves, and a change of account waits for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standstill {
    // Nothing is left to do.
    Rests,
    // The phone asks all of these side by side, and `welcomed` hears what came.
    Greets(Vec<FirstHello>),
    // The phone deletes the credential it keeps of the account, and goes on.
    Forgets(AccountId),
    // The person says what becomes of it, by `chosen`, or turns away.
    Asks(JoinQuestion),
    // The sign-in stays begun, and `resume` takes it up again.
    Waits(Waiting),
    // Somebody else is signed in, who signs out first by their own word.
    Taken(AccountId),
}

// A sign-in as far as it came in this process. None of it is on the disk, so whoever comes back to one that was cut short is asked again, and no answer to a question outlives the process it was given in.
#[derive(Clone, Debug)]
struct SigningIn {
    account: AccountId,
    welcomes: BTreeMap<ProductName, Welcome>,
    // The work of each store the question was put for, as it was counted then.
    asked: Vec<(StoreName, SignedOutWork)>,
    choice: Option<SignInChoice>,
    question: Option<Question>,
}

impl SigningIn {
    fn new(account: AccountId) -> SigningIn {
        SigningIn {
            account,
            welcomes: BTreeMap::new(),
            asked: vec![],
            choice: None,
            question: None,
        }
    }

    // Asked again of all there is: what was answered was an answer to something else.
    fn unanswered(&mut self) {
        self.asked = vec![];
        self.choice = None;
        self.question = None;
    }

    fn holds(&self, product: &ProductName) -> bool {
        self.welcomes.get(product).is_none_or(|welcome| welcome.holds(product))
    }

    // The work of a store that its account is asked about.
    fn work(
        &self,
        stores: &PhoneStores<'_>,
        name: &StoreName,
    ) -> Result<Option<SignedOutWork>, StoreError> {
        let work = stores.signed_out_work(name)?;

        Ok(work.filter(|work| self.holds(work.product())))
    }

    // Every store is asked what the sign-in would cost or bring it, once its service said what the account holds.
    fn ask(
        &mut self,
        stores: &PhoneStores<'_>,
        names: &[StoreName],
    ) -> Result<Option<Standstill>, StoreError> {
        let unheard = names.iter().map(|name| stores.store(name));
        let unheard = unheard.filter(|store| !self.welcomes.contains_key(store.product()));
        let hellos = unheard.map(|store| {
            let schema = store.registry().version();
            FirstHello::new(store.product().clone(), self.account.clone(), schema)
        });
        let hellos: Vec<FirstHello> = hellos.collect();
        if !hellos.is_empty() {
            return Ok(Some(Standstill::Greets(hellos)));
        }

        let refused = Welcome::Unknown(Waiting::Credential);
        if self.welcomes.values().any(|welcome| *welcome == refused) {
            return Ok(Some(Standstill::Waits(Waiting::Credential)));
        }

        let mut asked = vec![];
        let mut counted = vec![];
        let mut joining = vec![];
        for name in names {
            let store = stores.store(name);
            let Some(work) = stores.signed_out_work(name)? else {
                continue;
            };
            if let Some(Welcome::Unknown(waiting)) = self.welcomes.get(store.product()) {
                return Ok(Some(Standstill::Waits(*waiting)));
            }

            let count = CountedWork::new(&work, store.drafts()?);
            if !self.holds(store.product()) {
                joining.push(count);
                continue;
            }
            counted.push(count);
            asked.push((name.clone(), work));
        }

        self.question = Some(Question::answered(names.to_vec()));
        if asked.is_empty() {
            return Ok(None);
        }
        self.asked = asked;
        Ok(Some(Standstill::Asks(JoinQuestion::new(counted, joining))))
    }

    // Whether what was counted is what is there still. What came since is asked about with the rest.
    fn check(&mut self, stores: &PhoneStores<'_>, names: &[StoreName]) -> Result<(), StoreError> {
        let mut found = vec![];
        for name in names {
            if let Some(work) = self.work(stores, name)? {
                found.push((name.clone(), work));
            }
        }

        if found != self.asked {
            self.unanswered();
            return Ok(());
        }
        self.question = self.question.take().map(Question::standing);
        Ok(())
    }

    // One store binds, with what was said of the work that was counted in it.
    fn join(
        &mut self,
        stores: &PhoneStores<'_>,
        name: &StoreName,
        asks: bool,
    ) -> Result<(), StoreError> {
        let asked = self.asked.iter().filter(|(store, _)| store == name);
        let answers = asked.filter_map(|(_, work)| {
            let answer = SignInAnswer::new(self.choice?, Some(work.counted().clone()));
            Some((work.product().clone(), answer))
        });
        let is_known = self.holds(stores.store(name).product());
        let joining = Joining::new(self.account.clone(), is_known, answers.collect(), asks);

        if !stores.sign_in(name, &joining)? {
            self.unanswered();
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default)]
enum Wish {
    // What was begun before goes on.
    #[default]
    Resume,
    SignIn(SigningIn),
    Cancel(AccountId),
}

impl Wish {
    fn change(&self) -> AccountChange {
        match self {
            Wish::Resume => AccountChange::Resume,
            Wish::SignIn(signing_in) => {
                let is_answered = signing_in.asked.is_empty() || signing_in.choice.is_some();
                let question = signing_in.question.clone().filter(|_| is_answered);
                AccountChange::SignIn {
                    signing_in: SignInAs::Account(signing_in.account.clone()),
                    question,
                }
            }
            Wish::Cancel(account) => AccountChange::CancelSignIn {
                turned_away: SignInAs::Account(account.clone()),
                asked: vec![],
            },
        }
    }
}

// Where a phone's one change of account at a time is made. It says each next step from what the stores hold, so a process that died anywhere goes on by the same steps.
#[derive(Debug, Default)]
pub struct AccountDesk {
    wish: Wish,
}

impl AccountDesk {
    pub fn new() -> AccountDesk {
        AccountDesk::default()
    }

    // A person signs in, whose credential the phone has just saved.
    pub fn begin(&mut self, account: AccountId) {
        self.wish = Wish::SignIn(SigningIn::new(account));
    }

    // Asked as the app starts, and where a sign-in waited. Whatever was answered before is asked again.
    pub fn resume(&mut self) {
        self.wish = Wish::Resume;
    }

    // What came of the hellos to the services, none of one that brought no answer. A word to an account that no longer signs in is let go of.
    pub fn welcomed(
        &mut self,
        stores: &PhoneStores<'_>,
        account: &AccountId,
        answers: &[(ProductName, Option<ServerAnswer>)],
    ) {
        let Wish::SignIn(signing_in) = &mut self.wish else {
            return;
        };
        if signing_in.account != *account {
            return;
        }

        for (product, answer) in answers {
            let name = StoreName::new(product.as_str());
            let registry = stores.store(&name).registry();
            let welcome = Welcome::new(answer.as_ref(), account, registry);
            signing_in.welcomes.insert(product.clone(), welcome);
        }
    }

    // What the person said to the question, which is let go of where no question stands.
    pub fn chosen(&mut self, choice: SignInChoice) {
        match &mut self.wish {
            Wish::SignIn(signing_in) if !signing_in.asked.is_empty() => {
                signing_in.choice = Some(choice);
            }
            Wish::SignIn(_) | Wish::Resume | Wish::Cancel(_) => {}
        }
    }

    // The person turns away from a sign-in. One that is over is not undone by it.
    pub fn cancel(&mut self, account: AccountId) {
        self.wish = Wish::Cancel(account);
    }

    // Every step until one is not the stores' to take.
    pub fn go_on(
        &mut self,
        stores: &PhoneStores<'_>,
        credentials: &[AccountId],
    ) -> Result<Standstill, StoreError> {
        loop {
            if let Some(standstill) = self.step(stores, credentials)? {
                return Ok(standstill);
            }
        }
    }

    // The next step, or what the change stands still for. The credentials are the accounts whose own the phone keeps.
    pub fn step(
        &mut self,
        stores: &PhoneStores<'_>,
        credentials: &[AccountId],
    ) -> Result<Option<Standstill>, StoreError> {
        let step = stores.standing(credentials)?.next_step(&self.wish.change());

        match step {
            AccountStep::BeginSignIn { store, account } => {
                stores.begin_sign_in(&store, &account)?;
                Ok(None)
            }
            AccountStep::AskSignIn {
                account,
                stores: names,
            } => {
                let standstill = self.signing_in(account).ask(stores, &names)?;
                if let Some(Standstill::Waits(_)) = &standstill {
                    self.resume();
                }
                Ok(standstill)
            }
            AccountStep::CheckSignIn {
                account,
                stores: names,
            } => {
                self.signing_in(account).check(stores, &names)?;
                Ok(None)
            }
            AccountStep::SignIn {
                store,
                account,
                asks,
            } => {
                self.signing_in(account).join(stores, &store, asks)?;
                Ok(None)
            }
            AccountStep::CancelSignIn {
                store,
                turned_away: SignInAs::Account(account),
            } => {
                stores.cancel_sign_in(&store, &account)?;
                Ok(None)
            }
            AccountStep::SignOut {
                store,
                leaving: Leaving::Keep,
            } => {
                stores.leave_with_keep(&store)?;
                Ok(None)
            }
            AccountStep::ForgetCredential(account) => Ok(Some(Standstill::Forgets(account))),
            AccountStep::SignedIn(account) => {
                self.resume();
                Ok(Some(Standstill::Taken(account)))
            }
            AccountStep::Done => {
                self.resume();
                Ok(Some(Standstill::Rests))
            }
            AccountStep::SignOut {
                leaving: Leaving::Discard(_) | Leaving::DiscardAll,
                ..
            }
            | AccountStep::Clear { .. }
            | AccountStep::BeginSignOut(_)
            | AccountStep::CheckSignOut(_)
            | AccountStep::DiscardUnsent { .. }
            | AccountStep::SignOutOpen(_) => {
                unreachable!("no account leaves this phone by its own word yet")
            }
            AccountStep::CancelSignIn {
                turned_away: SignInAs::Session(_),
                ..
            }
            | AccountStep::EndSession { .. }
            | AccountStep::Overtaken => unreachable!("a phone's sign-in is by no session"),
        }
    }

    // The sign-in a step is of: the one under way, or the one that an earlier process began.
    fn signing_in(&mut self, account: AccountId) -> &mut SigningIn {
        let is_under_way = match &self.wish {
            Wish::SignIn(signing_in) => signing_in.account == account,
            Wish::Resume | Wish::Cancel(_) => false,
        };
        if !is_under_way {
            self.begin(account);
        }

        match &mut self.wish {
            Wish::SignIn(signing_in) => signing_in,
            Wish::Resume | Wish::Cancel(_) => unreachable!("a sign-in was begun above"),
        }
    }
}
