use std::future::{Future, ready};

use sync_core::id::{RecordId, TypeId};
use sync_server::errors::StoreFault;
use sync_server::ports::product::{Elsewhere, Locked};

use crate::tables::ProbeTables;

// The probe holds no id outside its scopes.
#[derive(Default)]
pub struct ProbeElsewhere;

impl ProbeElsewhere {
    pub fn new() -> Self {
        Self
    }
}

impl<T: ProbeTables> Elsewhere<T> for ProbeElsewhere {
    fn held<L: Locked<T>>(
        &self,
        _type_id: TypeId,
        _ids: &[RecordId],
        _locked: &mut L,
    ) -> impl Future<Output = Result<Vec<RecordId>, StoreFault>> + Send {
        ready(Ok(Vec::new()))
    }
}
