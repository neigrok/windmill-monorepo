use sync_core::json::Json;
use sync_core::limits::{
    ACCOUNT_ID_BYTES, BACKOFF_BASE, BACKOFF_CEILING, BACKOFF_LIVE_CEILING, CLOCK_JUMP,
    EFFECT_MAX_BYTES, HELLO_RESPONSE_MAX_BYTES, HOLD, JOINED_PULL_FAULT, JOINED_PULL_GAP, K_POISON,
    KEEPALIVE_BYTES, LEAVE_DEBOUNCE, LIVE_FRAME_BYTES, LIVE_INLINE_BYTES, LIVE_PING, LIVE_PONG,
    LOCK_TIMEOUT, MAX_RECORD_BYTES, MAX_SKEW, MERGE_WORK_CELLS, OFFSET_SAMPLES, PULL_FALLBACK,
    PULL_MAX_BYTES, PULL_MAX_SCOPES, PULL_PAGE_BYTES, PUSH_MAX_BYTES, PUSH_MAX_INTENTS,
    PUSH_RESPONSE_MAX_BYTES, PUSH_WORK, RECEIPT_MAX_BYTES, REPLICA_GC, REQUEST_ID_MAX_BYTES,
    REQUEST_LEASE, REQUEST_RETENTION, REQUEST_TIMEOUT, SCOPE_HORIZON, SCOPED_RESPONSE_MAX_BYTES,
    SIGNOUT_FLUSH, WRITER_SLICE,
};
use sync_core::number::Number;

use crate::names::EntryName;

// Each constant in the unit constants.json states it in, narrowed to u32 while the crate compiles.
const STATED: [(&str, u32); 40] = [
    ("HOLD_MS", stated(HOLD.as_millis())),
    ("LEAVE_DEBOUNCE_MS", stated(LEAVE_DEBOUNCE.as_millis())),
    ("SIGNOUT_FLUSH_MS", stated(SIGNOUT_FLUSH.as_millis())),
    ("MAX_SKEW_MS", stated(MAX_SKEW.as_millis())),
    ("LOCK_TIMEOUT_MS", stated(LOCK_TIMEOUT.as_millis())),
    ("PULL_FALLBACK_MS", stated(PULL_FALLBACK.as_millis())),
    (
        "JOINED_PULL_FAULT_MS",
        stated(JOINED_PULL_FAULT.as_millis()),
    ),
    ("JOINED_PULL_GAP_MS", stated(JOINED_PULL_GAP.as_millis())),
    ("BACKOFF_BASE_MS", stated(BACKOFF_BASE.as_millis())),
    ("BACKOFF_CEILING_MS", stated(BACKOFF_CEILING.as_millis())),
    (
        "BACKOFF_LIVE_CEILING_MS",
        stated(BACKOFF_LIVE_CEILING.as_millis()),
    ),
    ("LIVE_PING_MS", stated(LIVE_PING.as_millis())),
    ("LIVE_PONG_MS", stated(LIVE_PONG.as_millis())),
    ("REQUEST_TIMEOUT_MS", stated(REQUEST_TIMEOUT.as_millis())),
    ("CLOCK_JUMP_MS", stated(CLOCK_JUMP.as_millis())),
    ("REQUEST_LEASE_MS", stated(REQUEST_LEASE.as_millis())),
    ("PUSH_WORK_MS", stated(PUSH_WORK.as_millis())),
    ("WRITER_SLICE_MS", stated(WRITER_SLICE.as_millis())),
    (
        "SCOPE_HORIZON_DAYS",
        stated(SCOPE_HORIZON.as_secs() as u128 / 86_400),
    ),
    (
        "REPLICA_GC_DAYS",
        stated(REPLICA_GC.as_secs() as u128 / 86_400),
    ),
    (
        "REQUEST_RETENTION_DAYS",
        stated(REQUEST_RETENTION.as_secs() as u128 / 86_400),
    ),
    ("MAX_RECORD_BYTES", stated(MAX_RECORD_BYTES.get() as u128)),
    ("PUSH_MAX_BYTES", stated(PUSH_MAX_BYTES.get() as u128)),
    ("EFFECT_MAX_BYTES", stated(EFFECT_MAX_BYTES.get() as u128)),
    ("RECEIPT_MAX_BYTES", stated(RECEIPT_MAX_BYTES.get() as u128)),
    (
        "SCOPED_RESPONSE_MAX_BYTES",
        stated(SCOPED_RESPONSE_MAX_BYTES.get() as u128),
    ),
    (
        "PUSH_RESPONSE_MAX_BYTES",
        stated(PUSH_RESPONSE_MAX_BYTES.get() as u128),
    ),
    (
        "HELLO_RESPONSE_MAX_BYTES",
        stated(HELLO_RESPONSE_MAX_BYTES.get() as u128),
    ),
    ("PULL_PAGE_BYTES", stated(PULL_PAGE_BYTES.get() as u128)),
    ("PULL_MAX_BYTES", stated(PULL_MAX_BYTES.get() as u128)),
    ("LIVE_FRAME_BYTES", stated(LIVE_FRAME_BYTES.get() as u128)),
    ("LIVE_INLINE_BYTES", stated(LIVE_INLINE_BYTES.get() as u128)),
    ("KEEPALIVE_BYTES", stated(KEEPALIVE_BYTES.get() as u128)),
    ("ACCOUNT_ID_BYTES", stated(ACCOUNT_ID_BYTES.get() as u128)),
    (
        "REQUEST_ID_MAX_BYTES",
        stated(REQUEST_ID_MAX_BYTES.get() as u128),
    ),
    ("K_POISON", stated(K_POISON as u128)),
    ("OFFSET_SAMPLES", stated(OFFSET_SAMPLES as u128)),
    ("PUSH_MAX_INTENTS", stated(PUSH_MAX_INTENTS as u128)),
    ("PULL_MAX_SCOPES", stated(PULL_MAX_SCOPES as u128)),
    ("MERGE_WORK_CELLS", stated(MERGE_WORK_CELLS as u128)),
];

pub fn answers() -> Vec<(EntryName, Json)> {
    STATED.map(|(name, value)| (EntryName::new(name), Json::Number(Number::from(value)))).into()
}

// Evaluated in STATED only, so a constant beyond u32 fails the build rather than a run.
const fn stated(value: u128) -> u32 {
    assert!(value <= u32::MAX as u128);
    value as u32
}
