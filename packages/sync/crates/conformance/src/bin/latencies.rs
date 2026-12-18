use std::env;
use std::error::Error;
use std::path::PathBuf;
use std::process::ExitCode;

use sync_conformance::errors::LatencyError;
use sync_conformance::latency::boot_page::BootPage;
use sync_conformance::latency::decision_stages::DecisionStages;
use sync_conformance::latency::fan_out::FanOut;
use sync_conformance::latency::postgres_push::PostgresPush;
use sync_conformance::latency::scenario::Scenario;
use sync_conformance::latency::worker::{Builds, decline, serve};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<ExitCode, Box<dyn Error>> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let base = match arguments.as_slice() {
        ["--worker", scenario] => {
            let served = async {
                match *scenario {
                    DecisionStages::KEY => serve(DecisionStages::new()?).await,
                    FanOut::KEY => serve(FanOut::new().await?).await,
                    PostgresPush::KEY => serve(PostgresPush::new().await?).await,
                    BootPage::KEY => serve(BootPage::new().await?).await,
                    unknown => decline(unknown).await,
                }
            };
            return match served.await {
                Ok(()) => Ok(ExitCode::SUCCESS),
                Err(error) => {
                    eprintln!("{error}");
                    Ok(ExitCode::FAILURE)
                }
            };
        }
        ["--base", base] => Some(PathBuf::from(base)),
        [] => None,
        unexpected => {
            eprintln!("{}", LatencyError::Usage(unexpected.join(" ")));
            return Ok(ExitCode::FAILURE);
        }
    };
    let builds = Builds::new(env::current_exe()?, base);

    let compared = async {
        Ok::<_, LatencyError>([
            builds.compare::<DecisionStages>().await?,
            builds.compare::<FanOut>().await?,
            builds.compare::<PostgresPush>().await?,
            builds.compare::<BootPage>().await?,
        ])
    };
    let comparisons = match compared.await {
        Ok(comparisons) => comparisons,
        Err(error) => {
            eprintln!("{error}");
            return Ok(ExitCode::FAILURE);
        }
    };

    match builds.base() {
        Some(base) => println!("against {}", base.display()),
        None => println!("against no base: only twice each budget is checked"),
    }
    for comparison in &comparisons {
        let base = match (
            builds.base(),
            comparison.base_p99(),
            comparison.median_ratio(),
        ) {
            (Some(_), Some(base_p99), Some(median_ratio)) => {
                format!("base {base_p99:>9.2?}  median ratio {median_ratio:.2}")
            }
            (Some(_), None, None) => "base none: only twice its budget is checked".to_string(),
            (None, None, None) => "base none".to_string(),
            (None, _, _) | (Some(_), Some(_), None) | (Some(_), None, Some(_)) => {
                unreachable!("a base's p99 and the ratios to it come from a base")
            }
        };
        println!(
            "{:<66} p99 {:>9.2?}  {base}  in {} rounds",
            comparison.scenario(),
            comparison.head_p99(),
            comparison.rounds()
        );
    }

    let failures: Vec<LatencyError> =
        comparisons.iter().filter_map(|comparison| comparison.check().err()).collect();
    for failure in &failures {
        eprintln!("{failure}");
    }

    if failures.is_empty() {
        return Ok(ExitCode::SUCCESS);
    }
    Ok(ExitCode::FAILURE)
}
