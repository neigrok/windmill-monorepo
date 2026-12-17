use std::env;

use server::config::{Config, Variables};
use server::errors::ServiceError;
use server::service::Service;
use server::telemetry::Telemetry;
use tokio::signal::unix::{SignalKind, signal};
use tokio_util::sync::CancellationToken;

#[tokio::main]
async fn main() -> Result<(), ServiceError> {
    let variables = env::vars_os().map(|(name, value)| {
        let name = name.to_string_lossy().into_owned();
        let value = value.to_string_lossy().into_owned();
        (name, value)
    });
    let config = Config::new(&Variables::new(variables.collect()))?;
    let telemetry = Telemetry::start(config.telemetry());

    let served = async {
        let mut terminate = signal(SignalKind::terminate()).map_err(ServiceError::Signals)?;
        let mut interrupt = signal(SignalKind::interrupt()).map_err(ServiceError::Signals)?;
        let service = Service::start(&config).await?;

        let stop = CancellationToken::new();
        let signalled = stop.clone();
        tokio::spawn(async move {
            tokio::select! {
                _ = terminate.recv() => {}
                _ = interrupt.recv() => {}
            }
            tracing::info!("the service is asked to stop");
            signalled.cancel();
        });

        service.serve(stop).await?;
        Ok(())
    };
    let served = served.await;

    if let Err(error) = &served {
        tracing::error!(%error, "the service ended");
    }
    telemetry.stop();
    served
}
