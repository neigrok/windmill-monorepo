use std::env;
use std::error::Error;
use std::process::ExitCode;

use sqlx::postgres::PgConnectOptions;
use sync_conformance::errors::LatencyError;
use sync_conformance::latency::boot_page::BootPage;
use sync_conformance::latency::decision_stages::DecisionStages;
use sync_conformance::latency::fan_out::FanOut;
use sync_conformance::latency::postgres_push::PostgresPush;
use sync_conformance::latency::scenario::Measurement;
use sync_conformance::latency::scratch_database::ScratchDatabase;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<ExitCode, Box<dyn Error>> {
    let maintenance: PgConnectOptions = env::var("SYNC_TEST_DATABASE_URL")?.parse()?;
    let mut measurements = Vec::new();

    measurements.push(Measurement::new(&mut DecisionStages::new()?).await?);
    measurements.push(Measurement::new(&mut FanOut::new().await?).await?);

    let database = ScratchDatabase::new(&maintenance, "push").await?;
    let pushed = async {
        let mut push = PostgresPush::new(database.options()).await?;
        let measured = Measurement::new(&mut push).await;
        push.close().await;
        measured
    };
    let pushed = pushed.await;
    database.drop().await?;
    measurements.push(pushed?);

    let database = ScratchDatabase::new(&maintenance, "boot").await?;
    let booted = async {
        let mut boot = BootPage::new(database.options(), 10_000).await?;
        let measured = Measurement::new(&mut boot).await;
        boot.close().await;
        measured
    };
    let booted = booted.await;
    database.drop().await?;
    measurements.push(booted?);

    for measurement in &measurements {
        println!(
            "{:<66} p99 {:>8.1?}  reference {:>8.1?}  on the pins' machine {:>8.1?}  in {:>2} rounds",
            measurement.name(),
            measurement.p99(),
            measurement.reference(),
            measurement.scaled_p99(),
            measurement.rounds()
        );
    }

    let failures: Vec<LatencyError> =
        measurements.iter().filter_map(|measurement| measurement.check().err()).collect();
    for failure in &failures {
        eprintln!("{failure}");
    }

    if failures.is_empty() {
        return Ok(ExitCode::SUCCESS);
    }
    Ok(ExitCode::FAILURE)
}
