use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::str::FromStr;
use std::time::{SystemTime, UNIX_EPOCH};

use binding::binding::RoadmapBinding;
use mcp::shapes::AppOrigin;
use sqlx::postgres::PgConnectOptions;
use sync_core::clock::EpochMs;

use crate::copy::CopyRoadmap;
use crate::errors::{CopyError, StartError};
use crate::report::{CopyReport, Mode};
use crate::source::SourceDatabase;

// One run of the tool as its arguments and environment tell it: the copy, the report's path and whether it keeps
// what it wrote. The databases are named by `SOURCE_DATABASE_URL` and `DATABASE_URL`, so no URL is an argument a
// process list shows.
pub struct CopyCommand {
    copy: CopyRoadmap,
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
                "--answers" | "--report" | "--app-origin" => {
                    let Some(value) = unread.next() else {
                        let argument = argument.as_str().into();
                        return Err(StartError::NoValue { argument });
                    };
                    values.insert(argument, value);
                }
                unknown => {
                    let argument = unknown.into();
                    return Err(StartError::UnknownArgument { argument });
                }
            }
        }
        let (Some(answers), Some(report), Some(origin)) = (
            values.get("--answers"),
            values.get("--report"),
            values.get("--app-origin"),
        ) else {
            return Err(StartError::Usage);
        };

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
        let since_epoch = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        let server_now = u64::try_from(since_epoch.as_millis()).ok().and_then(EpochMs::new);
        let Some(server_now) = server_now else {
            return Err(StartError::Usage);
        };
        let copy = CopyRoadmap::new(
            source,
            target_connect,
            binding,
            PathBuf::from(answers),
            AppOrigin::new(origin),
            server_now,
        );

        Ok(CopyCommand {
            copy,
            report: PathBuf::from(report),
            mode,
        })
    }

    // Copies, then writes the report whether or not a step stopped it; the copy's own failure comes back after.
    pub async fn run(&self) -> Result<(), CopyError> {
        let mut report = CopyReport::new(self.mode);
        let copied = self.copy.run(&mut report).await;

        let text = report.to_json().to_string();
        fs::write(&self.report, text).map_err(CopyError::Report)?;
        copied
    }
}
