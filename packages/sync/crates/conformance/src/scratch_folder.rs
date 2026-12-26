use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::{env, fs, io, process};

// A folder of one test's own files, removed with whatever stands in it when its test ends.
pub struct ScratchFolder {
    path: PathBuf,
    stores: Cell<usize>,
}

impl ScratchFolder {
    // Named as its test and as the process that runs it, so two runs on one machine share none.
    pub fn new(name: &str) -> io::Result<Self> {
        let path = env::temp_dir().join(format!("sync_{name}_{}", process::id()));
        fs::create_dir(&path)?;

        Ok(Self {
            path,
            stores: Cell::new(0),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    // Where a store may be made that no other of the test is.
    pub fn new_store(&self) -> PathBuf {
        self.stores.set(self.stores.get() + 1);
        self.path.join(format!("{}.db", self.stores.get()))
    }
}

impl Drop for ScratchFolder {
    // A folder that does not go is left to the system, which clears where it stands.
    fn drop(&mut self) {
        fs::remove_dir_all(&self.path).ok();
    }
}
