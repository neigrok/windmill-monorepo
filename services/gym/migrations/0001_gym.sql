-- Gym's read models of the workout log and its receipts, which the engine never reads.

-- A trusted extension, which a database's own role may add: it lets the span index below lead with the account.
create extension if not exists btree_gist with schema gym;

-- One row an alive workout. `routine` is the one it was started from, kept after that routine is gone.
create table gym.sessions (
  account     text collate "C" not null,
  id          text collate "C" not null,
  started_at  bigint not null,
  finished_at bigint,
  routine     text collate "C",
  primary key (account, id)
);
create index sessions_log on gym.sessions (account, started_at desc, id desc);
-- Not unique: the rule allows one open workout, and data from before the rule may hold more.
create index sessions_open on gym.sessions (account) where finished_at is null;
-- Which finished workouts a span crosses, found by the span and not by a walk over the account's history.
create index sessions_span on gym.sessions
  using gist (account gym.gist_text_ops, int8range(started_at, greatest(finished_at, started_at + 1)))
  where finished_at is not null;

-- One row an alive set.
create table gym.sets (
  account      text collate "C" not null,
  id           text collate "C" not null,
  session      text collate "C" not null,
  exercise     text collate "C" not null,
  number       integer not null,
  load_kg      numeric not null,
  reps         integer not null,
  completed_at bigint not null,
  primary key (account, id)
);
create index sets_by_session on gym.sets (account, session);
create index sets_by_exercise on gym.sets (account, exercise, completed_at desc);

-- The answer a repeated call or set gets: what was first asked, and what came of it.
create table gym.receipts (
  account text collate "C" not null,
  kind    text collate "C" not null
    check (kind in ('start', 'import', 'correction', 'set', 'routine', 'proposal', 'applied_proposal',
                    'applied_workout_proposal', 'movement', 'movement_edit', 'note')),
  id      text collate "C" not null,
  digest  text collate "C",
  result  text,
  primary key (account, kind, id)
);

-- The link a workout is read by, one at most. It goes with its workout, in the write that ends the workout.
create table gym.session_shares (
  account    text collate "C" not null,
  session    text collate "C" not null,
  token      text collate "C" not null unique,
  expires_at bigint not null,
  primary key (account, session),
  foreign key (account, session) references gym.sessions (account, id) on delete cascade
);

-- A link to the log, or to what of it began in a period. A revoked one stays, so that its id makes no other.
create table gym.log_shares (
  account    text collate "C" not null,
  id         text collate "C" not null,
  token      text collate "C" not null unique,
  mode       text collate "C" not null check (mode in ('snapshot', 'live')),
  from_at    bigint,
  until_at   bigint,
  created_at bigint not null,
  expires_at bigint not null,
  is_revoked boolean not null default false,
  primary key (account, id),
  check ((from_at is null) = (until_at is null))
);

-- One row a workout a snapshot froze: what its link shows of it, and so no note and no plan.
create table gym.log_share_sessions (
  account text collate "C" not null,
  share   text collate "C" not null,
  session text collate "C" not null,
  workout jsonb not null,
  primary key (account, share, session),
  foreign key (account, share) references gym.log_shares (account, id) on delete cascade
);
