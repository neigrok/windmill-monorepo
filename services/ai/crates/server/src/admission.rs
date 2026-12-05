use crate::{
    Service,
    config::{READS_PER_MINUTE, WAITING_BOUND},
    guards::{Arrival, Ticket, Window, rate_key},
    ledger::{database, ledger_ready, lifecycle, prepare},
    principal_key,
    results::ResultEntry,
    telemetry::{self, LedgerOperation},
};
use ai_domain::*;
use std::sync::Arc;
use tokio::sync::OwnedSemaphorePermit;

pub struct ActiveCall {
    service: Arc<Service>,
    id: i64,
    _permit: OwnedSemaphorePermit,
}

impl ActiveCall {
    pub fn new(service: Arc<Service>, id: i64, permit: OwnedSemaphorePermit) -> Self {
        service
            .active
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id);
        Self {
            service,
            id,
            _permit: permit,
        }
    }
}

impl Drop for ActiveCall {
    fn drop(&mut self) {
        self.service
            .active
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.id);
    }
}

pub enum Arrived {
    Repeat(Call),
    New(Candidate),
}

pub struct Candidate {
    pub identity: Identity,
    pub allowance: Allowance,
    pub rule: TierRule,
    caller: CallerId,
    _ticket: Ticket,
}

pub enum Admitted {
    Repeat(Call),
    New(AdmittedCall),
}

pub struct AdmittedCall {
    pub call: Call,
    pub active: ActiveCall,
    pub entry: Arc<ResultEntry>,
    pub session: Option<OwnedSemaphorePermit>,
}

pub async fn arrive(
    service: &Service,
    identity: &Identity,
    id: String,
    capability: Capability,
) -> Result<Arrived, StaticCode> {
    let caller = CallerId::new(id);
    let puts_per_minute = service
        .policy
        .tiers
        .rows
        .iter()
        .map(|row| row.calls_per_minute as usize)
        .max()
        .unwrap_or_default()
        + READS_PER_MINUTE;
    if !service
        .rates
        .allow(rate_key(identity), Window::Put, puts_per_minute)
    {
        return Err(StaticCode::RateLimited);
    }
    let caller = caller.map_err(|_| StaticCode::CallIdMalformed)?;
    prepare(service, identity).await?;
    let ticket = loop {
        if let Some(call) = database(
            LedgerOperation::Lookup,
            service.ledger.lookup(&identity.principal, &caller),
        )
        .await?
        {
            if !service.rates.allow_read(identity) {
                return Err(StaticCode::RateLimited);
            }
            replay_call(call.capability, capability)?;
            return Ok(Arrived::Repeat(call));
        }
        match service.arrivals.enter(identity, &caller) {
            Arrival::Entered(ticket) => break ticket,
            Arrival::Behind(waiter) => tokio::select! {
                () = waiter => {}
                () = tokio::time::sleep(WAITING_BOUND) => return Err(StaticCode::WaitingFull),
                () = service.drain.cancelled() => return Err(StaticCode::Draining),
            },
            Arrival::Full(code) => return Err(code),
        }
    };
    if service.drain.is_cancelled() {
        return Err(StaticCode::Draining);
    }
    if service.calls.available_permits() == 0
        || (capability == Capability::Transcription && service.sessions.available_permits() == 0)
    {
        return Err(StaticCode::Busy);
    }
    let allowance = database(
        LedgerOperation::Allowance,
        service.ledger.allowance(identity, service.now()),
    )
    .await?;
    let rule = service.policy.tiers.row(allowance.tier)?.clone();
    if !service.rates.allow(
        rate_key(identity),
        Window::CallStart,
        rule.calls_per_minute as usize,
    ) {
        return Err(StaticCode::RateLimited);
    }
    if !ledger_ready(&service.ledger).await {
        return Err(StaticCode::AccountingUnavailable);
    }
    allowance.admits(capability)?;
    Ok(Arrived::New(Candidate {
        identity: identity.clone(),
        allowance,
        rule,
        caller,
        _ticket: ticket,
    }))
}

pub async fn fuse(service: &Service, provider: Provider) -> Result<(), StaticCode> {
    if database(
        LedgerOperation::Fuse,
        service.ledger.fuse(provider, service.now()),
    )
    .await?
    .paused
    {
        telemetry::report_fuse(provider);
        return Err(StaticCode::Paused);
    }
    Ok(())
}

pub async fn admit(
    service: &Arc<Service>,
    candidate: Candidate,
    label: String,
    requested: ModelClass,
    route: ModelRoute,
    reservation: Reservation,
) -> Result<Admitted, StaticCode> {
    let provider = route.provider;
    let capability = reservation.capability();
    let permit = service
        .calls
        .clone()
        .try_acquire_owned()
        .map_err(|_| StaticCode::Busy)?;
    let session = match capability {
        Capability::Transcription => Some(
            service
                .sessions
                .clone()
                .try_acquire_owned()
                .map_err(|_| StaticCode::Busy)?,
        ),
        Capability::Text => None,
    };
    let _lifecycle = lifecycle(service).await?;
    if service.drain.is_cancelled() {
        return Err(StaticCode::Draining);
    }
    let admission = Admission {
        attempt: Attempt::new(uuid::Uuid::new_v4().simple().to_string()),
        identity: candidate.identity,
        caller_id: candidate.caller,
        label,
        requested,
        expected_route: route,
        reservation,
    };
    let call = match database(
        LedgerOperation::Admit,
        service.ledger.admit(admission.clone(), service.now()),
    )
    .await
    {
        Ok(AdmissionOutcome::Admitted(call)) => call,
        Ok(AdmissionOutcome::Existing(call)) => return Ok(Admitted::Repeat(call)),
        Err(StaticCode::Paused) => {
            telemetry::report_fuse(provider);
            return Err(StaticCode::Paused);
        }
        Err(StaticCode::AccountingUnavailable) => {
            let started = std::time::Instant::now();
            let withdrawn = database(
                LedgerOperation::Withdraw,
                service.ledger.withdraw(&admission, service.now()),
            )
            .await;
            tracing::info!(
                operation = "call.withdraw",
                product = "ai",
                door = "public",
                id = withdrawn.ok().flatten(),
                outcome = match withdrawn {
                    Ok(Some(_)) => "withdrawn",
                    Ok(None) => "none",
                    Err(code) => code.as_str(),
                },
                duration_ms = started.elapsed().as_millis() as u64,
                "write"
            );
            return Err(StaticCode::AccountingUnavailable);
        }
        Err(code) => return Err(code),
    };
    let entry = service.results.create(
        call.id.to_string(),
        principal_key(&call.principal),
        capability == Capability::Transcription,
    );
    let active = ActiveCall::new(service.clone(), call.id, permit);
    Ok(Admitted::New(AdmittedCall {
        call,
        active,
        entry,
        session,
    }))
}
