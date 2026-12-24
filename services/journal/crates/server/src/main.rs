use std::env;
use std::io;
use std::process::ExitCode;
use std::sync::Arc;

use server::config::Config;
use server::service::Service;
use service_process::environment::Variables;
use service_process::telemetry::Telemetry;
use service_shell::clock::WallClock;
use tokio::runtime::Runtime;
use tokio_util::sync::CancellationToken;

// A failure is printed once, worded, to stderr, and the process exits 1; one of the start or the serving is logged too.
fn main() -> io::Result<ExitCode> {
    let variables = Variables::new(env::vars_os().collect());
    let config = match Config::new(&variables) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("windmill-journal: {error}");
            return Ok(ExitCode::FAILURE);
        }
    };
    let telemetry = match Telemetry::start(config.settings().telemetry()) {
        Ok(telemetry) => telemetry,
        Err(error) => {
            eprintln!("windmill-journal: {error}");
            return Ok(ExitCode::FAILURE);
        }
    };

    let runtime = Runtime::new()?;
    let service = Service::run(&config, Arc::new(WallClock), CancellationToken::new());
    let ran = runtime.block_on(service);
    // A page under comparison holds a thread for seconds and hears no stop, so the process ends without it.
    runtime.shutdown_background();
    telemetry.stop();

    let Err(error) = ran else {
        return Ok(ExitCode::SUCCESS);
    };
    eprintln!("windmill-journal: {error}");
    Ok(ExitCode::FAILURE)
}
