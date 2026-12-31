use std::collections::BTreeMap;
use std::mem;

use device_kit::day::EpochMillis;
use device_kit::errors::StoreError;
use device_kit::service_call::{CallFault, ServiceAnswer};
use device_kit::syncing::orders::{AskId, Question as Asking, Request, Speaker};
use sync_core::id::{AccountId, ProductName};
use sync_replica::account_change::answered_sign_out::AnsweredSignOut;
use sync_replica::account_change::change::{AccountChange, Question, SignOutAnswer};
use sync_replica::account_change::step::{AccountStep, Leaving, Otherwise};
use sync_replica::account_change::stores::StoreName;
use sync_replica::clock::ClockReading;
use sync_replica::decisions::lifecycle::sign_in::{SignInAnswer, SignInChoice};
use sync_replica::decisions::lifecycle::sign_out::SignOutChoice;
use sync_replica::lineage::signed_out_work::SignedOutWork;
use sync_replica::model::session::SignInAs;
use sync_replica::sender::server_answer::ServerAnswer;
use sync_replica_sqlite::entropy::Entropy;

use crate::account_call::AccountCall;
use crate::arrival::{Arrival, ArrivalStep, Arriving};
use crate::closing::{Closing, ClosingStep, KeptClosing, NotClosed};
use crate::person::Person;
use crate::phone_file::KeptSignOut;
use crate::phone_stores::{Joining, PhoneStores, SignedIn};
use crate::questions::{CountedWork, JoinQuestion, SignOutQuestion};
use crate::restore_key::{
    KeyChallenge, KeyDuty, KeyMaking, KeyNote, KeyTask, RestoreDoor, RestoreEnd, RestoreStep,
    Restored,
};
use crate::signing_out::SigningOut;
use crate::welcome::{Waiting, Welcome};

// A hello to the service of one product, as an account that is not signed in yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FirstHello {
    product: ProductName,
    account: AccountId,
    schema: u64,
}

impl FirstHello {
    pub fn new(product: ProductName, account: AccountId, schema: u64) -> FirstHello {
        FirstHello {
            product,
            account,
            schema,
        }
    }

    pub fn product(&self) -> &ProductName {
        &self.product
    }

    pub fn account(&self) -> &AccountId {
        &self.account
    }

    pub fn request(&self) -> Request {
        let speaker = Speaker::Account(self.account.clone());

        Request::new(AskId::new(0), Asking::Hello, speaker, self.schema)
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
    // The services take what the stores still hold. The phone goes on after each step of theirs, and by `stop_sending` once it waited `SIGNOUT_FLUSH` since the first such word.
    Sends,
    // The person says whether they leave and what becomes of it, by `chosen_to_leave`, or stays, by `resume`.
    AsksToLeave(SignOutQuestion),
    // The phone takes down whatever it shows of a product outside the app, and says so by `cleared`.
    Clears(ProductName),
    // The sign-in stays begun, and `resume` takes it up again.
    Waits(Waiting),
    // Somebody else is signed in, who signs out first by their own word.
    Taken(AccountId),
    // The phone makes the call with the session of the account, or with none where it keeps none, and says what came of it by `closing_answered`. Nothing takes such a call back, so its answer is waited for.
    Calls {
        account: AccountId,
        call: AccountCall,
    },
    // Nobody deleted anything here, and no service is asked for the account until that is known. `resume` looks for it again, and `begin_closing` is the person's own new word.
    NotClosed(NotClosed),
}

// Why a change came to no standstill. It is taken up again from where it is.
#[derive(Clone, Debug, PartialEq)]
pub enum Unfinished {
    Failed(StoreError),
    // Its steps lead to one another, and it would go on for ever.
    GoesRound(TakenStep),
}

impl From<StoreError> for Unfinished {
    fn from(error: StoreError) -> Self {
        Unfinished::Failed(error)
    }
}

// A step that a change took, by words of ours alone: which change, and what kind of step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TakenStep {
    change: &'static str,
    step: &'static str,
}

impl TakenStep {
    fn new(change: &'static str, step: &'static str) -> TakenStep {
        TakenStep { change, step }
    }

    pub fn change(&self) -> &'static str {
        self.change
    }

    pub fn step(&self) -> &'static str {
        self.step
    }
}

// A sign-in as far as it came in this process. None of it is on the disk, so whoever comes back to one that was cut short is asked again, and no answer to a question outlives the process it was given in.
#[derive(Clone, Debug)]
struct SigningIn {
    account: AccountId,
    // None where an earlier process began it, which kept who it is.
    person: Option<Person>,
    welcomes: BTreeMap<ProductName, Welcome>,
    // The work of each store the question was put for, as it was counted then.
    asked: Vec<(StoreName, SignedOutWork)>,
    choice: Option<SignInChoice>,
    question: Option<Question>,
}

impl SigningIn {
    fn new(account: AccountId, person: Option<Person>) -> SigningIn {
        SigningIn {
            account,
            person,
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
    SignOut(SigningOut),
    Close(Closing),
}

impl Wish {
    fn name(&self) -> &'static str {
        match self {
            Wish::Resume => "account.resume",
            Wish::SignIn(_) => "account.sign_in",
            Wish::Cancel(_) => "account.cancel_sign_in",
            Wish::SignOut(_) => "account.sign_out",
            Wish::Close(_) => "account.close",
        }
    }

    fn change(&self) -> AccountChange {
        match self {
            // Until its service closed the account, its stores stand as they are.
            Wish::Resume | Wish::Close(_) => AccountChange::Resume,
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
            Wish::SignOut(signing_out) => signing_out.change(),
        }
    }
}

// What the phone's file says is to be done whatever is wished, since it cannot be asked of anybody again.
enum Kept {
    SignOut(AnsweredSignOut),
    // The account is closed at its service.
    Closed(AccountId),
}

impl Kept {
    fn name(&self) -> &'static str {
        match self {
            Kept::SignOut(_) => "account.sign_out",
            Kept::Closed(_) => "account.close",
        }
    }

    fn change(&self) -> AccountChange {
        match self {
            Kept::SignOut(answered) => answered.change(),
            Kept::Closed(account) => AccountChange::Close(account.clone()),
        }
    }
}

// Where a phone's one change of account at a time is made. It says each next step from what the stores hold, so a process that died anywhere goes on by the same steps. A sign-out that was answered and an account that was closed go before whatever is wished, as the phone's file keeps them.
#[derive(Debug, Default)]
pub struct AccountDesk {
    wish: Wish,
    // What the last sign-in brings back, for as long as it comes.
    arrival: Option<Arrival>,
    // The product whose showings the phone took down.
    cleared: Option<ProductName>,
    // Whose deletion its service was asked of without a session, and did not confirm. It is not asked so again.
    unconfirmed: Option<AccountId>,
    // What went wrong and held up nothing.
    told: Vec<&'static str>,
    last_step: TakenStep,
}

impl AccountDesk {
    // What stands still for nothing after so many steps goes round. An honest change takes a third of them at most, and one that took more would not be locked in: every step is on the disk, so the next try goes on from there. They are few, for each start pays for them again.
    pub const MOST_STEPS: usize = 100;

    pub fn new() -> AccountDesk {
        AccountDesk::default()
    }

    // A person signs in, whose credential the phone has just saved.
    pub fn begin(&mut self, person: Person) {
        let account = person.account().clone();

        self.wish = Wish::SignIn(SigningIn::new(account, Some(person)));
        self.arrival = None;
    }

    // Asked as the app starts, and where a sign-in waited. Whatever was answered before is asked again, but no service says a second time that it closed an account: where the disk did not take that, it is kept now.
    pub fn resume(&mut self) {
        if self.heard_closed().is_none() {
            self.wish = Wish::Resume;
        }
    }

    // Until when an account can be brought back that its service closed, while the disk does not hold that yet.
    pub fn heard_closed(&self) -> Option<EpochMillis> {
        match &self.wish {
            Wish::Close(closing) => match closing.step() {
                ClosingStep::ClosedUntil(until) => Some(until),
                ClosingStep::Looks
                | ClosingStep::Closes
                | ClosingStep::Open
                | ClosingStep::Unknown(_) => None,
            },
            Wish::Resume | Wish::SignIn(_) | Wish::Cancel(_) | Wish::SignOut(_) => None,
        }
    }

    // Who is signed in. Whoever deleted an account whose session has ended signs in again before anything of it goes on, as one whom a service refused.
    pub fn signed_in(&self, stores: &PhoneStores<'_>) -> Result<SignedIn, StoreError> {
        let signed_in = stores.signed_in()?;
        let Wish::Close(closing) = &self.wish else {
            return Ok(signed_in);
        };

        let is_unconfirmed = closing.step() == ClosingStep::Unknown(NotClosed::Unconfirmed);
        Ok(match signed_in {
            SignedIn::Account(person)
                if is_unconfirmed && person.account() == closing.account() =>
            {
                SignedIn::Paused(person)
            }
            SignedIn::Nobody | SignedIn::Account(_) | SignedIn::Paused(_) => signed_in,
        })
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
            Wish::SignIn(_)
            | Wish::Resume
            | Wish::Cancel(_)
            | Wish::SignOut(_)
            | Wish::Close(_) => {}
        }
    }

    // The person turns away from a sign-in. One that is over is not undone by it.
    pub fn cancel(&mut self, account: AccountId) {
        self.wish = Wish::Cancel(account);
    }

    // A person asks to leave. Nothing changes hands before they are asked and answer.
    pub fn begin_sign_out(&mut self, account: AccountId) {
        self.arrival = None;
        self.wish = Wish::SignOut(SigningOut::new(account));
    }

    // The phone waited for its services long enough.
    pub fn stop_sending(&mut self) {
        match &mut self.wish {
            Wish::SignOut(signing_out) => signing_out.stop_waiting(),
            Wish::SignIn(_) | Wish::Resume | Wish::Cancel(_) | Wish::Close(_) => {}
        }
    }

    pub fn chosen_to_leave(&mut self, answer: SignOutAnswer) {
        match &mut self.wish {
            Wish::SignOut(signing_out) => signing_out.choose(answer),
            Wish::SignIn(_) | Wish::Resume | Wish::Cancel(_) | Wish::Close(_) => {}
        }
    }

    // The person of the account deletes it. Nothing of it is touched before its service said that it is closed, and one that it did close is not asked for again.
    pub fn begin_closing(&mut self, account: AccountId) {
        self.arrival = None;
        if self.heard_closed().is_none() {
            self.wish = Wish::Close(Closing::new(account));
        }
    }

    // What came of the call that a deletion waits for, and what there is to report of it. Where nothing waits it is let go of.
    pub fn closing_answered(&mut self, answer: ServiceAnswer<'_>) -> Option<CallFault> {
        let Wish::Close(closing) = &mut self.wish else {
            return None;
        };

        let fault = closing.hear(answer);
        let is_unconfirmed = closing.step() == ClosingStep::Unknown(NotClosed::Unconfirmed);
        if is_unconfirmed && !closing.has_session() {
            self.unconfirmed = Some(closing.account().clone());
        }
        fault
    }

    pub fn cleared(&mut self, product: ProductName) {
        self.cleared = Some(product);
    }

    // How much of what a sign-in brings back is here by now, none where nothing comes or all of it was told of.
    pub fn look_at_arrival(
        &mut self,
        stores: &PhoneStores<'_>,
        now: &ClockReading,
    ) -> Result<Option<(Vec<Arriving>, ArrivalStep)>, StoreError> {
        let Some(arrival) = &mut self.arrival else {
            return Ok(None);
        };

        let mut landed = BTreeMap::new();
        for product in arrival.counted() {
            landed.insert(product.clone(), stores.landed(product)?);
        }
        arrival.land(landed, now.clone());

        let can_come = stores.can_come(arrival.opening())?;
        let step = arrival.step(can_come, now);
        let rows = arrival.rows();
        let is_over = match &step {
            ArrivalStep::Waits(_) => false,
            ArrivalStep::Opens(_) => !can_come || rows.is_empty(),
            ArrivalStep::Whole(_) => true,
        };
        if is_over {
            self.arrival = None;
        }
        Ok(Some((rows, step)))
    }

    // What there is to report that no answer says, once.
    pub fn take_told(&mut self) -> Vec<&'static str> {
        mem::take(&mut self.told)
    }

    // Whether what goes on next takes the stores from one person to another, or begins to.
    pub fn changes_hands(
        &self,
        stores: &PhoneStores<'_>,
        credentials: &[AccountId],
    ) -> Result<bool, StoreError> {
        match stores.phone().closing()? {
            KeptClosing::Asked(_) | KeptClosing::Closed(_) => return Ok(true),
            KeptClosing::Nothing | KeptClosing::Unreadable => {}
        }
        match stores.phone().answered_sign_out()? {
            KeptSignOut::Answered(_) => return Ok(true),
            KeptSignOut::Nothing | KeptSignOut::Unreadable => {}
        }
        if let Wish::Close(_) = &self.wish {
            return Ok(true);
        }

        Ok(
            match stores.standing(credentials)?.next_step(&self.wish.change()) {
                AccountStep::CancelSignIn { .. }
                | AccountStep::SignOut { .. }
                | AccountStep::BeginSignIn { .. }
                | AccountStep::AskSignIn { .. }
                | AccountStep::CheckSignIn { .. }
                | AccountStep::SignIn { .. }
                | AccountStep::BeginSignOut(_)
                | AccountStep::CheckSignOut(_) => true,
                AccountStep::ForgetCredential(_)
                | AccountStep::Clear { .. }
                | AccountStep::DiscardUnsent { .. }
                | AccountStep::EndSession { .. }
                | AccountStep::SignedIn(_)
                | AccountStep::SignOutOpen(_)
                | AccountStep::Overtaken
                | AccountStep::Done => false,
            },
        )
    }

    // What there is to do about the phone's key while the account is at rest, or none. A key that is begun is noted first: Google's services put it in the place of the one before, so a phone that dies then has none that is kept.
    pub fn key_task(
        &self,
        stores: &PhoneStores<'_>,
        credentials: &[AccountId],
        entropy: &dyn Entropy,
    ) -> Result<Option<KeyTask>, StoreError> {
        match self.key_duty(stores, credentials)? {
            KeyDuty::Rests => Ok(None),
            KeyDuty::Makes(account) => {
                let challenge = KeyChallenge::drawn(entropy)?;
                stores.phone().keep_key_note(&KeyNote::Begun(challenge.clone()))?;
                Ok(Some(KeyTask::Makes(KeyMaking::new(account, challenge))))
            }
            KeyDuty::Opens(account) => {
                let own = KeyChallenge::drawn(entropy)?;
                Ok(Some(KeyTask::Opens(RestoreDoor::new(account, &own))))
            }
            KeyDuty::LetsGo => Ok(Some(KeyTask::LetsGo)),
        }
    }

    // What comes of a door that is at its end. Whoever signed in by hand meanwhile has a session, or is about to. A key that was refused is noted, so no start tries it again.
    pub fn end_restore(
        &self,
        stores: &PhoneStores<'_>,
        credentials: &[AccountId],
        door: &RestoreDoor,
    ) -> Result<Restored, StoreError> {
        let awaited = KeyDuty::Opens(door.account().clone());
        if self.key_duty(stores, credentials)? != awaited {
            return Ok(door.unwanted());
        }

        match door.step() {
            RestoreStep::Over(RestoreEnd::Opened(session)) => {
                Ok(Restored::SignsIn(session.clone()))
            }
            RestoreStep::Over(RestoreEnd::Refused) => {
                stores.phone().keep_key_note(&KeyNote::Loose)?;
                Ok(Restored::Nothing)
            }
            RestoreStep::LooksForKey { .. }
            | RestoreStep::AsksChallenge
            | RestoreStep::Signs { .. }
            | RestoreStep::SendsSignature(_)
            | RestoreStep::Over(RestoreEnd::Nothing) => Ok(Restored::Nothing),
        }
    }

    // Google's services hold no key of the phone any more. One that was begun since is another.
    pub fn key_let_go(
        &self,
        stores: &PhoneStores<'_>,
        credentials: &[AccountId],
    ) -> Result<(), StoreError> {
        if self.key_duty(stores, credentials)? != KeyDuty::LetsGo {
            return Ok(());
        }

        stores.phone().keep_key_note(&KeyNote::Nothing)
    }

    // Every step until one is not the stores' to take.
    pub fn go_on(
        &mut self,
        stores: &PhoneStores<'_>,
        credentials: &[AccountId],
    ) -> Result<Standstill, Unfinished> {
        for _ in 0..AccountDesk::MOST_STEPS {
            if let Some(standstill) = self.step(stores, credentials)? {
                return Ok(standstill);
            }
        }

        Err(Unfinished::GoesRound(self.last_step))
    }

    // The next step, or what the change stands still for. The credentials are the accounts whose own the phone keeps.
    pub fn step(
        &mut self,
        stores: &PhoneStores<'_>,
        credentials: &[AccountId],
    ) -> Result<Option<Standstill>, StoreError> {
        // On a phone where no session has been, one that is saved is of a sign-in that no store heard of as the process died. It is taken up, so whoever ends that session finds the phone signed out.
        if let Wish::Resume = &self.wish
            && stores.phone().key_note()? == KeyNote::CameAlong
            && let Some(account) = stores.signed_in()?.account()
            && credentials.contains(account)
        {
            self.wish = Wish::SignIn(SigningIn::new(account.clone(), None));
        }

        // Who signs in is told of no deletion any more: it may be the account they bring back. No key that is here was kept beside their session.
        if let Wish::SignIn(_) = &self.wish {
            stores.phone().forget_closed_until()?;
            stores.phone().keep_key_note(&KeyNote::Loose)?;
        }

        let Some(kept) = self.kept(stores, credentials)? else {
            if let Wish::Close(closing) = &self.wish {
                let closing = closing.clone();
                self.last_step = TakenStep::new(self.wish.name(), "account.goes_round.close");
                return self.close(&closing, stores, credentials);
            }

            let step = stores.standing(credentials)?.next_step(&self.wish.change());
            self.last_step = TakenStep::new(self.wish.name(), AccountDesk::word(&step));
            if let Some(may_ask) = AccountDesk::may_ask(&step) {
                stores.let_ask(may_ask);
            }
            return self.take(step, stores, None);
        };

        // The seat leaves first, and the stores after it are the account's still: nothing of theirs goes out against what was said.
        stores.let_ask(false);

        // Somebody may sign in meanwhile, whose credential was just saved and is no stray one.
        let signing_in = match &self.wish {
            Wish::SignIn(signing_in) => Some(&signing_in.account),
            Wish::Resume | Wish::Cancel(_) | Wish::SignOut(_) | Wish::Close(_) => None,
        };
        let known = credentials.iter().filter(|kept| Some(*kept) != signing_in);
        let known: Vec<AccountId> = known.cloned().collect();
        let step = stores.standing(&known)?.next_step(&kept.change());
        self.last_step = TakenStep::new(kept.name(), AccountDesk::word(&step));
        self.take(step, stores, Some(&kept))
    }

    // Nothing while the account changes.
    fn key_duty(
        &self,
        stores: &PhoneStores<'_>,
        credentials: &[AccountId],
    ) -> Result<KeyDuty, StoreError> {
        if self.changes_hands(stores, credentials)? {
            return Ok(KeyDuty::Rests);
        }

        let signed_in = stores.signed_in()?;
        let has_session =
            signed_in.served_account().is_some_and(|account| credentials.contains(account));
        Ok(stores.phone().key_note()?.duty(signed_in.account(), has_session))
    }

    // What goes before the wish. What cannot be read is told once and gone by no more.
    fn kept(
        &mut self,
        stores: &PhoneStores<'_>,
        credentials: &[AccountId],
    ) -> Result<Option<Kept>, StoreError> {
        match stores.phone().closing()? {
            KeptClosing::Nothing => {}
            KeptClosing::Asked(account) => self.look_for(account, stores, credentials)?,
            KeptClosing::Closed(account) => return Ok(Some(Kept::Closed(account))),
            KeptClosing::Unreadable => {
                stores.phone().forget_closing()?;
                self.told.push("account.unreadable_closing");
            }
        }

        match stores.phone().answered_sign_out()? {
            KeptSignOut::Nothing => Ok(None),
            KeptSignOut::Answered(answered) => Ok(Some(Kept::SignOut(answered))),
            KeptSignOut::Unreadable => {
                stores.phone().forget_answered_sign_out()?;
                self.told.push("account.unreadable_answer");
                Ok(None)
            }
        }
    }

    // A deletion that was asked for, of which nobody knows what came, is looked into where nothing else is wished. It is over where its account left the phone, and where its person signs in again, which brings the account back.
    fn look_for(
        &mut self,
        account: AccountId,
        stores: &PhoneStores<'_>,
        credentials: &[AccountId],
    ) -> Result<(), StoreError> {
        let is_back = match &self.wish {
            Wish::SignIn(signing_in) => signing_in.account == account,
            Wish::Resume | Wish::Cancel(_) | Wish::SignOut(_) | Wish::Close(_) => false,
        };
        if is_back || stores.signed_in()?.account() != Some(&account) {
            return stores.phone().forget_closing();
        }

        if let Wish::Resume = &self.wish {
            let has_session = credentials.contains(&account);
            let is_unconfirmed = self.unconfirmed.as_ref() == Some(&account);
            self.wish = Wish::Close(match has_session {
                true => Closing::found(account),
                false if is_unconfirmed => Closing::unconfirmed(account),
                false => Closing::found_without_session(account),
            });
        }
        Ok(())
    }

    // The next step of a deletion until its service closed the account. No store of the account is asked or changed meanwhile, and the phone's file says so before its service is asked.
    fn close(
        &mut self,
        closing: &Closing,
        stores: &PhoneStores<'_>,
        credentials: &[AccountId],
    ) -> Result<Option<Standstill>, StoreError> {
        let account = closing.account();
        if stores.signed_in()?.account() != Some(account) {
            self.wish = Wish::Resume;
            return Ok(None);
        }

        stores.let_ask(false);
        if let Some(call) = closing.call() {
            if closing.has_session() && !credentials.contains(account) {
                self.wish = Wish::Close(Closing::unconfirmed(account.clone()));
                return Ok(None);
            }
            if stores.phone().closing()? != KeptClosing::Asked(account.clone()) {
                stores.phone().keep_asked_closing(account)?;
                return Ok(None);
            }

            let account = account.clone();
            return Ok(Some(Standstill::Calls { account, call }));
        }

        match closing.step() {
            ClosingStep::ClosedUntil(until) => {
                stores.phone().keep_closed(account, until)?;
                self.wish = Wish::Resume;
                Ok(None)
            }
            ClosingStep::Open => {
                stores.phone().forget_closing()?;
                self.wish = Wish::Resume;
                Ok(None)
            }
            ClosingStep::Unknown(why) => Ok(Some(Standstill::NotClosed(why))),
            ClosingStep::Looks | ClosingStep::Closes => {
                unreachable!("each of the two waits for a call")
            }
        }
    }

    // Whether the services may be asked while the step is taken. None may for an account that is let go of, be it one that a person has just turned away from, nor while its unsent work is counted: `BeginSignOut` tells itself when that begins.
    fn may_ask(step: &AccountStep) -> Option<bool> {
        match step {
            AccountStep::CancelSignIn { .. }
            | AccountStep::ForgetCredential(_)
            | AccountStep::SignOut { .. }
            | AccountStep::CheckSignOut(_) => Some(false),
            AccountStep::BeginSignOut(_) => None,
            AccountStep::Clear { .. }
            | AccountStep::BeginSignIn { .. }
            | AccountStep::AskSignIn { .. }
            | AccountStep::CheckSignIn { .. }
            | AccountStep::SignIn { .. }
            | AccountStep::DiscardUnsent { .. }
            | AccountStep::EndSession { .. }
            | AccountStep::SignedIn(_)
            | AccountStep::SignOutOpen(_)
            | AccountStep::Overtaken
            | AccountStep::Done => Some(true),
        }
    }

    // The word a report has for a change that went round and took such a step last.
    fn word(step: &AccountStep) -> &'static str {
        match step {
            AccountStep::CancelSignIn { .. } => "account.goes_round.cancel_sign_in",
            AccountStep::ForgetCredential(_) => "account.goes_round.forget_credential",
            AccountStep::SignOut { .. } => "account.goes_round.sign_out",
            AccountStep::Clear { .. } => "account.goes_round.clear",
            AccountStep::BeginSignIn { .. } => "account.goes_round.begin_sign_in",
            AccountStep::AskSignIn { .. } => "account.goes_round.ask_sign_in",
            AccountStep::CheckSignIn { .. } => "account.goes_round.check_sign_in",
            AccountStep::SignIn { .. } => "account.goes_round.sign_in",
            AccountStep::BeginSignOut(_) => "account.goes_round.begin_sign_out",
            AccountStep::CheckSignOut(_) => "account.goes_round.check_sign_out",
            AccountStep::DiscardUnsent { .. } => "account.goes_round.discard_unsent",
            AccountStep::EndSession { .. } => "account.goes_round.end_session",
            AccountStep::SignedIn(_) => "account.goes_round.signed_in",
            AccountStep::SignOutOpen(_) => "account.goes_round.sign_out_open",
            AccountStep::Overtaken => "account.goes_round.overtaken",
            AccountStep::Done => "account.goes_round.done",
        }
    }

    fn take(
        &mut self,
        step: AccountStep,
        stores: &PhoneStores<'_>,
        kept: Option<&Kept>,
    ) -> Result<Option<Standstill>, StoreError> {
        match step {
            // How they are shown stands before any store knows them, so nobody is ever signed in and shown by no name.
            AccountStep::BeginSignIn { store, account } => {
                if let Some(person) = &self.signing_in(account.clone()).person {
                    stores.phone().keep_person(person)?;
                }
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
                stores.sign_out(&store, &SignOutChoice::Keep)?;
                Ok(None)
            }
            AccountStep::SignOut {
                store,
                leaving: Leaving::Discard(otherwise),
            } => {
                let Some(Kept::SignOut(answered)) = kept else {
                    unreachable!("a Discard is kept before the first store leaves");
                };
                self.discard(stores, &store, otherwise, answered)?;
                Ok(None)
            }
            AccountStep::SignOut {
                store,
                leaving: Leaving::DiscardAll,
            } => {
                stores.discard_all(&store)?;
                Ok(None)
            }
            AccountStep::DiscardUnsent { store, replica } => {
                stores.discard_unsent(&store, &replica)?;
                Ok(None)
            }
            AccountStep::BeginSignOut(names) => {
                let signing_out = self.signing_out();
                signing_out.release(stores, &names)?;
                let is_sending = signing_out.is_sending(stores, &names)?;
                stores.let_ask(is_sending);
                if is_sending {
                    return Ok(Some(Standstill::Sends));
                }

                let question = signing_out.count(stores, &names)?;
                Ok(Some(Standstill::AsksToLeave(question)))
            }
            AccountStep::CheckSignOut(_) => {
                let signing_out = self.signing_out();
                let Some(answered) = signing_out.answered(stores)? else {
                    *signing_out = signing_out.anew();
                    return Ok(None);
                };

                stores.phone().keep_answered_sign_out(&answered)?;
                self.resume();
                Ok(None)
            }
            AccountStep::Clear { store, owed } => {
                let product = stores.store(&store).product();
                if self.cleared.take().as_ref() != Some(product) {
                    return Ok(Some(Standstill::Clears(product.clone())));
                }
                stores.clear(&store, owed.token())?;
                Ok(None)
            }
            AccountStep::ForgetCredential(account) => {
                // One that nothing explains is of a sign-in that was cut short, which may have brought a deleted account back.
                if kept.is_none() {
                    stores.phone().forget_closed_until()?;
                }
                Ok(Some(Standstill::Forgets(account)))
            }
            AccountStep::SignedIn(account) => {
                self.resume();
                Ok(Some(Standstill::Taken(account)))
            }
            AccountStep::Done => match kept {
                // Only now may somebody sign in, who could be signed out by an answer that was given before.
                Some(Kept::SignOut(_)) => {
                    stores.phone().forget_answered_sign_out()?;
                    Ok(None)
                }
                // What was set aside goes once no store holds the account. The deletion stands in the phone's file until nothing of it is left to do.
                Some(Kept::Closed(_)) => {
                    if stores.delete_set_aside()? {
                        return Ok(None);
                    }

                    stores.empty_logs()?;
                    stores.phone().forget_closing()?;
                    Ok(None)
                }
                None => {
                    match &self.wish {
                        Wish::SignIn(signing_in) => {
                            self.arrival = Arrival::new(&signing_in.welcomes);
                        }
                        Wish::Resume | Wish::Cancel(_) | Wish::SignOut(_) | Wish::Close(_) => {}
                    }
                    stores.phone().show_only(stores.signed_in()?.account())?;
                    self.resume();
                    Ok(Some(Standstill::Rests))
                }
            },
            AccountStep::CancelSignIn {
                turned_away: SignInAs::Session(_),
                ..
            }
            | AccountStep::EndSession { .. }
            | AccountStep::SignOutOpen(_)
            | AccountStep::Overtaken => unreachable!("a phone's stores are of no session"),
        }
    }

    // One store's work goes with its account, where it is the work the question counted. As long as the seat holds the account every store is looked at first, and what came since is asked about; after that it stays under the account's name.
    fn discard(
        &mut self,
        stores: &PhoneStores<'_>,
        name: &StoreName,
        otherwise: Otherwise,
        answered: &AnsweredSignOut,
    ) -> Result<(), StoreError> {
        let mut stands = true;
        match otherwise {
            Otherwise::Ask => {
                for (store, counted) in answered.counted() {
                    stands &= stores.unsent_work(store)?.counted() == counted;
                }
            }
            Otherwise::Keep => {}
        }

        let mut counted = answered.counted().iter().filter(|(store, _)| store == name);
        let counted = counted.next().map(|(_, counted)| counted.clone());
        let Some(counted) = counted else {
            unreachable!("a Discard is of a store that was asked about");
        };
        if stands && stores.sign_out(name, &SignOutChoice::Discard(Some(counted)))? {
            return Ok(());
        }

        match otherwise {
            Otherwise::Ask => {
                stores.phone().forget_answered_sign_out()?;
                self.wish = Wish::SignOut(SigningOut::new(answered.account().clone()));
            }
            Otherwise::Keep => {
                stores.sign_out(name, &SignOutChoice::Keep)?;
            }
        }
        Ok(())
    }

    fn signing_out(&mut self) -> &mut SigningOut {
        match &mut self.wish {
            Wish::SignOut(signing_out) => signing_out,
            Wish::Resume | Wish::SignIn(_) | Wish::Cancel(_) | Wish::Close(_) => {
                unreachable!("an account leaves by a person's word alone")
            }
        }
    }

    // The sign-in a step is of: the one under way, or the one that an earlier process began.
    fn signing_in(&mut self, account: AccountId) -> &mut SigningIn {
        let is_under_way = match &self.wish {
            Wish::SignIn(signing_in) => signing_in.account == account,
            Wish::Resume | Wish::Cancel(_) | Wish::SignOut(_) | Wish::Close(_) => false,
        };
        if !is_under_way {
            self.wish = Wish::SignIn(SigningIn::new(account, None));
            self.arrival = None;
        }

        match &mut self.wish {
            Wish::SignIn(signing_in) => signing_in,
            Wish::Resume | Wish::Cancel(_) | Wish::SignOut(_) | Wish::Close(_) => {
                unreachable!("a sign-in was begun above")
            }
        }
    }
}
