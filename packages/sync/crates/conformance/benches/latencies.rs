use std::env;
use std::error::Error;
use std::time::Duration;

use criterion::Criterion;
use sqlx::postgres::PgConnectOptions;
use sync_conformance::errors::LatencyError;
use sync_conformance::latency::boot_page::BootPage;
use sync_conformance::latency::decision_stages::DecisionStages;
use sync_conformance::latency::fan_out::FanOut;
use sync_conformance::latency::postgres_push::PostgresPush;
use sync_conformance::latency::scenario::Scenario;
use sync_conformance::latency::scratch_database::ScratchDatabase;
use tokio::runtime::{Builder, Runtime};

// Every latency budget of sync-server.md §12.5 under criterion, for reading one closely and comparing it
// between trees (`--save-baseline`, `--baseline`). The two over PostgreSQL run only where
// SYNC_TEST_DATABASE_URL names a database. CI's check is the `latencies` binary.
fn main() -> Result<(), Box<dyn Error>> {
    let runtime = Builder::new_current_thread().enable_all().build()?;
    let mut criterion = Criterion::default().configure_from_args();

    bench(&mut criterion, &runtime, &mut DecisionStages::new()?)?;
    bench(
        &mut criterion,
        &runtime,
        &mut runtime.block_on(FanOut::new())?,
    )?;

    if let Ok(url) = env::var("SYNC_TEST_DATABASE_URL") {
        let maintenance: PgConnectOptions = url.parse()?;

        let database = runtime.block_on(ScratchDatabase::new(&maintenance, "push_bench"))?;
        let pushed =
            runtime.block_on(PostgresPush::new(database.options())).and_then(|mut push| {
                let benched = bench(&mut criterion, &runtime, &mut push);
                runtime.block_on(push.close());
                benched
            });
        runtime.block_on(database.drop())?;
        pushed?;

        let database = runtime.block_on(ScratchDatabase::new(&maintenance, "boot_bench"))?;
        let booted =
            runtime.block_on(BootPage::new(database.options(), 10_000)).and_then(|mut boot| {
                let benched = bench(&mut criterion, &runtime, &mut boot);
                runtime.block_on(boot.close());
                benched
            });
        runtime.block_on(database.drop())?;
        booted?;
    }

    criterion.final_summary();
    Ok(())
}

// One scenario's runs timed by criterion, each run's own time summed, so whatever readies a run is left out
// as the load test leaves it out; the first run that answers otherwise ends it.
fn bench<S: Scenario>(
    criterion: &mut Criterion,
    runtime: &Runtime,
    scenario: &mut S,
) -> Result<(), LatencyError> {
    let mut failed = None;
    criterion.bench_function(S::NAME, |bencher| {
        bencher.iter_custom(|iterations| {
            let mut total = Duration::ZERO;
            for _ in 0..iterations {
                match runtime.block_on(scenario.time_once()) {
                    Ok(elapsed) => total += elapsed,
                    Err(error) => {
                        failed = Some(error);
                        break;
                    }
                }
            }
            total
        })
    });

    match failed {
        Some(error) => Err(error),
        None => Ok(()),
    }
}
