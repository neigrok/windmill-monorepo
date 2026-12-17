use std::io::{self, BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::limits::ByteCount;

use crate::differential::server::DifferentialServer;
use crate::differential::step::Step;
use crate::errors::{OracleError, ServerFault};

// The JS reference server as a process (`reference/server/oracle.js`), the oracle the Rust server runs beside:
// one line in, one line out. Its answers are read on a thread of their own, so a process that hangs is
// stopped once it has kept a step waiting `PATIENCE`, and the run fails at that step.
pub struct ReferenceServer {
    process: Child,
    input: ChildStdin,
    answers: Receiver<io::Result<String>>,
}

impl ReferenceServer {
    pub const PROGRAM: &str = "node";
    pub const ORACLE: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../api-contract/sync/reference/server/oracle.js"
    );
    pub const PATIENCE: Duration = Duration::from_secs(10);

    pub fn start(push_response: ByteCount) -> Result<Self, OracleError> {
        let limits =
            ObjectBuilder::new().count("PUSH_RESPONSE_MAX_BYTES", push_response.get() as u64);
        let limits = Canonical::new(&limits.object()).into_string();

        let started = Command::new(Self::PROGRAM)
            .arg(Self::ORACLE)
            .arg(limits)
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
        let (sender, answers) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                if sender.send(line).is_err() {
                    return;
                }
            }
        });
        Ok(Self {
            process,
            input,
            answers,
        })
    }
}

impl DifferentialServer for ReferenceServer {
    async fn answer(&mut self, step: &Step) -> Result<Json, ServerFault> {
        let op = step.op();
        let failed = |reason: String| ServerFault::new("reference process", &reason);

        let mut sent = Canonical::new(&step.line()).into_string();
        sent.push('\n');
        if let Err(error) = self.input.write_all(sent.as_bytes()).and_then(|()| self.input.flush())
        {
            return Err(failed(format!("took no {op} line: {error}")));
        }

        let answered = match self.answers.recv_timeout(Self::PATIENCE) {
            Ok(Ok(answered)) => answered,
            Ok(Err(error)) => {
                return Err(failed(format!(
                    "could not be read answering its {op} line: {error}"
                )));
            }
            Err(RecvTimeoutError::Timeout) => {
                let _ = self.process.kill();
                let patience = Self::PATIENCE.as_secs();
                return Err(failed(format!(
                    "gave no answer to its {op} line within {patience} s, and was stopped"
                )));
            }
            Err(RecvTimeoutError::Disconnected) => {
                return Err(failed(format!("ended without answering its {op} line")));
            }
        };
        Json::parse(answered.as_bytes())
            .map_err(|error| failed(format!("answered its {op} line with no JSON: {error}")))
    }

    async fn finish(&mut self) -> Result<(), ServerFault> {
        Ok(())
    }
}

impl Drop for ReferenceServer {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}
