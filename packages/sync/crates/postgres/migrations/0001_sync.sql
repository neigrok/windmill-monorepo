-- The engine's tables: rows kept in page form, scope keys interned, every key ordered by its bytes.

create type sync.scope_kind as enum ('product', 'tree', 'overlay');
create type sync.scope_state as enum ('alive', 'dead');
create type sync.row_state as enum ('present', 'dead', 'spent');
create type sync.request_state as enum ('running', 'done');

create table sync.meta (
  singleton  boolean primary key default true check (singleton),
  epoch      text not null,
  created_at timestamptz not null default now()
);

-- What a tree page's header shows of its owner.
create table sync.accounts (
  id   text collate "C" primary key,
  name text not null
);

-- A tree's governor is kept by scope key, since a tree may stand while that scope has no head.
create table sync.scopes (
  id             bigint generated always as identity primary key,
  key            text collate "C" not null unique,
  kind           sync.scope_kind not null,
  owner          text collate "C" not null,
  tree           text collate "C",
  governor_scope text collate "C",
  governor_type  text collate "C",
  state          sync.scope_state not null,
  seq            bigint not null,
  counters       jsonb not null,
  digest         bytea not null check (octet_length(digest) = 32),
  open           boolean not null,
  clock_ms       bigint not null,
  dead_at        bigint,
  check ((kind = 'product') = (tree is null)),
  check ((kind = 'tree') = (governor_scope is not null)),
  check ((governor_scope is null) = (governor_type is null)),
  check ((state = 'dead') = (dead_at is not null))
);
create index scopes_overlays on sync.scopes (tree) where kind = 'overlay';

-- `wire` is what a page carries, `body` a dead revivable row's record, `hash` h(wire) if present.
create table sync.rows (
  scope_id bigint not null references sync.scopes (id),
  type     text collate "C" not null,
  id       bytea not null,
  seq      bigint not null,
  state    sync.row_state not null,
  wire     bytea not null,
  body     bytea,
  hash     bytea check (octet_length(hash) = 32),
  rc       bigint,
  ru       bigint,
  primary key (scope_id, type, id),
  check ((state = 'present') = (hash is not null)),
  check (state = 'dead' or body is null),
  check ((state = 'spent') = (rc is null)),
  check ((rc is null) = (ru is null))
);
create unique index rows_feed on sync.rows (scope_id, seq, type, id);
create index rows_global on sync.rows (type, id);

-- Alive rows' set serials by the sha256 of their serialNext JCS, kept by the rows statement.
create table sync.row_serials (
  scope_id bigint not null,
  type     text collate "C" not null,
  id       bytea not null,
  field    text collate "C" not null,
  grp      bytea not null check (octet_length(grp) = 32),
  serial   bigint not null check (serial > 0),
  primary key (scope_id, type, id, field),
  foreign key (scope_id, type, id) references sync.rows (scope_id, type, id)
);
create index row_serials_groups on sync.row_serials (scope_id, type, field, grp, serial);

-- Superseded text heads, kept as UTF-8 bytes since a text column refuses U+0000.
create table sync.text_revisions (
  scope_id bigint not null references sync.scopes (id),
  type     text collate "C" not null,
  id       bytea not null,
  field    text collate "C" not null,
  rev      bigint not null,
  text     bytea not null,
  archive  text not null,
  primary key (scope_id, type, id, field, rev)
);

create table sync.replicas (
  id      text collate "C" primary key,
  account text collate "C" not null,
  last_n  bigint not null
);

-- An intent's answer as canonical JSON text, since jsonb refuses U+0000; none while it faults.
create table sync.results (
  replica text collate "C" not null,
  n       bigint not null,
  digest  bytea not null check (octet_length(digest) = 32),
  result  text,
  faults  bigint not null,
  primary key (replica, n)
);

-- A server call by its account and requestId, with its parts `requestId#k` as `[{k, result}]`.
create table sync.requests (
  account    text collate "C" not null,
  request_id text collate "C" not null,
  digest     bytea not null check (octet_length(digest) = 32),
  state      sync.request_state not null,
  result     text,
  started_at bigint not null,
  parts      text not null,
  primary key (account, request_id),
  check ((state = 'done') = (result is not null))
);

-- One lock pass in key byte order: each absent head given inserted, then locked, said if inserted.
create function sync.lock_scopes(
  keys text[], kinds text[], owners text[], trees text[], governor_scopes text[],
  governor_types text[], states text[], seqs bigint[], counter_objects text[], digests text[],
  opens boolean[], clocks bigint[], dead_ats bigint[], modes text[]
) returns table (head sync.scopes, inserted boolean)
language plpgsql as $$
declare
  at integer;
  created boolean;
begin
  for at in select position from generate_subscripts(keys, 1) as position
            order by keys[position] collate "C" loop
    created := false;
    if kinds[at] is not null then
      insert into sync.scopes (key, kind, owner, tree, governor_scope, governor_type, state, seq,
                               counters, digest, open, clock_ms, dead_at)
      values (keys[at], kinds[at]::sync.scope_kind, owners[at], trees[at], governor_scopes[at],
              governor_types[at], states[at]::sync.scope_state, seqs[at],
              counter_objects[at]::jsonb, decode(digests[at], 'hex'), opens[at], clocks[at],
              dead_ats[at])
      on conflict (key) do nothing;
      created := found;
    end if;

    case modes[at]
      when 'key share' then
        return query select s, created from sync.scopes s where s.key = keys[at] for key share;
      when 'share' then
        return query select s, created from sync.scopes s where s.key = keys[at] for share;
      when 'no key update' then
        return query select s, created from sync.scopes s where s.key = keys[at] for no key update;
      when 'update' then
        return query select s, created from sync.scopes s where s.key = keys[at] for update;
    end case;
  end loop;
end
$$;

-- A push's bind: the replica inserted when absent, else its row locked once a racing insert ends.
create function sync.bind_replica(bound_id text, bound_account text)
returns table (id text, account text, last_n bigint, inserted boolean)
language plpgsql as $$
begin
  loop
    return query
      insert into sync.replicas as r (id, account, last_n) values (bound_id, bound_account, 0)
      on conflict on constraint replicas_pkey do nothing
      returning r.id::text, r.account::text, r.last_n, true;
    if found then
      return;
    end if;

    return query
      select r.id::text, r.account::text, r.last_n, false from sync.replicas r
      where r.id = bound_id
      for update;
    if found then
      return;
    end if;
  end loop;
end
$$;

-- A server call's lock, then its row, read once the lock is held.
create function sync.lock_request(locked_account text, locked_request_id text)
returns setof sync.requests
language plpgsql as $$
begin
  perform pg_advisory_xact_lock(
    hashtextextended('request ' || locked_account || ' ' || locked_request_id, 0));

  return query
    select * from sync.requests r
    where r.account = locked_account and r.request_id = locked_request_id;
end
$$;

-- A page's rows in (seq, type, id bytes) order from just after the mark, to one past the budget,
-- read in chunks of 256 so each scan is a limit the planner sees, bounded in `rows_feed`.
create function sync.read_feed(
  scope_key text, after_seq bigint, after_type text, after_id bytea, through bigint,
  kept_dead text[], budget bigint
) returns table (seq bigint, type text, id bytea, wire bytea)
language plpgsql stable as $$
declare
  feed_scope bigint := (select s.id from sync.scopes s where s.key = scope_key);
  from_seq bigint := 0;
  from_type text := '';
  from_id bytea := '\x';
  through_seq bigint := coalesce(through, 9223372036854775807);
  chunk_rows integer;
  taken_rows bigint := 0;
  taken_bytes bigint := 0;
begin
  if after_seq is not null and after_type is null then
    from_seq := after_seq + 1;
  elsif after_seq is not null then
    from_seq := after_seq;
    from_type := after_type;
    from_id := after_id || '\x00'::bytea;
  end if;

  loop
    chunk_rows := 0;
    for seq, type, id, wire in
      select r.seq, r.type, r.id, r.wire from sync.rows r
      where r.scope_id = feed_scope
        and (r.seq, r.type, r.id) >= (from_seq, from_type collate "C", from_id)
        and r.seq <= through_seq
        and (r.state = 'present' or r.type = any(kept_dead))
      order by r.seq, r.type, r.id
      limit 256
    loop
      return next;
      chunk_rows := chunk_rows + 1;
      taken_rows := taken_rows + 1;
      taken_bytes := taken_bytes + octet_length(wire);
      if taken_rows > 1 and taken_bytes > budget then
        return;
      end if;

      from_seq := seq;
      from_type := type;
      from_id := id || '\x00'::bytea;
    end loop;

    exit when chunk_rows < 256;
  end loop;
end
$$;
