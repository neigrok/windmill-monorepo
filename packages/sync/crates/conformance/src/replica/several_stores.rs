use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::{fs, io};

use sync_core::id::{AccountId, ReplicaId, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};
use sync_replica::account_change::answered_sign_out::AnsweredSignOut;
use sync_replica::account_change::change::{AccountChange, Question, SignOutAnswer};
use sync_replica::account_change::standing::StoreStanding;
use sync_replica::account_change::step::{AccountStep, Leaving, Otherwise};
use sync_replica::account_change::stores::{AccountStores, RememberedBy, StandingStore, StoreName};
use sync_replica::clock::ClockReading;
use sync_replica::model::counted::Counted;
use sync_replica::model::session::SignInAs;
use sync_replica::views::view::ViewKind;

use crate::errors::HostError;
use crate::replica::client_steps::{StepCall, StepHost, starting_actor};

// What a person answers of work made signed out, in every store alike.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignInDecision {
    Add,
    Discard,
}

// What a person says as they are asked, the first time and each time after.
#[derive(Clone, Copy, Debug)]
pub struct Person {
    signing_in: [SignInDecision; 2],
    signing_out: [SignOutAnswer; 2],
}

impl Person {
    pub fn new(signing_in: [SignInDecision; 2], signing_out: [SignOutAnswer; 2]) -> Self {
        Self {
            signing_in,
            signing_out,
        }
    }
}

// A gesture a person makes in one store while an account changes, once so many turns were taken: a `commit` step.
#[derive(Clone, Debug)]
pub struct Arrival {
    after_turns: usize,
    store: StoreName,
    commit: Json,
}

impl Arrival {
    pub fn new(after_turns: usize, store: StoreName, commit: Json) -> Self {
        Self {
            after_turns,
            store,
            commit,
        }
    }
}

// One store as a person finds it: whose it is, the titles drawn of whoever is signed in, and every title it holds, whoever's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShownStore {
    account: Option<Box<str>>,
    drawn: BTreeSet<Box<str>>,
    held: BTreeSet<Box<str>>,
}

impl ShownStore {
    pub fn account(&self) -> Option<&str> {
        self.account.as_deref()
    }

    pub fn drawn(&self) -> Vec<&str> {
        self.drawn.iter().map(Box::as_ref).collect()
    }

    pub fn held(&self) -> Vec<&str> {
        self.held.iter().map(Box::as_ref).collect()
    }
}

// How a change ended: at the step nothing follows, or cut short as its process died.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Played {
    Ended(AccountStep),
    Cut,
}

// Where a host notes what a person answered as they sign out, beside its stores and outside them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignOutNote {
    // The browser and the iPhone keep none: what a process that died left goes with Keep.
    NotKept,
    InMemory(Option<Box<str>>),
    InFile(PathBuf),
}

impl SignOutNote {
    // What it says, as it was written; none where nothing is noted.
    pub fn read(&self) -> Result<Option<Box<str>>, HostError> {
        match self {
            Self::NotKept => Ok(None),
            Self::InMemory(noted) => Ok(noted.clone()),
            Self::InFile(path) => match fs::read_to_string(path) {
                Ok(noted) => Ok(Some(noted.into())),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
                Err(_) => Err(Self::UNREAD),
            },
        }
    }

    fn write(&mut self, said: &str) -> Result<(), HostError> {
        match self {
            Self::NotKept => Ok(()),
            Self::InMemory(noted) => {
                *noted = Some(said.into());
                Ok(())
            }
            Self::InFile(path) => fs::write(path, said).map_err(|_| Self::UNREAD),
        }
    }

    fn take_away(&mut self) -> Result<(), HostError> {
        match self {
            Self::NotKept => Ok(()),
            Self::InMemory(noted) => {
                *noted = None;
                Ok(())
            }
            Self::InFile(path) => fs::remove_file(path).map_err(|_| Self::UNREAD),
        }
    }

    const UNREAD: HostError = HostError::OutcomeUnread { place: "note" };
}

// A host of several stores that changes its account by the steps the library names, each store behind a host of its own. It keeps what a real one keeps: the credentials, what a person answered as they sign out where it notes that, and while its process lives how far the question has come. It may be stopped before any turn, as a process that dies there stops.
pub struct SeveralStores<'h> {
    remembered_by: RememberedBy,
    stores: Vec<(StoreName, Box<dyn StepHost + 'h>)>,
    credentials: Vec<AccountId>,
    note: SignOutNote,
    // The notes it found and could not read, each reported by its code.
    unread_notes: usize,
    person: Person,
    arrival: Option<Arrival>,
    // The turns it takes before it dies; none where it lives.
    lives: Option<usize>,
    turns: usize,
}

impl<'h> SeveralStores<'h> {
    pub fn new(
        remembered_by: RememberedBy,
        stores: Vec<(StoreName, Box<dyn StepHost + 'h>)>,
        credentials: Vec<AccountId>,
        person: Person,
    ) -> Self {
        Self {
            remembered_by,
            stores,
            credentials,
            note: SignOutNote::NotKept,
            unread_notes: 0,
            person,
            arrival: None,
            lives: None,
            turns: 0,
        }
    }

    pub fn noting_in(self, note: SignOutNote) -> Self {
        Self { note, ..self }
    }

    pub fn dying_after(self, turns: usize) -> Self {
        Self {
            lives: Some(turns),
            ..self
        }
    }

    // The same stores with a process that lives, over what one that died left them.
    pub fn living(&mut self) -> &mut Self {
        self.lives = None;
        self
    }

    pub fn with_arrival(self, arrival: Arrival) -> Self {
        Self {
            arrival: Some(arrival),
            ..self
        }
    }

    // The turns its stores took.
    pub fn turns(&self) -> usize {
        self.turns
    }

    pub fn credentials(&self) -> &[AccountId] {
        &self.credentials
    }

    pub fn note(&self) -> &SignOutNote {
        &self.note
    }

    pub fn unread_notes(&self) -> usize {
        self.unread_notes
    }

    // What a person finds in each store, in the host's order.
    pub fn shown(&self) -> Result<Vec<ShownStore>, HostError> {
        let unread = HostError::OutcomeUnread { place: "scope" };
        let probe = ScopeRef::new("self/probe").map_err(|_| unread)?;

        let shown = self.stores.iter().map(|(_, host)| {
            let standing = parsed(&host.query(&StepCall::standing())?)?;
            let account = standing.get("account").and_then(Json::as_str);
            let drawn = parsed(&host.query(&StepCall::view(&probe, ViewKind::Drawn))?)?;
            let device = parsed(&host.query(&StepCall::device())?)?;

            Ok(ShownStore {
                account: account.map(Box::from),
                drawn: titles(&drawn),
                held: titles(&device),
            })
        });
        shown.collect()
    }

    // The device of each store as it stands, for a process that starts over it.
    pub fn devices(&self) -> Result<Vec<Json>, HostError> {
        let devices = self.stores.iter();
        devices.map(|(_, host)| parsed(&host.query(&StepCall::device())?)).collect()
    }

    // Takes one step after another until none follows. A process that starts first ends the sign-outs a page before it left open.
    pub fn play(&mut self, change: AccountChange) -> Result<Played, HostError> {
        if change == AccountChange::Resume {
            for (store, standing) in self.standings()? {
                let nothing_said = ObjectBuilder::new().object();
                let cancelled = StepCall::cancel_sign_out(&nothing_said);
                if standing.sign_out().is_some() && self.turn(&store, &cancelled)?.is_none() {
                    return Ok(Played::Cut);
                }
            }
        }
        if let AccountChange::SignIn {
            signing_in: SignInAs::Account(account),
            ..
        } = &change
        {
            self.credentials.retain(|kept| kept != account);
            self.credentials.push(account.clone());
        }

        let mut asking = Asking {
            change,
            counted: BTreeMap::new(),
            times: 0,
        };
        // A process that starts goes on with the sign-out it finds noted, as it was answered. A note that cannot be read is reported and taken away, and what it left behind goes with Keep.
        if asking.change == AccountChange::Resume
            && let Some(noted) = self.note.read()?
        {
            let noted = Json::parse(noted.as_bytes()).ok();
            match noted.as_ref().and_then(AnsweredSignOut::decode) {
                Some(answered) => asking.goes_on(&answered),
                None => {
                    self.unread_notes += 1;
                    if self.dies()? {
                        return Ok(Played::Cut);
                    }
                    self.note.take_away()?;
                }
            }
        }

        loop {
            let mut standing = self
                .standings()?
                .into_iter()
                .map(|(name, standing)| StandingStore::new(name, standing));
            let Some(seat) = standing.next() else {
                return Ok(Played::Ended(AccountStep::Done));
            };
            let stores = AccountStores::new(
                self.remembered_by,
                seat,
                standing.collect(),
                self.credentials.clone(),
            );

            let step = stores.next_step(&asking.change);
            if matches!(
                step,
                AccountStep::SignedIn(_)
                    | AccountStep::SignOutOpen(_)
                    | AccountStep::Overtaken
                    | AccountStep::Done
            ) {
                if self.note.read()?.is_some() {
                    if self.dies()? {
                        return Ok(Played::Cut);
                    }
                    self.note.take_away()?;
                }
                return Ok(Played::Ended(step));
            }
            if self.take(&step, &mut asking)?.is_none() {
                return Ok(Played::Cut);
            }
        }
    }

    fn standings(&self) -> Result<Vec<(StoreName, StoreStanding)>, HostError> {
        let standings = self.stores.iter().map(|(name, host)| {
            let standing = parsed(&host.query(&StepCall::standing())?)?;
            let unread = HostError::OutcomeUnread { place: "standing" };
            Ok((
                name.clone(),
                StoreStanding::decode(&standing).ok_or(unread)?,
            ))
        });
        standings.collect()
    }

    // A turn of a store or of the note begins, after the gesture that was to come before it. Whether the process died there instead.
    fn dies(&mut self) -> Result<bool, HostError> {
        if self.lives == Some(self.turns) {
            return Ok(true);
        }

        let due = self.arrival.take_if(|arrival| arrival.after_turns <= self.turns);
        if let Some(arrival) = due {
            let moment = ClockReading::new(5000, 1000, "first boot");
            let host = self.host(&arrival.store)?;
            let binding = parsed(&host.query(&StepCall::binding())?)?;
            let tab = starting_actor();
            let commit = StepCall::commit(&arrival.commit, &binding, tab, moment, &[], &[7; 64]);
            host.request(&commit)?;
        }

        self.turns += 1;
        Ok(false)
    }

    // One request of one store, with the replica ids it asks for; none where the process died before it.
    fn turn(&mut self, store: &StoreName, call: &StepCall) -> Result<Option<Json>, HostError> {
        if self.dies()? {
            return Ok(None);
        }
        Ok(Some(parsed(&self.host(store)?.request(call)?)?))
    }

    fn host(&mut self, store: &StoreName) -> Result<&mut Box<dyn StepHost + 'h>, HostError> {
        let host = self.stores.iter_mut().find(|(name, _)| name == store);
        let no_such_store = HostError::OutcomeUnread { place: "store" };
        host.map(|(_, host)| host).ok_or(no_such_store)
    }

    // An id no replica of the store has, for the one a turn may make.
    fn free_id(&mut self, store: &StoreName) -> Result<Vec<ReplicaId>, HostError> {
        let device = self.host(store)?.query(&StepCall::device())?;
        let mut ids = (0xc1..).map(|id: u64| format!("rp_{id:032x}"));
        let free = ids.find(|id| !device.as_str().contains(id.as_str()));
        Ok(free.and_then(|id| ReplicaId::new(&id).ok()).into_iter().collect())
    }

    // The work each of these stores holds now, as its own request counts it: whether each counts what it did as the person was last asked. None where the process died between two stores.
    fn count(
        &mut self,
        stores: &[StoreName],
        asking: &mut Asking,
    ) -> Result<Option<bool>, HostError> {
        let mut is_the_same = true;
        for store in stores {
            let call = match asking.change {
                AccountChange::SignOut { .. } => {
                    StepCall::sign_out(&self.sign_out(store)?.object(), &[])
                }
                AccountChange::Resume
                | AccountChange::SignIn { .. }
                | AccountChange::CancelSignIn { .. }
                | AccountChange::Close(_) => {
                    let holds = ObjectBuilder::new().bool("probe", true).object();
                    let ask = ObjectBuilder::new().json("holdsRecords", holds);
                    StepCall::ask_sign_in(&ask.object())
                }
            };
            let Some(answer) = self.turn(store, &call)? else {
                return Ok(None);
            };
            is_the_same &= asking.hears(store, &answer);
        }

        Ok(Some(is_the_same))
    }

    // What every request of a store's sign-out says: whose it is where a page opened it, and what it leaves to clear.
    fn sign_out(&self, store: &StoreName) -> Result<ObjectBuilder, HostError> {
        let standings = self.standings()?;
        let open = standings.iter().find(|(name, _)| name == store);
        let open = open.and_then(|(_, standing)| standing.sign_out());

        let cleanup = format!("clear {}", store.as_str());
        let said = ObjectBuilder::new().str("cleanup", &cleanup);
        Ok(match open {
            Some(open) => said.str("holder", open.holder().as_str()),
            None => said,
        })
    }

    // One step as a host takes it, and what the change is asked with after it. None where the process died in it.
    fn take(&mut self, step: &AccountStep, asking: &mut Asking) -> Result<Option<()>, HostError> {
        match step {
            AccountStep::CancelSignIn { store, turned_away } => {
                let cancelled = StepCall::cancel_sign_in(&signing_in(turned_away).object());
                Ok(self.turn(store, &cancelled)?.map(drop))
            }
            AccountStep::ForgetCredential(account) => {
                self.credentials.retain(|kept| kept != account);
                Ok(Some(()))
            }
            AccountStep::SignOut { store, leaving } => {
                let said = self.sign_out(store)?;
                let said = match leaving {
                    Leaving::Keep => said.str("choice", "keep"),
                    Leaving::Discard(_) => {
                        said.str("choice", "discard").json("counted", asking.counted(store))
                    }
                    Leaving::DiscardAll => said.str("choice", "discard"),
                };

                let ids = self.free_id(store)?;
                let Some(left) = self.turn(store, &StepCall::sign_out(&said.object(), &ids))?
                else {
                    return Ok(None);
                };
                if left.get("complete").and_then(Json::as_bool) == Some(true) {
                    return Ok(Some(()));
                }

                match leaving {
                    Leaving::Discard(Otherwise::Ask) => {
                        asking.hears(store, &left);
                        asking.answered(&self.person, &[]);
                        Ok(Some(()))
                    }
                    Leaving::Keep | Leaving::Discard(Otherwise::Keep) | Leaving::DiscardAll => {
                        let keeps = self.sign_out(store)?.str("choice", "keep").object();
                        Ok(self.turn(store, &StepCall::sign_out(&keeps, &ids))?.map(drop))
                    }
                }
            }
            AccountStep::Clear { store, owed } => {
                let token = ObjectBuilder::new().str("token", owed.token().as_str());
                Ok(self.turn(store, &StepCall::clear_cleanup(&token.object()))?.map(drop))
            }
            AccountStep::BeginSignIn { store, account } => {
                let begun = ObjectBuilder::new().str("account", account.as_str());
                Ok(self.turn(store, &StepCall::begin_sign_in(&begun.object()))?.map(drop))
            }
            AccountStep::AskSignIn { account, stores } => {
                // A start goes on with the sign-in the seat remembers.
                if asking.change == AccountChange::Resume {
                    asking.change = AccountChange::SignIn {
                        signing_in: SignInAs::Account(account.clone()),
                        question: None,
                    };
                }

                let counted = self.count(stores, asking)?;
                Ok(counted.map(|_| asking.answered(&self.person, stores)))
            }
            AccountStep::BeginSignOut(stores) => {
                for store in stores {
                    let begun = match self.remembered_by {
                        RememberedBy::EveryStore => {
                            let moment = ClockReading::new(5000, 1000, "first boot");
                            let begun = ObjectBuilder::new().str("holder", "first tab");
                            StepCall::begin_sign_out(&begun.object(), moment)
                        }
                        RememberedBy::TheSeat => StepCall::release_all(),
                    };
                    if self.turn(store, &begun)?.is_none() {
                        return Ok(None);
                    }
                }

                let counted = self.count(stores, asking)?;
                Ok(counted.map(|_| asking.answered(&self.person, stores)))
            }
            AccountStep::CheckSignIn { stores, .. } | AccountStep::CheckSignOut(stores) => {
                let Some(is_the_same) = self.count(stores, asking)? else {
                    return Ok(None);
                };
                if !is_the_same {
                    asking.answered(&self.person, stores);
                    return Ok(Some(()));
                }
                asking.stands();

                // The answer is noted before the first store leaves by it.
                let answered = asking.answered_sign_out();
                let Some(answered) = answered.filter(|_| self.note != SignOutNote::NotKept) else {
                    return Ok(Some(()));
                };
                if self.dies()? {
                    return Ok(None);
                }
                self.note.write(Canonical::new(&answered.to_json()).as_str())?;
                Ok(Some(()))
            }
            AccountStep::SignIn {
                store,
                account,
                asks,
            } => {
                let as_whom = match &asking.change {
                    AccountChange::SignIn { signing_in, .. } => signing_in.clone(),
                    AccountChange::Resume
                    | AccountChange::CancelSignIn { .. }
                    | AccountChange::SignOut { .. }
                    | AccountChange::Close(_) => SignInAs::Account(account.clone()),
                };
                let holds = ObjectBuilder::new().bool("probe", true).object();
                let mut said = signing_in(&as_whom).json("holdsRecords", holds).bool("asks", *asks);

                let counted = asking.counted(store);
                if counted.as_array().is_some_and(|counted| !counted.is_empty()) {
                    let decision =
                        match self.person.signing_in[asking.times.min(2).saturating_sub(1)] {
                            SignInDecision::Add => "add",
                            SignInDecision::Discard => "discard",
                        };
                    let decided = ObjectBuilder::new().str("probe", decision).object();
                    let counted = ObjectBuilder::new().json("probe", counted).object();
                    said = said.json("decisions", decided).json("counted", counted);
                }

                let ids = self.free_id(store)?;
                let bound = self.turn(store, &StepCall::sign_in(&said.object(), &ids))?;
                Ok(bound.map(|bound| {
                    if bound.get("complete").and_then(Json::as_bool) != Some(true) {
                        asking.hears(store, &bound);
                        asking.answered(&self.person, &[]);
                    }
                }))
            }
            AccountStep::DiscardUnsent { store, replica } => {
                let given_up = ObjectBuilder::new().str("replica", replica.as_str());
                Ok(self.turn(store, &StepCall::discard_unsent(&given_up.object()))?.map(drop))
            }
            AccountStep::EndSession { store, session } => {
                let ended = ObjectBuilder::new().str("session", session.as_str());
                Ok(self.turn(store, &StepCall::end_session(&ended.object()))?.map(drop))
            }
            AccountStep::SignedIn(_)
            | AccountStep::SignOutOpen(_)
            | AccountStep::Overtaken
            | AccountStep::Done => unreachable!("a change ends at a step that does nothing"),
        }
    }
}

// The change as it is asked now, the work each store's last question counted, and how often the person was asked.
struct Asking {
    change: AccountChange,
    counted: BTreeMap<Box<str>, Json>,
    times: usize,
}

impl Asking {
    fn counted(&self, store: &StoreName) -> Json {
        let counted = self.counted.get(store.as_str()).cloned();
        counted.unwrap_or_else(|| Json::Array(Box::new([])))
    }

    // Takes what a store's request counted, of a sign-in for its one product or of a sign-out, and says whether it is what was counted before.
    fn hears(&mut self, store: &StoreName, answer: &Json) -> bool {
        let due = answer.get("due").and_then(Json::as_array).and_then(<[Json]>::first);
        let counted = due.unwrap_or(answer).get("counted").cloned();
        let counted = counted.unwrap_or_else(|| Json::Array(Box::new([])));

        let before = self.counted.insert(store.as_str().into(), counted.clone());
        before == Some(counted)
    }

    // The person was asked once more, of these stores beside those asked of before, and answered.
    fn answered(&mut self, person: &Person, stores: &[StoreName]) {
        self.times += 1;
        let answer = person.signing_out[self.times.min(2) - 1];

        let also_asked = |question: Option<&Question>| {
            let before = question.map(Question::asked).unwrap_or_default().iter();
            let new = stores.iter().filter(|store| !question.is_some_and(|q| q.covers(store)));
            Question::answered(before.chain(new).cloned().collect())
        };
        match &mut self.change {
            AccountChange::SignIn { question, .. } => {
                *question = Some(also_asked(question.as_ref()));
            }
            AccountChange::SignOut { answered, .. } => {
                let question = answered.as_ref().map(|(question, _)| question);
                *answered = Some((also_asked(question), answer));
            }
            AccountChange::Resume
            | AccountChange::CancelSignIn { .. }
            | AccountChange::Close(_) => {}
        }
    }

    // The sign-out as a person answered it and a process before this one noted it.
    fn goes_on(&mut self, noted: &AnsweredSignOut) {
        self.change = noted.change();
        let counted = noted.counted().iter();
        self.counted =
            counted.map(|(store, work)| (store.as_str().into(), work.to_json())).collect();
    }

    // What a host notes of a sign-out whose question stands; none of any other change.
    fn answered_sign_out(&self) -> Option<AnsweredSignOut> {
        let AccountChange::SignOut {
            account,
            answered: Some((question, answer)),
        } = &self.change
        else {
            return None;
        };

        let counted = question.asked().iter();
        let counted =
            counted.map(|store| Some((store.clone(), Counted::decode(&self.counted(store))?)));
        let counted = counted.collect::<Option<Vec<(StoreName, Counted)>>>()?;
        Some(AnsweredSignOut::new(account.clone(), *answer, counted))
    }

    // Every store was read again and holds what the question counted.
    fn stands(&mut self) {
        match &mut self.change {
            AccountChange::SignIn { question, .. } => {
                *question = question.take().map(Question::standing);
            }
            AccountChange::SignOut { answered, .. } => {
                let answer = answered.take();
                *answered = answer.map(|(question, answer)| (question.standing(), answer));
            }
            AccountChange::Resume
            | AccountChange::CancelSignIn { .. }
            | AccountChange::Close(_) => {}
        }
    }
}

// Whom a sign-in is as, in the words of its step.
fn signing_in(signing_in: &SignInAs) -> ObjectBuilder {
    match signing_in {
        SignInAs::Account(account) => ObjectBuilder::new().str("account", account.as_str()),
        SignInAs::Session(session) => ObjectBuilder::new().str("session", session.as_str()),
    }
}

// The titles written anywhere in a store's words, each once and in their order.
fn titles(said: &Json) -> BTreeSet<Box<str>> {
    match said {
        Json::Object(said) => {
            let members = said.members().iter().flat_map(|(name, value)| {
                let written = value.as_array().and_then(<[Json]>::first).unwrap_or(value);
                let title = written.as_str().filter(|_| **name == *"title");
                title.map(Box::from).into_iter().chain(titles(value))
            });
            members.collect()
        }
        Json::Array(said) => said.iter().flat_map(titles).collect(),
        Json::Null | Json::Bool(_) | Json::Number(_) | Json::String(_) => BTreeSet::new(),
    }
}

fn parsed(answer: &Canonical) -> Result<Json, HostError> {
    let unread = HostError::OutcomeUnread { place: "answer" };
    Json::parse(answer.as_str().as_bytes()).map_err(|_| unread)
}
