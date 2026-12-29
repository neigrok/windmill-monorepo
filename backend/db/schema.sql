-- The backend's tables. Re-applied in order on every deploy: every statement must be idempotent. Each product keeps its
-- tables in its own service's database.

create extension if not exists citext;

-- The one-time data steps of this file: each runs in the first apply that meets it, which records it here, and in no
-- apply after.
create table if not exists schema_steps (
  step      text primary key,
  ran_at_ms bigint not null
);

create table if not exists users (
  id         uuid primary key,
  email      citext unique not null,
  name       text not null default '',
  created_at timestamptz not null default now()
);

alter table users add column if not exists name text not null default '';
-- Never reset on restoration: fences token exchanges that began before account closure.
alter table users add column if not exists oauth_generation bigint not null default 0;
alter table users drop column if exists password_hash;
alter table users drop column if exists handle;

-- Passwordless sign-in. A link is addressed by the digest of its secret; the raw token is never at
-- rest. *_ms are epoch milliseconds. consumed_ms is null until spent. Retention collects a row at its
-- expiry, as it does an Apple ticket.
create table if not exists magic_links (
  token_hash  text primary key,
  email       citext not null,
  created_ms  bigint not null,
  expires_ms  bigint not null,
  consumed_ms bigint,
  created_at  timestamptz not null default now()
);
create index if not exists magic_links_email_created on magic_links (email, created_ms);
-- fork_source: a tree to copy into whatever account verify signs in.
alter table magic_links add column if not exists fork_source text;
-- The 6-digit code twin lives on the link's row; either credential flips consumed_ms. At the
-- attempts cap the row stops resolving.
alter table magic_links add column if not exists code_hash text;
alter table magic_links add column if not exists attempts int not null default 0;

-- One row per device, keyed by the digest of the cookie secret.
create table if not exists sessions (
  token_hash text primary key,
  user_id    uuid not null references users(id) on delete cascade,
  expires_ms bigint not null,
  created_at timestamptz not null default now()
);
create index if not exists sessions_user on sessions (user_id);

-- `id` is the public per-session handle; the digest stays server-side. last_seen_ms rolls forward
-- on every authenticated use; 0 means never recorded, and the list reads created_at instead.
alter table sessions add column if not exists id uuid not null default gen_random_uuid();
alter table sessions add column if not exists user_agent text not null default '';
alter table sessions add column if not exists last_seen_ms bigint not null default 0;
create unique index if not exists sessions_id on sessions (id);
-- The replica this session last pushed each product for, which the product's service reports through the internal door
-- (roadmap-service.md §8.2) and GET /v1/me answers, so a browser whose store was cleared is told (web-device-parity.md §7);
-- null until its first. Each goes with the session's row.
alter table sessions add column if not exists roadmap_replica text;
alter table sessions add column if not exists gym_replica text;
alter table sessions add column if not exists journal_replica text;
-- When the session was revoked while a product service is configured (roadmap-service.md §8.2): from then on it is gone to
-- every reader and no refresh revives it, and its row is deleted once every service acknowledged the revocation. Null while
-- the session is usable; with no product service a session is deleted at once and never revoked so.
alter table sessions add column if not exists revoked_ms bigint;

-- Immutable closure receipts survive account erasure until their own bounded expiry.
create table if not exists account_closures (
  operation_id uuid primary key,
  account_id uuid not null,
  proof_hash text not null check (proof_hash ~ '^[0-9a-f]{64}$'),
  requested_ms bigint not null check (requested_ms > 0),
  closes_ms bigint not null,
  expires_ms bigint not null check (expires_ms > closes_ms)
);
create index if not exists account_closures_expiry on account_closures (expires_ms);

-- (provider, subject) is the identity; the email is only ever a hint. email_at_link records the
-- address the door came in on and is never read to resolve anyone.
create table if not exists user_identities (
  provider      text not null check (provider in ('google','apple')),
  subject       text not null,
  user_id       uuid not null references users(id) on delete cascade,
  email_at_link text not null default '',
  created_at    timestamptz not null default now(),
  primary key (provider, subject)
);
create index if not exists user_identities_user on user_identities (user_id);
alter table user_identities add column if not exists relay boolean not null default false;

create table if not exists apple_tickets (
  token_hash text primary key,
  subject text not null,
  email text not null,
  relay boolean not null,
  name text not null default '',
  expires_ms bigint not null,
  consumed_ms bigint
);

-- Apple's refresh token beside each Apple door, sealed under the server's seal key (adapters/crypto/SecretSeal):
-- `seal_key` names the key, `refresh_token_sealed` holds the box. It is kept so the person's authorization is revoked
-- when the door goes (AUTH.md, Apple's tokens), and is null on a door that came with no authorization code or while
-- no key is set. A ticket carries the token of the sign-in it holds until it is spent, and drops it then.
alter table user_identities add column if not exists refresh_token_sealed text;
alter table user_identities add column if not exists seal_key text;
alter table apple_tickets add column if not exists refresh_token_sealed text;
alter table apple_tickets add column if not exists seal_key text;
do $$ begin
  if not exists (select 1 from pg_constraint
                 where conrelid = 'user_identities'::regclass and conname = 'user_identities_sealed_token_check') then
    alter table user_identities add constraint user_identities_sealed_token_check
      check ((refresh_token_sealed is null) = (seal_key is null));
  end if;
  if not exists (select 1 from pg_constraint
                 where conrelid = 'apple_tickets'::regclass and conname = 'apple_tickets_sealed_token_check') then
    alter table apple_tickets add constraint apple_tickets_sealed_token_check
      check ((refresh_token_sealed is null) = (seal_key is null));
  end if;
end $$;

-- The revoke each deleted Apple door owes Apple: written by the trigger below in the transaction that deletes a door
-- holding a token, whatever deletes it — its account's erasure, through the users row's cascade, or the person removing
-- the door — and deleted once Apple takes it, or once the backend gives it up after 30 days owed (AppleRevokeSweep). It
-- keeps the sealed token alone: no account, subject or address. A null `next_attempt_ms` is due at once; each attempt
-- Apple did not take counts in `attempts` and waits until `next_attempt_ms`, and `reported_at_ms` is when the revoke was
-- last reported while owed.
create table if not exists owed_apple_revokes (
  id                   bigint generated always as identity primary key,
  seal_key             text not null,
  refresh_token_sealed text not null,
  owed_since_ms        bigint not null default (extract(epoch from clock_timestamp()) * 1000)::bigint,
  attempts             integer not null default 0 check (attempts >= 0),
  next_attempt_ms      bigint,
  reported_at_ms       bigint
);
create or replace function owe_apple_revoke() returns trigger language plpgsql as $$
begin
  insert into owed_apple_revokes (seal_key, refresh_token_sealed) values (old.seal_key, old.refresh_token_sealed);
  return old;
end $$;
create or replace trigger user_identities_owe_apple_revoke after delete on user_identities
  for each row when (old.provider = 'apple' and old.refresh_token_sealed is not null)
  execute function owe_apple_revoke();

-- Long-lived per-user bearer tokens for OAuth-less MCP clients, keyed by the digest of the secret;
-- the raw token is never stored. `id` is the public per-key handle. expires_ms null = never expires.
create table if not exists mcp_keys (
  token_hash   text primary key,
  id           uuid not null default gen_random_uuid(),
  user_id      uuid not null references users(id) on delete cascade,
  name         text not null default '',
  created_ms   bigint not null,
  last_used_ms bigint,
  expires_ms   bigint,
  created_at   timestamptz not null default now()
);
create index if not exists mcp_keys_user on mcp_keys (user_id);
create unique index if not exists mcp_keys_id on mcp_keys (id);

-- What the key's bearer may reach: space-delimited `<product>:<level>`, never empty (below, scopes_written_out).
alter table mcp_keys add column if not exists scope text not null;
-- When the key was revoked while a product service is configured, as sessions.revoked_ms: gone to every reader, deleted once
-- every service acknowledged the revocation.
alter table mcp_keys add column if not exists revoked_ms bigint;

-- deleted_at is the close stamp, and authenticate refuses any session whose user carries it.
-- closes_at is the instant the close turns final: a sign-in before it clears both, and from it on
-- the account is erased. Every close writes both. A close made before closes_at existed promised an
-- unlimited undo, so it is given 30 days from the deploy that first sees it, and never less than
-- its own 30; only a null is filled, so no later deploy moves a date. Until a deploy fills it, a
-- null closes_at is never final.
alter table users add column if not exists deleted_at timestamptz;
alter table users add column if not exists closes_at timestamptz;
update users set oauth_generation = 1 where deleted_at is not null and oauth_generation = 0;
update users set closes_at = greatest(deleted_at, now()) + interval '30 days'
  where deleted_at is not null and closes_at is null;
drop index if exists users_closed;
create index if not exists users_closes_at on users (closes_at) where closes_at is not null;

-- granted_ms is set once and kept as the earliest; last_used_ms advances as the client's tokens
-- act.
create table if not exists oauth_grants (
  user_id      uuid not null references users(id) on delete cascade,
  client_id    text not null,
  granted_ms   bigint not null,
  last_used_ms bigint not null default 0,
  primary key (user_id, client_id)
);

-- The scope the human approved, spelled as a key's.
alter table oauth_grants add column if not exists scope text not null;
-- The grant's own id, which credential resolution names an OAuth token by (roadmap-service.md §8.5): kept across every
-- rotation of the grant's tokens, so one revocation names them all. A grant revoked and approved again is a new row.
alter table oauth_grants add column if not exists id uuid not null default gen_random_uuid();
create unique index if not exists oauth_grants_id on oauth_grants (id);
-- When the grant was revoked while a product service is configured, as sessions.revoked_ms: its codes and tokens go with the
-- revocation, no token of it serves, and the row is deleted once every service acknowledged the revocation by the grant's id.
alter table oauth_grants add column if not exists revoked_ms bigint;

-- OAuth 2.1 for the MCP resource server. Only digests are at rest.
create table if not exists oauth_clients (
  client_id     text primary key,
  redirect_uris text[] not null,
  client_name   text not null default '',
  created_at    timestamptz not null default now()
);

-- The anonymous registration ceiling must stay a range scan over one hour, never a table scan.
create index if not exists oauth_clients_created on oauth_clients (created_at);

create table if not exists oauth_codes (
  code_hash      text primary key,      -- digest of the authorization code
  client_id      text not null,
  user_id        uuid not null references users(id) on delete cascade,
  redirect_uri   text not null,         -- must match the one the token request presents
  code_challenge text not null,         -- PKCE S256 challenge
  resource       text not null,         -- audience the eventual token is bound to
  scope          text not null,
  expires_ms     bigint not null,
  created_at     timestamptz not null default now()
);

alter table oauth_codes add column if not exists account_generation bigint not null default 0;
-- The digest of the session the code's consent was given through: the code exchanges only while that session is live.
alter table oauth_codes add column if not exists session_hash text;

create table if not exists oauth_tokens (
  token_hash         text primary key,  -- digest of the access token
  refresh_hash       text unique,       -- digest of the rotating refresh token
  client_id          text not null,
  user_id            uuid not null references users(id) on delete cascade,
  resource           text not null,     -- audience: the MCP server this token is valid for
  scope              text not null,
  expires_ms         bigint not null,   -- access-token expiry
  refresh_expires_ms bigint,            -- refresh-token expiry
  created_at         timestamptz not null default now()
);
alter table oauth_tokens add column if not exists account_generation bigint not null default 0;
create index if not exists oauth_tokens_user on oauth_tokens (user_id);
create index if not exists oauth_codes_user on oauth_codes (user_id);
create index if not exists oauth_tokens_refresh on oauth_tokens (refresh_hash);
-- When this row's refresh token was spent. A rotated row stays as a tombstone with its access token
-- expired to 0 until the retention sweep collects it, so replaying a spent refresh token is
-- detectable and revokes the grant.
alter table oauth_tokens add column if not exists rotated_ms bigint;

-- Once: each row that stands with an empty scope names roadmap and gym, which it was given for, and from then on no table
-- takes an empty one, whoever writes it (agents-gateway.md D-9). One of blanks alone names nothing, so it is empty too.
-- The locks keep a row from landing between the two.
do $$
declare
  roadmap_and_gym constant text := 'roadmap:read roadmap:write roadmap:delete gym:read gym:write gym:delete';
  keys   integer;
  grants integer;
  codes  integer;
  tokens integer;
begin
  if not exists (select 1 from schema_steps where step = 'scopes_written_out') then
    lock table mcp_keys, oauth_grants, oauth_codes, oauth_tokens;

    update mcp_keys set scope = roadmap_and_gym where scope !~ '[^ \t\n\v\f\r]';
    get diagnostics keys = row_count;
    update oauth_grants set scope = roadmap_and_gym where scope !~ '[^ \t\n\v\f\r]';
    get diagnostics grants = row_count;
    update oauth_codes set scope = roadmap_and_gym where scope !~ '[^ \t\n\v\f\r]';
    get diagnostics codes = row_count;
    update oauth_tokens set scope = roadmap_and_gym where scope !~ '[^ \t\n\v\f\r]';
    get diagnostics tokens = row_count;

    alter table mcp_keys alter column scope drop default,
      add constraint mcp_keys_scope_named check (scope ~ '[^ \t\n\v\f\r]');
    alter table oauth_grants alter column scope drop default,
      add constraint oauth_grants_scope_named check (scope ~ '[^ \t\n\v\f\r]');
    alter table oauth_codes alter column scope drop default,
      add constraint oauth_codes_scope_named check (scope ~ '[^ \t\n\v\f\r]');
    alter table oauth_tokens alter column scope drop default,
      add constraint oauth_tokens_scope_named check (scope ~ '[^ \t\n\v\f\r]');

    insert into schema_steps (step, ran_at_ms)
      values ('scopes_written_out', (extract(epoch from clock_timestamp()) * 1000)::bigint);
    raise notice 'scopes: roadmap and gym written into % keys, % grants, % codes and % tokens whose scope was empty',
      keys, grants, codes, tokens;
  end if;
end $$;

-- The order every owed name carries, drawn each time a name is owed and shared by every service it is owed to, so each
-- keeps the latest name of an account whichever PUT lands last.
create sequence if not exists roadmap_name_orders;

-- The calls the backend owes each product service that is configured (roadmap-service.md §8.5, gym-service.md §8.4,
-- journal-service.md §8.4), one row a service, each written in the transaction of the change that owes it: an account's
-- name on sign-up and rename (`put-account`, its `body` the JSON the door takes, its `order` drawn from
-- roadmap_name_orders), an account's erasure (`erase-account`), a revoked credential's revocation (`revoke-credential`, its
-- `target` the credential's id), to roadmap alone the plant of a fork a sign-in followed (`plant-signup-fork`, owed with
-- the sign-in's session, its `target`
-- `<account>/<source>` and its `body` the JSON the door takes), and to journal alone the account's answer about Echoes
-- (`put-echoes`, its `body` the JSON the door takes, not due while the account's name is owed to journal).
-- `target` is otherwise the account's or the credential's id; one owed call of each kind per service and target, so one
-- plant an account and source, and a later name or answer replaces one not yet acknowledged. A call is due once
-- `next_at_ms` has come, owed at 0 so at once; a call that stopped (a 400) has none and waits for an operator. `attempts`
-- counts the answers that left it owed, `last_outcome` is the last one's word (`503`, `timeout`, …), and `version` moves
-- with every write, so a sweep that claimed a call finishes it only while no other has claimed it since. An erasure or a
-- revocation its service took is `acknowledged`, due no more, and stands until every service's of the same target is: the
-- account's or credential's own rows go then, and these with them. No row keeps a name, an answer or a plant past its
-- acknowledgement or its account's erasure, owed in its place. The unique key leads with the kind and the target, by
-- which an ending finds every service's call. The checks are named, so a later image that owes another service or kind
-- replaces them by name; this one leaves a kind it does not call alone.
create table if not exists owed_service_calls (
  id           bigint generated always as identity primary key,
  service      text not null
               constraint owed_service_calls_service_check check (service in ('roadmap', 'gym', 'journal')),
  kind         text not null
               constraint owed_service_calls_kind_check
               check (kind in ('put-account', 'erase-account', 'revoke-credential', 'plant-signup-fork', 'put-echoes')),
  target       text not null,
  body         text not null default '',
  attempts     integer not null default 0 check (attempts >= 0),
  next_at_ms   bigint,
  last_outcome text not null default '',
  version      bigint not null default 0,
  acknowledged boolean not null default false,
  unique (kind, target, service)
);
create index if not exists owed_service_calls_due on owed_service_calls (service, next_at_ms, id)
  where next_at_ms is not null;

-- Accounts merged once, and a merge owed the services the release of its fence. None is owed or drawn an order any more.
do $$ begin
  if exists (select 1 from pg_constraint
             where conname = 'owed_service_calls_kind_check' and pg_get_constraintdef(oid) like '%release-fence%') then
    delete from owed_service_calls where kind = 'release-fence';
    alter table owed_service_calls drop constraint owed_service_calls_kind_check;
    alter table owed_service_calls add constraint owed_service_calls_kind_check
      check (kind in ('put-account', 'erase-account', 'revoke-credential', 'plant-signup-fork', 'put-echoes'));
  end if;
end $$;
drop sequence if exists roadmap_fence_orders;

-- Append-only. A client batch's session_key is the client-minted per-browser id and its user_id is
-- resolved server-side, never trusted from the body, null for a ghost. An event the server records
-- itself (a subscription's lifecycle) carries the account it names in user_id, or, when this backend
-- holds no such account, a server-made device key in session_key, never both; client_ms is when it
-- happened.
create table if not exists events (
  id          bigserial primary key,
  ts          timestamptz not null default now(),
  client_ms   bigint,
  session_key text,
  user_id     uuid,
  name        text not null,
  props       jsonb
);
-- The key an event the server recorded itself is recorded once under (server_event_keys); null for a client's.
alter table events add column if not exists server_key text;
-- When a server-origin event reached Amplitude; null until confirmed (and always null for a client's).
alter table events add column if not exists forwarded_at timestamptz;
-- Per-row retry pacing for server-origin events: a failing or 4xx-rejected row backs off so newer events keep moving.
alter table events add column if not exists forward_attempts integer not null default 0;
alter table events add column if not exists next_forward_at timestamptz;
create index if not exists events_name_ts on events (name, ts);
-- The per-session ingest bound must stay a range scan over one session, never a scan of the stream.
create index if not exists events_session_ts on events (session_key, ts);
-- An account's erasure finds its events by owner.
create index if not exists events_user on events (user_id) where user_id is not null;
-- Server-origin events carry one unique key; marking forwarded_at looks up by it without scanning client rows.
create unique index if not exists events_server_key on events (server_key) where server_key is not null;
-- Unforwarded server events in due order, for the resend pass: skips client rows and already-forwarded rows.
create index if not exists events_unforwarded_server on events (coalesce(next_forward_at, ts), ts, id)
  where server_key is not null and forwarded_at is null;
-- The key of every event the server recorded itself, a digest that names no person. It outlives the
-- row, which retention and an account's erasure delete, so a source read again, as a restored
-- subscription feed is, records no event twice.
create table if not exists server_event_keys (
  key text primary key
);

-- session_key is a client-minted correlation id, never identity; user_id is resolved server-side,
-- never trusted from the body, null for a ghost.
create table if not exists feedback (
  id          bigserial primary key,
  ts          timestamptz not null default now(),
  session_key text,
  user_id     uuid,
  message     text not null,
  email       text,
  context     text
);
create index if not exists feedback_ts on feedback (ts);
create index if not exists feedback_user on feedback (user_id) where user_id is not null;

-- Exceptions that escaped a handler. method/path/message are best-effort; actor is null when the
-- caller could not be resolved.
create table if not exists server_errors (
  id      bigserial primary key,
  ts      timestamptz not null default now(),
  method  text,
  path    text,
  status  int not null default 500,
  message text,
  actor   uuid
);
create index if not exists server_errors_ts on server_errors (ts);
create index if not exists server_errors_actor on server_errors (actor) where actor is not null;

-- The backend keeps no AI ledger: the AI service is the only one (docs/foundation/ai-service.md I-8).
drop table if exists ai_budget_reservations, ai_budget_grants, ai_budget_balances, ai_budget_alerts, ai_usage;

create table if not exists ai_installations (
  id text primary key,
  token_digest text not null unique check (token_digest ~ '^[0-9a-f]{64}$'),
  created_at_ms bigint not null check (created_at_ms > 0)
);
-- The one account an installation is bound to for good once a person signs in on it; an erasure keeps the row. The
-- table's former name is taken over, and where an older schema put it back beside this one, its bindings join this
-- table's, a binding here keeping its account.
do $$ begin
  if to_regclass('ai_budget_device_accounts') is null then return; end if;
  if to_regclass('ai_installation_accounts') is null then
    alter table ai_budget_device_accounts rename to ai_installation_accounts;
    alter index if exists ai_budget_device_accounts_pkey rename to ai_installation_accounts_pkey;
    alter index if exists ai_budget_device_accounts_account rename to ai_installation_accounts_account;
    return;
  end if;
  insert into ai_installation_accounts (device_id, account_id, bound_at_ms)
    select device_id, account_id, bound_at_ms from ai_budget_device_accounts
    on conflict (device_id) do nothing;
  drop table ai_budget_device_accounts;
end $$;
create table if not exists ai_installation_accounts (
  device_id   text primary key,
  account_id  text not null,
  bound_at_ms bigint not null
);
create index if not exists ai_installation_accounts_account on ai_installation_accounts (account_id);
create table if not exists ai_installation_network_limits (
  network_digest text primary key check (network_digest ~ '^[0-9a-f]{64}$'),
  expires_at_ms bigint not null check (expires_at_ms > 0),
  count integer not null check (count > 0)
);
create index if not exists ai_installation_network_limits_expiry on ai_installation_network_limits (expires_at_ms);
-- An installation's pass is counted by its network alone.
drop table if exists ai_installation_network_admissions;

-- An account's answers to the asks before an AI service is used for it (AUTH.md, AI services); unasked is no row.
create table if not exists ai_consent (
  user_id        uuid not null references users(id) on delete cascade,
  feature        text not null check (feature in ('coach', 'talk', 'echoes')),
  answer         text not null check (answer in ('on', 'off')),
  answered_at_ms bigint not null check (answered_at_ms between 1 and 9007199254740991),
  stored_at_ms   bigint not null check (stored_at_ms > 0),
  primary key (user_id, feature)
);

drop table if exists paddle_subscriptions, paddle_customers;

-- ── Windmill One entitlements (platform/subscriptions, docs/foundation/subscriptions.md §6.1) ──────────
-- The backend's own copy of each account's entitlement, as the subscription service's feed last stated it: each
-- environment's accessUntil (epoch ms, null when that environment grants none), which access reads, and the whole
-- EntitlementResponse, which surfaces show. It is json, not jsonb, which refuses a \u0000 the feed may carry: any
-- body the follower accepts is storable. `seq` is the feed entry that wrote the row; no entry takes it back to an
-- older one. A rebuild from zero replaces every row in one transaction.
create table if not exists account_entitlements (
  account_id              uuid primary key references users(id) on delete cascade,
  production_access_until bigint,
  sandbox_access_until    bigint,
  entitlement             json not null,
  seq                     bigint not null
);

-- Where the copy stands in the feed: the ledger's epoch and the last seq applied, moved in the same transaction as the
-- rows a page wrote. A null epoch is a copy that never read the feed.
create table if not exists subscription_feed_cursor (
  one   boolean primary key default true check (one),
  epoch text,
  seq   bigint not null default 0
);
insert into subscription_feed_cursor (one) values (true) on conflict (one) do nothing;

-- The unbind each deleted account owes the subscription service (subscriptions.md §6.4): written by the trigger below in
-- the transaction that deletes the account's users row, whatever deletes it — an erasure, an empty account folded into
-- another — and deleted once the service takes it, so neither an outage of the service nor a path that forgets leaves a
-- subscription bound to an account that is gone. It keeps the deleted account's id alone, and no foreign key to users.
-- A null `next_attempt_ms` is due at once; each attempt the service did not take counts in `attempts` and waits until
-- `next_attempt_ms`, and `reported_at_ms` is when the unbind was last reported while owed.
create table if not exists owed_subscription_unbinds (
  account_id      uuid primary key,
  owed_since_ms   bigint not null default (extract(epoch from clock_timestamp()) * 1000)::bigint,
  attempts        integer not null default 0 check (attempts >= 0),
  next_attempt_ms bigint,
  reported_at_ms  bigint
);
create or replace function owe_subscription_unbind() returns trigger language plpgsql as $$
begin
  insert into owed_subscription_unbinds (account_id) values (old.id) on conflict (account_id) do nothing;
  return old;
end $$;
create or replace trigger users_owe_subscription_unbind after delete on users
  for each row execute function owe_subscription_unbind();

-- The grant each paid production period owes the AI service (ai-service.md I-7; subscriptions.md §6.3, §6.4).
create table if not exists period_grants (
  period_id             uuid primary key,
  account_id            uuid references users(id) on delete set null,  -- null once erased, owed a close
  period_start_ms       bigint not null,
  period_end_ms         bigint not null check (period_end_ms > period_start_ms),
  recorded_seq          bigint not null check (recorded_seq > 0),     -- the statement that recorded the row
  refunded_at_ms        bigint,
  erased_at_ms          bigint,
  statement_epoch       text not null,
  statement_seq         bigint not null check (statement_seq > 0),
  owed_since_ms         bigint,                                         -- not null: a delivery still due
  attempts              integer not null default 0 check (attempts >= 0),
  next_attempt_ms       bigint,
  reported_at_ms        bigint,
  answer                text check (answer in ('funded', 'closed', 'unchanged', 'conflict')),  -- the service's, null: unknown
  answered_at_ms        bigint,
  answered_closed_at_ms bigint,
  check ((answer is null) = (answered_at_ms is null)),
  check ((answer = 'closed') = (answered_closed_at_ms is not null)),
  check ((account_id is null) = (erased_at_ms is not null))
);
create index if not exists period_grants_owed on period_grants (period_start_ms) where owed_since_ms is not null;
create index if not exists period_grants_account on period_grants (account_id);
create index if not exists period_grants_settled on period_grants (period_end_ms)
  where owed_since_ms is null and answer is not null;
create or replace function close_period_grants() returns trigger language plpgsql as $$
declare
  erased bigint := (extract(epoch from clock_timestamp()) * 1000)::bigint;
begin
  update period_grants set account_id = null, erased_at_ms = erased, owed_since_ms = erased, attempts = 0,
    next_attempt_ms = null, reported_at_ms = null
  where account_id = old.id;
  return old;
end $$;
create or replace trigger users_close_period_grants before delete on users
  for each row execute function close_period_grants();
-- A grant the AI service stored before its 0004_grant_requested_start_and_legs.sql may start later than the period it
-- was funded for, until a replayed Fund of it reaches a service that carries that migration (docs/foundation/
-- subscriptions.md §6.3). Once, every running period's grant is owed again, so the grant sweep brings each one to the
-- service in its next passes; the daily re-check brings each again within 24 h.
do $$
declare
  owed_at bigint := (extract(epoch from clock_timestamp()) * 1000)::bigint;
  owed integer;
begin
  if not exists (select 1 from schema_steps where step = 'period_grants_owed_for_ai_grant_starts') then
    update period_grants set owed_since_ms = owed_at, attempts = 0, next_attempt_ms = null, reported_at_ms = null
      where owed_since_ms is null and period_end_ms > owed_at;
    get diagnostics owed = row_count;
    insert into schema_steps (step, ran_at_ms) values ('period_grants_owed_for_ai_grant_starts', owed_at);
    raise notice 'period_grants: % grants of running periods owed to the AI service again', owed;
  end if;
end $$;
