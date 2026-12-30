use std::env;
use std::process::ExitCode;

use server::service::Service;
use server::settings::Settings;
use service_process::environment::Variables;
use service_process::telemetry::Telemetry;

// A failure is printed once, worded, to stderr, and the process exits 1; one of the start is reported too.
#[tokio::main]
async fn main() -> ExitCode {
    let variables = Variables::new(env::vars_os().collect());
    let settings = match Settings::new(&variables) {
        Ok(settings) => settings,
        Err(error) => {
            eprintln!("windmill-accounts: {error}");
            return ExitCode::FAILURE;
        }
    };
    // Asked of a candidate by a deploy, before anything that serves is replaced.
    if env::args().nth(1).as_deref() == Some("--check-settings") {
        return ExitCode::SUCCESS;
    }

    let telemetry = match Telemetry::start(&settings.telemetry) {
        Ok(telemetry) => telemetry,
        Err(error) => {
            eprintln!("windmill-accounts: {error}");
            return ExitCode::FAILURE;
        }
    };

    let ran = Service::run(settings).await;
    if let Err(error) = &ran {
        tracing::error!(%error, "the accounts service did not start");
        eprintln!("windmill-accounts: {error}");
    }
    telemetry.stop();

    match ran {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}
