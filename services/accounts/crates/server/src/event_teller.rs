use std::sync::Arc;
use std::time::Duration;

use actions::action::{Action, ActionError, Workbench};
use actions::settle_event::{AnsweredEvent, SettleEvent};
use domain::telemetry::{Analytics, EventBatch, Hearing, ToldEvent};
use tokio::sync::Mutex;
use tokio::sync::mpsc::{self, Receiver, Sender};
use tokio::time::sleep;
use tokio_util::sync::CancellationToken;
use vendors::amplitude::Amplitude;

use crate::sweep::Sweep;

// Tells product analytics what the apps told us. Our own table has it already, so what is not heard after a few tries is let go.
pub struct EventTeller {
    analytics: Arc<Amplitude>,
    sender: Sender<Vec<ToldEvent>>,
    waiting: Mutex<Receiver<Vec<ToldEvent>>>,
}

impl EventTeller {
    const MOST_WAITING: usize = 1_000;
    const ATTEMPTS: u32 = 3;
    const OPERATION: &str = "accounts.tell app events";

    pub fn new(analytics: Arc<Amplitude>) -> Self {
        let (sender, waiting) = mpsc::channel(Self::MOST_WAITING);
        Self {
            analytics,
            sender,
            waiting: Mutex::new(waiting),
        }
    }

    // Keeps no request waiting. While analytics are away the queue fills, and then the newest are let go.
    pub fn tell_later(&self, batch: &EventBatch) {
        if self.sender.try_send(batch.told()).is_err() {
            tracing::warn!(
                operation = Self::OPERATION,
                outcome = "let go",
                "the queue is full"
            );
        }
    }

    pub async fn run(&self, stop: CancellationToken) {
        let mut waiting = self.waiting.lock().await;
        let telling = async {
            while let Some(events) = waiting.recv().await {
                self.tell(&events).await;
            }
        };
        tokio::select! {
            () = telling => {}
            () = stop.cancelled() => {}
        }
    }

    async fn tell(&self, events: &[ToldEvent]) {
        let operation = Self::OPERATION;
        let count = events.len();
        for attempt in 1..=Self::ATTEMPTS {
            match self.analytics.tell(events).await {
                Hearing::Heard => return,
                Hearing::Refused(status) => {
                    tracing::error!(operation, outcome = "refused", status, count);
                    return;
                }
                Hearing::Unanswered(fault) if attempt == Self::ATTEMPTS => {
                    tracing::warn!(operation, outcome = "let go", fault, count, attempt);
                }
                Hearing::Unanswered(_) => sleep(Duration::from_secs(attempt.into())).await,
            }
        }
    }
}

// Tells them the service's own events, each until it is heard: no one else will tell of it.
pub struct UntoldEvents {
    workbench: Workbench,
    analytics: Arc<Amplitude>,
}

impl UntoldEvents {
    const MOST_AT_ONCE: i64 = 50;

    pub fn new(workbench: Workbench, analytics: Arc<Amplitude>) -> Self {
        Self {
            workbench,
            analytics,
        }
    }
}

impl Sweep for UntoldEvents {
    const PERIOD: Duration = Duration::from_secs(10);
    const WORK: &str = "the service's own events, owed to product analytics";

    async fn pass(&self) -> Result<(), ActionError> {
        let now = self.workbench.clock.now();
        let untold = self.workbench.database.events().find_untold(now, Self::MOST_AT_ONCE).await;
        let untold = untold.map_err(ActionError::Store)?;

        let settle = SettleEvent::new(self.workbench.clone());
        for event in untold {
            let hearing = self.analytics.tell(std::slice::from_ref(event.event())).await;
            let answered = AnsweredEvent {
                key: event.key().to_owned(),
                hearing,
            };
            let Some(settled) = settle.run(&answered).await? else {
                continue;
            };

            let operation = "accounts.tell own event";
            let attempt = settled.attempts();
            let name = event.event().name.as_str();
            match hearing {
                _ if settled.is_to_report(hearing) => {
                    tracing::error!(operation, ?hearing, event = name, attempt);
                }
                Hearing::Heard => {
                    tracing::info!(operation, outcome = "heard", event = name, attempt);
                }
                Hearing::Refused(_) | Hearing::Unanswered(_) => {
                    tracing::warn!(operation, ?hearing, event = name, attempt);
                }
            }

            // Away for one is away for the next.
            if matches!(hearing, Hearing::Unanswered(_)) {
                break;
            }
        }
        Ok(())
    }
}
