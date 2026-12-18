use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{self, AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

use crate::errors::LatencyError;
use crate::latency::comparison::Comparison;
use crate::latency::contender::{Contender, Local};
use crate::latency::scenario::Scenario;

// A build of `latencies` running one scenario in a process of its own, a round each time it is asked.
pub struct Worker {
    binary: PathBuf,
    scenario: &'static str,
    child: Child,
    asked: ChildStdin,
    answered: Lines<BufReader<ChildStdout>>,
}

impl Worker {
    const READY: &str = "ready";
    const UNKNOWN: &str = "unknown";
    const ROUND: &str = "round";

    // Started once its scenario is seeded; none where the build has no such scenario.
    pub async fn new(binary: &Path, scenario: &'static str) -> Result<Option<Self>, LatencyError> {
        let mut child = Command::new(binary)
            .args(["--worker", scenario])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| LatencyError::Unspawned {
                binary: binary.to_path_buf(),
                error,
            })?;
        let (Some(asked), Some(answered)) = (child.stdin.take(), child.stdout.take()) else {
            unreachable!("a worker's stdin and stdout are piped");
        };

        let mut worker = Self {
            binary: binary.to_path_buf(),
            scenario,
            child,
            asked,
            answered: BufReader::new(answered).lines(),
        };

        let said = worker.answered.next_line().await?;
        if said == Some(format!("{} {scenario}", Self::UNKNOWN)) {
            worker.close().await?;
            return Ok(None);
        }
        if said != Some(format!("{} {scenario}", Self::READY)) {
            return Err(worker.failure(said).await);
        }

        Ok(Some(worker))
    }

    // Its stdin closed, so it closes its scenario and ends.
    pub async fn close(mut self) -> Result<(), LatencyError> {
        drop(self.asked);

        let mut told = String::new();
        if let Some(mut stderr) = self.child.stderr.take() {
            stderr.read_to_string(&mut told).await?;
        }
        let status = self.child.wait().await?;
        if status.success() {
            return Ok(());
        }

        Err(LatencyError::Worker {
            binary: self.binary,
            scenario: self.scenario,
            said: format!("{status}: {}", told.trim_end()),
        })
    }

    // A line it was not asked for, or what it told its stderr before it ended.
    async fn failure(&mut self, said: Option<String>) -> LatencyError {
        let said = match said {
            Some(said) => format!("it said {said:?}"),
            None => {
                let mut told = String::new();
                if let Some(mut stderr) = self.child.stderr.take()
                    && let Err(error) = stderr.read_to_string(&mut told).await
                {
                    return LatencyError::Process(error);
                }
                told.trim_end().to_string()
            }
        };

        LatencyError::Worker {
            binary: self.binary.clone(),
            scenario: self.scenario,
            said,
        }
    }
}

impl Contender for Worker {
    async fn round(&mut self) -> Result<Duration, LatencyError> {
        self.asked.write_all(format!("{}\n", Self::ROUND).as_bytes()).await?;
        self.asked.flush().await?;

        let said = self.answered.next_line().await?;
        let nanos = said.as_deref().and_then(|said| said.parse::<u64>().ok());
        match nanos {
            Some(nanos) => Ok(Duration::from_nanos(nanos)),
            None => Err(self.failure(said).await),
        }
    }
}

// This build and, where one is named, the base it is compared against, each running its scenarios as workers.
pub struct Builds {
    head: PathBuf,
    base: Option<PathBuf>,
}

impl Builds {
    pub fn new(head: PathBuf, base: Option<PathBuf>) -> Self {
        Self { head, base }
    }

    pub fn base(&self) -> Option<&Path> {
        self.base.as_deref()
    }

    // One scenario's rounds on both builds, or on the head alone where the base has no such scenario.
    pub async fn compare<S: Scenario>(&self) -> Result<Comparison, LatencyError> {
        let Some(mut head) = Worker::new(&self.head, S::KEY).await? else {
            return Err(LatencyError::UnknownScenario(S::KEY));
        };
        let mut base = match &self.base {
            Some(base) => Worker::new(base, S::KEY).await?,
            None => None,
        };

        let comparison = Comparison::new(S::NAME, S::BUDGET, &mut head, base.as_mut()).await?;

        head.close().await?;
        if let Some(base) = base {
            base.close().await?;
        }
        Ok(comparison)
    }
}

// The worker's side: says it is ready, then answers each round asked on stdin with its p99 in nanoseconds.
pub async fn serve<S: Scenario>(scenario: S) -> Result<(), LatencyError> {
    let mut local = Local::new(scenario);
    let mut answers = io::stdout();
    answers.write_all(format!("{} {}\n", Worker::READY, S::KEY).as_bytes()).await?;
    answers.flush().await?;

    let served = async {
        let mut asked = BufReader::new(io::stdin()).lines();
        while let Some(line) = asked.next_line().await? {
            if line != Worker::ROUND {
                return Err(LatencyError::Unasked(line));
            }
            let p99 = local.round().await?;
            answers.write_all(format!("{}\n", p99.as_nanos()).as_bytes()).await?;
            answers.flush().await?;
        }
        Ok(())
    };
    let served = served.await;

    let closed = local.close().await;
    served?;
    closed
}

// The worker's side for a scenario this build does not have.
pub async fn decline(scenario: &str) -> Result<(), LatencyError> {
    let mut answers = io::stdout();
    answers.write_all(format!("{} {scenario}\n", Worker::UNKNOWN).as_bytes()).await?;
    answers.flush().await?;
    Ok(())
}
