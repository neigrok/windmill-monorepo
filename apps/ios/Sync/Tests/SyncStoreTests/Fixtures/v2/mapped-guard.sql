PRAGMA foreign_keys=OFF;
BEGIN TRANSACTION;
CREATE TABLE grdb_migrations (identifier TEXT NOT NULL PRIMARY KEY);
INSERT INTO grdb_migrations VALUES('v1');
INSERT INTO grdb_migrations VALUES('v2');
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
  auth_paused      INTEGER NOT NULL DEFAULT 0,
  CHECK ((state = 'anon') = (account IS NULL))
);
INSERT INTO replica VALUES(1,'rp_00000000000000000000000000000001','bound','A',2,5016,0,'5016:0:r_aaaaaaaaaaaa','5010:0:srv',5,x'5b7b226f6666736574223a352c22727474223a31317d5d',x'7b22626f6f74223a22626f6f742d31222c226d6f6e6f223a353031312c2277616c6c223a353031317d','ep-1',1,0);
CREATE TABLE device (
  id                INTEGER PRIMARY KEY CHECK (id = 1),
  fork_guard        TEXT NULL,
  pending_sign_in   TEXT NULL,
  active_replica    INTEGER NOT NULL REFERENCES replica DEFERRABLE INITIALLY DEFERRED,
  ref_index_version INTEGER NOT NULL
);
INSERT INTO device VALUES(1,NULL,NULL,1,2);
CREATE TABLE row_set (
  id      INTEGER PRIMARY KEY AUTOINCREMENT,
  replica INTEGER NULL REFERENCES replica ON DELETE SET NULL,
  scope   TEXT NOT NULL,
  role    TEXT NULL CHECK (role IN ('confirmed','staging'))
);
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
  born    TEXT NOT NULL,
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
  orphan_of    TEXT NULL, write_targets BLOB NULL,
  UNIQUE (replica, commit_order),
  CHECK ((n IS NULL) = (state IN ('held','ready'))),
  CHECK ((state = 'acked') = (result_seq IS NOT NULL))
);
INSERT INTO outbox VALUES('g1/0',1,'g1','A','self/probe','acked',1,0,'5000:0:r_aaaaaaaaaaaa',x'7b22636d64223a7b2261726773223a7b226964223a2272756e3030303039222c226a6f696e223a747275652c226c6162656c223a22476f222c22737461727465644174223a353030307d2c226e616d65223a2270726f62652e7374617274227d2c22676573747572654964223a226731222c226e223a312c2273636f7065223a2273656c662f70726f6265227d',x'5b7b22626f726e223a22353031303a303a737276222c2266223a7b226c6162656c223a5b22476f222c22353031303a303a737276225d2c22737461727465644174223a5b353030302c22353031303a303a737276225d7d2c226964223a2272756e3030303039222c226c696665223a5b22616c697665222c22353031303a303a737276225d2c2274223a2272756e227d5d',NULL,1,x'177300124ab5a4c241db5e15f2b78e7678084ea28de55a395c685b9c79551030',1,'ep-1',NULL,x'5b7b22626f726e223a22353031303a303a737276222c2266726f6d223a2272756e3030303039222c226964223a2272756e3030303039222c2274223a2272756e227d5d');
INSERT INTO outbox VALUES('g2/0',1,'g2','A','self/probe','ready',2,0,'5001:0:r_aaaaaaaaaaaa',x'7b2264223a5b7b22626f726e223a22353031303a303a737276222c2266223a7b226c6162656c223a5b224c61746572222c22353031363a303a725f616161616161616161616161225d7d2c226964223a2272756e3030303039222c2274223a2272756e227d5d2c22676573747572654964223a226732222c226775617264223a5b7b226669656c64223a226c6162656c222c226964223a2272756e3030303039222c227374616d70223a22353031303a303a737276222c2274223a2272756e227d5d2c2273636f7065223a2273656c662f70726f6265227d',NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL);
CREATE TABLE outbox_touch (
  local_id TEXT NOT NULL REFERENCES outbox ON DELETE CASCADE,
  scope    TEXT NOT NULL,
  type     TEXT NOT NULL,
  id       TEXT NOT NULL,
  PRIMARY KEY (scope, type, id, local_id)
) WITHOUT ROWID;
INSERT INTO outbox_touch VALUES('g1/0','self/probe','run','"run00009"');
INSERT INTO outbox_touch VALUES('g2/0','self/probe','run','"run00009"');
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
COMMIT;
