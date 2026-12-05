use crate::config::CALLS_PAGE;
use ai_domain::*;
use ai_providers::AssistantMessage;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct FundRequest {
    pub account_id: String,
    pub plan: String,
    pub period: PeriodRequest,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PeriodRequest {
    pub start: i64,
    pub end: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CloseRequest {
    pub closed_at: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CorrectRequest {
    pub charged: String,
}

#[derive(Serialize)]
pub struct HealthResponse {
    pub status: &'static str,
}

#[derive(Serialize)]
pub struct RefusalResponse {
    pub allowance: Option<AllowanceResponse>,
    pub code: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AllowanceResponse {
    budget_resets_at: Option<i64>,
    capabilities: CapabilitiesResponse,
    code: &'static str,
    limit: String,
    period: &'static str,
    remaining: String,
    reserved: String,
    resets_at: Option<i64>,
    tier: &'static str,
    used: String,
}

#[derive(Serialize)]
struct CapabilitiesResponse {
    text: TextClassesResponse,
    transcription: bool,
}

#[derive(Serialize)]
struct TextClassesResponse {
    large: &'static str,
    medium: &'static str,
    small: &'static str,
}

impl AllowanceResponse {
    pub fn new(allowance: &Allowance) -> Option<Self> {
        if allowance.tier == Tier::Background {
            return None;
        }
        Some(Self {
            budget_resets_at: allowance.budget_resets_at,
            capabilities: CapabilitiesResponse {
                text: TextClassesResponse {
                    large: allowance.text[0].as_str(),
                    medium: allowance.text[1].as_str(),
                    small: allowance.text[2].as_str(),
                },
                transcription: allowance.transcription,
            },
            code: allowance.code.as_str(),
            limit: allowance.limit.usd(),
            period: allowance.period.as_str(),
            remaining: allowance.remaining.usd(),
            reserved: allowance.reserved.usd(),
            resets_at: allowance.resets_at,
            tier: allowance.tier.as_str(),
            used: allowance.used.usd(),
        })
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusResponse {
    call_id: String,
    capability: &'static str,
    charged: Option<String>,
    code: Option<&'static str>,
    ended_at: Option<i64>,
    served: &'static str,
    state: &'static str,
    stop: Option<&'static str>,
}

impl StatusResponse {
    pub fn new(call: &Call) -> Self {
        Self {
            call_id: call.caller_id.as_str().to_owned(),
            capability: call.capability.as_str(),
            charged: call.charged.map(NanoUsd::usd),
            code: call.code.map(StaticCode::as_str),
            ended_at: call.ended_at,
            served: call.route.served.as_str(),
            state: call.state.as_str(),
            stop: call.stop.map(Stop::as_str),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextStartedResponse {
    call_id: String,
    max_tokens: Option<u32>,
    served: &'static str,
}

impl TextStartedResponse {
    pub fn new(call: &Call) -> Self {
        Self {
            call_id: call.caller_id.as_str().to_owned(),
            max_tokens: call.max_tokens,
            served: call.route.served.as_str(),
        }
    }
}

#[derive(Serialize)]
pub struct TextDeltaResponse {
    pub delta: String,
}

#[derive(Serialize)]
pub struct ToolCallResponse<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub input: &'a Value,
}

#[derive(Serialize)]
pub struct TextEndedResponse<'a> {
    pub stop: Option<&'static str>,
    pub message: Option<&'a AssistantMessage>,
    pub charged: Option<String>,
    pub allowance: Option<AllowanceResponse>,
}

#[derive(Serialize)]
pub struct TextFailedResponse {
    pub allowance: Option<AllowanceResponse>,
    pub charged: Option<String>,
    pub code: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveStartedResponse {
    call_id: String,
    remaining_seconds: u64,
    #[serde(rename = "type")]
    kind: &'static str,
}

impl LiveStartedResponse {
    pub fn new(call: &Call, remaining_seconds: u64) -> Self {
        Self {
            call_id: call.caller_id.as_str().to_owned(),
            remaining_seconds,
            kind: "started",
        }
    }
}

#[derive(Serialize)]
#[serde(untagged)]
pub enum LiveTranscriptResponse {
    Text {
        delta: String,
        turn: usize,
        #[serde(rename = "type")]
        kind: &'static str,
    },
    Turn {
        text: String,
        turn: usize,
        #[serde(rename = "type")]
        kind: &'static str,
    },
}

impl LiveTranscriptResponse {
    pub fn text(turn: usize, delta: String) -> Self {
        Self::Text {
            delta,
            turn,
            kind: "text",
        }
    }

    pub fn turn(turn: usize, text: String) -> Self {
        Self::Turn {
            text,
            turn,
            kind: "turn",
        }
    }
}

#[derive(Serialize)]
pub struct LiveTerminalResponse {
    allowance: Option<AllowanceResponse>,
    charged: Option<String>,
    code: Option<&'static str>,
    seconds: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    stop: Option<&'static str>,
    text: String,
    #[serde(rename = "type")]
    kind: &'static str,
}

impl LiveTerminalResponse {
    pub fn failed(
        code: StaticCode,
        text: String,
        seconds: u64,
        charged: Option<NanoUsd>,
        allowance: Option<AllowanceResponse>,
    ) -> Self {
        Self {
            allowance,
            charged: charged.map(NanoUsd::usd),
            code: Some(code.as_str()),
            seconds,
            stop: None,
            text,
            kind: "failed",
        }
    }

    pub fn ended(
        stop: Stop,
        code: Option<StaticCode>,
        text: String,
        seconds: u64,
        charged: Option<NanoUsd>,
        allowance: Option<AllowanceResponse>,
    ) -> Self {
        Self {
            allowance,
            charged: charged.map(NanoUsd::usd),
            code: code.map(StaticCode::as_str),
            seconds,
            stop: Some(stop.as_str()),
            text,
            kind: "ended",
        }
    }

    pub fn kind(&self) -> &'static str {
        self.kind
    }
}

#[derive(Serialize)]
pub struct GrantOutcomeResponse {
    pub outcome: &'static str,
}

#[derive(Serialize)]
pub struct CorrectionResponse {
    pub charged: String,
    pub replay: bool,
    pub state: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CallResponse {
    audio_bytes: u64,
    audio_seconds: u64,
    call_id: String,
    capability: &'static str,
    charged: Option<String>,
    client: &'static str,
    code: Option<&'static str>,
    created_at: i64,
    ended_at: Option<i64>,
    id: i64,
    label: String,
    max_tokens: Option<u32>,
    model: String,
    original_charge: Option<String>,
    price_version: String,
    principal: PrincipalResponse,
    provider: &'static str,
    provider_request_id: Option<String>,
    requested: &'static str,
    reservation: String,
    served: &'static str,
    slices: u32,
    state: &'static str,
    stop: Option<&'static str>,
    tier: &'static str,
    turns: u32,
    usage: Option<UsageResponse>,
}

#[derive(Serialize)]
struct PrincipalResponse {
    id: String,
    kind: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UsageResponse {
    cache_read: u64,
    cache_write: u64,
    cache_write_1h: u64,
    input: u64,
    output: u64,
}

impl CallResponse {
    pub fn new(call: &Call) -> Self {
        Self {
            audio_bytes: call.audio_bytes,
            audio_seconds: call.audio_seconds,
            call_id: call.caller_id.as_str().to_owned(),
            capability: call.capability.as_str(),
            charged: call.charged.map(NanoUsd::usd),
            client: call.client.as_str(),
            code: call.code.map(StaticCode::as_str),
            created_at: call.created_at,
            ended_at: call.ended_at,
            id: call.id,
            label: call.label.clone(),
            max_tokens: call.max_tokens,
            model: call.route.model.clone(),
            original_charge: call.original_charge.map(NanoUsd::usd),
            price_version: call.price_version.clone(),
            principal: PrincipalResponse {
                id: call.principal.id().to_owned(),
                kind: call.principal.kind(),
            },
            provider: call.route.provider.as_str(),
            provider_request_id: call.provider_request_id.clone(),
            requested: call.requested.as_str(),
            reservation: call.reservation.usd(),
            served: call.route.served.as_str(),
            slices: call.slices,
            state: call.state.as_str(),
            stop: call.stop.map(Stop::as_str),
            tier: call.tier.as_str(),
            turns: call.turns,
            usage: call.usage.map(|usage| UsageResponse {
                cache_read: usage.cache_read,
                cache_write: usage.cache_write,
                cache_write_1h: usage.cache_write_1h,
                input: usage.input,
                output: usage.output,
            }),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CallsResponse {
    calls: Vec<CallResponse>,
    next_before_id: Option<i64>,
}

impl CallsResponse {
    pub fn new(mut calls: Vec<Call>) -> Self {
        let more = calls.len() > CALLS_PAGE;
        calls.truncate(CALLS_PAGE);
        Self {
            calls: calls.iter().map(CallResponse::new).collect(),
            next_before_id: calls.last().map(|call| call.id).filter(|_| more),
        }
    }
}

#[derive(Serialize)]
struct PeriodResponse {
    end: i64,
    start: i64,
}

impl PeriodResponse {
    fn new(period: Period) -> Self {
        Self {
            end: period.end,
            start: period.start,
        }
    }
}

#[derive(Serialize)]
struct BudgetResponse {
    held: String,
    id: Option<i64>,
    kind: &'static str,
    limit: String,
    period: Option<PeriodResponse>,
    spent: String,
}

impl BudgetResponse {
    fn new(budget: &Budget) -> Self {
        Self {
            held: budget.held.usd(),
            id: budget.id,
            kind: budget.kind.as_str(),
            limit: budget.limit.usd(),
            period: budget.period.map(PeriodResponse::new),
            spent: budget.spent.usd(),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GrantResponse {
    account_id: String,
    amount: String,
    closed_at: Option<i64>,
    held: String,
    id: i64,
    period: PeriodResponse,
    reference: String,
    source: &'static str,
    spent: String,
}

impl GrantResponse {
    fn new(grant: &Grant) -> Self {
        Self {
            account_id: grant.account_id.clone(),
            amount: grant.amount.usd(),
            closed_at: grant.closed_at,
            held: grant.held.usd(),
            id: grant.id,
            period: PeriodResponse::new(grant.period),
            reference: grant.reference.clone(),
            source: grant.source.as_str(),
            spent: grant.spent.usd(),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrincipalLedgerResponse {
    budgets: Vec<BudgetResponse>,
    calls: Vec<CallResponse>,
    grants: Vec<GrantResponse>,
    installations: Vec<String>,
    next_before_id: Option<i64>,
}

impl PrincipalLedgerResponse {
    pub fn new(ledger: PrincipalLedger) -> Self {
        let CallsResponse {
            calls,
            next_before_id,
        } = CallsResponse::new(ledger.calls);
        Self {
            budgets: ledger.budgets.iter().map(BudgetResponse::new).collect(),
            calls,
            grants: ledger.grants.iter().map(GrantResponse::new).collect(),
            installations: ledger.installations,
            next_before_id,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedLedgerResponse {
    background_hour: BackgroundHourResponse,
    budgets: Vec<BudgetResponse>,
    fuses: Vec<FuseResponse>,
}

#[derive(Serialize)]
struct BackgroundHourResponse {
    held: String,
    limit: String,
    spent: String,
}

#[derive(Serialize)]
struct FuseResponse {
    limit: String,
    paused: bool,
    provider: &'static str,
    spent: String,
}

impl SharedLedgerResponse {
    pub fn new(ledger: SharedLedger) -> Self {
        Self {
            background_hour: BackgroundHourResponse {
                held: ledger.background_hour.held.usd(),
                limit: ledger.background_hour.limit.usd(),
                spent: ledger.background_hour.spent.usd(),
            },
            budgets: ledger.budgets.iter().map(BudgetResponse::new).collect(),
            fuses: ledger
                .fuses
                .iter()
                .map(|fuse| FuseResponse {
                    limit: fuse.limit.usd(),
                    paused: fuse.paused,
                    provider: fuse.provider.as_str(),
                    spent: fuse.spent.usd(),
                })
                .collect(),
        }
    }
}

pub fn identity(claims: crate::pass::Claims) -> Identity {
    Identity {
        principal: match claims.sub.account {
            Some(id) => Principal::Account(id),
            None => Principal::Installation(claims.sub.installation.unwrap_or_default()),
        },
        plan: if claims.plan == Some(crate::pass::Plan::One) {
            Plan::One
        } else {
            Plan::None
        },
        owner_grant: claims.owner_grant == Some(true),
        installation: claims.installation,
        client: match claims.client {
            crate::pass::Client::Ios => Client::Ios,
            crate::pass::Client::Android => Client::Android,
            crate::pass::Client::Web => Client::Web,
            crate::pass::Client::Server => Client::Server,
        },
    }
}
