use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use sync_server::admission::gates::KeyHash;

// A number of its own for each key, in the order they are first asked for: no two keys of a test share
// a stripe.
#[derive(Default)]
pub struct MemoryKeyHash {
    numbered: Mutex<HashMap<Box<str>, u64>>,
}

impl MemoryKeyHash {
    pub fn new() -> Self {
        Self::default()
    }
}

impl KeyHash for MemoryKeyHash {
    fn hash(&self, key: &str) -> u64 {
        let mut numbered = self.numbered.lock().unwrap_or_else(PoisonError::into_inner);
        let next = numbered.len() as u64;
        *numbered.entry(key.into()).or_insert(next)
    }
}
