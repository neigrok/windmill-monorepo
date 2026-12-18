use std::env;
use std::error::Error;
use std::path::PathBuf;
use std::process::ExitCode;

use sync_conformance::errors::LatencyError;
use sync_conformance::latency::boot_page::BootPage;
use sync_conformance::latency::comparison::{Absence, Base};
use sync_conformance::latency::decision_stages::DecisionStages;
use sync_conformance::latency::fan_out::FanOut;
use sync_conformance::latency::postgres_push::PostgresPush;
use sync_conformance::latency::scenario::Scenario;
use sync_conformance::latency::worker::{Builds, decline, serve};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<ExitCode, Box<dyn Error>> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();

    match arguments.as_slice() {
        ["--worker", scenario] => Ok(work(scenario).await),
        ["--base", base] => {
            let base = PathBuf::from(base);
            let builds = Builds::new(env::current_exe()?, Some(base));
            Ok(drive(&builds).await)
        }
        [] => {
            let builds = Builds::new(env::current_exe()?, None);
            Ok(drive(&builds).await)
        }
        unexpected => {
            eprintln!("{}", LatencyError::Usage(unexpected.join(" ")));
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

// The driver: each scenario compared on its builds' workers, what was measured printed, then every failure.
async fn drive(builds: &Builds) -> ExitCode {
    let mut comparisons = Vec::new();
    let measured = async {
        comparisons.push(builds.compare::<DecisionStages>().await?);
        comparisons.push(builds.compare::<FanOut>().await?);
        comparisons.push(builds.compare::<PostgresPush>().await?);
        comparisons.push(builds.compare::<BootPage>().await?);
        Ok::<_, LatencyError>(())
    };
    let measured = measured.await;

    match builds.base() {
        Some(base) => println!("against {}", base.display()),
        None => println!("against no base: only twice each budget is checked"),
    }
    for comparison in &comparisons {
        let base = match comparison.base() {
            Base::Measured { p99, median_ratio } => {
                format!("base {p99:>9.2?}  median ratio {median_ratio:.2}")
            }
            Base::Absent(Absence::Unnamed) => "base none".to_string(),
            Base::Absent(Absence::NoScenario) => {
                "base none: it has no such scenario, so only twice its budget is checked"
                    .to_string()
            }
            Base::Absent(Absence::OtherProtocol { said }) => format!(
                "base none: it speaks another worker protocol, saying {said:?}, so only twice its budget is checked"
            ),
        };
        println!(
            "{:<66} p99 {:>9.2?}  {base}  in {} rounds",
            comparison.scenario(),
            comparison.head_p99(),
            comparison.rounds()
        );
    }

    let mut failures: Vec<LatencyError> =
        comparisons.iter().filter_map(|comparison| comparison.check().err()).collect();
    failures.extend(measured.err());
    for failure in &failures {
        eprintln!("{failure}");
    }

    if failures.is_empty() {
        return ExitCode::SUCCESS;
    }
    ExitCode::FAILURE
}
