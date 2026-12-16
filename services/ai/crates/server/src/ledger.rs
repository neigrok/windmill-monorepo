use crate::{
    Service,
    admission::ActiveCall,
    config::{DATABASE_DEADLINE, SETTLE_REFUSALS, SETTLE_RETRY},
    telemetry::{self, LedgerOperation, report_events},
};
use ai_domain::*;
use ai_storage::{Cause, Ledger, LedgerError};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::oneshot;

const SETTLE_ATTEMPT_PAUSE: Duration = Duration::from_secs(1);

pub async fn database<T>(
    operation: LedgerOperation,
    request: impl std::future::Future<Output = Result<T, LedgerError>>,
) -> Result<T, StaticCode> {
    match tokio::time::timeout(DATABASE_DEADLINE, request)
        .await
        .unwrap_or(Err(Cause::Deadline.into()))
    {
        Ok(value) => Ok(value),
        Err(LedgerError::Refused(code)) => Err(code),
        Err(LedgerError::Unavailable(cause)) => {
            telemetry::report_failure(
                operation,
                StaticCode::AccountingUnavailable.as_str(),
                Some(cause.as_str()),
            );
            Err(StaticCode::AccountingUnavailable)
        }
    }
}

pub async fn dispatch(service: &Service, id: i64) -> Result<(), StaticCode> {
    if service.drain.is_cancelled() {
        return Err(StaticCode::Draining);
    }
    database(
        LedgerOperation::Dispatch,
        service.ledger.dispatch(id, service.now()),
    )
    .await
}

pub async fn lifecycle(service: &Service) -> Result<tokio::sync::MutexGuard<'_, ()>, StaticCode> {
    tokio::time::timeout(DATABASE_DEADLINE, service.lifecycle.lock())
        .await
        .map_err(|_| {
            telemetry::report_failure(
                LedgerOperation::Lifecycle,
                StaticCode::AccountingUnavailable.as_str(),
                Some(Cause::Deadline.as_str()),
            );
            StaticCode::AccountingUnavailable
        })
}

pub async fn ledger_ready(ledger: &Ledger) -> bool {
    let ready = tokio::time::timeout(DATABASE_DEADLINE, ledger.lock_alive())
        .await
        .unwrap_or(false);
    if !ready {
        report_lock_lost();
    }
    ready
}

pub fn report_lock_lost() {
    telemetry::report_failure(
        LedgerOperation::Lock,
        StaticCode::AccountingUnavailable.as_str(),
        Some(Cause::LockNotHeld.as_str()),
    );
}

pub async fn prepare(service: &Service, identity: &Identity) -> Result<(), StaticCode> {
    let started = Instant::now();
    let preparation = database(
        LedgerOperation::Prepare,
        service.ledger.prepare(identity, service.now()),
    )
    .await?;
    report_events(preparation.events, started.elapsed());
    Ok(())
}

pub async fn settle(
    service: Arc<Service>,
    call: Call,
    mut settlement: Settlement,
    active: ActiveCall,
    signal: telemetry::CallSignal,
) -> Option<NanoUsd> {
    let (sender, receiver) = oneshot::channel();
    tokio::spawn(async move {
        let mut sender = Some(sender);
        let start = Instant::now();
        let mut reported = false;
        let mut refusals = 0;
        loop {
            match tokio::time::timeout(
                DATABASE_DEADLINE,
                service
                    .ledger
                    .settle(call.id, settlement.clone(), service.now()),
            )
            .await
            .unwrap_or(Err(Cause::Deadline.into()))
            {
                Ok(outcome) => {
                    drop(active);
                    if let Some(sender) = sender.take() {
                        let _ = sender.send(Some(outcome.charged));
                    }
                    if outcome.excess > NanoUsd::ZERO {
                        telemetry::report_failure(
                            LedgerOperation::Settle,
                            "reservation_excess",
                            None,
                        );
                    }
                    if outcome.state == CallState::Assumed {
                        telemetry::report_failure(LedgerOperation::Settle, "assumed", None);
                    }
                    signal
                        .finish(&call, &settlement, &outcome, service.config.environment)
                        .await;
                    break;
                }
                Err(LedgerError::Refused(StaticCode::UnpricedUsage)) => {
                    settlement.charge = Charge::Assumed;
                }
                Err(LedgerError::Refused(StaticCode::CallUnknown)) => {
                    telemetry::report_call_failure(
                        LedgerOperation::Settle,
                        StaticCode::CallUnknown.as_str(),
                        None,
                        call.id,
                    );
                    drop(active);
                    if let Some(sender) = sender.take() {
                        let _ = sender.send(None);
                    }
                    break;
                }
                Err(LedgerError::Refused(code)) => {
                    if !reported {
                        telemetry::report_failure(LedgerOperation::Settle, code.as_str(), None);
                        reported = true;
                    }
                    refusals += 1;
                    if refusals == SETTLE_REFUSALS {
                        settlement.charge = Charge::Assumed;
                        settlement.provider_request_id = None;
                    }
                }
                Err(LedgerError::Unavailable(cause)) if !reported => {
                    telemetry::report_failure(
                        LedgerOperation::Settle,
                        StaticCode::AccountingUnavailable.as_str(),
                        Some(cause.as_str()),
                    );
                    reported = true;
                }
                Err(_) => {}
            }
            if start.elapsed() >= SETTLE_RETRY
                && let Some(sender) = sender.take()
            {
                let _ = sender.send(None);
            }
            tokio::time::sleep(SETTLE_ATTEMPT_PAUSE).await;
        }
    });
    receiver.await.unwrap_or(None)
}
