PRAGMA foreign_keys=OFF;
BEGIN TRANSACTION;
CREATE TABLE grdb_migrations (identifier TEXT NOT NULL PRIMARY KEY);
INSERT INTO grdb_migrations VALUES('v1');
INSERT INTO grdb_migrations VALUES('v2');
INSERT INTO grdb_migrations VALUES('v3');
INSERT INTO grdb_migrations VALUES('v4');
INSERT INTO grdb_migrations VALUES('v5');
INSERT INTO grdb_migrations VALUES('v6');
CREATE TABLE replica (
  handle           INTEGER PRIMARY KEY,
  id               TEXT NOT NULL UNIQUE,
  state            TEXT NOT NULL CHECK (state IN ('anon','bound','dormant')),
  account          TEXT NULL,
  next_n           INTEGER NOT NULL DEFAULT 1,
  hlc_ms           INTEGER NOT NULL DEFAULT 0,
  hlc_counter      INTEGER NOT NULL DEFAULT 0,
  hlc_high         TEXT NOT NULL DEFAULT '0:0:',
  admitted_high    TEXT NOT NULL DEFAULT '0:0:',
  server_offset_ms INTEGER NOT NULL DEFAULT 0,
  offset_samples   BLOB NOT NULL DEFAULT '[]',
  clock_reading    BLOB NULL,
  server_epoch     TEXT NULL,
  ack_through      INTEGER NOT NULL DEFAULT 0,
  auth_paused      INTEGER NOT NULL DEFAULT 0, journaled INTEGER NOT NULL DEFAULT 0 CHECK (journaled IN (0, 1)), server_schema INTEGER NULL,
  CHECK ((state = 'anon') = (account IS NULL))
);
INSERT INTO replica VALUES(1,'rp_00000000000000000000000000000001','bound','A',4,3001,0,'3001:0:r_aaaaaaaaaaaa','3000:0:srv',0,x'5b7b226f6666736574223a302c22727474223a307d5d',x'7b22626f6f74223a22626f6f742d31222c226d6f6e6f223a333030302c2277616c6c223a333030307d','ep-1',1,0,0,NULL);
CREATE TABLE device (
  id                INTEGER PRIMARY KEY CHECK (id = 1),
  fork_guard        TEXT NULL,
  pending_sign_in   TEXT NULL,
  active_replica    INTEGER NOT NULL REFERENCES replica DEFERRABLE INITIALLY DEFERRED,
  ref_index_version INTEGER NOT NULL
);
INSERT INTO device VALUES(1,NULL,NULL,1,6);
CREATE TABLE row_set (
  id      INTEGER PRIMARY KEY AUTOINCREMENT,
  replica INTEGER NULL REFERENCES replica ON DELETE SET NULL,
  scope   TEXT NOT NULL,
  role    TEXT NULL CHECK (role IN ('confirmed','staging'))
);
INSERT INTO row_set VALUES(1,1,'self/probe','confirmed');
CREATE TABLE set_row (
  row_set INTEGER NOT NULL REFERENCES row_set,
  type    TEXT NOT NULL,
  id      TEXT NOT NULL,
  seq     INTEGER NOT NULL,
  visible INTEGER NOT NULL,
  row     BLOB NOT NULL,
  hash    BLOB NOT NULL,
  PRIMARY KEY (row_set, type, id)
) WITHOUT ROWID;
INSERT INTO set_row VALUES(1,'card','"card0001"',1,1,x'7b22626f726e223a22313030303a303a725f616161616161616161616161222c2266223a7b227469746c65223a5b224265666f7265222c22313030303a303a725f616161616161616161616161225d7d2c226964223a226361726430303031222c226c696665223a5b22616c697665222c22313030303a303a725f616161616161616161616161225d2c227263223a313030302c227275223a313030302c22736571223a312c2274223a2263617264227d',x'a7286d896e1fe70bd1a9b27ccd69805cc9b4f7c36dd9a2aa2bf20481b22cb742');
CREATE TABLE set_ref (
  row_set INTEGER NOT NULL REFERENCES row_set,
  type    TEXT NOT NULL,
  field   TEXT NOT NULL,
  target  TEXT NOT NULL,
  id      TEXT NOT NULL,
  PRIMARY KEY (row_set, type, field, target, id)
) WITHOUT ROWID;
CREATE TABLE spent (
  replica INTEGER NOT NULL REFERENCES replica ON DELETE CASCADE,
  scope   TEXT NOT NULL,
  type    TEXT NOT NULL,
  id      TEXT NOT NULL,
  born    TEXT NOT NULL, seq INTEGER NULL,
  PRIMARY KEY (replica, scope, type, id)
) WITHOUT ROWID;
CREATE TABLE cursor (
  replica        INTEGER NOT NULL REFERENCES replica ON DELETE CASCADE,
  scope          TEXT NOT NULL,
  cursor         TEXT NULL,
  digest         BLOB NOT NULL,
  staging_digest BLOB NULL,
  booted         INTEGER NOT NULL DEFAULT 0,
  behind         INTEGER NOT NULL DEFAULT 0,
  mismatch_reset INTEGER NOT NULL DEFAULT 0,
  digest_stop    TEXT NULL,
  PRIMARY KEY (replica, scope)
);
INSERT INTO cursor VALUES(1,'self/probe','eyJlIjoiZXAtMSIsIm0iOiJsaXZlIiwicyI6MX0',x'a7286d896e1fe70bd1a9b27ccd69805cc9b4f7c36dd9a2aa2bf20481b22cb742',NULL,1,0,0,NULL);
CREATE TABLE known_scope (
  replica INTEGER NOT NULL REFERENCES replica ON DELETE CASCADE,
  scope   TEXT NOT NULL,
  kind    TEXT NOT NULL CHECK (kind IN ('gone','not-found')),
  PRIMARY KEY (replica, scope)
) WITHOUT ROWID;
CREATE TABLE outbox (
  local_id     TEXT PRIMARY KEY,
  replica      INTEGER NOT NULL REFERENCES replica ON DELETE CASCADE,
  gesture_id   TEXT NOT NULL,
  lineage      TEXT NOT NULL,
  scope        TEXT NOT NULL,
  state        TEXT NOT NULL CHECK (state IN ('held','ready','sent','acked')),
  commit_order INTEGER NOT NULL,
  release_at   INTEGER NOT NULL DEFAULT 0,
  stamp        TEXT NOT NULL,
  intent       BLOB NOT NULL,
  predict      BLOB NULL,
  base_texts   BLOB NULL,
  n            INTEGER NULL,
  digest       BLOB NULL,
  result_seq   INTEGER NULL,
  result_epoch TEXT NULL,
  orphan_of    TEXT NULL, write_targets BLOB NULL, predictions BLOB NULL, accepted_effects BLOB NULL, inverse_of TEXT NULL,
  UNIQUE (replica, commit_order),
  CHECK ((n IS NULL) = (state IN ('held','ready'))),
  CHECK ((state = 'acked') = (result_seq IS NOT NULL))
);
INSERT INTO outbox VALUES('g1/0',1,'g1','A','self/probe','acked',1,0,'2000:0:r_aaaaaaaaaaaa',x'7b22636d64223a7b2261726773223a7b7d2c226e616d65223a2270726f62652e63617074757265227d2c2264223a5b7b22626f726e223a22313030303a303a725f616161616161616161616161222c2266223a7b227469746c65223a5b224d696e65222c22323030303a303a725f616161616161616161616161225d7d2c226964223a226361726430303031222c2274223a2263617264227d5d2c22676573747572654964223a226731222c226e223a312c2273636f7065223a2273656c662f70726f6265227d',NULL,NULL,1,x'6bb6819ec540be94971bf9e466a25a861b7bb23c47d56591d65ca8226e1944c7',2,'ep-1',NULL,x'5b5d',x'5b7b2264223a5b5d2c22726573756c74536571223a322c2273636f7065223a2273656c662f70726f6265227d5d',x'5b7b226265666f7265536571223a312c22726f7773223a5b7b226265666f7265526f77536571223a312c226964223a226361726430303031222c22726f77536571223a322c22736c6f7473223a5b7b22736c6f74223a7b226b696e64223a226669656c64222c226e616d65223a227469746c65227d2c2276657273696f6e223a7b226b696e64223a227374616d70222c227374616d70223a22333030303a303a737276227d7d5d2c2274223a2263617264227d5d2c2273636f7065223a2273656c662f70726f6265222c22736571223a327d5d',NULL);
INSERT INTO outbox VALUES('g2/0',1,'g2','A','self/probe','sent',2,0,'2001:0:r_aaaaaaaaaaaa',x'7b2264223a5b7b22626f726e223a22313030303a303a725f616161616161616161616161222c2266223a7b22626f6479223a5b22517565756564222c22323030313a303a725f616161616161616161616161225d7d2c226964223a226361726430303031222c2274223a2263617264227d5d2c22676573747572654964223a226732222c226775617264223a5b7b226669656c64223a227469746c65222c226964223a226361726430303031222c227374616d70223a22333030303a303a737276222c2274223a2263617264227d5d2c226e223a322c2273636f7065223a2273656c662f70726f6265227d',NULL,NULL,2,x'3d69d1c3a3c25f2a2fd458ca9da31c9ec33e0ffe290c46fd95365bef7af070b5',NULL,NULL,NULL,NULL,NULL,NULL,NULL);
INSERT INTO outbox VALUES('g3/0',1,'g3','A','self/probe','sent',3,0,'3001:0:r_aaaaaaaaaaaa',x'7b2264223a5b7b22626f726e223a22313030303a303a725f616161616161616161616161222c2266223a7b22626f6479223a5b224e657874222c22333030313a303a725f616161616161616161616161225d7d2c226964223a226361726430303031222c2274223a2263617264227d5d2c22676573747572654964223a226733222c226775617264223a5b7b226669656c64223a227469746c65222c226964223a226361726430303031222c227374616d70223a22333030303a303a737276222c2274223a2263617264227d5d2c226e223a332c2273636f7065223a2273656c662f70726f6265227d',NULL,NULL,3,x'ccade1ff02f6a908b86947134f617f97cd410f68b3a6a9fb870468288054c843',NULL,NULL,NULL,NULL,NULL,NULL,NULL);
CREATE TABLE outbox_touch (
  local_id TEXT NOT NULL REFERENCES outbox ON DELETE CASCADE,
  scope    TEXT NOT NULL,
  type     TEXT NOT NULL,
  id       TEXT NOT NULL,
  PRIMARY KEY (scope, type, id, local_id)
) WITHOUT ROWID;
INSERT INTO outbox_touch VALUES('g1/0','self/probe','card','"card0001"');
INSERT INTO outbox_touch VALUES('g2/0','self/probe','card','"card0001"');
INSERT INTO outbox_touch VALUES('g3/0','self/probe','card','"card0001"');
CREATE TABLE notice (
  id        TEXT PRIMARY KEY,
  replica   INTEGER NOT NULL REFERENCES replica ON DELETE CASCADE,
  product   TEXT NOT NULL,
  scope     TEXT NOT NULL,
  code      TEXT NOT NULL,
  detail    BLOB NULL,
  content   BLOB NOT NULL,
  at        INTEGER NOT NULL,
  dismissed INTEGER NOT NULL CHECK (dismissed IN (0, 1))
);
CREATE TABLE device_row (
  replica INTEGER NOT NULL REFERENCES replica ON DELETE CASCADE,
  product TEXT NOT NULL,
  key     TEXT NOT NULL,
  value   BLOB NOT NULL,
  PRIMARY KEY (replica, product, key)
) WITHOUT ROWID;
CREATE TABLE outbox_projection (
  local_id   TEXT NOT NULL REFERENCES outbox ON DELETE CASCADE,
  scope      TEXT NOT NULL,
  result_seq INTEGER NULL,
  covered    INTEGER NOT NULL CHECK (covered IN (0, 1)),
  PRIMARY KEY (local_id, scope)
) WITHOUT ROWID;
INSERT INTO outbox_projection VALUES('g1/0','self/probe',2,0);
CREATE TABLE journal_act (
  act_id  TEXT PRIMARY KEY,
  replica INTEGER NOT NULL REFERENCES replica ON DELETE CASCADE,
  act     BLOB NOT NULL
);
CREATE TABLE inverse_request (
  request_id     TEXT PRIMARY KEY,
  replica        INTEGER NOT NULL REFERENCES replica ON DELETE CASCADE,
  inverse_act_id TEXT NOT NULL,
  request        BLOB NOT NULL
);
CREATE TABLE cancellation (
  inverse_act_id TEXT PRIMARY KEY,
  replica        INTEGER NOT NULL REFERENCES replica ON DELETE CASCADE,
  receipt        BLOB NOT NULL
);
DELETE FROM sqlite_sequence;
INSERT INTO sqlite_sequence VALUES('row_set',1);
CREATE UNIQUE INDEX replica_one_anon    ON replica(state)   WHERE state = 'anon';
CREATE UNIQUE INDEX replica_one_bound   ON replica(state)   WHERE state = 'bound';
CREATE UNIQUE INDEX replica_per_account ON replica(account) WHERE account IS NOT NULL;
CREATE UNIQUE INDEX row_set_role     ON row_set(replica, scope, role) WHERE role IS NOT NULL;
CREATE INDEX row_set_released ON row_set(id)                   WHERE role IS NULL;
CREATE INDEX set_ref_record ON set_ref(row_set, type, id);
CREATE UNIQUE INDEX outbox_n       ON outbox(replica, n) WHERE state = 'sent';
CREATE INDEX outbox_scope   ON outbox(replica, scope, commit_order);
CREATE INDEX outbox_state   ON outbox(replica, state, commit_order);
CREATE INDEX outbox_gesture ON outbox(gesture_id);
CREATE INDEX outbox_touch_entry ON outbox_touch(local_id);
CREATE INDEX outbox_projection_scope ON outbox_projection(scope, covered, result_seq);
CREATE INDEX outbox_projection_open  ON outbox_projection(scope) WHERE covered = 0;
CREATE INDEX journal_act_replica ON journal_act(replica, act_id);
CREATE INDEX inverse_request_replica ON inverse_request(replica, request_id);
CREATE INDEX inverse_request_act ON inverse_request(inverse_act_id);
CREATE INDEX cancellation_replica ON cancellation(replica, inverse_act_id);
COMMIT;
