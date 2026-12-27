use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use sync_core::declarations::registry::Registry;
use sync_core::json::Json;
use sync_replica::instance::presence::Presence;
use sync_replica::model::device_meta::ForkGuard;
use sync_replica::replica::Replica;
use sync_replica_sqlite::engine::Engine;
use sync_replica_sqlite::entropy::SystemEntropy;
use sync_replica_sqlite::file::StoreFile;
use sync_replica_sqlite::function::{ReadingFunction, WritePlan, WritingFunction, Written};
use sync_replica_sqlite::watch::Observed;

use crate::errors::StoreError;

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

    pub fn store(&self, product: &str) -> PathBuf {
        self.backed_up.join(format!("{product}.db"))
    }

    // A store that was restored finds no copy of its guard here, or another's, and so knows itself for a copy.
    pub fn guard(&self, product: &str) -> PathBuf {
        self.left_out.join(format!("{product}.guard"))
    }
}

// The copy of a store's fork guard that is kept outside every backup.
struct GuardFile {
    path: PathBuf,
}

impl GuardFile {
    fn new(path: PathBuf) -> GuardFile {
        GuardFile { path }
    }

    // None where there is no file. One that is there and cannot be read is a fault, which may pass; one whose bytes are no text is another's guard, and the store names itself anew, which loses nothing.
    fn read(&self) -> io::Result<Option<ForkGuard>> {
        match fs::read(&self.path) {
            Ok(bytes) => Ok(Some(ForkGuard::new(&String::from_utf8_lossy(&bytes)))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    // Whole or not at all, and on the disk once it answers.
    fn write(&self, guard: &ForkGuard) -> io::Result<()> {
        let unfinished = self.path.with_extension("guard.new");
        let mut file = File::create(&unfinished)?;
        file.write_all(guard.as_str().as_bytes())?;
        file.sync_all()?;
        fs::rename(&unfinished, &self.path)?;

        match self.path.parent() {
            Some(folder) => File::open(folder)?.sync_all(),
            None => Ok(()),
        }
    }
}

// One product's store on a phone: its engine, started, with the copy of its guard kept.
pub struct ProductStore {
    engine: Engine,
}

impl ProductStore {
    // Opens the product's store, or makes it where there is none, by the registry's own text. A guard that the start made is kept once the start is written: a process that dies between the two names its store anew at the next start and loses nothing.
    pub fn new(
        place: &DataPlace,
        product: &str,
        registry: &str,
        presence: Presence,
    ) -> Result<ProductStore, StoreError> {
        let registry = Json::parse(registry.as_bytes()).map_err(StoreError::RegistryText)?;
        let registry = Registry::load(&registry).map_err(StoreError::Registry)?;
        let guard_file = GuardFile::new(place.guard(product));
        let guard = guard_file.read().map_err(|error| StoreError::Guard(error.kind()))?;

        let (engine, started) = Engine::new(
            StoreFile::new(&place.store(product)),
            Replica::new(registry),
            Box::new(SystemEntropy),
            presence,
            guard,
        )?;
        if let Some(guard) = started.next().keep_guard() {
            guard_file.write(guard).map_err(|error| StoreError::Guard(error.kind()))?;
        }

        Ok(ProductStore { engine })
    }

    pub fn read<F: ReadingFunction>(&self, function: F) -> Result<Observed<F::Answer>, StoreError> {
        Ok(self.engine.read_through(function)?)
    }

    pub fn write<F: WritingFunction>(
        &self,
        plan: WritePlan,
        function: F,
    ) -> Result<Written<F::Answer>, StoreError> {
        Ok(self.engine.write_through(plan, function)?)
    }
}
