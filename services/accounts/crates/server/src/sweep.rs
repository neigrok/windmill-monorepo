use std::future::Future;
use std::time::Duration;

use actions::action::ActionError;
use storage::errors::StoreFault;
use tokio::time::sleep;
use tokio_util::sync::CancellationToken;

// Work that is looked for again and again until the service stops. What a stop cuts off comes due again.
pub trait Sweep: Send + Sync + Sized {
    const PERIOD: Duration;
    // What waits while the database is away.
    const WORK: &str;

    fn pass(&self) -> impl Future<Output = Result<(), ActionError>> + Send;

    fn sweep(self, stop: CancellationToken) -> impl Future<Output = ()> + Send {
        async move {
            let pace = async {
                loop {
                    sleep(Self::PERIOD).await;
                    if let Err(error) = self.pass().await {
                        Self::log_fault(&error);
                    }
                }
            };
            tokio::select! {
                () = pace => {}
                () = stop.cancelled() => {}
            }
        }
    }

    // A pass that failed begins again soon, so only what will not pass by itself is a fault.
    fn log_fault(error: &ActionError) {
        let work = Self::WORK;
        match error {
            ActionError::Contended { .. } | ActionError::Store(StoreFault::Unreachable) => {
                tracing::warn!(%error, work, "a sweep waits for the database");
            }
            ActionError::Store(StoreFault::Refused { .. } | StoreFault::Unread { .. }) => {
                tracing::error!(%error, work, "what a sweep looks after could not be read or kept");
            }
        }
    }
}
