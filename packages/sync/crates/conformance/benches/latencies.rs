use std::env;
use std::error::Error;
use std::time::Duration;

use criterion::Criterion;
use sync_conformance::errors::LatencyError;
use sync_conformance::latency::boot_page::BootPage;
use sync_conformance::latency::decision_stages::DecisionStages;
use sync_conformance::latency::fan_out::FanOut;
use sync_conformance::latency::postgres_push::PostgresPush;
use sync_conformance::latency::scenario::Scenario;
use sync_conformance::latency::scratch_database::ScratchDatabase;
use tokio::runtime::{Builder, Runtime};

// The latency scenarios under criterion, for reading one closely; CI's check is the `latencies` binary.
fn main() -> Result<(), Box<dyn Error>> {
    let runtime = Builder::new_current_thread().enable_all().build()?;
    let mut criterion = Criterion::default().configure_from_args();

    bench(&mut criterion, &runtime, DecisionStages::new()?)?;
    bench(&mut criterion, &runtime, runtime.block_on(FanOut::new())?)?;

    if env::var(ScratchDatabase::VARIABLE).is_ok() {
        bench(
            &mut criterion,
            &runtime,
            runtime.block_on(PostgresPush::new())?,
        )?;
        bench(&mut criterion, &runtime, runtime.block_on(BootPage::new())?)?;
    }

    criterion.final_summary();
    Ok(())
}

// Each run's own time summed, as the load test times it; the first run that answers otherwise ends it.
fn bench<S: Scenario>(
    criterion: &mut Criterion,
    runtime: &Runtime,
    mut scenario: S,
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
    let closed = runtime.block_on(scenario.close());

    match failed {
        Some(error) => Err(error),
        None => closed,
    }
}
