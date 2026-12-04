use crate::{
    ActiveCall, Service,
    config::ARRIVALS_PER_PRINCIPAL,
    database,
    guards::{Arrival, Ticket},
    ledger_ready, lifecycle, prepare, principal_key, rate_key, read_rate,
    results::ResultEntry,
    telemetry,
};
use ai_domain::*;
use std::sync::Arc;
use tokio::sync::OwnedSemaphorePermit;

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
    let caller = match CallerId::new(id) {
        Ok(caller) => caller,
        Err(code) if read_rate(service, identity) => {
            prepare(service, identity).await?;
            return Err(code);
        }
        Err(_) => return Err(StaticCode::RateLimited),
    };
    let ticket = loop {
        match service
            .arrivals
            .enter(identity, &caller, ARRIVALS_PER_PRINCIPAL)
        {
            Arrival::Entered(ticket) => break ticket,
            Arrival::Behind(released) => tokio::select! {
                () = released => {}
                () = service.drain.cancelled() => return Err(StaticCode::Busy),
            },
            Arrival::Full => return Err(StaticCode::Busy),
        }
    };
    if let Some(call) = database(
        "ledger.lookup",
        service.ledger.lookup(&identity.principal, &caller),
    )
    .await?
    {
        if !read_rate(service, identity) {
            return Err(StaticCode::RateLimited);
        }
        replay_call(call.capability, capability)?;
        return Ok(Arrived::Repeat(call));
    }
    let full = service.calls.available_permits() == 0
        || (capability == Capability::Transcription && service.sessions.available_permits() == 0);
    if service.drain.is_cancelled() || full {
        return Err(StaticCode::Busy);
    }
    prepare(service, identity).await?;
    let allowance = database(
        "ledger.allowance",
        service.ledger.allowance(identity, service.now()),
    )
    .await?;
    let rule = service.policy.tiers.row(allowance.tier)?.clone();
    if !service
        .rates
        .allow(rate_key(identity), true, rule.calls_per_minute as usize)
    {
        return Err(StaticCode::RateLimited);
    }
    if !ledger_ready(&service.ledger).await {
        return Err(StaticCode::AccountingUnavailable);
    }
    if capability == Capability::Transcription && !allowance.transcription {
        return Err(StaticCode::FundingRequired);
    }
    if allowance.code != StaticCode::Ok {
        return Err(allowance.code);
    }
    Ok(Arrived::New(Candidate {
        identity: identity.clone(),
        allowance,
        rule,
        caller,
        _ticket: ticket,
    }))
}

pub async fn fuse(service: &Service, provider: Provider) -> Result<(), StaticCode> {
    if database("ledger.fuse", service.ledger.fuse(provider, service.now()))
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
        return Err(StaticCode::Busy);
    }
    let admission = Admission {
        identity: candidate.identity,
        caller_id: candidate.caller,
        label,
        requested,
        expected_route: route,
        reservation,
    };
    let call = match database(
        "ledger.admit",
        service.ledger.admit(admission, service.now()),
    )
    .await
    {
        Ok(AdmissionOutcome::Admitted(call)) => call,
        Ok(AdmissionOutcome::Existing(call)) => return Ok(Admitted::Repeat(call)),
        Err(StaticCode::Paused) => {
            telemetry::report_fuse(provider);
            return Err(StaticCode::Paused);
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
