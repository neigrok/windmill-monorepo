use std::collections::BTreeMap;
use std::io::{self, Write};
use std::str::FromStr;
use std::time::{SystemTime, UNIX_EPOCH};

use binding::binding::RoadmapBinding;
use sqlx::postgres::PgConnectOptions;
use sync_core::clock::EpochMs;

use crate::copy::CopyRoadmap;
use crate::errors::{CopyError, StartError};
use crate::report::CopyReport;
use crate::source::SourceDatabase;

// One run as its environment tells it; the URLs come from there, never from a process list.
pub struct CopyCommand {
    copy: CopyRoadmap,
}

impl CopyCommand {
    pub fn new(
        arguments: &[String],
        variables: &BTreeMap<String, String>,
    ) -> Result<CopyCommand, StartError> {
        if !arguments.is_empty() {
            return Err(StartError::Usage);
        }

        let connect = |variable: &'static str| {
            let url = variables.get(variable).ok_or(StartError::NoVariable { variable })?;
            PgConnectOptions::from_str(url).map_err(|_| StartError::UnreadUrl { variable })
        };
        let source_connect = connect("SOURCE_DATABASE_URL")?;
        let target_connect = connect("DATABASE_URL")?;

        let binding = RoadmapBinding::new().map_err(|error| StartError::Registry {
            registry: "rails",
            cause: error.to_string(),
        })?;
        let source = SourceDatabase::new(source_connect)?;
        let since_epoch =
            SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_| StartError::Clock)?;
        let server_now = u64::try_from(since_epoch.as_millis()).ok().and_then(EpochMs::new);
        let server_now = server_now.ok_or(StartError::Clock)?;

        Ok(CopyCommand {
            copy: CopyRoadmap::new(source, target_connect, binding, server_now),
        })
    }

    // Copies, then writes the report however the copy ended; a report it cannot write names that ending.
    pub async fn run(&self) -> Result<(), CopyError> {
        let mut report = CopyReport::new();
        let copied = self.copy.run(&mut report).await;

        let written = writeln!(io::stdout(), "{}", report.to_json());
        written.map_err(|cause| CopyError::Report {
            outcome: report.outcome(),
            cause,
        })?;

        copied
    }
}
