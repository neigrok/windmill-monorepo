use sync_core::json::Json;
use sync_core::limits::{
    ACCOUNT_ID_BYTES, BACKOFF_BASE_MS, BACKOFF_CEILING_MS, BACKOFF_LIVE_CEILING_MS, CLOCK_JUMP_MS,
    EFFECT_MAX_BYTES, HOLD_MS, JOINED_PULL_FAULT_MS, JOINED_PULL_GAP_MS, K_POISON, KEEPALIVE_BYTES,
    LEAVE_DEBOUNCE_MS, LIVE_FRAME_BYTES, LIVE_INLINE_BYTES, LIVE_PING_MS, LIVE_PONG_MS,
    LOCK_TIMEOUT_MS, MAX_RECORD_BYTES, MAX_SKEW_MS, MERGE_WORK_CELLS, OFFSET_SAMPLES,
    PULL_FALLBACK_MS, PULL_MAX_BYTES, PULL_MAX_SCOPES, PULL_PAGE_BYTES, PUSH_MAX_BYTES,
    PUSH_MAX_INTENTS, PUSH_WORK_MS, RECEIPT_MAX_BYTES, REPLICA_GC_DAYS, REQUEST_LEASE_MS,
    REQUEST_RETENTION_DAYS, REQUEST_TIMEOUT_MS, SCOPE_HORIZON_DAYS, SCOPED_RESPONSE_MAX_BYTES,
    SIGNOUT_FLUSH_MS, WRITER_SLICE_MS,
};
use sync_core::number::Number;

// Each constant in the unit constants.json states it in, narrowed to u32 while the crate compiles.
const STATED: [(&str, u32); 37] = [
    ("HOLD_MS", stated(HOLD_MS.as_millis())),
    ("LEAVE_DEBOUNCE_MS", stated(LEAVE_DEBOUNCE_MS.as_millis())),
    ("SIGNOUT_FLUSH_MS", stated(SIGNOUT_FLUSH_MS.as_millis())),
    ("MAX_SKEW_MS", stated(MAX_SKEW_MS.as_millis())),
    ("LOCK_TIMEOUT_MS", stated(LOCK_TIMEOUT_MS.as_millis())),
    ("PULL_FALLBACK_MS", stated(PULL_FALLBACK_MS.as_millis())),
    (
        "JOINED_PULL_FAULT_MS",
        stated(JOINED_PULL_FAULT_MS.as_millis()),
    ),
    ("JOINED_PULL_GAP_MS", stated(JOINED_PULL_GAP_MS.as_millis())),
    ("BACKOFF_BASE_MS", stated(BACKOFF_BASE_MS.as_millis())),
    ("BACKOFF_CEILING_MS", stated(BACKOFF_CEILING_MS.as_millis())),
    (
        "BACKOFF_LIVE_CEILING_MS",
        stated(BACKOFF_LIVE_CEILING_MS.as_millis()),
    ),
    ("LIVE_PING_MS", stated(LIVE_PING_MS.as_millis())),
    ("LIVE_PONG_MS", stated(LIVE_PONG_MS.as_millis())),
    ("REQUEST_TIMEOUT_MS", stated(REQUEST_TIMEOUT_MS.as_millis())),
    ("CLOCK_JUMP_MS", stated(CLOCK_JUMP_MS.as_millis())),
    ("REQUEST_LEASE_MS", stated(REQUEST_LEASE_MS.as_millis())),
    ("PUSH_WORK_MS", stated(PUSH_WORK_MS.as_millis())),
    ("WRITER_SLICE_MS", stated(WRITER_SLICE_MS.as_millis())),
    (
        "SCOPE_HORIZON_DAYS",
        stated(SCOPE_HORIZON_DAYS.as_secs() as u128 / 86_400),
    ),
    (
        "REPLICA_GC_DAYS",
        stated(REPLICA_GC_DAYS.as_secs() as u128 / 86_400),
    ),
    (
        "REQUEST_RETENTION_DAYS",
        stated(REQUEST_RETENTION_DAYS.as_secs() as u128 / 86_400),
    ),
    ("MAX_RECORD_BYTES", stated(MAX_RECORD_BYTES.get() as u128)),
    ("PUSH_MAX_BYTES", stated(PUSH_MAX_BYTES.get() as u128)),
    ("EFFECT_MAX_BYTES", stated(EFFECT_MAX_BYTES.get() as u128)),
    ("RECEIPT_MAX_BYTES", stated(RECEIPT_MAX_BYTES.get() as u128)),
    (
        "SCOPED_RESPONSE_MAX_BYTES",
        stated(SCOPED_RESPONSE_MAX_BYTES.get() as u128),
    ),
    ("PULL_PAGE_BYTES", stated(PULL_PAGE_BYTES.get() as u128)),
    ("PULL_MAX_BYTES", stated(PULL_MAX_BYTES.get() as u128)),
    ("LIVE_FRAME_BYTES", stated(LIVE_FRAME_BYTES.get() as u128)),
    ("LIVE_INLINE_BYTES", stated(LIVE_INLINE_BYTES.get() as u128)),
    ("KEEPALIVE_BYTES", stated(KEEPALIVE_BYTES.get() as u128)),
    ("ACCOUNT_ID_BYTES", stated(ACCOUNT_ID_BYTES.get() as u128)),
    ("K_POISON", stated(K_POISON as u128)),
    ("OFFSET_SAMPLES", stated(OFFSET_SAMPLES as u128)),
    ("PUSH_MAX_INTENTS", stated(PUSH_MAX_INTENTS as u128)),
    ("PULL_MAX_SCOPES", stated(PULL_MAX_SCOPES as u128)),
    ("MERGE_WORK_CELLS", stated(MERGE_WORK_CELLS as u128)),
];

pub fn answers() -> Vec<(&'static str, Json)> {
    STATED.map(|(name, value)| (name, Json::Number(Number::from(value)))).into()
}

// Evaluated in STATED only, so a constant beyond u32 fails the build rather than a run.
const fn stated(value: u128) -> u32 {
    assert!(value <= u32::MAX as u128);
    value as u32
}
