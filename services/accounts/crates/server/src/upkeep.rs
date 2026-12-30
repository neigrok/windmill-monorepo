use std::time::Duration;

use actions::action::{Action, Workbench};
use actions::drop_expired::DropExpired;
use actions::owe_erasures::OweErasures;
use domain::retention::RetentionWindows;
use tokio::time::sleep;
use tokio_util::sync::CancellationToken;

// Each hour: the accounts whose close is final begin to be erased, and the rows whose time is over go.
pub struct Upkeep {
    workbench: Workbench,
    windows: RetentionWindows,
}

impl Upkeep {
    // A service that keeps starting anew deletes nothing.
    const FIRST: Duration = Duration::from_secs(5 * 60);
    const PERIOD: Duration = Duration::from_secs(60 * 60);

    pub fn new(workbench: Workbench, windows: RetentionWindows) -> Self {
        Self { workbench, windows }
    }

    pub async fn sweep(self, stop: CancellationToken) {
        let pace = async {
            sleep(Self::FIRST).await;
            loop {
                self.pass().await;
                sleep(Self::PERIOD).await;
            }
        };
        tokio::select! {
            () = pace => {}
            () = stop.cancelled() => {}
        }
    }

    // One half that fails leaves the other to its work, and both to the next hour.
    async fn pass(&self) {
        if let Err(error) = OweErasures::new(self.workbench.clone()).run(&()).await {
            tracing::error!(%error, "the accounts whose close is final could not be found");
        }

        match DropExpired::new(self.workbench.clone(), self.windows).drop_rows().await {
            Ok(dropped) => {
                if dropped.apple_revokes > 0 {
                    tracing::warn!(
                        given_up = dropped.apple_revokes,
                        "Apple did not take these revokes in 30 days, and is asked no more"
                    );
                }
                tracing::info!(?dropped, "the rows whose time was over are gone");
            }
            Err(error) => {
                tracing::error!(%error, "the rows whose time is over could not be dropped")
            }
        }
    }
}
