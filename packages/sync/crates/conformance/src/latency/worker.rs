use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{self, AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdout, Command};

use crate::errors::LatencyError;
use crate::latency::contender::{Contender, Local};
use crate::latency::rounds::{Absence, Entry, Rival, Role, Rounds};
use crate::latency::scenario::Scenario;

// A build of `latencies` running one scenario in a process of its own, a round each time it is asked.
pub struct Worker {
    binary: PathBuf,
    scenario: &'static str,
    child: Child,
    answered: Lines<BufReader<ChildStdout>>,
}

impl Worker {
    const READY: &str = "ready";
    const PROTOCOL: &str = "v1";
    const UNKNOWN: &str = "unknown";
    const ROUND: &str = "round";

    // Started once its scenario is seeded, in a process group of its own: a Ctrl-C reaches only its driver.
    pub async fn start(binary: &Path, scenario: &'static str) -> Result<Entry<Self>, LatencyError> {
        let mut child = Command::new(binary)
            .args(["--worker", scenario])
            .process_group(0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| LatencyError::Unspawned {
                binary: binary.to_path_buf(),
                error,
            })?;
        let Some(answered) = child.stdout.take() else {
            unreachable!("a worker's stdout is piped");
        };

        let mut worker = Self {
            binary: binary.to_path_buf(),
            scenario,
            child,
            answered: BufReader::new(answered).lines(),
        };

        let ready = format!("{} {} {scenario}", Self::READY, Self::PROTOCOL);
        let unknown = format!("{} {scenario}", Self::UNKNOWN);
        match worker.answered.next_line().await? {
            Some(said) if said == ready => Ok(Entry::Running(worker)),
            Some(said) if said == unknown => {
                worker.close().await?;
                Ok(Entry::Absent(Absence::NoScenario))
            }
            Some(said) if said.split(' ').next() == Some(Self::READY) => {
                worker.close().await?;
                Ok(Entry::Absent(Absence::OtherProtocol { said }))
            }
            said => Err(worker.failure(said).await),
        }
    }

    // Its stdin closed, so it closes its scenario and ends.
    pub async fn close(mut self) -> Result<(), LatencyError> {
        drop(self.child.stdin.take());

        let told = self.told().await?;
        let status = self.child.wait().await?;
        if status.success() {
            return Ok(());
        }

        Err(LatencyError::Worker {
            binary: self.binary,
            scenario: self.scenario,
            said: format!("{status}: {told}"),
        })
    }

    // What it told its stderr, read to the end, which comes as it ends.
    async fn told(&mut self) -> Result<String, LatencyError> {
        let Some(mut stderr) = self.child.stderr.take() else {
            unreachable!("a worker's stderr is piped, and read once, as it ends");
        };

        let mut told = String::new();
        stderr.read_to_string(&mut told).await?;
        Ok(told.trim_end().to_string())
    }

    // A line it was not asked for, or what it told its stderr before it ended.
    async fn failure(&mut self, said: Option<String>) -> LatencyError {
        let said = match said {
            Some(said) => Ok(format!("it said {said:?}")),
            None => self.told().await,
        };

        match said {
            Ok(said) => LatencyError::Worker {
                binary: self.binary.clone(),
                scenario: self.scenario,
                said,
            },
            Err(error) => error,
        }
    }
}

impl Contender for Worker {
    async fn round(&mut self) -> Result<Duration, LatencyError> {
        let Some(asked) = self.child.stdin.as_mut() else {
            unreachable!("a worker's stdin is piped, and open until it is closed");
        };
        asked.write_all(format!("{}\n", Self::ROUND).as_bytes()).await?;
        asked.flush().await?;

        let said = self.answered.next_line().await?;
        let nanos = said.as_deref().and_then(|said| said.parse::<u64>().ok());
        match nanos {
            Some(nanos) => Ok(Duration::from_nanos(nanos)),
            None => Err(self.failure(said).await),
        }
    }
}

// This build and the builds named beside it, by their role, each running a scenario's rounds as a worker.
pub struct Builds {
    head: PathBuf,
    rivals: BTreeMap<Role, Build>,
}

// A build of `latencies` named beside the head: the commit it was built from, and its binary.
#[derive(Debug, PartialEq)]
pub struct Build {
    commit: String,
    binary: PathBuf,
}

impl Build {
    pub fn new(commit: String, binary: PathBuf) -> Self {
        Self { commit, binary }
    }

    pub fn commit(&self) -> &str {
        &self.commit
    }

    pub fn binary(&self) -> &Path {
        &self.binary
    }
}

impl Builds {
    pub fn new(head: PathBuf, rivals: BTreeMap<Role, Build>) -> Self {
        Self { head, rivals }
    }

    pub fn rivals(&self) -> &BTreeMap<Role, Build> {
        &self.rivals
    }

    // One scenario's rounds on the head and on every build named beside it that runs the scenario.
    pub async fn compare<S: Scenario>(&self) -> Result<Rounds, LatencyError> {
        let Entry::Running(mut head) = Worker::start(&self.head, S::KEY).await? else {
            return Err(LatencyError::UnknownScenario(S::KEY));
        };
        let mut rivals = BTreeMap::new();
        for (role, build) in &self.rivals {
            let entry = Worker::start(build.binary(), S::KEY).await?;
            rivals.insert(*role, Rival::new(build.commit().to_string(), entry));
        }

        let rounds = Rounds::new(S::NAME, S::BUDGET, &mut head, &mut rivals).await?;

        for rival in rivals.into_values() {
            if let Entry::Running(worker) = rival.into_entry() {
                worker.close().await?;
            }
        }
        head.close().await?;

        Ok(rounds)
    }
}

// The worker's side: says it is ready, answers each round with its p99 in nanoseconds, and closes however that ends.
pub async fn serve<S: Scenario>(scenario: S) -> Result<(), LatencyError> {
    let mut local = Local::new(scenario);

    let served = async {
        let mut answers = io::stdout();
        let ready = format!("{} {} {}\n", Worker::READY, Worker::PROTOCOL, S::KEY);
        answers.write_all(ready.as_bytes()).await?;
        answers.flush().await?;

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
