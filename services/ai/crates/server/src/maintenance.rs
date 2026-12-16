use crate::{
    Service,
    config::SWEEP_EVERY,
    ledger::{database, lifecycle, report_lock_lost},
    telemetry::{LedgerOperation, report_events},
};
use ai_domain::LedgerEvent;
use ai_storage::LockClaim;
use std::{sync::Arc, time::Instant};

pub struct Maintenance {
    service: Arc<Service>,
    swept_at: Instant,
}

impl Maintenance {
    pub fn new(service: Arc<Service>) -> Self {
        Self {
            service,
            swept_at: Instant::now(),
        }
    }

    pub async fn run(&mut self) {
        let ledger = &self.service.ledger;

        let claim = database(LedgerOperation::AcquireLock, ledger.acquire_lock()).await;
        let sweep_due = match claim {
            Ok(LockClaim::Kept) => self.swept_at.elapsed() >= SWEEP_EVERY,
            Ok(LockClaim::Taken) => {
                report_lock_lost();
                true
            }
            Ok(LockClaim::HeldElsewhere) => {
                report_lock_lost();
                return;
            }
            Err(_) => return,
        };

        if sweep_due {
            self.swept_at = Instant::now();
            let Ok(_lifecycle) = lifecycle(&self.service).await else {
                return;
            };
            let active = self
                .service
                .active
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .iter()
                .copied()
                .collect::<Vec<_>>();
            let sweep = ledger.sweep(&active, self.service.now());
            if let Ok(outcome) = database(LedgerOperation::Sweep, sweep).await {
                report_events(outcome.failures, self.swept_at.elapsed());
            }
        }

        let drain_start = Instant::now();
        let drained = database(LedgerOperation::DrainEvents, ledger.drain_events()).await;
        if let Ok(events) = drained {
            for event in &events {
                if let LedgerEvent::SweepEnd { call_id, .. } = event {
                    self.service.results.remove(&call_id.to_string());
                }
            }
            report_events(events, drain_start.elapsed());
        }
    }
}
