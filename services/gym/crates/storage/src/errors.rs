use std::error::Error;
use std::fmt;

use sync_server::errors::{AdapterReport, FaultCause, StoreFault};

// A stored value gym does not read back: the column and what it holds.
#[derive(Debug, PartialEq, Eq)]
pub struct UnreadColumn {
    column: &'static str,
    value: String,
}

impl UnreadColumn {
    pub fn new(column: &'static str, value: &str) -> UnreadColumn {
        UnreadColumn {
            column,
            value: value.to_owned(),
        }
    }
}

impl fmt::Display for UnreadColumn {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{} holds {:?}, which gym does not read",
            self.column, self.value
        )
    }
}

impl Error for UnreadColumn {}

impl From<UnreadColumn> for StoreFault {
    fn from(error: UnreadColumn) -> Self {
        let report = AdapterReport::new("gym", &error.to_string());
        StoreFault::Fault(FaultCause::Adapter(report))
    }
}
