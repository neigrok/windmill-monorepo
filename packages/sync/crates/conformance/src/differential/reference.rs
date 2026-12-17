use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use sync_core::jcs::Canonical;
use sync_core::json::Json;

use crate::differential::server::DifferentialServer;
use crate::differential::step::Members;
use crate::errors::OracleError;

// The JS reference server as a process (`reference/server/oracle.js`), the oracle the Rust server runs beside:
// one line in, one line out. A line it cannot be sent or never answers is answered as an error line.
pub struct ReferenceServer {
    process: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl ReferenceServer {
    pub const PROGRAM: &str = "node";
    pub const ORACLE: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../api-contract/sync/reference/server/oracle.js"
    );

    pub fn start() -> Result<Self, OracleError> {
        let started = Command::new(Self::PROGRAM)
            .arg(Self::ORACLE)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn();
        let mut process = started.map_err(|error| OracleError::Unstarted {
            program: Self::PROGRAM,
            kind: error.kind(),
        })?;

        let (Some(input), Some(output)) = (process.stdin.take(), process.stdout.take()) else {
            unreachable!("both pipes are asked for");
        };
        Ok(Self {
            process,
            input,
            output: BufReader::new(output),
        })
    }
}

impl DifferentialServer for ReferenceServer {
    async fn answer(&mut self, line: &Json) -> Json {
        let op = line.get("op").and_then(Json::as_str).unwrap_or_default();
        let failed = |reason: String| {
            let error = format!("{op}: the reference process {reason}");
            Members::new().str("op", op).str("error", &error).object()
        };

        let mut sent = Canonical::new(line).into_string();
        sent.push('\n');
        if let Err(error) = self.input.write_all(sent.as_bytes()).and_then(|()| self.input.flush())
        {
            return failed(format!("took no line: {error}"));
        }

        let mut answered = String::new();
        match self.output.read_line(&mut answered) {
            Ok(0) => failed("ended without an answer".to_string()),
            Ok(_) => match Json::parse(answered.trim_end_matches('\n').as_bytes()) {
                Ok(answer) => answer,
                Err(error) => failed(format!("answered no JSON: {error}")),
            },
            Err(error) => failed(format!("could not be read: {error}")),
        }
    }
}

impl Drop for ReferenceServer {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}
