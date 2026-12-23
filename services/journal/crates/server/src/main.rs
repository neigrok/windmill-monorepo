use std::env;
use std::process::ExitCode;
use std::sync::Arc;

use server::config::Config;
use server::service::Service;
use service_shell::clock::WallClock;
use service_shell::settings::Variables;
use service_shell::telemetry::Telemetry;
use tokio_util::sync::CancellationToken;

// A failure is printed once, worded, to stderr, and the process exits 1; one of the start or the serving is logged too.
#[tokio::main]
async fn main() -> ExitCode {
    let variables = Variables::new(env::vars_os().collect());
    let config = match Config::new(&variables) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("windmill-journal: {error}");
            return ExitCode::FAILURE;
        }
    };
    let telemetry = match Telemetry::start(config.settings().telemetry()) {
        Ok(telemetry) => telemetry,
        Err(error) => {
            eprintln!("windmill-journal: {error}");
            return ExitCode::FAILURE;
        }
    };

    let ran = Service::run(&config, Arc::new(WallClock), CancellationToken::new()).await;
    telemetry.stop();

    let Err(error) = ran else {
        return ExitCode::SUCCESS;
    };
    eprintln!("windmill-journal: {error}");
    ExitCode::FAILURE
}
