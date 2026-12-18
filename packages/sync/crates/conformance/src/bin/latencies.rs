use std::collections::BTreeMap;
use std::env;
use std::error::Error;
use std::process::ExitCode;

use sync_conformance::errors::LatencyError;
use sync_conformance::latency::boot_page::BootPage;
use sync_conformance::latency::decision_stages::DecisionStages;
use sync_conformance::latency::fan_out::FanOut;
use sync_conformance::latency::invocation::Invocation;
use sync_conformance::latency::postgres_push::PostgresPush;
use sync_conformance::latency::rounds::{Outcome, Role};
use sync_conformance::latency::scenario::Scenario;
use sync_conformance::latency::worker::{Builds, decline, serve};

// What a run holds each scenario to: twice its budget on the reference machine, or the builds beside it on one runner.
enum Held {
    Budgets,
    Rivals,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<ExitCode, Box<dyn Error>> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();

    match Invocation::new(&arguments) {
        Ok(Invocation::Worker(scenario)) => Ok(work(&scenario).await),
        Ok(Invocation::Reference) => {
            let builds = Builds::new(env::current_exe()?, BTreeMap::new());
            Ok(drive(&builds, Held::Budgets).await)
        }
        Ok(Invocation::Compare(rivals)) => {
            let builds = Builds::new(env::current_exe()?, rivals);
            Ok(drive(&builds, Held::Rivals).await)
        }
        Err(usage) => {
            eprintln!("{usage}");
            Ok(ExitCode::FAILURE)
        }
    }
}

// A worker: one scenario served to the driver that started it, or declined where this build has no such scenario.
async fn work(scenario: &str) -> ExitCode {
    let served = async {
        match scenario {
            DecisionStages::KEY => serve(DecisionStages::new()?).await,
            FanOut::KEY => serve(FanOut::new().await?).await,
            PostgresPush::KEY => serve(PostgresPush::new().await?).await,
            BootPage::KEY => serve(BootPage::new().await?).await,
            unknown => decline(unknown).await,
        }
    };

    match served.await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

// The driver: each scenario's rounds on its builds' workers, what was measured printed, then every failure.
async fn drive(builds: &Builds, held: Held) -> ExitCode {
    let mut measured = Vec::new();
    let finished = async {
        measured.push(builds.compare::<DecisionStages>().await?);
        measured.push(builds.compare::<FanOut>().await?);
        measured.push(builds.compare::<PostgresPush>().await?);
        measured.push(builds.compare::<BootPage>().await?);
        Ok::<_, LatencyError>(())
    };
    let finished = finished.await;

    match held {
        Held::Budgets => {
            println!("the reference check: each scenario's least p99 within twice its budget")
        }
        Held::Rivals => {
            for role in Role::all() {
                match builds.rivals().get(&role) {
                    Some(build) => println!(
                        "against the {} {}: {}",
                        role.name(),
                        build.commit(),
                        build.binary().display()
                    ),
                    None => println!("against no {}", role.name()),
                }
            }
        }
    }
    for rounds in &measured {
        println!(
            "{:<66} p99 {:>9.2?}  in {} rounds",
            rounds.scenario(),
            rounds.head_p99(),
            rounds.rounds()
        );
        for comparison in rounds.comparisons() {
            let against = format!("{} {}", comparison.role().name(), comparison.commit());
            match comparison.outcome() {
                Outcome::Measured { p99, median_ratio } => {
                    println!("  {against:<64} p99 {p99:>9.2?}  median ratio {median_ratio:.2}")
                }
                Outcome::Absent(absence) => {
                    println!("  {against:<64} none: {}", absence.reason())
                }
            }
        }
    }

    let mut failures: Vec<LatencyError> = measured
        .iter()
        .filter_map(|rounds| match held {
            Held::Budgets => rounds.check_budget().err(),
            Held::Rivals => rounds.check_rivals().err(),
        })
        .collect();
    failures.extend(finished.err());
    for failure in &failures {
        eprintln!("{failure}");
    }

    if failures.is_empty() {
        return ExitCode::SUCCESS;
    }
    ExitCode::FAILURE
}
