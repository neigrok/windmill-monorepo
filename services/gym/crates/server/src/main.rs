use std::env;
use std::process::ExitCode;
use std::sync::Arc;

use server::product::GYM;
use server::service::Service;
use service_process::environment::Variables;
use service_process::telemetry::Telemetry;
use service_shell::clock::WallClock;
use service_shell::settings::Settings;
use tokio_util::sync::CancellationToken;

// A failure is printed once, worded, to stderr, and the process exits 1; one of the start or the serving is logged too.
#[tokio::main]
async fn main() -> ExitCode {
    let variables = Variables::new(env::vars_os().collect());
    let settings = match Settings::new(GYM, &variables) {
        Ok(settings) => settings,
        Err(error) => {
            eprintln!("windmill-gym: {error}");
            return ExitCode::FAILURE;
        }
    };
    let telemetry = match Telemetry::start(settings.telemetry()) {
        Ok(telemetry) => telemetry,
        Err(error) => {
            eprintln!("windmill-gym: {error}");
            return ExitCode::FAILURE;
        }
    };

    let ran = Service::run(&settings, Arc::new(WallClock), CancellationToken::new()).await;
    telemetry.stop();

    let Err(error) = ran else {
        return ExitCode::SUCCESS;
    };
    eprintln!("windmill-gym: {error}");
    ExitCode::FAILURE
}
