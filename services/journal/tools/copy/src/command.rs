use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::str::FromStr;
use std::time::{SystemTime, UNIX_EPOCH};

use sqlx::postgres::PgConnectOptions;
use sync_core::clock::EpochMs;
use sync_core::jcs::Canonical;

use crate::copy::CopyJournal;
use crate::errors::{CopyError, StartError};
use crate::report::{CopyReport, Mode};

// One run as its arguments and environment tell it; the URLs come from the environment, never a process list.
pub struct CopyCommand {
    copy: CopyJournal,
    pulls: PathBuf,
    report: PathBuf,
    mode: Mode,
}

impl CopyCommand {
    pub fn new(
        arguments: &[String],
        variables: &BTreeMap<String, String>,
    ) -> Result<CopyCommand, StartError> {
        let mut values: BTreeMap<&str, &str> = BTreeMap::new();
        let mut mode = Mode::Copy;
        let mut unread = arguments.iter();
        while let Some(argument) = unread.next() {
            match argument.as_str() {
                "--rehearse" => mode = Mode::Rehearsal,
                "--pulls" | "--report" => {
                    let value = unread.next().ok_or(StartError::Usage)?;
                    values.insert(argument, value);
                }
                _ => return Err(StartError::Usage),
            }
        }
        let pulls = values.get("--pulls").ok_or(StartError::Usage)?;
        let report = values.get("--report").ok_or(StartError::Usage)?;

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
            pulls: PathBuf::from(pulls),
            report: PathBuf::from(report),
            mode,
        })
    }

    // Copies, then writes the report however the copy ended; a report it cannot write names that ending.
    pub async fn run(&self) -> Result<(), CopyError> {
        let mut report = CopyReport::new(self.mode);
        let copied = match fs::read(&self.pulls) {
            Ok(pulls) => self.copy.run(&pulls, &mut report).await,
            Err(cause) => Err(CopyError::NoPulls(cause)),
        };
        if let Err(error) = &copied {
            report.stop(error);
        }

        let written = fs::write(&self.report, Canonical::new(&report.to_json()).as_str());
        written.map_err(|cause| CopyError::Report {
            outcome: report.outcome(),
            cause,
        })?;

        copied
    }
}
