use std::future::{Future, ready};

use sync_core::digest::RegistryFingerprint;
use sync_core::id::RecordKey;
use sync_server::errors::StoreFault;
use sync_server::ports::product::{Elsewhere, Locked, ResolvedPart};

use crate::tables::ProbeTables;

// The probe holds no id outside its scopes.
#[derive(Default)]
pub struct ProbeElsewhere;

impl ProbeElsewhere {
    pub fn new() -> Self {
        Self
    }
}

impl ResolvedPart for ProbeElsewhere {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        None
    }
}

impl<T: ProbeTables> Elsewhere<T> for ProbeElsewhere {
    fn held<L: Locked<T>>(
        &self,
        _keys: &[RecordKey],
        _locked: &mut L,
    ) -> impl Future<Output = Result<Vec<RecordKey>, StoreFault>> + Send {
        ready(Ok(Vec::new()))
    }
}
