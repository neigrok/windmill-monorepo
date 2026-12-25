use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::str::FromStr;
use std::time::{SystemTime, UNIX_EPOCH};

use sqlx::postgres::PgConnectOptions;
use sync_core::clock::EpochMs;
use sync_core::jcs::Canonical;

use crate::copy::CopyJournal;
use crate::errors::{CopyError, StartError};
use crate::report::CopyReport;

// One run as its environment tells it; the URLs come from there, never from a process list.
pub struct CopyCommand {
    copy: CopyJournal,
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
            let url = variables.get(variable).ok_or(StartError::NoVariable(variable))?;
            PgConnectOptions::from_str(url).map_err(|_| StartError::UnreadUrl(variable))
        };
        let source = connect("SOURCE_DATABASE_URL")?;
        let target = connect("DATABASE_URL")?;

        let since_epoch = SystemTime::now().duration_since(UNIX_EPOCH).ok();
        let server_now = since_epoch.and_then(|since| u64::try_from(since.as_millis()).ok());
        let server_now = server_now.and_then(EpochMs::new).ok_or(StartError::Clock)?;

        Ok(CopyCommand {
            copy: CopyJournal::new(source, target, server_now)?,
        })
    }

    // The pulls from stdin, the report to stdout however the copy ended; one it cannot write names that ending.
    pub async fn run(&self) -> Result<(), CopyError> {
        let mut report = CopyReport::new();
        let mut pulls = Vec::new();
        let copied = match io::stdin().lock().read_to_end(&mut pulls) {
            Ok(_) => self.copy.run(&pulls, &mut report).await,
            Err(cause) => Err(CopyError::NoPulls(cause)),
        };
        if let Err(error) = &copied {
            report.stop(error);
        }

        let written = writeln!(
            io::stdout(),
            "{}",
            Canonical::new(&report.to_json()).as_str()
        );
        written.map_err(|cause| CopyError::Report {
            outcome: report.outcome(),
            cause,
        })?;

        copied
    }
}
