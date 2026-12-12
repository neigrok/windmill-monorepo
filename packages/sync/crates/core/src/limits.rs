use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ByteCount(usize);

impl ByteCount {
    pub const fn new(bytes: usize) -> Self {
        Self(bytes)
    }

    pub const fn get(self) -> usize {
        self.0
    }
}

// The wire's limits.
pub const MAX_RECORD_BYTES: ByteCount = ByteCount::new(1_048_576);
pub const PUSH_MAX_INTENTS: usize = 64;
pub const PUSH_MAX_BYTES: ByteCount = ByteCount::new(2_097_152);
pub const EFFECT_MAX_BYTES: ByteCount = ByteCount::new(67_108_864);
pub const RECEIPT_MAX_BYTES: ByteCount = ByteCount::new(67_108_864);
pub const SCOPED_RESPONSE_MAX_BYTES: ByteCount = ByteCount::new(71_303_168);
pub const PUSH_WORK_MS: Duration = Duration::from_millis(50);
pub const PULL_PAGE_BYTES: ByteCount = ByteCount::new(1_048_576);
pub const PULL_MAX_SCOPES: usize = 64;
pub const PULL_MAX_BYTES: ByteCount = ByteCount::new(65_536);
pub const LIVE_FRAME_BYTES: ByteCount = ByteCount::new(131_072);
pub const LIVE_INLINE_BYTES: ByteCount = ByteCount::new(65_536);
pub const KEEPALIVE_BYTES: ByteCount = ByteCount::new(65_536);
pub const ACCOUNT_ID_BYTES: ByteCount = ByteCount::new(64);
pub const MERGE_WORK_CELLS: usize = 4_194_304;
pub const MAX_SAFE_INTEGER: i64 = 9_007_199_254_740_991;

// The engine's timings, counts and retention.
pub const HOLD_MS: Duration = Duration::from_millis(9_000);
pub const LEAVE_DEBOUNCE_MS: Duration = Duration::from_millis(500);
pub const SIGNOUT_FLUSH_MS: Duration = Duration::from_millis(5_000);
pub const MAX_SKEW_MS: Duration = Duration::from_millis(300_000);
pub const K_POISON: usize = 3;
pub const LOCK_TIMEOUT_MS: Duration = Duration::from_millis(2_000);
pub const PULL_FALLBACK_MS: Duration = Duration::from_millis(300_000);
pub const JOINED_PULL_FAULT_MS: Duration = Duration::from_millis(300_000);
pub const JOINED_PULL_GAP_MS: Duration =
    BACKOFF_CEILING_MS.saturating_add(Duration::from_millis(30_000));
pub const BACKOFF_BASE_MS: Duration = Duration::from_millis(1_000);
pub const BACKOFF_CEILING_MS: Duration = Duration::from_millis(300_000);
pub const BACKOFF_LIVE_CEILING_MS: Duration = Duration::from_millis(30_000);
pub const LIVE_PING_MS: Duration = Duration::from_millis(25_000);
pub const LIVE_PONG_MS: Duration = Duration::from_millis(10_000);
pub const REQUEST_TIMEOUT_MS: Duration = Duration::from_millis(60_000);
pub const WRITER_SLICE_MS: Duration = Duration::from_millis(25);
pub const OFFSET_SAMPLES: usize = 8;
pub const CLOCK_JUMP_MS: Duration = Duration::from_millis(1_000);
pub const REQUEST_LEASE_MS: Duration = Duration::from_millis(60_000);
pub const SCOPE_HORIZON_DAYS: Duration = Duration::from_secs(30 * 86_400);
pub const REPLICA_GC_DAYS: Duration = Duration::from_secs(365 * 86_400);
pub const REQUEST_RETENTION_DAYS: Duration = Duration::from_secs(90 * 86_400);

// The library's own bounds.
pub const JSON_MAX_DEPTH: usize = 1_000;
