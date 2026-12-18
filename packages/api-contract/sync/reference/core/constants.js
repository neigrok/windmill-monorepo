// Appendix B constants and the §9.7 limits. Algorithms take a `limits` object defaulting to these, so
// tests can shrink a limit without patching.

export const CONSTANTS = Object.freeze({
  HOLD_MS: 9000,
  LEAVE_DEBOUNCE_MS: 500,
  SIGNOUT_FLUSH_MS: 5000,
  MAX_SKEW_MS: 300_000,
  K_POISON: 3,
  LOCK_TIMEOUT_MS: 2000,
  PULL_FALLBACK_MS: 300_000,
  JOINED_PULL_FAULT_MS: 300_000,
  // BACKOFF_CEILING_MS and a 30-second margin.
  JOINED_PULL_GAP_MS: 330_000,
  BACKOFF_BASE_MS: 1000,
  BACKOFF_CEILING_MS: 300_000,
  BACKOFF_LIVE_CEILING_MS: 30_000,
  LIVE_PING_MS: 25_000,
  LIVE_PONG_MS: 10_000,
  REQUEST_TIMEOUT_MS: 60_000,
  OFFSET_SAMPLES: 8,
  CLOCK_JUMP_MS: 1000,
  REQUEST_LEASE_MS: 60_000,
  SCOPE_HORIZON_DAYS: 30,
  REPLICA_GC_DAYS: 365,
  REQUEST_RETENTION_DAYS: 90,
  MAX_RECORD_BYTES: 1_048_576,
  PUSH_MAX_INTENTS: 64,
  PUSH_MAX_BYTES: 2_097_152,
  // Generated effects and local scoped predictions each share this budget across their scopes.
  EFFECT_MAX_BYTES: 67_108_864,
  // Canonical receipt metadata bytes; scoped push responses reserve another 4 MiB for the envelope.
  RECEIPT_MAX_BYTES: 67_108_864,
  SCOPED_RESPONSE_MAX_BYTES: 71_303_168,
  // A push response of ordinary results with its envelope.
  PUSH_RESPONSE_MAX_BYTES: 4_194_304,
  // A hello response; a registry's widest is a few hundred bytes.
  HELLO_RESPONSE_MAX_BYTES: 65_536,
  PUSH_WORK_MS: 50,
  WRITER_SLICE_MS: 25,
  PULL_PAGE_BYTES: 1_048_576,
  PULL_MAX_SCOPES: 64,
  PULL_MAX_BYTES: 65_536,
  LIVE_FRAME_BYTES: 131_072,
  LIVE_INLINE_BYTES: 65_536,
  KEEPALIVE_BYTES: 65_536,
  MERGE_WORK_CELLS: 4_194_304,
  ACCOUNT_ID_BYTES: 64,
  REQUEST_ID_MAX_BYTES: 1024,
});

// D-18: the longest epoch a server mints, in bytes `jcs` prints unescaped.
export const EPOCH_MAX_BYTES = 64;
export const COUNTER_LIMIT = 2 ** 32;
export const MS_LIMIT = 2 ** 53;
