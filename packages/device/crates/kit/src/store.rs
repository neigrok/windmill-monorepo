use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use sync_core::declarations::registry::Registry;
use sync_core::id::{ProductName, ScopeRef};
use sync_core::json::Json;
use sync_replica::clock::ClockReading;
use sync_replica::decisions::dismiss::Dismiss;
use sync_replica::errors::FrameFault;
use sync_replica::hooks::questions::Hook;
use sync_replica::instance::open::OpenScope;
use sync_replica::instance::presence::Presence;
use sync_replica::model::device_meta::ForkGuard;
use sync_replica::model::notice::ReadNotice;
use sync_replica::model::replica_meta::Binding;
use sync_replica::puller::pull_answer::PullAnswer;
use sync_replica::queries::binding::BindingQuery;
use sync_replica::queries::device_rows::{DeviceRowsPart, DeviceRowsQuery};
use sync_replica::queries::due::Silence;
use sync_replica::replica::Replica;
use sync_replica::sender::server_answer::ServerAnswer;
use sync_replica_sqlite::asked::AskedRequest;
use sync_replica_sqlite::engine::Engine;
use sync_replica_sqlite::entropy::SystemEntropy;
use sync_replica_sqlite::errors::{CallError, Stop, TurnError};
use sync_replica_sqlite::file::StoreFile;
use sync_replica_sqlite::function::{
    Drafted, LentStore, ReadingFunction, WritePlan, WritingDesk, WritingFunction,
};
use sync_replica_sqlite::watch::Settled;

use crate::errors::StoreError;
use crate::own_rows::{OwnRows, StoreHooks};
use crate::syncing::awaits::Awaits;
use crate::syncing::orders::{AskId, Heard, Stepped};
use crate::syncing::store_sync::{Now, ReadCaughtUp, ReadDue, StoreSync};
use crate::turn_log::LoggedEngine;
use crate::watch::{Observed, Watch, Written};

// The two folders of the app a phone gives it: the one its backup copies, and the one no backup holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataPlace {
    backed_up: PathBuf,
    left_out: PathBuf,
}

impl DataPlace {
    pub fn new(backed_up: &Path, left_out: &Path) -> DataPlace {
        DataPlace {
            backed_up: backed_up.to_owned(),
            left_out: left_out.to_owned(),
        }
    }

    // Each store lies in a folder of its own, with all that SQLite keeps beside it, so one rename takes it away whole.
    fn folder(&self, product: &str) -> PathBuf {
        self.backed_up.join("stores").join(product)
    }

    pub fn store(&self, product: &str) -> PathBuf {
        self.folder(product).join(format!("{product}.db"))
    }

    // The same path, once its folder is there.
    pub fn made_store(&self, product: &str) -> Result<PathBuf, StoreError> {
        let made = fs::create_dir_all(self.folder(product));
        made.map_err(|error| StoreError::Folder(error.kind()))?;

        Ok(self.store(product))
    }

    // Takes a store that nothing holds open to where no backup copies it and no build looks for it, and the next opening makes another in its place. The guard goes first: beside a new store it would pass that one for a restored one, and an old store that lacks it is only named anew. A process that dies on the way leaves the old store whole or none.
    pub fn set_aside(&self, product: &str) -> Result<(), StoreError> {
        let aside = self.left_out.join("set_aside");
        let moved = || -> io::Result<()> {
            fs::create_dir_all(&aside)?;
            match fs::remove_file(self.guard(product)) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
            File::open(&self.left_out)?.sync_all()?;

            let mut count = 1;
            while aside.join(format!("{product}-{count}")).exists() {
                count += 1;
            }
            fs::rename(
                self.folder(product),
                aside.join(format!("{product}-{count}")),
            )?;

            File::open(&aside)?.sync_all()?;
            File::open(self.backed_up.join("stores"))?.sync_all()
        };

        moved().map_err(|error| StoreError::Folder(error.kind()))
    }

    // Whether a store of the product was set aside here. They are counted from one, and all of them go together.
    pub fn has_set_aside(&self, product: &str) -> Result<bool, StoreError> {
        let first = self.left_out.join("set_aside").join(format!("{product}-1"));

        first.try_exists().map_err(|error| StoreError::Folder(error.kind()))
    }

    // Deletes every store that was set aside, whoever's work it holds: a file that does not open names nobody. It says whether there was any.
    pub fn delete_set_aside(&self) -> Result<bool, StoreError> {
        let deleted = || -> io::Result<bool> {
            match fs::remove_dir_all(self.left_out.join("set_aside")) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
                Err(error) => return Err(error),
            }

            File::open(&self.left_out)?.sync_all()?;
            Ok(true)
        };

        deleted().map_err(|error| StoreError::Folder(error.kind()))
    }

    // A store that was restored finds no copy of its guard here, or another's, and so knows itself for a copy.
    pub fn guard(&self, product: &str) -> PathBuf {
        self.left_out.join(format!("{product}.guard"))
    }
}

// The copy of a store's fork guard that is kept outside every backup.
pub struct GuardFile {
    path: PathBuf,
}

impl GuardFile {
    pub fn new(path: PathBuf) -> GuardFile {
        GuardFile { path }
    }

    // None where there is no file. One that is there and cannot be read is a fault, which may pass; one whose bytes are no text is another's guard, and the store names itself anew, which loses nothing.
    pub fn read(&self) -> Result<Option<ForkGuard>, StoreError> {
        match fs::read(&self.path) {
            Ok(bytes) => Ok(Some(ForkGuard::new(&String::from_utf8_lossy(&bytes)))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(StoreError::Guard(error.kind())),
        }
    }

    // Whole or not at all, and on the disk once it answers.
    pub fn write(&self, guard: &ForkGuard) -> Result<(), StoreError> {
        let unfinished = self.path.with_extension("guard.new");
        let written = || -> io::Result<()> {
            let mut file = File::create(&unfinished)?;
            file.write_all(guard.as_str().as_bytes())?;
            file.sync_all()?;
            fs::rename(&unfinished, &self.path)?;

            match self.path.parent() {
                Some(folder) => File::open(folder)?.sync_all(),
                None => Ok(()),
            }
        };

        written().map_err(|error| StoreError::Guard(error.kind()))
    }
}

// All that one product's store is opened by, each time it is.
struct Opening {
    store: PathBuf,
    guard: GuardFile,
    registry: Registry,
    product: ProductName,
    rows: Arc<dyn OwnRows>,
    presence: Presence,
}

impl Opening {
    // A guard that the start made is kept once the start is written: a process that dies between the two names its store anew at the next start and loses nothing.
    fn open(&self) -> Result<LoggedEngine, StoreError> {
        let guard = self.guard.read()?;

        let (engine, started) = Engine::new(
            StoreFile::new(&self.store),
            Replica::new(self.registry.clone()),
            Box::new(SystemEntropy),
            self.presence,
            guard,
        )
        .map_err(StoreError::Start)?;
        if let Some(guard) = started.next().keep_guard() {
            self.guard.write(guard)?;
        }

        let hooks = StoreHooks::new(self.product.clone(), self.rows.clone());
        let engine = engine
            .with_products(Box::new(hooks))
            .map_err(|fault| StoreError::Start(CallError::Failed(fault.into())))?;
        Ok(LoggedEngine::new(engine))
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

// How many texts were typed on this phone and are in no record yet.
#[derive(Clone)]
struct CountDrafts {
    product: ProductName,
    rows: Arc<dyn OwnRows>,
}

impl ReadingFunction for CountDrafts {
    type Answer = usize;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<usize, TurnError> {
        let scope = ScopeRef::new(&format!("self/{}", self.product.as_str()));
        let scope = scope.map_err(|_| FrameFault::shape("scope", "the product's own"))?;

        let mut drafts = 0;
        for kind in self.rows.kinds(Hook::PendingRows) {
            let part = DeviceRowsPart::Kind((*kind).into());
            let rows = store.read(&DeviceRowsQuery::new(store.registry(), &scope, part)?)?;
            let texts = rows.iter().map(|row| self.rows.drafts(row.row_key(), row.value()));
            drafts += texts.sum::<usize>();
        }
        Ok(drafts)
    }
}

// A function and what it answered last: a call that is made again runs it again.
struct Repeatable<F, A> {
    function: F,
    answer: Option<A>,
}

impl<F, A> Repeatable<F, A> {
    fn new(function: F) -> Repeatable<F, A> {
        Repeatable {
            function,
            answer: None,
        }
    }

    fn into_answer(self) -> A {
        match self.answer {
            Some(answer) => answer,
            None => unreachable!("a call that ended well has run its function"),
        }
    }
}

// What the store and its engine know of a function. It is the same for each of them, so the library holds one way through the two and not one for each function.
trait Reads {
    fn read(&mut self, store: &mut LentStore<'_, '_>) -> Result<(), TurnError>;
}

// Whether a function or an act: what it answers stays with it.
pub trait Drafting {
    // Asked anew where the call is made again, and what it answers is of the last time.
    fn draft(&mut self, desk: &mut WritingDesk<'_, '_>) -> Result<Drafted<()>, TurnError>;
}

impl<F: ReadingFunction + Clone> Reads for Repeatable<F, F::Answer> {
    fn read(&mut self, store: &mut LentStore<'_, '_>) -> Result<(), TurnError> {
        self.answer = Some(self.function.clone().run(store)?);
        Ok(())
    }
}

impl<F: WritingFunction + Clone> Drafting for Repeatable<F, F::Answer> {
    fn draft(&mut self, desk: &mut WritingDesk<'_, '_>) -> Result<Drafted<()>, TurnError> {
        let (answer, drafted) = self.function.clone().run(desk)?.parted();

        self.answer = Some(answer);
        Ok(drafted)
    }
}

impl ReadingFunction for &mut (dyn Reads + '_) {
    type Answer = ();

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<(), TurnError> {
        self.read(store)
    }
}

impl WritingFunction for &mut (dyn Drafting + '_) {
    type Answer = ();

    fn run(self, desk: &mut WritingDesk<'_, '_>) -> Result<Drafted<()>, TurnError> {
        self.draft(desk)
    }
}

// One product's store on a phone: its engine, started, with the copy of its guard kept.
pub struct ProductStore {
    opening: Opening,
    // Locked for a moment, or while the store is opened again, and never through a call.
    engine: Mutex<Arc<LoggedEngine>>,
    // Locked through each step and each change of account, so none falls between what a step reads and what it does.
    syncing: Mutex<StoreSync>,
}

impl ProductStore {
    // Opens the product's store, or makes it where there is none, by the registry's own text.
    pub fn new(
        place: &DataPlace,
        product: &str,
        registry: &str,
        presence: Presence,
        rows: Arc<dyn OwnRows>,
    ) -> Result<ProductStore, StoreError> {
        let product = ProductName::new(product).map_err(|_| {
            let fault = FrameFault::shape("product", "the name of a product");
            StoreError::Start(CallError::Failed(fault.into()))
        })?;
        let registry = Json::parse(registry.as_bytes()).map_err(StoreError::RegistryText)?;
        let registry = Registry::load(&registry).map_err(StoreError::Registry)?;
        let opening = Opening {
            store: place.made_store(product.as_str())?,
            guard: GuardFile::new(place.guard(product.as_str())),
            registry,
            product,
            rows,
            presence,
        };

        let engine = Mutex::new(Arc::new(opening.open()?));
        let syncing = Mutex::new(StoreSync::new(opening.registry.version()));
        Ok(ProductStore {
            opening,
            engine,
            syncing,
        })
    }

    pub fn product(&self) -> &ProductName {
        &self.opening.product
    }

    pub fn registry(&self) -> &Registry {
        &self.opening.registry
    }

    // How many texts a person typed that no record holds yet. A question that may cost them names this many, whichever way the account goes.
    pub fn drafts(&self) -> Result<usize, StoreError> {
        let count = CountDrafts {
            product: self.opening.product.clone(),
            rows: self.opening.rows.clone(),
        };

        Ok(self.read(count)?.into_parts().0)
    }

    pub fn read<F: ReadingFunction + Clone>(
        &self,
        function: F,
    ) -> Result<Observed<F::Answer>, StoreError> {
        let mut repeatable = Repeatable::new(function);
        let observed = self.read_through(&mut repeatable)?;

        Ok(observed.with_answer(repeatable.into_answer()))
    }

    // Whose it is at this moment.
    pub fn binding(&self) -> Result<Option<Binding>, StoreError> {
        Ok(self.read(ReadBinding)?.into_parts().0)
    }

    // Whether what was read may be another by now. Any doubt says that it may, so what it calls current is.
    pub fn outdates(&self, watch: &Watch) -> bool {
        let engine = self.engine().clone();

        watch.is_outdated(&engine)
    }

    // No turn tells of a write whose end is not known, so after one everything shown of the store is to be asked again.
    pub fn write<F: WritingFunction + Clone>(
        &self,
        plan: WritePlan,
        function: F,
    ) -> Result<Written<F::Answer>, StoreError> {
        let mut repeatable = Repeatable::new(function);
        let written = self.write_through(&plan, &mut repeatable)?;

        Ok(written.with_answer(repeatable.into_answer()))
    }

    fn read_through(&self, reads: &mut dyn Reads) -> Result<Observed<()>, StoreError> {
        self.call(|engine| {
            let observed = engine.read_through(&mut *reads)?;
            Ok(Observed::new(engine, observed))
        })
    }

    // The same of whatever drafts, which is asked for its own answer afterwards.
    pub fn write_through(
        &self,
        plan: &WritePlan,
        writes: &mut dyn Drafting,
    ) -> Result<Written<()>, StoreError> {
        let written = self.call(|engine| {
            let written = engine.write_through(plan.clone(), &mut *writes)?;
            Ok(Written::new(written))
        })?;

        if written.decided().is_some() {
            self.syncing().kick();
        }
        Ok(written)
    }

    // One change of whose the store is, or a word on that. The request is asked for anew each time the call is made again.
    pub fn change_account(&self, asked: impl Fn() -> AskedRequest) -> Result<Settled, StoreError> {
        self.call(|engine| {
            let mut syncing = self.syncing();

            let settled = engine.decide(asked())?;
            syncing.change_account();
            Ok(settled)
        })
    }

    // A word on the account that changes nobody's hands, so what is out goes on.
    pub fn ask_account(&self, asked: impl Fn() -> AskedRequest) -> Result<Settled, StoreError> {
        self.call(|engine| {
            let _syncing = self.syncing();

            engine.decide(asked())
        })
    }

    // What somebody else shows is here from now on, until whoever opened it lets go of it.
    pub fn follow(&self, scope: &OpenScope) -> Result<(), StoreError> {
        self.call(|engine| self.syncing().follow(engine, scope))
    }

    pub fn let_go_of(&self, scope: &OpenScope) -> Result<(), StoreError> {
        self.call(|engine| self.syncing().let_go(engine, scope))
    }

    // What was held for an Undo is held no longer, and goes with the rest.
    pub fn release_all(&self) -> Result<(), StoreError> {
        self.call(|engine| {
            let mut syncing = self.syncing();

            engine.decide(AskedRequest::ReleaseAll)?;
            syncing.kick();
            Ok(())
        })
    }

    // What its account refused is told no more, by itself and not as something else is written. One that is gone already is let go of as well, and what came to one since it was read is told on.
    pub fn let_go(&self, refusals: &[ReadNotice]) -> Result<Settled, StoreError> {
        let dismiss = Dismiss::new(refusals.to_vec())
            .map_err(|fault| StoreError::Call(CallError::Failed(fault.into())))?;

        self.call(|engine| engine.decide(AskedRequest::Dismiss(dismiss.clone())))
    }

    // Whether it holds anything that its service is asked to take and has not answered. One whose credential fails, or whose service refuses this app, asks nothing.
    pub fn owes(&self, app_version: &str) -> Result<bool, StoreError> {
        let due = self.read(ReadDue::new(app_version))?;

        Ok(due.into_parts().0.owes())
    }

    // Leaves nothing in the store's log of what was removed from it.
    pub fn empty_log(&self) -> Result<(), StoreError> {
        let emptied = self.engine().clone().empty_log();

        Ok(emptied?)
    }

    // Whether its service may be asked for anything. A new process may ask, until it is told otherwise.
    pub fn let_ask(&self, may_ask: bool) {
        self.syncing().let_ask(may_ask);
    }

    // Whether it was written, or told of something, since the last step looked at what there is to send.
    pub fn is_kicked(&self) -> bool {
        self.syncing().is_kicked()
    }

    // Whether a call let go of what it could not read, which the next step tells of and asks for anew.
    pub fn has_forgotten(&self) -> bool {
        self.syncing().has_forgotten()
    }

    // What the rest of it waits for, where not all of it is here.
    pub fn awaits(&self, app_version: &str) -> Result<Awaits, StoreError> {
        let due = self.read(ReadDue::new(app_version))?.into_parts().0;

        Ok(self.syncing().awaits(&due))
    }

    // What the rest of a scope waits for, as somebody is told who waits for it before the screen: none once all of it came since the app was opened. A service that left the last request without an answer is out of reach, whatever the phone says of its network.
    pub fn awaits_scope(
        &self,
        scope: &ScopeRef,
        app_version: &str,
    ) -> Result<Option<Awaits>, StoreError> {
        let has_caught_up = self.read(ReadCaughtUp::new(scope.clone()))?.into_parts().0;
        if has_caught_up {
            return Ok(None);
        }

        let awaits = self.awaits(app_version)?;
        Ok(Some(match awaits {
            Awaits::Answers if !self.syncing().is_answered() => Awaits::Network,
            Awaits::Answers | Awaits::Network | Awaits::SignIn | Awaits::Update => awaits,
        }))
    }

    // Whether something keeps here what a person made, longer than a request takes: no network, a service that takes nothing now, a session that ended or an app too old. What is merely on its way is not kept, and with nobody signed in there is no account it could go to.
    pub fn is_held_back(&self, app_version: &str) -> Result<bool, StoreError> {
        let due = self.read(ReadDue::new(app_version))?.into_parts().0;
        let syncing = self.syncing();
        let is_cut_off = !syncing.has_network() || syncing.is_failing();

        Ok(match due.silence() {
            // A store that asks nothing cannot say whether it owes anything.
            Some(Silence::CredentialFails | Silence::BuildRefused) => true,
            Some(Silence::ReaderRefused) => false,
            None => due.owes() && is_cut_off,
        })
    }

    // Reads an answer to one of the requests that are out. That of a pull may take a while, and no step waits for it. Nothing is read of one that nobody waits for.
    pub fn receive(
        &self,
        ask: AskId,
        status: u16,
        body: Vec<u8>,
        send: ClockReading,
        recv: ClockReading,
    ) -> Heard {
        let syncing = self.syncing();
        let is_sending = syncing.is_sending(ask);
        let is_pulling = syncing.is_pulling(ask);
        drop(syncing);

        if is_pulling {
            let answer = PullAnswer::new(&self.opening.registry, status, body, send, recv);
            return Heard::Pulled { ask, answer };
        }
        if is_sending {
            let answer = ServerAnswer::new(status, &body, send, recv);
            return Heard::Answered { ask, answer };
        }
        Heard::NoAnswer(ask)
    }

    // What came from outside is kept for the next step, which acts on it.
    pub fn hear(&self, heard: Heard) {
        self.syncing().hear(heard);
    }

    // The next thing the store does by itself. After one that says there is more another follows at once, and after any other what its orders say is waited for.
    pub fn step(&self, app_version: &str, moment: &ClockReading) -> Result<Stepped, StoreError> {
        self.call(|engine| self.syncing().step(&Now::new(engine, app_version, moment)))
    }

    // A call that wrote nothing is made again once what kept it from its end is out of the way. One that met a body it cannot read, which the service gives again, has its scopes let go of first, each of them once: one that is no better for it fails the call. A commit whose end is not known stops its engine, and only the file, opened again, tells what stands: the call that made it is told so, and the first call after it opens the file.
    fn call<Answered>(
        &self,
        mut work: impl FnMut(&Arc<LoggedEngine>) -> Result<Answered, CallError<TurnError>>,
    ) -> Result<Answered, StoreError> {
        let mut let_go = BTreeSet::new();

        loop {
            let engine = self.engine().clone();

            match work(&engine) {
                Err(CallError::Failed(TurnError::Forgets(unread)))
                    if !unread.scopes().is_subset(&let_go) =>
                {
                    let_go.extend(unread.scopes().iter().cloned());
                    self.syncing().forget(&engine, unread).map_err(StoreError::Call)?;
                }
                Err(CallError::Stopped(Stop::Unsettled(_))) => self.reopen(&engine)?,
                answered => return answered.map_err(StoreError::Call),
            }
        }
    }

    // Of the calls that found one engine stopped the first opens the next. Where it cannot, the stopped one stays, and a later call tries again.
    fn reopen(&self, stopped: &Arc<LoggedEngine>) -> Result<(), StoreError> {
        let mut engine = self.engine();

        if Arc::ptr_eq(&engine, stopped) {
            *engine = Arc::new(self.opening.open()?);
        }
        Ok(())
    }

    // A lock left by a step that panicked holds what stood as it began the turn that did.
    fn syncing(&self) -> MutexGuard<'_, StoreSync> {
        self.syncing.lock().unwrap_or_else(PoisonError::into_inner)
    }

    // A lock left by an opening that panicked holds the engine that was there before it.
    fn engine(&self) -> MutexGuard<'_, Arc<LoggedEngine>> {
        self.engine.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;
    use std::{env, process};

    use sync_replica::gestures::gesture::Gesture;
    use sync_replica::queries::arguments::{ScopePart, ScopeType};
    use sync_replica::queries::view::ViewQuery;
    use sync_replica::views::view::ViewKind;
    use sync_replica_sqlite::errors::FileFault;

    use super::*;
    use crate::errors::WriteEnd;
    use crate::own_rows::NoOwnRows;

    // The days a journal holds a page of, and whose journal it is.
    #[derive(Clone)]
    struct Days;

    impl ReadingFunction for Days {
        type Answer = (Vec<String>, Option<Binding>);

        fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
            let scope = ScopeRef::new("self/journal").unwrap();
            let pages = ScopeType::new(store.registry(), scope, "page")?;
            let view = store.read(&ViewQuery::new(ScopePart::OneType(pages), ViewKind::Drawn))?;

            let days = view.records().iter().filter_map(|page| page.name().id().text());
            Ok((days.map(String::from).collect(), store.read(&BindingQuery)?))
        }
    }

    #[derive(Clone)]
    struct Whose;

    impl ReadingFunction for Whose {
        type Answer = Option<Binding>;

        fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
            store.read(&BindingQuery)
        }
    }

    #[derive(Clone)]
    struct WritePage(&'static str);

    impl WritingFunction for WritePage {
        type Answer = &'static str;

        fn run(self, desk: &mut WritingDesk<'_, '_>) -> Result<Drafted<&'static str>, TurnError> {
            let day = self.0;
            let page =
                format!(r#"[{{"op":"write","t":"page","id":"{day}","x":{{"body":"Big task"}}}}]"#);
            let page = Json::parse(page.as_bytes()).unwrap();
            let scope = Json::String("self/journal".into());

            let registry = desk.store().registry();
            let gesture = Gesture::decode(registry, Some(&scope), Some(&page), None)?;
            Ok(Drafted::new(day, Some(gesture)))
        }
    }

    impl ProductStore {
        fn days(&self) -> Result<Vec<String>, StoreError> {
            Ok(self.read(Days)?.into_parts().0.0)
        }

        fn write_page(
            &self,
            binding: &Option<Binding>,
            day: &'static str,
        ) -> Result<Written<&'static str>, StoreError> {
            let moment = ClockReading::new(5000, 1000, "first boot");
            self.write(WritePlan::new(binding.clone(), moment), WritePage(day))
        }
    }

    // The turns after the first move nothing, but the log does not reach back for ever.
    #[test]
    fn an_answer_is_current_until_a_turn_moves_it_or_too_many_have_passed() {
        let root = env::temp_dir().join(format!("device_kit_log_{}", process::id()));
        fs::create_dir_all(&root).unwrap();
        let store = ProductStore::new(
            &DataPlace::new(&root, &root),
            "journal",
            include_str!("../../../../api-contract/journal/sync/journal.registry.json"),
            Presence::new(true),
            Arc::new(NoOwnRows),
        )
        .unwrap();
        let (binding, whose) = store.read(Whose).unwrap().into_parts();
        let days = store.read(Days).unwrap().into_parts().1;

        store.write_page(&binding, "2026-01-01").unwrap();
        assert_eq!(
            [&days, &whose].map(|watch| store.outdates(watch)),
            [true, false]
        );

        for _ in 1..32 {
            store.release_all().unwrap();
        }
        assert!(!store.outdates(&whose));
        store.release_all().unwrap();
        assert!(store.outdates(&whose));
        fs::remove_dir_all(&root).unwrap();
    }

    // Beside a new store the old guard would pass that one for a restored one.
    #[test]
    fn a_store_that_is_set_aside_leaves_neither_a_file_nor_a_guard_in_its_place() {
        let root = env::temp_dir().join(format!("device_kit_aside_{}", process::id()));
        let place = DataPlace::new(&root.join("backed_up"), &root.join("left_out"));
        fs::create_dir_all(root.join("left_out")).unwrap();
        fs::write(place.made_store("journal").unwrap(), "Original entity").unwrap();
        fs::write(place.guard("journal"), "its guard").unwrap();

        place.set_aside("journal").unwrap();

        let stays = [place.store("journal"), place.guard("journal")].map(|file| file.exists());
        let aside = root.join("left_out/set_aside/journal-1/journal.db");
        assert_eq!((stays, aside.exists()), ([false; 2], true));
        fs::remove_dir_all(&root).unwrap();
    }

    // The disk fails the next sync of the log where a file of this name lies beside it, as the calls of `failing_calls.c` have it.
    fn fail_next_sync(place: &DataPlace) {
        File::create(place.store("journal").with_extension("db-wal.no-next-sync")).unwrap();
    }

    #[test]
    #[ignore = "its disk fails: the test below runs it, in a process of its own"]
    fn a_page_whose_commit_is_not_synced() {
        let root = PathBuf::from(env::var("DEVICE_FAILING_STORE").unwrap());
        let place = DataPlace::new(&root, &root);
        let registry = include_str!("../../../../api-contract/journal/sync/journal.registry.json");
        let store = ProductStore::new(
            &place,
            "journal",
            registry,
            Presence::new(true),
            Arc::new(NoOwnRows),
        )
        .unwrap();
        let guard = fs::read(place.guard("journal")).unwrap();

        let ((_, binding), before) = store.read(Days).unwrap().into_parts();
        store.write_page(&binding, "2026-01-01").unwrap();
        let (_, shown) = store.read(Days).unwrap().into_parts();
        assert_eq!(
            [&before, &shown].map(|watch| store.outdates(watch)),
            [true, false]
        );

        fail_next_sync(&place);
        let met = store.write_page(&binding, "2026-01-02").unwrap_err();
        let unsettled = CallError::Unsettled(FileFault::Unsettled { code: 1034 });
        assert_eq!(met, StoreError::Call(unsettled));
        assert_eq!(met.write_end(), WriteEnd::NotKnown);
        assert!(store.outdates(&shown));

        // The opening syncs the log too. A write that comes to a store that does not open was not begun.
        fail_next_sync(&place);
        let unopened = store.write_page(&binding, "2026-01-03").unwrap_err();
        assert!(matches!(unopened, StoreError::Start(CallError::Open(_))));
        assert_eq!(unopened.write_end(), WriteEnd::NotWritten);

        assert_eq!(store.days().unwrap(), ["2026-01-01", "2026-01-02"]);
        assert_eq!(fs::read(place.guard("journal")).unwrap(), guard);

        // The new engine counts its turns anew, and this is its first.
        let next = store.write_page(&binding, "2026-01-03").unwrap();
        assert_eq!(next.answer(), &"2026-01-03");
        assert!(store.outdates(&shown));
        assert_eq!(
            store.days().unwrap(),
            ["2026-01-01", "2026-01-02", "2026-01-03"]
        );
    }

    #[test]
    fn a_store_whose_commit_has_no_known_end_is_opened_again_and_shows_what_stands() {
        let root = env::temp_dir().join(format!("device_kit_unsettled_{}", process::id()));
        fs::create_dir_all(&root).unwrap();

        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../sync/crates/replica_sqlite/src/failing_calls.c");
        let calls = root.join("failing_calls");
        let mut build = Command::new("cc");
        build.args(["-shared", "-fPIC", "-o"]).arg(&calls).arg(source);
        assert!(build.status().unwrap().success());

        let stands_before = match cfg!(target_os = "macos") {
            true => "DYLD_INSERT_LIBRARIES",
            false => "LD_PRELOAD",
        };
        let waiting = "store::tests::a_page_whose_commit_is_not_synced";
        let ended = Command::new(env::current_exe().unwrap())
            .args(["--exact", waiting, "--ignored", "--nocapture"])
            .env(stands_before, calls)
            .env("DEVICE_FAILING_STORE", &root)
            .output()
            .unwrap();
        fs::remove_dir_all(&root).unwrap();

        let said = [ended.stdout, ended.stderr].concat();
        let said = String::from_utf8_lossy(&said);
        assert!(said.contains("1 passed; 0 failed"), "{said}");
    }
}
