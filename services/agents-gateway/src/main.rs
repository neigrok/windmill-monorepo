use std::env;
use std::process::ExitCode;

use agents_gateway::config::Config;
use agents_gateway::service::Service;
use service_process::environment::Variables;
use service_process::telemetry::Telemetry;

// A failure is printed once, worded, to stderr, and the process exits 1; one of the start is reported too.
#[tokio::main]
async fn main() -> ExitCode {
    let variables = Variables::new(env::vars_os().collect());
    let config = match Config::new(&variables) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("windmill-agents-gateway: {error}");
            return ExitCode::FAILURE;
        }
    };
    let telemetry = match Telemetry::start(config.telemetry()) {
        Ok(telemetry) => telemetry,
        Err(error) => {
            eprintln!("windmill-agents-gateway: {error}");
            return ExitCode::FAILURE;
        }
    };

    let ran = Service::run(&config).await;
    if let Err(error) = &ran {
        tracing::error!(%error, "the gateway did not start");
        eprintln!("windmill-agents-gateway: {error}");
    }
    telemetry.stop();

    match ran {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}
