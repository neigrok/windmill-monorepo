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
pub const PUSH_RESPONSE_MAX_BYTES: ByteCount = ByteCount::new(4_194_304);
pub const HELLO_RESPONSE_MAX_BYTES: ByteCount = ByteCount::new(65_536);
pub const PUSH_WORK: Duration = Duration::from_millis(50);
pub const PULL_PAGE_BYTES: ByteCount = ByteCount::new(1_048_576);
pub const PULL_MAX_SCOPES: usize = 64;
pub const PULL_MAX_BYTES: ByteCount = ByteCount::new(65_536);
pub const LIVE_FRAME_BYTES: ByteCount = ByteCount::new(131_072);
pub const LIVE_INLINE_BYTES: ByteCount = ByteCount::new(65_536);
pub const KEEPALIVE_BYTES: ByteCount = ByteCount::new(65_536);
pub const ACCOUNT_ID_BYTES: ByteCount = ByteCount::new(64);
pub const REQUEST_ID_MAX_BYTES: ByteCount = ByteCount::new(1_024);
pub const MERGE_CHANGES: usize = 2_048;

// The engine's timings, counts and retention.
pub const HOLD: Duration = Duration::from_millis(9_000);
pub const LEAVE_DEBOUNCE: Duration = Duration::from_millis(500);
pub const SIGNOUT_FLUSH: Duration = Duration::from_millis(5_000);
pub const MAX_SKEW: Duration = Duration::from_millis(300_000);
pub const K_POISON: usize = 3;
pub const TRANSIENT_RETRY: Duration = Duration::from_millis(1_000);
pub const LOCK_TIMEOUT: Duration = Duration::from_millis(2_000);
pub const STATEMENT_TIMEOUT: Duration = Duration::from_millis(5_000);
pub const BACKOFF_BASE: Duration = Duration::from_millis(1_000);
pub const BACKOFF_CEILING: Duration = Duration::from_millis(300_000);
pub const BACKOFF_LIVE_CEILING: Duration = Duration::from_millis(30_000);
pub const PULL_FALLBACK: Duration = Duration::from_millis(300_000);
pub const JOINED_PULL_FAULT: Duration = Duration::from_millis(300_000);
pub const JOINED_PULL_GAP: Duration = BACKOFF_CEILING.saturating_add(Duration::from_millis(30_000));
pub const LIVE_PING: Duration = Duration::from_millis(25_000);
pub const LIVE_PONG: Duration = Duration::from_millis(10_000);
pub const REQUEST_TIMEOUT: Duration = Duration::from_millis(60_000);
pub const WRITER_SLICE: Duration = Duration::from_millis(25);
pub const OFFSET_SAMPLES: usize = 8;
pub const CLOCK_JUMP: Duration = Duration::from_millis(1_000);
pub const REQUEST_LEASE: Duration = Duration::from_millis(60_000);
pub const SCOPE_HORIZON: Duration = Duration::from_secs(30 * 86_400);
pub const REPLICA_GC: Duration = Duration::from_secs(365 * 86_400);
pub const REQUEST_RETENTION: Duration = Duration::from_secs(90 * 86_400);
pub const LAST_SEEN_STEP: Duration = Duration::from_secs(86_400);

// The library's own bounds.
pub const JSON_MAX_DEPTH: usize = 1_000;
// The most containers the law's form of an entry or a notice a device stores may nest, or a device row: what one device stores comes back to every device of its account or to its product's own code, and a phone's parser reads no deeper.
pub const STORED_MAX_DEPTH: usize = 128;
pub const ADMISSION_ATTEMPTS: usize = 4;
pub const ADMISSION_READS: usize = 3;
pub const ENGINE_QUEUE: usize = 256;
pub const LIVE_SOCKETS: usize = 128;
pub const LIVE_CLIENT_SOCKETS: usize = 8;
pub const LIVE_ANONYMOUS_SOCKETS: usize = LIVE_SOCKETS / 2;
pub const LIVE_SILENCE: Duration = LIVE_PING.saturating_add(LIVE_PONG).saturating_mul(2);
pub const LIVE_SUBSCRIPTIONS: usize = 4_096;
pub const LIVE_FOLLOWED_BYTES: ByteCount = ByteCount::new(4_194_304);
pub const LIVE_QUEUE_FRAMES: usize = 256;
pub const LIVE_QUEUE_BYTES: ByteCount = ByteCount::new(1_048_576);
pub const LIVE_REQUEST_BYTES: ByteCount = ByteCount::new(1_048_576);
pub const LIVE_ROOM_BYTES: ByteCount = ByteCount::new(4_194_304);
// Every read takes a connection of the doors', whose few serve hellos and upgrades too.
pub const LIVE_READS: usize = 1;
pub const SWEEP_BATCH: usize = 500;
pub const SWEEP_SCOPES: usize = 1;
pub const SWEEP_TIMEOUT: Duration = Duration::from_secs(60);
pub const SWEEP_FAILURES: usize = 10;
pub const TOOL_SLICE_SCOPES: usize = 500;
pub const TOOL_SLICE_ROWS: usize = 1_000;
pub const TOOL_SLICE_BYTES: ByteCount = ByteCount::new(4_194_304);
pub const IMPORT_LINE_BYTES: ByteCount = ByteCount::new(8_388_608);
pub const TOOL_FINDINGS: usize = 100;
// An account read's scopes per statement: more trees cost statements, not time in one; 127 trees with overlays are one.
pub const OWNED_SLICE_SCOPES: usize = 256;
