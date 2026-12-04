-- Re-applied in order on every deploy: every statement must be idempotent. Grouped by FK
-- dependency, so the per-product banners alternate.

create extension if not exists citext;

-- The one-time data steps of this file: each runs in the first apply that meets it, which records it here, and in no
-- apply after.
create table if not exists schema_steps (
  step      text primary key,
  ran_at_ms bigint not null
);

-- ── Platform (platform/) ─────────────────────────────────────────────────────────────────────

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

-- Unused: nothing in the backend reads or writes orgs, org_members or trees.org_id.
create table if not exists orgs (
  id         uuid primary key,
  name       text not null,
  slug       text unique not null,
  created_at timestamptz not null default now()
);

create table if not exists org_members (
  org_id  uuid not null references orgs(id),
  user_id uuid not null references users(id),
  role    text not null,
  primary key (org_id, user_id)
);
create index if not exists org_members_user on org_members (user_id);

-- ── Roadmap (products/roadmap) ───────────────────────────────────────────────────────────────

-- title and guide are LWW registers: `<register>_hlc` is its stamp ('' = unset);
-- `<register>_ms`/`<register>_counter` are that stamp's numeric split, so the guard runs in SQL.
-- guide is a plain-text note on how the tree is worked, at most 5000 characters.
-- guide_inherited marks a guide a fork copied from someone else's tree: its author's words, until a
-- guide of the new owner's lands over it.
create table if not exists trees (
  id            text primary key,
  org_id        uuid,
  owner_id      uuid,
  title         text not null default '',
  title_hlc     text not null default '',
  title_ms      bigint not null default 0,
  title_counter bigint not null default 0,
  guide         text not null default '',
  guide_hlc     text not null default '',
  guide_ms      bigint not null default 0,
  guide_counter bigint not null default 0,
  guide_inherited boolean not null default false,
  visibility    text not null default 'private',
  head_seq      bigint not null default 0,
  forked_from   text,
  document      jsonb not null default '{"nodes":[]}'::jsonb,
  deleted_at    timestamptz,
  created_at    timestamptz not null default now(),
  updated_at    timestamptz not null default now()
);
alter table trees add column if not exists title_hlc text not null default '';
alter table trees add column if not exists title_ms bigint not null default 0;
alter table trees add column if not exists title_counter bigint not null default 0;
alter table trees add column if not exists guide text not null default '';
alter table trees add column if not exists guide_hlc text not null default '';
alter table trees add column if not exists guide_ms bigint not null default 0;
alter table trees add column if not exists guide_counter bigint not null default 0;
alter table trees add column if not exists guide_inherited boolean not null default false;
-- visibility gates every read: 'public' is readable by anyone holding the id, and any other value
-- reads as 'private', owner-only.
alter table trees add column if not exists visibility text not null default 'private';
alter table trees alter column visibility set default 'private';

create index if not exists trees_owner on trees (owner_id) where deleted_at is null;
create index if not exists trees_forked_from on trees (forked_from) where deleted_at is null;
create index if not exists trees_public on trees (visibility) where visibility = 'public' and deleted_at is null;
-- Retired trees included: an account's erasure takes every tree it ever owned.
create index if not exists trees_owner_any on trees (owner_id);

-- A tree's place among trees. A root has no parent, is its own root_tree and sits at depth 0. A subtree is owned by
-- the step parent_step of the tree parent_tree, and trees_place takes its root_tree, owner and depth from its parent's
-- standing row, whatever the insert names, and refuses a parent that does not stand, a depth past 8, and a place that
-- names a parent without a step or a step without a parent. A subtree is read by its root's owner and visibility, so
-- its own visibility column holds 'private' and nothing reads it. The four are written once, at insert, and never
-- updated. Every row that holds no root_tree is a root.
alter table trees add column if not exists parent_tree text;
alter table trees add column if not exists parent_step text;
alter table trees add column if not exists root_tree text;
alter table trees add column if not exists depth integer not null default 0;
create or replace function trees_place() returns trigger language plpgsql as $$
declare
  parent record;
begin
  if (new.parent_tree is null) <> (new.parent_step is null) then
    raise exception 'a subtree names its parent tree and the step that owns it, a root neither'
      using errcode = 'not_null_violation';
  end if;
  if new.parent_tree is null then
    new.root_tree := new.id;
    new.depth := 0;
    return new;
  end if;
  select root_tree, depth, owner_id into parent from trees
    where id = new.parent_tree and deleted_at is null for key share;
  if not found then
    raise exception 'a subtree''s parent tree does not stand' using errcode = 'foreign_key_violation';
  end if;
  if parent.depth >= 8 then
    raise exception 'a subtree sits at most 8 below its root' using errcode = 'check_violation';
  end if;
  new.root_tree := parent.root_tree;
  new.depth := parent.depth + 1;
  new.owner_id := parent.owner_id;
  new.visibility := 'private';
  return new;
end $$;
create or replace trigger trees_place before insert on trees
  for each row execute function trees_place();
update trees set root_tree = id where root_tree is null;
alter table trees alter column root_tree set not null;
create or replace function trees_place_fixed() returns trigger language plpgsql as $$
begin
  raise exception 'a tree''s parent, root and depth are written once, when it is created'
    using errcode = 'integrity_constraint_violation';
end $$;
create or replace trigger trees_place_fixed before update of parent_tree, parent_step, root_tree, depth on trees
  for each row when (old.parent_tree is distinct from new.parent_tree or old.parent_step is distinct from new.parent_step
    or old.root_tree is distinct from new.root_tree or old.depth is distinct from new.depth)
  execute function trees_place_fixed();
-- One subtree per step, whatever writes it.
create unique index if not exists trees_parent_step on trees (parent_tree, parent_step) where parent_tree is not null;

-- Grow-only: a delete is a tombstone stamp, so saves are pure upserts and rows are never deleted.
-- Stamps are HLC text ("physicalMs:counter:actor", '' = unset), never compared in SQL; `present` is
-- the writer's projection of them.
create table if not exists tree_nodes (
  tree_id         text not null,
  node_id         text not null,
  created_hlc     text not null default '',
  deleted_hlc     text not null default '',
  label           text not null default '',
  label_hlc       text not null default '',
  icon            text not null default '',
  icon_hlc        text not null default '',
  color           text not null default 'terracotta',
  color_hlc       text not null default '',
  ord             text not null default '',
  ord_hlc         text not null default '',
  status          text,
  status_hlc      text not null default '',
  description     text not null default '',
  description_hlc text not null default '',
  links           jsonb not null default '[]'::jsonb,
  links_hlc       text not null default '',
  opens           text not null default '',
  opens_hlc       text not null default '',
  present         boolean not null default false,
  primary key (tree_id, node_id)
);
-- `ord` is a fractional-index sort key (opaque text, LWW by `ord_hlc`), scoped to its parent.
alter table tree_nodes add column if not exists ord text not null default '';
alter table tree_nodes add column if not exists ord_hlc text not null default '';
-- `opens` is the id of the tree this node opens ('' = none, LWW by `opens_hlc`); the index finds a tree's openers.
alter table tree_nodes add column if not exists opens text not null default '';
alter table tree_nodes add column if not exists opens_hlc text not null default '';
create index if not exists tree_nodes_opens_idx on tree_nodes (opens) where present and opens <> '';
-- The trees a tree's present nodes open, read without its other nodes: the walk to the trees above a tree asks this
-- of each tree its reader owns, so its cost follows that account's pointers and not the ones other accounts plant.
create index if not exists tree_nodes_pointers_idx on tree_nodes (tree_id, opens) where present and opens <> '';
-- A node holds no position: every client lays a tree out from its structure.
alter table tree_nodes drop column if exists pos_x, drop column if exists pos_y, drop column if exists pos_hlc;

create table if not exists tree_edges (
  tree_id     text not null,
  from_id     text not null,
  to_id       text not null,
  added_hlc   text not null default '',
  removed_hlc text not null default '',
  primary key (tree_id, from_id, to_id)
);

create table if not exists tree_kinds (
  tree_id         text not null,
  kind_id         text not null,
  created_hlc     text not null default '',
  deleted_hlc     text not null default '',
  hue             text not null default 'terracotta',
  hue_hlc         text not null default '',
  label           text not null default '',
  label_hlc       text not null default '',
  description     text not null default '',
  description_hlc text not null default '',
  rank            double precision not null default 0,
  rank_hlc        text not null default '',
  primary key (tree_id, kind_id)
);
-- A kind holds no cross-branch flag.
alter table tree_kinds drop column if exists cross_branch_exempt, drop column if exists cross_branch_exempt_hlc;
-- The seq of the tree's stream at which a row, or one of the tree's own registers, last landed late on the server: under
-- a stamp at or below one the tree already held, which a subscriber's vector may hide. A subscriber that says the last
-- seq it applied is sent everything past it, whatever its vector covers. 0, which every other row holds, is past no
-- position.
alter table tree_nodes add column if not exists land_seq bigint not null default 0;
alter table tree_edges add column if not exists land_seq bigint not null default 0;
alter table tree_kinds add column if not exists land_seq bigint not null default 0;
alter table trees add column if not exists title_land_seq bigint not null default 0;
alter table trees add column if not exists guide_land_seq bigint not null default 0;

-- The unfurl card served by GET /og/:id.png. No FK to trees: addressed by tree id and read behind
-- the tree's own visibility gate.
create table if not exists tree_og_images (
  tree_id    text primary key,
  png        bytea not null,
  updated_at timestamptz not null default now()
);

-- The share video served by GET /v1/trees/:id/og-video; a missing video is a plain 404. No FK to
-- trees, same as tree_og_images.
create table if not exists tree_og_videos (
  tree_id    text primary key,
  video      bytea not null,
  mime       text not null default 'video/mp4',
  updated_at timestamptz not null default now()
);

-- append-only op log: the history the activity feed reads; a tree's state is its snapshot alone
create table if not exists tree_ops (
  tree_id    text not null,
  seq        bigint not null,
  actor_id   text not null default '',
  op_id      text not null,
  kind       text not null,
  payload    jsonb not null,
  hlc        text not null,
  created_at timestamptz not null default now(),
  primary key (tree_id, seq),
  unique (tree_id, op_id)
);

-- Per-user private progress, LWW per node. `status` is a stamped value including 'none' — a clear
-- is a value, never a row delete. `out_of_order` rides the same stamp: the marker's word that a
-- completion before its prerequisites was meant. (`stamp_ms`, `stamp_counter`) is the HLC split
-- for numeric LWW and is unique per write to a tree.
create table if not exists node_progress (
  tree_id       text not null,
  user_id       text not null,
  node_id       text not null,
  status        text not null,
  out_of_order  boolean not null default false,
  hlc           text not null default '',
  stamp_ms      bigint not null default 0,
  stamp_counter bigint not null default 0,
  updated_at    timestamptz not null default now(),
  primary key (tree_id, user_id, node_id)
);
alter table node_progress add column if not exists stamp_ms bigint not null default 0;
alter table node_progress add column if not exists stamp_counter bigint not null default 0;
alter table node_progress add column if not exists out_of_order boolean not null default false;
-- A reader's marks, by reader then tree: every read by reader alone, and one tree's marks of one reader as narrowly as
-- the primary key reads them, so a plan that takes this index for that read cannot wander into the reader's other trees.
create index if not exists node_progress_user_tree on node_progress (user_id, tree_id);
drop index if exists node_progress_user;

-- Roadmap completion has two values. Keep register stamps and receipt times so a migration
-- cannot outrank later user work or make an old node appear newly touched.
update node_progress set status = 'none', out_of_order = false
where status in ('active', 'inProgress');
update tree_nodes set status = 'none' where status in ('active', 'inProgress');
update trees
set document = jsonb_set(document, '{nodes}', (
  select jsonb_agg(case when node->>'status' in ('active', 'inProgress')
    then jsonb_set(node, '{status}', '"none"'::jsonb) else node end order by ordinal)
  from jsonb_array_elements(document->'nodes') with ordinality as entries(node, ordinal)
))
where jsonb_typeof(document->'nodes') = 'array'
  and jsonb_path_exists(document, '$.nodes[*] ? (@.status == "active" || @.status == "inProgress")');

-- ── Platform (platform/), continued ──────────────────────────────────────────────────────────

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
alter table sessions add column if not exists ip text not null default '';
create unique index if not exists sessions_id on sessions (id);
-- The replica this session's latest accepted sync push was for, which GET /v1/me answers so a browser whose store was
-- cleared is told (web-device-parity.md §7); null until its first. It goes with the session's row.
alter table sessions add column if not exists sync_replica text;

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

-- What the key's bearer may reach: space-delimited `<product>:<level>`. '' is account-wide.
alter table mcp_keys add column if not exists scope text not null default '';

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

-- The scope the human approved; '' is account-wide.
alter table oauth_grants add column if not exists scope text not null default '';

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
  scope          text not null default '',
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
  scope              text not null default '',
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

-- One append-only row per vendor call: counts and costs only, never content. user_id null = the
-- anonymous birth canvas. cost_nanos null = the model was absent from the price table, and the
-- ceilings read cost_floor_nanos instead. run_id groups one tool loop's iterations. Failures
-- record too.
create table if not exists ai_usage (
  id                 bigserial primary key,
  ts                 timestamptz not null default now(),
  user_id            uuid,
  product            text not null,
  operation          text not null,
  run_id             text not null default '',
  iteration          int  not null default 0,
  model              text not null,
  outcome            text not null default 'ok',  -- ok | truncated | refused | rate_limited | transport | schema_invalid
  input_tokens       bigint not null default 0,
  output_tokens      bigint not null default 0,
  cache_read_tokens  bigint not null default 0,
  cache_write_tokens bigint not null default 0,
  audio_seconds      bigint not null default 0,
  cost_nanos         bigint,
  cost_floor_nanos   bigint not null default 0
);
alter table ai_usage add column if not exists audio_seconds bigint not null default 0;
alter table ai_usage add column if not exists cost_floor_nanos bigint not null default 0;
update ai_usage set cost_floor_nanos = cost_nanos where cost_floor_nanos = 0 and cost_nanos is not null;
create index if not exists ai_usage_user_ts on ai_usage (user_id, ts);
create index if not exists ai_usage_ts on ai_usage (ts);

create table if not exists ai_budget_grants (
  id                 text primary key,
  account_id         text not null,
  source             text not null check (source in ('subscription', 'owner')),
  funding_reference  text not null,
  period_start_ms    bigint not null,
  period_end_ms      bigint not null check (period_end_ms > period_start_ms),
  amount_nanos       bigint not null check (amount_nanos > 0),
  unique (source, funding_reference)
);
-- One account and source never funds an instant twice: the overlap rule decides it under the ledger's lock, holding each
-- grant up to its close, so a period of the same stretch as a grant refunded before it began is funded.
alter table ai_budget_grants drop constraint if exists ai_budget_grants_account_id_source_period_start_ms_period_e_key;
create index if not exists ai_budget_grants_account_period
  on ai_budget_grants (account_id, period_start_ms, period_end_ms);
-- A store's refund of the period a subscription grant funds (docs/foundation/subscriptions.md §6.3): the grant funds
-- nothing from closed_at_ms on, and null again when the store reverses the refund. Owner grants are never closed.
alter table ai_budget_grants add column if not exists closed_at_ms bigint;
do $$ begin
  if not exists (select 1 from pg_constraint
      where conrelid = 'ai_budget_grants'::regclass and conname = 'ai_budget_grant_closed') then
    alter table ai_budget_grants add constraint ai_budget_grant_closed
      check (closed_at_ms is null or (source = 'subscription' and closed_at_ms >= 0 and closed_at_ms <= period_end_ms));
  end if;
end $$;
-- The newest statement of its period a subscription grant was brought to: the feed's epoch and seq. A statement no later
-- in the same epoch changes nothing, so a rebuild never moves a grant back to an older one.
alter table ai_budget_grants add column if not exists statement_epoch text;
alter table ai_budget_grants add column if not exists statement_seq bigint;
do $$ begin
  if not exists (select 1 from pg_constraint
      where conrelid = 'ai_budget_grants'::regclass and conname = 'ai_budget_grant_statement') then
    alter table ai_budget_grants add constraint ai_budget_grant_statement
      check ((statement_epoch is null) = (statement_seq is null)
             and (statement_seq is null or (source = 'subscription' and statement_seq > 0)));
  end if;
end $$;

create table if not exists ai_budget_device_accounts (
  device_id   text primary key,
  account_id  text not null,
  bound_at_ms bigint not null
);
create index if not exists ai_budget_device_accounts_account on ai_budget_device_accounts (account_id);

create table if not exists ai_installations (
  id text primary key,
  token_digest text not null unique check (token_digest ~ '^[0-9a-f]{64}$'),
  created_at_ms bigint not null check (created_at_ms > 0)
);
create table if not exists ai_installation_network_limits (
  network_digest text primary key check (network_digest ~ '^[0-9a-f]{64}$'),
  expires_at_ms bigint not null check (expires_at_ms > 0),
  count integer not null check (count > 0)
);
create index if not exists ai_installation_network_limits_expiry on ai_installation_network_limits (expires_at_ms);
create table if not exists ai_installation_network_admissions (
  installation_id text not null references ai_installations(id),
  request_id text not null,
  expires_at_ms bigint not null check (expires_at_ms > 0),
  primary key (installation_id, request_id)
);
create index if not exists ai_installation_network_admissions_expiry on ai_installation_network_admissions (expires_at_ms);

create table if not exists gym_coach_onboarding (
  device_id text not null references ai_installations(id),
  request_id text not null,
  input_hash text not null check (length(input_hash) = 64),
  result_id text not null,
  state text not null check (state in ('pending', 'completed', 'failed', 'expired')),
  payload jsonb,
  error_code text not null default '',
  created_at_ms bigint not null,
  lease_until_ms bigint not null,
  expires_at_ms bigint not null,
  terminal_at_ms bigint not null default 0,
  primary key (device_id, request_id),
  check ((state = 'completed') = (payload is not null))
);
create index if not exists gym_coach_onboarding_active_expiry on gym_coach_onboarding (expires_at_ms) where state <> 'expired';
create index if not exists gym_coach_onboarding_pending_lease on gym_coach_onboarding (lease_until_ms) where state = 'pending';
create index if not exists gym_coach_onboarding_device_created on gym_coach_onboarding (device_id, created_at_ms);


create table if not exists ai_budget_balances (
  scope            text not null check (scope in ('free_month', 'free_day', 'anonymous_lifetime', 'account_month', 'funded_period')),
  subject_key      text not null,
  period_start_ms  bigint not null,
  period_end_ms    bigint not null check (period_end_ms > period_start_ms or (period_start_ms = 0 and period_end_ms = 0)),
  limit_nanos      bigint not null check (limit_nanos >= 0),
  spent_nanos      numeric not null default 0 check (spent_nanos >= 0 and spent_nanos = trunc(spent_nanos)),
  held_nanos       numeric not null default 0 check (held_nanos >= 0 and held_nanos = trunc(held_nanos)),
  debt_nanos       numeric not null default 0 check (debt_nanos >= 0 and debt_nanos = trunc(debt_nanos)),
  primary key (scope, subject_key, period_start_ms)
);

create table if not exists ai_budget_reservations (
  id                  text primary key,
  subject_kind        text not null check (subject_kind in ('device', 'account')),
  subject_id          text not null,
  tier                text not null check (tier in ('anonymous', 'logged_in', 'windmill_one')),
  period_start_ms     bigint not null,
  period_end_ms       bigint not null check (period_end_ms > period_start_ms or (period_start_ms = 0 and period_end_ms = 0)),
  admitted_at_ms      bigint not null,
  grant_id            text references ai_budget_grants(id),
  amount_nanos        bigint not null check (amount_nanos > 0),
  state               text not null check (state in ('reserved', 'dispatched', 'uncertain', 'settled', 'released')),
  actual_nanos        bigint check (actual_nanos >= 0),
  overrun_reconciled  boolean not null default false,
  check ((tier = 'anonymous') = (subject_kind = 'device')),
  check ((tier = 'windmill_one') = (grant_id is not null)),
  check ((state = 'settled') = (actual_nanos is not null)),
  check (not overrun_reconciled or (state = 'settled' and actual_nanos > amount_nanos))
);
create index if not exists ai_budget_reservations_subject on ai_budget_reservations (subject_kind, subject_id, admitted_at_ms);
create index if not exists ai_budget_reservations_unresolved on ai_budget_reservations (subject_kind, subject_id)
  where state in ('reserved', 'dispatched', 'uncertain');

alter table ai_budget_reservations add column if not exists input_cost_nanos bigint;
alter table ai_budget_reservations add column if not exists output_token_cost_nanos bigint;
alter table ai_budget_reservations add column if not exists min_output_tokens integer;
alter table ai_budget_reservations add column if not exists max_output_tokens integer;
do $$ begin
  if not exists (select 1 from pg_constraint
      where conrelid = 'ai_budget_reservations'::regclass and conname = 'ai_budget_output_offer') then
    alter table ai_budget_reservations add constraint ai_budget_output_offer check (
      (input_cost_nanos is null and output_token_cost_nanos is null and min_output_tokens is null and max_output_tokens is null)
      or (input_cost_nanos is not null and output_token_cost_nanos is not null and min_output_tokens is not null
          and max_output_tokens is not null and input_cost_nanos >= 0 and output_token_cost_nanos > 0
          and min_output_tokens > 0 and max_output_tokens >= min_output_tokens
          and input_cost_nanos::numeric + max_output_tokens::numeric * output_token_cost_nanos <= 9223372036854775807
          and amount_nanos >= input_cost_nanos::numeric + min_output_tokens::numeric * output_token_cost_nanos
          and amount_nanos <= input_cost_nanos::numeric + max_output_tokens::numeric * output_token_cost_nanos
          and mod(amount_nanos::numeric - input_cost_nanos, nullif(output_token_cost_nanos, 0)) = 0)
    );
  end if;
end $$;

-- The state a released hold left: a `reserved` one was never sent, a `dispatched` or `uncertain` one lapsed unconfirmed
-- and whatever the vendor billed for it is Windmill's.
alter table ai_budget_reservations add column if not exists released_from text
  check (released_from in ('reserved', 'dispatched', 'uncertain'));
do $$ begin
  if not exists (select 1 from pg_constraint
      where conrelid = 'ai_budget_reservations'::regclass and conname = 'ai_budget_released_from') then
    update ai_budget_reservations set released_from = 'reserved' where state = 'released' and released_from is null;
    alter table ai_budget_reservations add constraint ai_budget_released_from
      check ((state = 'released') = (released_from is not null));
  end if;
end $$;

create table if not exists ai_budget_alerts (
  id                 text primary key default gen_random_uuid()::text,
  scope              text not null check (scope in ('free_month', 'free_day', 'anonymous_lifetime', 'account_month', 'funded_period')),
  subject_key        text not null,
  period_start_ms    bigint not null,
  period_end_ms      bigint not null,
  threshold_percent int not null check (threshold_percent in (50, 80, 95)),
  limit_nanos        bigint not null,
  spent_nanos        bigint not null,
  held_nanos         bigint not null,
  funding_source     text check (funding_source in ('subscription', 'owner')),
  state              text not null default 'pending' check (state in ('pending', 'claimed', 'delivered')),
  claim_token        text,
  lease_until_ms     bigint not null default 0,
  next_attempt_ms    bigint not null,
  unique (scope, subject_key, period_start_ms, threshold_percent)
);
create index if not exists ai_budget_alerts_due on ai_budget_alerts (next_attempt_ms, lease_until_ms)
  where state <> 'delivered';

-- ── Sync engine (platform/, docs/foundation/engine.md §2.1) ──────────────────────────────────
-- The engine's own tables. A product's synced types live in its own typed tables (§2.2), which the
-- engine reaches only through the product's store. Times the engine writes (dead_at, last_seen,
-- started_at) are epoch milliseconds from the engine's clock.

-- One row: the database's epoch. A restore from backup MUST regenerate it, so that clients see the
-- epoch change and resend what the restored database lost (§7.5).
create table if not exists sync_meta (
  one   boolean primary key default true check (one),
  epoch text not null
);
insert into sync_meta (epoch) values (replace(gen_random_uuid()::text, '-', '')) on conflict (one) do nothing;

-- One row per server scope (D-4): 'acct:<A>/<product>', 'tree:<T>' or 'acct:<A>/overlay/<T>'. A tree
-- is governed_by '<scope>#<type>#<id>', an overlay by 'tree:<T>'. `digest` is the scope digest (§6.12),
-- 32 big-endian bytes. `counters` hold the alive count of each capped type (§6.5). `open` mirrors whether
-- the tree's opening field holds an opening value (D-4), written with that field.
create table if not exists sync_scopes (
  key         text primary key,
  kind        text not null check (kind in ('product', 'tree', 'overlay')),
  owner       uuid not null references users(id),
  governed_by text,
  state       text not null default 'alive' check (state in ('alive', 'dead')),
  seq         bigint not null default 0 check (seq >= 0),
  counters    jsonb not null default '{}'::jsonb,
  digest      bytea not null default decode(repeat('00', 32), 'hex') check (octet_length(digest) = 32),
  open        boolean not null default false,
  dead_at     bigint,
  created_at  timestamptz not null default now(),
  check ((state = 'dead') = (dead_at is not null))
);
create index if not exists sync_scopes_governed_by on sync_scopes (governed_by) where governed_by is not null;
create index if not exists sync_scopes_owner on sync_scopes (owner);
create index if not exists sync_scopes_dead_at on sync_scopes (dead_at) where state = 'dead';

create table if not exists sync_replicas (
  replica   text primary key,
  account   uuid not null references users(id),
  last_n    bigint not null default 0 check (last_n >= 0),
  last_seen bigint not null
);
create index if not exists sync_replicas_account on sync_replicas (account);
create index if not exists sync_replicas_last_seen on sync_replicas (last_seen);

-- One final answer per (replica, n); a row whose result is null only tallies faults (§6.6).
create table if not exists sync_results (
  replica text not null references sync_replicas(replica) on delete cascade,
  n       bigint not null check (n > 0),
  digest  bytea not null check (octet_length(digest) = 32),
  result  jsonb,
  faults  int not null default 0,
  primary key (replica, n)
);

-- The dead records of `deadRows: spent` types, kept for the scope's lifetime (G2). `id` is a string id
-- itself, or a tuple's JCS; a keyed type's row has no born.
create table if not exists sync_spent (
  scope_key  text not null references sync_scopes(key),
  type       text not null,
  id         text not null,
  born       text,
  life_stamp text not null,
  seq        bigint not null,
  primary key (scope_key, type, id)
);
create index if not exists sync_spent_feed on sync_spent (scope_key, type, seq);
create index if not exists sync_spent_global on sync_spent (type, id);

-- §6.3: one row per server-origin call (request_id) and one per admit of it (request_id#k).
create table if not exists sync_requests (
  account    uuid not null references users(id),
  request_id text not null,
  digest     bytea not null check (octet_length(digest) = 32),
  state      text not null check (state in ('running', 'done')),
  result     jsonb,
  started_at bigint not null,
  primary key (account, request_id)
);
create index if not exists sync_requests_started_at on sync_requests (started_at);

-- ── Roadmap on the engine (products/roadmap/sync/, docs/foundation/roadmap-on-the-engine.md §4, §7) ─────────────
-- Roadmap's records as the sync engine stores them (engine.md §2.2, Appendix A.1), beside trees, tree_nodes,
-- tree_edges, tree_kinds and node_progress, the tables of roadmap's own sync, from which the cutover adopted these
-- (roadmap-on-the-engine.md §8.1). Nothing here alters those tables; windmill_server serves nothing from them and only an
-- account's erasure deletes their rows.
--
-- Every table carries the envelope PgTableType reads: scope_key, id, seq, rc and ru (epoch ms); born for a minted or
-- derived type; life where dead rows are kept; life_stamp for a type with life; <field>_stamp beside every lattice
-- field; <field>_rev and <field>_merged beside the one text field. A `deadRows: spent` type's row exists only while the
-- record is alive (sync_spent keeps its death). A tree's and Coach's ids are global, so their id is the key; every other
-- type's id is its scope's. An id is a string id itself, or an edge's [from, to] as its JCS. Ids hold no foreign key to
-- other records: a reference names an engine record (§6.1 step 10). Every row goes with its scope, so erasing an
-- account's scopes erases its roadmap rows.

create table if not exists roadmap_trees (
  scope_key    text not null references sync_scopes(key) on delete cascade,
  id           text primary key,
  seq          bigint not null,
  rc           bigint not null,
  ru           bigint not null,
  born         text not null,
  life         text not null check (life in ('alive', 'dead')),
  life_stamp   text not null,
  parent       jsonb,
  parent_stamp text
);
create index if not exists roadmap_trees_feed on roadmap_trees (scope_key, seq);

create table if not exists roadmap_metas (
  scope_key             text not null references sync_scopes(key) on delete cascade,
  id                    text not null,
  seq                   bigint not null,
  rc                    bigint not null,
  ru                    bigint not null,
  title                 text,
  title_stamp           text,
  guide                 text,
  guide_stamp           text,
  guide_inherited       boolean,
  guide_inherited_stamp text,
  visibility            text,
  visibility_stamp      text,
  reach                 text,
  reach_stamp           text,
  root                  text,
  root_stamp            text,
  parent                jsonb,
  parent_stamp          text,
  depth                 bigint,
  depth_stamp           text,
  forked_from           text,
  forked_from_stamp     text,
  primary key (scope_key, id)
);
create index if not exists roadmap_metas_feed on roadmap_metas (scope_key, seq);

create table if not exists roadmap_nodes (
  scope_key         text not null references sync_scopes(key) on delete cascade,
  id                text not null,
  seq               bigint not null,
  rc                bigint not null,
  ru                bigint not null,
  born              text not null,
  life              text not null check (life in ('alive', 'dead')),
  life_stamp        text not null,
  label             text,
  label_stamp       text,
  icon              text,
  icon_stamp        text,
  color             text,
  color_stamp       text,
  ord               text,
  ord_stamp         text,
  status            text,
  status_stamp      text,
  description       text,
  description_stamp text,
  links             jsonb,
  links_stamp       text,
  branch            text,
  branch_stamp      text,
  primary key (scope_key, id)
);
create index if not exists roadmap_nodes_feed on roadmap_nodes (scope_key, seq);

create table if not exists roadmap_edges (
  scope_key  text not null references sync_scopes(key) on delete cascade,
  id         text not null,
  seq        bigint not null,
  rc         bigint not null,
  ru         bigint not null,
  life       text not null check (life in ('alive', 'dead')),
  life_stamp text not null,
  primary key (scope_key, id)
);
create index if not exists roadmap_edges_feed on roadmap_edges (scope_key, seq);

create table if not exists roadmap_kinds (
  scope_key         text not null references sync_scopes(key) on delete cascade,
  id                text not null,
  seq               bigint not null,
  rc                bigint not null,
  ru                bigint not null,
  born              text not null,
  life              text not null check (life in ('alive', 'dead')),
  life_stamp        text not null,
  hue               text,
  hue_stamp         text,
  label             text,
  label_stamp       text,
  description       text,
  description_stamp text,
  ord               text,
  ord_stamp         text,
  primary key (scope_key, id)
);
create index if not exists roadmap_kinds_feed on roadmap_kinds (scope_key, seq);

create table if not exists roadmap_progress (
  scope_key  text not null references sync_scopes(key) on delete cascade,
  id         text not null,
  seq        bigint not null,
  rc         bigint not null,
  ru         bigint not null,
  mark       jsonb,
  mark_stamp text,
  primary key (scope_key, id)
);
create index if not exists roadmap_progress_feed on roadmap_progress (scope_key, seq);

create table if not exists roadmap_pointers (
  scope_key   text not null references sync_scopes(key) on delete cascade,
  id          text not null,
  seq         bigint not null,
  rc          bigint not null,
  ru          bigint not null,
  life        text not null check (life in ('alive', 'dead')),
  life_stamp  text not null,
  opens       text,
  opens_stamp text,
  primary key (scope_key, id)
);
create index if not exists roadmap_pointers_feed on roadmap_pointers (scope_key, seq);

create table if not exists roadmap_subtasks (
  scope_key   text not null references sync_scopes(key) on delete cascade,
  id          text not null,
  seq         bigint not null,
  rc          bigint not null,
  ru          bigint not null,
  born        text not null,
  life_stamp  text not null,
  step        text,
  step_stamp  text,
  label       text,
  label_stamp text,
  done        boolean,
  done_stamp  text,
  ord         text,
  ord_stamp   text,
  primary key (scope_key, id)
);
create index if not exists roadmap_subtasks_feed on roadmap_subtasks (scope_key, seq);

create table if not exists roadmap_step_links (
  scope_key   text not null references sync_scopes(key) on delete cascade,
  id          text not null,
  seq         bigint not null,
  rc          bigint not null,
  ru          bigint not null,
  born        text not null,
  life_stamp  text not null,
  step        text,
  step_stamp  text,
  url         text,
  url_stamp   text,
  title       text,
  title_stamp text,
  ord         text,
  ord_stamp   text,
  primary key (scope_key, id)
);
create index if not exists roadmap_step_links_feed on roadmap_step_links (scope_key, seq);

create table if not exists roadmap_step_notes (
  scope_key   text not null references sync_scopes(key) on delete cascade,
  id          text not null,
  seq         bigint not null,
  rc          bigint not null,
  ru          bigint not null,
  text        text,
  text_rev    bigint,
  text_merged boolean not null default false,
  primary key (scope_key, id)
);
create index if not exists roadmap_step_notes_feed on roadmap_step_notes (scope_key, seq);

-- A step note's superseded head (§6.11 step 4); roadmap keeps one per note.
create table if not exists roadmap_step_notes_revisions (
  scope_key text not null references sync_scopes(key) on delete cascade,
  id        text not null,
  field     text not null,
  rev       bigint not null,
  text      text not null,
  primary key (scope_key, id, field, rev)
);

-- Roadmap Coach's records (roadmap-coach.md §9), in the owner's roadmap scope.
create table if not exists roadmap_coach_threads (
  scope_key     text not null references sync_scopes(key) on delete cascade,
  id            text primary key,
  seq           bigint not null,
  rc            bigint not null,
  ru            bigint not null,
  born          text not null,
  life_stamp    text not null,
  tree_id       text,
  tree_id_stamp text,
  step_id       text,
  step_id_stamp text,
  title         text,
  title_stamp   text
);
create index if not exists roadmap_coach_threads_feed on roadmap_coach_threads (scope_key, seq);

create table if not exists roadmap_coach_messages (
  scope_key         text not null references sync_scopes(key) on delete cascade,
  id                text primary key,
  seq               bigint not null,
  rc                bigint not null,
  ru                bigint not null,
  born              text not null,
  life_stamp        text not null,
  thread_id         text,
  thread_id_stamp   text,
  role              text,
  role_stamp        text,
  replica           text,
  replica_stamp     text,
  text              text,
  text_stamp        text,
  state             text,
  state_stamp       text,
  truncated         boolean,
  truncated_stamp   text,
  refusal           text,
  refusal_stamp     text,
  calls             jsonb,
  calls_stamp       text,
  receipts          jsonb,
  receipts_stamp    text,
  proposal_id       text,
  proposal_id_stamp text,
  pictures          jsonb,
  pictures_stamp    text,
  at                bigint,
  at_stamp          text
);
create index if not exists roadmap_coach_messages_feed on roadmap_coach_messages (scope_key, seq);

create table if not exists roadmap_coach_proposals (
  scope_key        text not null references sync_scopes(key) on delete cascade,
  id               text primary key,
  seq              bigint not null,
  rc               bigint not null,
  ru               bigint not null,
  born             text not null,
  life_stamp       text not null,
  tree_id          text,
  tree_id_stamp    text,
  thread_id        text,
  thread_id_stamp  text,
  message_id       text,
  message_id_stamp text,
  base             jsonb,
  base_stamp       text,
  changes          jsonb,
  changes_stamp    text,
  state            text,
  state_stamp      text,
  undone           boolean,
  undone_stamp     text
);
create index if not exists roadmap_coach_proposals_feed on roadmap_coach_proposals (scope_key, seq);

create table if not exists roadmap_coach_write_fates (
  scope_key        text not null references sync_scopes(key) on delete cascade,
  id               text primary key,
  seq              bigint not null,
  rc               bigint not null,
  ru               bigint not null,
  born             text not null,
  life_stamp       text not null,
  message_id       text,
  message_id_stamp text,
  receipt          bigint,
  receipt_stamp    text,
  fate             text,
  fate_stamp       text,
  code             text,
  code_stamp       text
);
create index if not exists roadmap_coach_write_fates_feed on roadmap_coach_write_fates (scope_key, seq);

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

-- ── Roadmap (products/roadmap), continued ────────────────────────────────────────────────────

-- ── Tending runs (server-side agent edits) ──────────────────────────────────────────────────
-- Durable state of a run that outlives its socket: the catch-up endpoint reads a row long after the
-- request that made it is gone. status is running/done/failed/refused; refusal '' = none.
-- started_at/finished_at are epoch ms from the service's clock, not now(). (seq_from, seq_to] is
-- the run's footprint in the tree's op log.
create table if not exists tend_runs (
  id           text primary key,
  tree_id      text not null,
  user_id      uuid not null,
  prompt       text not null,
  status       text not null default 'running',
  refusal      text not null default '',
  summary      text not null default '',
  detail       text not null default '',
  edits        int not null default 0,
  seq_from     bigint not null default 0,
  seq_to       bigint not null default 0,
  started_at   bigint not null default 0,
  finished_at  bigint not null default 0,
  created_node_ids jsonb not null default '[]',
  created_at   timestamptz not null default now()
);
alter table tend_runs add column if not exists refusal text not null default '';
alter table tend_runs add column if not exists detail text not null default '';
alter table tend_runs add column if not exists edits int not null default 0;
alter table tend_runs add column if not exists seq_from bigint not null default 0;
alter table tend_runs add column if not exists seq_to bigint not null default 0;
alter table tend_runs add column if not exists finished_at bigint not null default 0;
alter table tend_runs add column if not exists created_node_ids jsonb not null default '[]';
create index if not exists tend_runs_user_started on tend_runs (user_id, started_at);
create index if not exists tend_runs_tree on tend_runs (tree_id);

-- ── Weekly reminders (products/roadmap/domain/Reminders.h) ───────────────────────────────────
-- Do all calendar work in SQL via AT TIME ZONE: macOS and CI's Linux disagree in C++.
-- `next_due_at` is the materialized UTC instant of the next slot and the only thing the sweep
-- queries; NULL means never send, which the partial index enforces. slot_minute is confined to
-- 08:00–11:00 local so DST's nonexistent and ambiguous local times are unreachable. pause_digest is
-- a digest, never the secret.
create table if not exists reminder_subscription (
  user_id      uuid primary key references users(id) on delete cascade,
  enabled      boolean not null default false,
  iana_tz      text not null default '',
  slot_dow     int not null default 2 check (slot_dow between 1 and 7),      -- 1=Mon .. 7=Sun
  slot_minute  int not null default 540 check (slot_minute between 480 and 660),
  next_due_at  timestamptz,
  -- Set by the delivery webhook and by nothing else, on a permanent bounce or a complaint. It gates
  -- reminders only, never the sign-in path, and turning reminders on again lifts it.
  suppressed   boolean not null default false,
  pause_digest text not null default '',
  created_at   timestamptz not null default now()
);
create index if not exists reminder_due on reminder_subscription (next_due_at)
  where enabled and not suppressed and next_due_at is not null;
create unique index if not exists reminder_pause on reminder_subscription (pause_digest)
  where pause_digest <> '';

-- One row per eligible user per week; the primary key is the one-per-week mutex, and the claim
-- re-checks enabled/suppressed/deleted in its own transaction. A null sent_at is indistinguishable
-- from a lost update, so it must never be auto-retried. decision is 'sent' | 'skipped'; reason is
-- 'ok' | 'no-ready-steps' | 'recently-active' | 'in-grace' | 'too-late' | 'load-failed' | 'held' |
-- 'send-failed'.
create table if not exists reminder_week (
  user_id     uuid not null references users(id) on delete cascade,
  slot_date   date not null,          -- the LOCAL date of the slot; unique per week by construction
  decision    text not null,
  reason      text not null,
  tree_id     text,
  ready_count int not null default 0,
  sent_at     timestamptz,
  decided_at  timestamptz not null default now(),
  primary key (user_id, slot_date)
);
create index if not exists reminder_week_decided on reminder_week (decided_at);

-- ── The playable demo tree ──────────────────────────────────────────────────────────────────
-- Read anonymously over HTTP and WS: the row must exist and be public or read enforcement 404s it.
-- owner_id NULL leaves the tree unwritable by anyone. Stamps are the genesis HLC ('1:0:genesis');
-- '0:0:' is the never-set / never-deleted sentinel.
INSERT INTO trees (id, org_id, owner_id, title, visibility, head_seq, forked_from, document, deleted_at, created_at, updated_at, title_hlc, title_ms, title_counter) VALUES ('t_9e407a96b5330ebe', NULL, NULL, 'Learn to sail', 'public', 0, NULL, '{"nodes": []}', NULL, now(), now(), '', 0, 0)
ON CONFLICT DO NOTHING;

INSERT INTO tree_kinds (tree_id, kind_id, created_hlc, deleted_hlc, hue, hue_hlc, label, label_hlc, description, description_hlc, rank, rank_hlc) VALUES ('t_9e407a96b5330ebe', 'build', '1:0:genesis', '0:0:', 'terracotta', '1:0:genesis', 'Milestones', '1:0:genesis', 'The days you''ll remember', '1:0:genesis', 0, '1:0:genesis')
ON CONFLICT DO NOTHING;
INSERT INTO tree_kinds (tree_id, kind_id, created_hlc, deleted_hlc, hue, hue_hlc, label, label_hlc, description, description_hlc, rank, rank_hlc) VALUES ('t_9e407a96b5330ebe', 'learn', '1:0:genesis', '0:0:', 'olive', '1:0:genesis', 'Practice', '1:0:genesis', 'Hands on the boat — drills until they''re reflex', '1:0:genesis', 1, '1:0:genesis')
ON CONFLICT DO NOTHING;
INSERT INTO tree_kinds (tree_id, kind_id, created_hlc, deleted_hlc, hue, hue_hlc, label, label_hlc, description, description_hlc, rank, rank_hlc) VALUES ('t_9e407a96b5330ebe', 'milestone', '1:0:genesis', '0:0:', 'gold', '1:0:genesis', 'Theory', '1:0:genesis', 'What you learn ashore — wind, rules, weather', '1:0:genesis', 2, '1:0:genesis')
ON CONFLICT DO NOTHING;

INSERT INTO tree_nodes (tree_id, node_id, created_hlc, deleted_hlc, label, label_hlc, icon, icon_hlc, color, color_hlc, status, status_hlc, description, description_hlc, links, links_hlc, present) VALUES ('t_9e407a96b5330ebe', 'boat-parts', '1:0:genesis', '0:0:', 'Parts of the boat', '1:0:genesis', 'anchor', '1:0:genesis', 'gold', '1:0:genesis', NULL, '0:0:', '', '0:0:', '[]', '0:0:', true)
ON CONFLICT DO NOTHING;
INSERT INTO tree_nodes (tree_id, node_id, created_hlc, deleted_hlc, label, label_hlc, icon, icon_hlc, color, color_hlc, status, status_hlc, description, description_hlc, links, links_hlc, present) VALUES ('t_9e407a96b5330ebe', 'capsize', '1:0:genesis', '0:0:', 'Capsize & recover', '1:0:genesis', 'rotate-ccw', '1:0:genesis', 'olive', '1:0:genesis', NULL, '0:0:', '', '0:0:', '[]', '0:0:', true)
ON CONFLICT DO NOTHING;
INSERT INTO tree_nodes (tree_id, node_id, created_hlc, deleted_hlc, label, label_hlc, icon, icon_hlc, color, color_hlc, status, status_hlc, description, description_hlc, links, links_hlc, present) VALUES ('t_9e407a96b5330ebe', 'day-cruise', '1:0:genesis', '0:0:', 'Day cruise with crew', '1:0:genesis', 'users', '1:0:genesis', 'terracotta', '1:0:genesis', NULL, '0:0:', '', '0:0:', '[]', '0:0:', true)
ON CONFLICT DO NOTHING;
INSERT INTO tree_nodes (tree_id, node_id, created_hlc, deleted_hlc, label, label_hlc, icon, icon_hlc, color, color_hlc, status, status_hlc, description, description_hlc, links, links_hlc, present) VALUES ('t_9e407a96b5330ebe', 'docking', '1:0:genesis', '0:0:', 'Docking under sail', '1:0:genesis', 'anchor', '1:0:genesis', 'olive', '1:0:genesis', NULL, '0:0:', '', '0:0:', '[]', '0:0:', true)
ON CONFLICT DO NOTHING;
INSERT INTO tree_nodes (tree_id, node_id, created_hlc, deleted_hlc, label, label_hlc, icon, icon_hlc, color, color_hlc, status, status_hlc, description, description_hlc, links, links_hlc, present) VALUES ('t_9e407a96b5330ebe', 'dream', '1:0:genesis', '0:0:', 'Dream of sailing', '1:0:genesis', 'sparkles', '1:0:genesis', 'terracotta', '1:0:genesis', NULL, '0:0:', '', '0:0:', '[]', '0:0:', true)
ON CONFLICT DO NOTHING;
INSERT INTO tree_nodes (tree_id, node_id, created_hlc, deleted_hlc, label, label_hlc, icon, icon_hlc, color, color_hlc, status, status_hlc, description, description_hlc, links, links_hlc, present) VALUES ('t_9e407a96b5330ebe', 'first-aboard', '1:0:genesis', '0:0:', 'First time on board', '1:0:genesis', 'sailboat', '1:0:genesis', 'olive', '1:0:genesis', NULL, '0:0:', '', '0:0:', '[]', '0:0:', true)
ON CONFLICT DO NOTHING;
INSERT INTO tree_nodes (tree_id, node_id, created_hlc, deleted_hlc, label, label_hlc, icon, icon_hlc, color, color_hlc, status, status_hlc, description, description_hlc, links, links_hlc, present) VALUES ('t_9e407a96b5330ebe', 'first-solo', '1:0:genesis', '0:0:', 'First solo lap', '1:0:genesis', 'flag', '1:0:genesis', 'terracotta', '1:0:genesis', NULL, '0:0:', '', '0:0:', '[]', '0:0:', true)
ON CONFLICT DO NOTHING;
INSERT INTO tree_nodes (tree_id, node_id, created_hlc, deleted_hlc, label, label_hlc, icon, icon_hlc, color, color_hlc, status, status_hlc, description, description_hlc, links, links_hlc, present) VALUES ('t_9e407a96b5330ebe', 'forecast', '1:0:genesis', '0:0:', 'Read a forecast', '1:0:genesis', 'cloud-sun', '1:0:genesis', 'gold', '1:0:genesis', NULL, '0:0:', '', '0:0:', '[]', '0:0:', true)
ON CONFLICT DO NOTHING;
INSERT INTO tree_nodes (tree_id, node_id, created_hlc, deleted_hlc, label, label_hlc, icon, icon_hlc, color, color_hlc, status, status_hlc, description, description_hlc, links, links_hlc, present) VALUES ('t_9e407a96b5330ebe', 'jibing', '1:0:genesis', '0:0:', 'Jibing', '1:0:genesis', 'corner-down-right', '1:0:genesis', 'olive', '1:0:genesis', NULL, '0:0:', '', '0:0:', '[]', '0:0:', true)
ON CONFLICT DO NOTHING;
INSERT INTO tree_nodes (tree_id, node_id, created_hlc, deleted_hlc, label, label_hlc, icon, icon_hlc, color, color_hlc, status, status_hlc, description, description_hlc, links, links_hlc, present) VALUES ('t_9e407a96b5330ebe', 'mob-drill', '1:0:genesis', '0:0:', 'Man-overboard drill', '1:0:genesis', 'life-buoy', '1:0:genesis', 'olive', '1:0:genesis', NULL, '0:0:', '', '0:0:', '[]', '0:0:', true)
ON CONFLICT DO NOTHING;
INSERT INTO tree_nodes (tree_id, node_id, created_hlc, deleted_hlc, label, label_hlc, icon, icon_hlc, color, color_hlc, status, status_hlc, description, description_hlc, links, links_hlc, present) VALUES ('t_9e407a96b5330ebe', 'night-sail', '1:0:genesis', '0:0:', 'First night sail', '1:0:genesis', 'moon', '1:0:genesis', 'terracotta', '1:0:genesis', NULL, '0:0:', '', '0:0:', '[]', '0:0:', true)
ON CONFLICT DO NOTHING;
INSERT INTO tree_nodes (tree_id, node_id, created_hlc, deleted_hlc, label, label_hlc, icon, icon_hlc, color, color_hlc, status, status_hlc, description, description_hlc, links, links_hlc, present) VALUES ('t_9e407a96b5330ebe', 'points-of-sail', '1:0:genesis', '0:0:', 'Points of sail', '1:0:genesis', 'compass', '1:0:genesis', 'gold', '1:0:genesis', NULL, '0:0:', '', '0:0:', '[]', '0:0:', true)
ON CONFLICT DO NOTHING;
INSERT INTO tree_nodes (tree_id, node_id, created_hlc, deleted_hlc, label, label_hlc, icon, icon_hlc, color, color_hlc, status, status_hlc, description, description_hlc, links, links_hlc, present) VALUES ('t_9e407a96b5330ebe', 'rigging', '1:0:genesis', '0:0:', 'Rig the boat yourself', '1:0:genesis', 'cable', '1:0:genesis', 'olive', '1:0:genesis', NULL, '0:0:', '', '0:0:', '[]', '0:0:', true)
ON CONFLICT DO NOTHING;
INSERT INTO tree_nodes (tree_id, node_id, created_hlc, deleted_hlc, label, label_hlc, icon, icon_hlc, color, color_hlc, status, status_hlc, description, description_hlc, links, links_hlc, present) VALUES ('t_9e407a96b5330ebe', 'skipper-weekend', '1:0:genesis', '0:0:', 'Skipper a weekend trip', '1:0:genesis', 'map', '1:0:genesis', 'terracotta', '1:0:genesis', NULL, '0:0:', '', '0:0:', '[]', '0:0:', true)
ON CONFLICT DO NOTHING;
INSERT INTO tree_nodes (tree_id, node_id, created_hlc, deleted_hlc, label, label_hlc, icon, icon_hlc, color, color_hlc, status, status_hlc, description, description_hlc, links, links_hlc, present) VALUES ('t_9e407a96b5330ebe', 'tacking', '1:0:genesis', '0:0:', 'Tacking', '1:0:genesis', 'corner-up-right', '1:0:genesis', 'olive', '1:0:genesis', NULL, '0:0:', '', '0:0:', '[]', '0:0:', true)
ON CONFLICT DO NOTHING;
INSERT INTO tree_nodes (tree_id, node_id, created_hlc, deleted_hlc, label, label_hlc, icon, icon_hlc, color, color_hlc, status, status_hlc, description, description_hlc, links, links_hlc, present) VALUES ('t_9e407a96b5330ebe', 'water-rules', '1:0:genesis', '0:0:', 'Rules of the water', '1:0:genesis', 'scale', '1:0:genesis', 'gold', '1:0:genesis', NULL, '0:0:', '', '0:0:', '[]', '0:0:', true)
ON CONFLICT DO NOTHING;
INSERT INTO tree_nodes (tree_id, node_id, created_hlc, deleted_hlc, label, label_hlc, icon, icon_hlc, color, color_hlc, status, status_hlc, description, description_hlc, links, links_hlc, present) VALUES ('t_9e407a96b5330ebe', 'wind-basics', '1:0:genesis', '0:0:', 'How wind moves a boat', '1:0:genesis', 'wind', '1:0:genesis', 'gold', '1:0:genesis', NULL, '0:0:', '', '0:0:', '[]', '0:0:', true)
ON CONFLICT DO NOTHING;

INSERT INTO tree_edges (tree_id, from_id, to_id, added_hlc, removed_hlc) VALUES ('t_9e407a96b5330ebe', 'boat-parts', 'first-aboard', '1:0:genesis', '0:0:')
ON CONFLICT DO NOTHING;
INSERT INTO tree_edges (tree_id, from_id, to_id, added_hlc, removed_hlc) VALUES ('t_9e407a96b5330ebe', 'capsize', 'first-solo', '1:0:genesis', '0:0:')
ON CONFLICT DO NOTHING;
INSERT INTO tree_edges (tree_id, from_id, to_id, added_hlc, removed_hlc) VALUES ('t_9e407a96b5330ebe', 'day-cruise', 'night-sail', '1:0:genesis', '0:0:')
ON CONFLICT DO NOTHING;
INSERT INTO tree_edges (tree_id, from_id, to_id, added_hlc, removed_hlc) VALUES ('t_9e407a96b5330ebe', 'day-cruise', 'skipper-weekend', '1:0:genesis', '0:0:')
ON CONFLICT DO NOTHING;
INSERT INTO tree_edges (tree_id, from_id, to_id, added_hlc, removed_hlc) VALUES ('t_9e407a96b5330ebe', 'dream', 'boat-parts', '1:0:genesis', '0:0:')
ON CONFLICT DO NOTHING;
INSERT INTO tree_edges (tree_id, from_id, to_id, added_hlc, removed_hlc) VALUES ('t_9e407a96b5330ebe', 'dream', 'wind-basics', '1:0:genesis', '0:0:')
ON CONFLICT DO NOTHING;
INSERT INTO tree_edges (tree_id, from_id, to_id, added_hlc, removed_hlc) VALUES ('t_9e407a96b5330ebe', 'first-aboard', 'rigging', '1:0:genesis', '0:0:')
ON CONFLICT DO NOTHING;
INSERT INTO tree_edges (tree_id, from_id, to_id, added_hlc, removed_hlc) VALUES ('t_9e407a96b5330ebe', 'first-solo', 'day-cruise', '1:0:genesis', '0:0:')
ON CONFLICT DO NOTHING;
INSERT INTO tree_edges (tree_id, from_id, to_id, added_hlc, removed_hlc) VALUES ('t_9e407a96b5330ebe', 'forecast', 'day-cruise', '1:0:genesis', '0:0:')
ON CONFLICT DO NOTHING;
INSERT INTO tree_edges (tree_id, from_id, to_id, added_hlc, removed_hlc) VALUES ('t_9e407a96b5330ebe', 'jibing', 'capsize', '1:0:genesis', '0:0:')
ON CONFLICT DO NOTHING;
INSERT INTO tree_edges (tree_id, from_id, to_id, added_hlc, removed_hlc) VALUES ('t_9e407a96b5330ebe', 'jibing', 'docking', '1:0:genesis', '0:0:')
ON CONFLICT DO NOTHING;
INSERT INTO tree_edges (tree_id, from_id, to_id, added_hlc, removed_hlc) VALUES ('t_9e407a96b5330ebe', 'mob-drill', 'first-solo', '1:0:genesis', '0:0:')
ON CONFLICT DO NOTHING;
INSERT INTO tree_edges (tree_id, from_id, to_id, added_hlc, removed_hlc) VALUES ('t_9e407a96b5330ebe', 'points-of-sail', 'forecast', '1:0:genesis', '0:0:')
ON CONFLICT DO NOTHING;
INSERT INTO tree_edges (tree_id, from_id, to_id, added_hlc, removed_hlc) VALUES ('t_9e407a96b5330ebe', 'points-of-sail', 'jibing', '1:0:genesis', '0:0:')
ON CONFLICT DO NOTHING;
INSERT INTO tree_edges (tree_id, from_id, to_id, added_hlc, removed_hlc) VALUES ('t_9e407a96b5330ebe', 'points-of-sail', 'tacking', '1:0:genesis', '0:0:')
ON CONFLICT DO NOTHING;
INSERT INTO tree_edges (tree_id, from_id, to_id, added_hlc, removed_hlc) VALUES ('t_9e407a96b5330ebe', 'points-of-sail', 'water-rules', '1:0:genesis', '0:0:')
ON CONFLICT DO NOTHING;
INSERT INTO tree_edges (tree_id, from_id, to_id, added_hlc, removed_hlc) VALUES ('t_9e407a96b5330ebe', 'rigging', 'jibing', '1:0:genesis', '0:0:')
ON CONFLICT DO NOTHING;
INSERT INTO tree_edges (tree_id, from_id, to_id, added_hlc, removed_hlc) VALUES ('t_9e407a96b5330ebe', 'rigging', 'tacking', '1:0:genesis', '0:0:')
ON CONFLICT DO NOTHING;
INSERT INTO tree_edges (tree_id, from_id, to_id, added_hlc, removed_hlc) VALUES ('t_9e407a96b5330ebe', 'tacking', 'docking', '1:0:genesis', '0:0:')
ON CONFLICT DO NOTHING;
INSERT INTO tree_edges (tree_id, from_id, to_id, added_hlc, removed_hlc) VALUES ('t_9e407a96b5330ebe', 'tacking', 'mob-drill', '1:0:genesis', '0:0:')
ON CONFLICT DO NOTHING;
INSERT INTO tree_edges (tree_id, from_id, to_id, added_hlc, removed_hlc) VALUES ('t_9e407a96b5330ebe', 'water-rules', 'day-cruise', '1:0:genesis', '0:0:')
ON CONFLICT DO NOTHING;
INSERT INTO tree_edges (tree_id, from_id, to_id, added_hlc, removed_hlc) VALUES ('t_9e407a96b5330ebe', 'wind-basics', 'points-of-sail', '1:0:genesis', '0:0:')
ON CONFLICT DO NOTHING;

-- The INSERT above no-ops on an existing row, so force the demo public and un-deleted here.
update trees set visibility = 'public', deleted_at = null where id = 't_9e407a96b5330ebe';

-- ── Journal (products/journal) ───────────────────────────────────────────────────────────────
drop table if exists journal_sync_adoptions;
drop function if exists journal_sync_adoption_immutable();

-- One page per user per LOCAL day. Nothing is shared: every read is scoped `where user_id = $1`.
-- A user's devices converge last-writer-wins on (stamp_ms, stamp_counter).
create table if not exists journal_page (
  user_id       uuid not null references users(id) on delete cascade,
  day           date not null,                    -- the writer's local ISO day, the key
  body          text not null default '',
  mood          smallint check (mood between 0 and 10),     -- null = not answered; 0 IS an answer
  energy        smallint check (energy between 0 and 10),   -- null = not answered; 0 IS an answer
  source        text not null default 'typed',    -- typed | spoken
  stamp_ms      bigint not null default 0,         -- HLC physical ms  ┐ the LWW guard; a write
  stamp_counter bigint not null default 0,         -- HLC counter      ┘ never goes backwards
  stamp_actor   text not null default '',          -- HLC actor (the writing device/replica)
  updated_at    timestamptz not null default now(),
  primary key (user_id, day)
);
do $$ begin
  if not exists (select 1 from pg_constraint
                 where conrelid = 'journal_page'::regclass and conname = 'journal_page_mood_check') then
    alter table journal_page add constraint journal_page_mood_check check (mood between 0 and 10);
  end if;
  if not exists (select 1 from pg_constraint
                 where conrelid = 'journal_page'::regclass and conname = 'journal_page_energy_check') then
    alter table journal_page add constraint journal_page_energy_check check (energy between 0 and 10);
  end if;
end $$;

create index if not exists journal_page_user_day on journal_page (user_id, day);
create index if not exists journal_page_user_stamp on journal_page (user_id, stamp_ms, stamp_counter);

-- Superseded bodies, append-only and shown to nobody. Every superseding write prunes this table
-- inside its own transaction to ten revisions a day, five hundred rows and 8 MB per user, and
-- ninety days of age; nothing else deletes from here.
create table if not exists journal_page_revision (
  user_id       uuid not null references users(id) on delete cascade,
  day           date not null,
  body          text not null,
  stamp_ms      bigint not null default 0,
  stamp_counter bigint not null default 0,
  stamp_actor   text not null default '',
  superseded_at timestamptz not null default now()
);
create index if not exists journal_page_revision_key on journal_page_revision (user_id, day);

-- The sync engine's registers (docs/foundation/engine.md §2.2, Appendix D): a page's seq and row
-- times, each field's stamp, and its body's text revision; the account's first-run state; the claim
-- receipts and the content clock. engine_rev is the body revision a superseded row held.
alter table journal_page add column if not exists seq bigint;
alter table journal_page add column if not exists rc bigint;
alter table journal_page add column if not exists ru bigint;
alter table journal_page add column if not exists mood_stamp text;
alter table journal_page add column if not exists energy_stamp text;
alter table journal_page add column if not exists source_stamp text;
alter table journal_page add column if not exists document_stamp_stamp text;
alter table journal_page add column if not exists body_rev bigint;
alter table journal_page add column if not exists body_merged boolean;
create index if not exists journal_page_sync_feed on journal_page(user_id, seq);

drop trigger if exists journal_sync_revision_identity_immutable on journal_page_revision;
drop function if exists journal_sync_revision_identity_immutable();
alter table journal_page_revision drop column if exists migration_id;
alter table journal_page_revision add column if not exists engine_rev bigint;
create unique index if not exists journal_page_revision_engine_rev on journal_page_revision(user_id, engine_rev);

create table if not exists journal_sync_state (
  user_id uuid primary key references users(id) on delete cascade,
  placeholder text not null default 'pending', placeholder_stamp text,
  privacy_line text not null default 'pending', privacy_line_stamp text,
  first_page text not null default 'pending', first_page_stamp text,
  scales text not null default 'pending', scales_stamp text,
  seq bigint, rc bigint, ru bigint
);
create index if not exists journal_sync_state_feed on journal_sync_state(user_id, seq);

create table if not exists journal_claim_receipts (
  user_id uuid not null references users(id) on delete cascade,
  claim_id text not null,
  arguments_digest text not null,
  day date not null,
  document_stamp jsonb not null,
  primary key(user_id, claim_id)
);
create table if not exists journal_content_clock (
  user_id uuid primary key references users(id) on delete cascade,
  ms bigint not null,
  counter bigint not null
);

-- ── Journal nudges (one a day at most) ───────────────────────────────────────────────────────
-- next_due_at is materialised by the DEVICE, so the server keeps no timezone; NULL means never
-- send, which the partial index enforces. slot_day is the local day next_due_at belongs to and is
-- both the "did they already write today?" key and the ledger key. pause_digest is a digest, never
-- the secret.
create table if not exists journal_nudge (
  user_id      uuid primary key references users(id) on delete cascade,
  enabled      boolean not null default false,
  channel      text not null default 'email',    -- email | inapp
  next_due_at  timestamptz,                       -- device-materialised; NULL ⇒ never send
  slot_day     date,                              -- the LOCAL day next_due_at belongs to
  paused_until timestamptz,                       -- "pause for a week", one tap
  -- Set by the delivery webhook and by nothing else, on a permanent bounce or a complaint. It gates
  -- nudges only, never the sign-in path, and turning nudges on again lifts it.
  suppressed   boolean not null default false,
  pause_digest text not null default '',
  updated_at   timestamptz not null default now(),
  created_at   timestamptz not null default now()
);
create index if not exists journal_nudge_due on journal_nudge (next_due_at)
  where enabled and not suppressed and next_due_at is not null;
create unique index if not exists journal_nudge_pause on journal_nudge (pause_digest)
  where pause_digest <> '';

-- One row per eligible user per day; the primary key is the one-per-day mutex. A null sent_at is
-- indistinguishable from a lost update, so it must never be auto-retried. decision is
-- 'sent' | 'skipped'; reason is 'ok' | 'already-wrote' | 'paused' | 'too-late' | 'held' |
-- 'send-failed'.
create table if not exists journal_nudge_day (
  user_id    uuid not null references users(id) on delete cascade,
  slot_day   date not null,
  decision   text not null,
  reason     text not null,
  sent_at    timestamptz,
  decided_at timestamptz not null default now(),
  primary key (user_id, slot_day)
);
create index if not exists journal_nudge_day_decided on journal_nudge_day (decided_at);

-- ── Journal echoes ───────────────────────────────────────────────────────────────────────────
-- An older passage of the writer's own set beside one written tonight. Derived automatically for
-- every writer and served in full without a subscription. Everything is passage-level.

-- Guarded on a column the current shape lacks: an unguarded drop would delete real echoes on every
-- deploy.
do $$ begin
  if exists (select 1 from information_schema.columns
             where table_name = 'journal_echo' and column_name = 'trigger_lo') then
    drop table journal_echo;
  end if;
end $$;

drop table if exists journal_page_vector;

-- Mint span ids here only: sweeps can overlap, so max(span_id)+1 is a race with no lock behind it.
create sequence if not exists journal_span_id_seq;

-- One segmented passage of one page. span_id is the identity; (day, ord) is only a coordinate, and
-- re-derivation carries span_id forward for every passage whose normalised text survives.
-- vector is float32, little-endian, four bytes per dimension, in a bytea — never a real[].
-- text_sha256 digests the normalised text: outer whitespace trimmed, internal runs collapsed.
-- Retrieval must read one embed_version only; cosine between two embedding spaces is meaningless.
create table if not exists journal_span (
  user_id       uuid not null references users(id) on delete cascade,
  span_id       bigint not null,
  day           date not null,
  ord           int not null,
  lo            int not null,                    -- BYTE offsets into the page body [lo, hi); they
  hi            int not null,                    -- never leave the server (JS slices UTF-16)
  text          text not null,
  text_sha256   bytea not null,
  vector        bytea not null,
  embed_version text not null,
  body_stamp_ms bigint not null default 0,       -- the page HLC ms this derivation read
  primary key (user_id, span_id)
);
create index if not exists journal_span_page on journal_span (user_id, day, ord);
create index if not exists journal_span_hash on journal_span (user_id, text_sha256);

-- sha256 of the RAW page body these passages were cut from — the bytes, not the normalised text
-- text_sha256 digests. It answers "was this page already cut?", which body_stamp_ms only ever
-- proxied: a save that sets mood or energy moves the page HLC without moving one byte, and the
-- stamp comparison called that a moved body and bought the segmenter again for identical bytes.
-- NULL means unknown, which reads as MOVED — the safe answer, never "unchanged".
alter table journal_span add column if not exists body_sha256 bytea;

-- Rows written before the column know which page stamp they were cut from, so wherever that stamp
-- is still the page's, the page's body IS the body they were cut from and the hash is exact.
-- Everything else stays null and is cut once more, which is what the stamp comparison already said.
-- Idempotent: only nulls are touched, so a re-applied schema does nothing.
update journal_span s set body_sha256 = sha256(convert_to(p.body, 'UTF8'))
  from journal_page p
 where p.user_id = s.user_id and p.day = s.day
   and s.body_sha256 is null and s.body_stamp_ms = p.stamp_ms;

-- cosine is what retrieval measured. relation is the curator's judgement and is comparable only
-- within one call. curator_version names the model, the effort, a digest of the curator's own
-- system prompt, and the relation floor it applied — move any of them and the page is re-judged.
-- match_is_self false means the older passage is something the writer copied down, not their words.
create table if not exists journal_echo (
  user_id         uuid not null references users(id) on delete cascade,
  trigger_day     date not null,
  trigger_span_id bigint not null,
  match_day       date not null,
  match_span_id   bigint not null,
  cosine          real not null default 0,
  relation        real not null default 0,
  match_is_self   boolean not null default true,
  curator_version text not null default '',
  created_at      timestamptz not null default now(),
  primary key (user_id, trigger_span_id, match_span_id),
  check (match_day < trigger_day)
);
alter table journal_echo drop column if exists prompt_hash;
create index if not exists journal_echo_page on journal_echo (user_id, trigger_day);
-- The reverse edge: finds every page holding an echo into a page whose passages changed.
create index if not exists journal_echo_inbound on journal_echo (user_id, match_day);

-- The reader told a pairing to fade. Keyed on the content of both passages, never on span ids or
-- days, so a dismissal survives re-derivation and re-segmentation.
create table if not exists journal_echo_dismissal (
  user_id      uuid not null references users(id) on delete cascade,
  trigger_hash bytea not null,
  match_hash   bytea not null,
  created_at   timestamptz not null default now(),
  primary key (user_id, trigger_hash, match_hash)
);

-- What the reader said about one pairing. kind is 'opened' | 'useful' | 'not_useful' and is in the
-- primary key so the three answers coexist; every insert is ON CONFLICT DO NOTHING, so pressing a
-- button twice is one row. cosine, relation and curator_version are copied in as they stood.
create table if not exists journal_echo_signal (
  user_id         uuid not null references users(id) on delete cascade,
  trigger_day     date not null,
  trigger_span_id bigint not null,
  match_day       date not null,
  match_span_id   bigint not null,
  kind            text not null,
  cosine          real not null default 0,
  relation        real not null default 0,
  curator_version text not null default '',
  created_at      timestamptz not null default now(),
  primary key (user_id, trigger_span_id, match_span_id, kind)
);
create index if not exists journal_echo_signal_page
  on journal_echo_signal (user_id, trigger_day, kind);

-- The reader declined the upgrade offer on this page. Keyed on the day and not on a passage hash,
-- so rewriting the page's text does not put the offer back.
create table if not exists journal_echo_offer_dismissal (
  user_id    uuid not null references users(id) on delete cascade,
  day        date not null,
  created_at timestamptz not null default now(),
  primary key (user_id, day)
);

-- body_stamp_ms is the page HLC ms the derivation read; corpus_stamp is a FINGERPRINT (md5, 60 bits)
-- of every span the writer holds, compared for SAMENESS and never for order. It was the newest
-- body_stamp_ms across those spans, which is monotone only while a corpus grows: emptying a page
-- could LOWER it, and `corpus_stamp < stored` then reopened nothing at all.
-- These stamps are the "am I done" record: never advance them on a failed curate. status is
-- ok | empty_ok | transport | budget_limited | truncated | schema_invalid | refused; ok, empty_ok and
-- refused advance them, the rest do not. The due queries skip a refused row on corpus movement, so
-- only an edit to that body makes it due again. attempts counts consecutive unsettled failures, and
-- the due queries stop reopening a page past kCurationRetries of them — an unsettled page is due on
-- its status, and without the bound a body nothing can fix is re-derived, and re-bought, forever.
-- An unsettled pass still records the version columns for the steps that DID land, so work already
-- paid for is not paid for twice.
create table if not exists journal_page_curation (
  user_id       uuid not null references users(id) on delete cascade,
  day           date not null,
  body_stamp_ms bigint not null default 0,
  corpus_stamp  bigint not null default 0,
  status        text not null default '',
  attempts      int not null default 0,
  last_error    text not null default '',
  updated_at    timestamptz not null default now(),
  primary key (user_id, day)
);
-- Which pipeline derived the page; a change here is what makes it due again after a segmenter or
-- embedder change. The empty default reads as "not the current pipeline".
alter table journal_page_curation add column if not exists segment_version text not null default '';
alter table journal_page_curation add column if not exists embed_version   text not null default '';
-- The judging half: the curator's prompt and effort plus a digest of the selection knobs.
alter table journal_page_curation add column if not exists judge_version   text not null default '';

-- ── Gym (products/gym) ───────────────────────────────────────────────────────────────────────
-- Every gym_* row is owner-scoped and cascades on account deletion: every route stays
-- `WHERE user_id = :caller`, and the only reader who is not the owner comes in through
-- gym_session_shares. All date/time work stays in SQL; instants cross the wire and the domain as
-- epoch-ms. Create order is FK order. A reference from one engine record to another is checked at
-- commit and never deletes or rewrites on its own (docs/foundation/engine.md C.1); a record's own
-- rows, a routine's entries or a proposal's changes, go with it.

drop table if exists gym_sync_metadata_upgrades;
drop table if exists gym_sync_metadata_upgrade_runs;
drop table if exists gym_sync_adoptions;
drop function if exists gym_sync_metadata_upgrade_immutable();
drop function if exists gym_sync_metadata_run_immutable();
drop function if exists gym_sync_adoption_immutable();

-- id is a stable slug ('back-squat'), never renamed and never displayed; name is the mutable
-- display string, so every set keeps pointing at the same id across a rename. created_by NULL marks
-- a catalog seed; every read is `created_by IS NULL OR created_by = :caller`.
create table if not exists gym_exercises (
  id          text primary key,
  name        text not null,
  pattern     text not null check (pattern in
                ('squat','hinge','press','pull','carry','core','isolation')),
  equipment   text not null check (equipment in
                ('barbell','dumbbell','machine','cable','bodyweight','kettlebell','other')),
  step_kg     numeric(4,2) not null default 2.5,   -- per-movement increment, seeded and served;
                                                   -- read by nothing today
  created_by  uuid references users(id) on delete cascade,   -- null = catalog seed
  created_at  timestamptz not null default now()
);

-- What a lifter calls a SEEDED movement. Seed rows are global, so renaming one writes a line here
-- and every read coalesces it over the seed's name; a null name reads as the seed's own. A movement
-- the lifter created renames in place on its own row instead.
create table if not exists gym_exercise_names (
  user_id     uuid not null references users(id) on delete cascade,
  exercise_id text not null references gym_exercises(id) deferrable initially deferred,
  name        text,
  updated_at  timestamptz not null default now(),
  primary key (user_id, exercise_id)
);

-- Former names for a movement; the picker searches aliases beside the current name. The name is
-- part of the primary key, so renaming back to one is a delete of a single row. The write caps the
-- list per movement, because this row set ships on the catalog read.
create table if not exists gym_exercise_aliases (
  user_id     uuid not null references users(id) on delete cascade,
  exercise_id text not null references gym_exercises(id) deferrable initially deferred,
  name        text not null,
  created_at  timestamptz not null default now(),
  primary key (user_id, exercise_id, name)
);
create index if not exists gym_exercise_aliases_user on gym_exercise_aliases (user_id);

-- A routine is written as a whole document in one transaction, the row and its entries together, so
-- a routine holding no entries is not a state this schema can be left in. The client-minted id is
-- the idempotency key.
create table if not exists gym_routines (
  id          text primary key,                     -- client-minted 'rt_<hex>'
  user_id     uuid not null references users(id) on delete cascade,
  name        text not null,
  position    int  not null default 0,
  created_at  timestamptz not null default now()
);
create index if not exists gym_routines_user on gym_routines (user_id, position);
-- The concurrency token a proposal is minted against: an apply lands only while the routine still
-- stands at the revision its diff was computed from. It moves on every write that changes the
-- document, superseding a pending proposal in the same transaction; a client reads it, never sends
-- it.
alter table gym_routines add column if not exists revision int not null default 1;

-- Both columns are written by the create and by nothing else. created_entries is the line count the
-- routine was built with, stored rather than counted at read time so a later edit cannot rewrite
-- it. created_door is the agent door that made it; null is the lifter's own hand.
alter table gym_routines add column if not exists created_entries int;
alter table gym_routines add column if not exists created_door text
  check (created_door in ('mcp','ask'));

create table if not exists gym_routine_creations (
  routine_id text primary key,
  user_id uuid not null references users(id) on delete cascade,
  routine jsonb not null
);
create index if not exists gym_routine_creations_owner on gym_routine_creations(user_id);

-- Positions are dense and 1-based; entries have no id, their key is their position, and a replace
-- lays the whole run down again. The same movement twice is two rows. A line's target is the
-- scheme in gym_routine_entry_sets below; a line with no set rows is OPEN, decided at the rack.
create table if not exists gym_routine_entries (
  routine_id   text not null references gym_routines(id) on delete cascade,
  position     int  not null check (position >= 1),
  exercise_id  text not null references gym_exercises(id) deferrable initially deferred,
  rest_seconds int check (rest_seconds between 15 and 900),   -- null = client default
  primary key (routine_id, position)
);
-- One row per set of a line, in lifting order: the scheme. Both value columns mean something by
-- being null — no reps is `max`, no weight is last time's set of the same number. An explicit
-- zero load is a target. Written in the same transaction as the line, and bounded by it: at most 50 lines of at
-- most 20 sets per routine. The key cascades from the line, so a replace that lays the run down
-- again takes the old scheme with it.
create table if not exists gym_routine_entry_sets (
  routine_id text not null,
  position   int  not null,
  set_index  int  not null check (set_index between 1 and 20),
  reps       int  check (reps between 1 and 100),
  weight_kg  numeric constraint gym_routine_entry_sets_load_finite_cent
    check (weight_kg not in ('NaN'::numeric, 'Infinity'::numeric, '-Infinity'::numeric)
           and weight_kg = trunc(weight_kg, 2)),
  primary key (routine_id, position, set_index),
  foreign key (routine_id, position) references gym_routine_entries (routine_id, position)
    on delete cascade
);

-- An agent mints a row here and nothing moves until the lifter applies it. No tool at any grant
-- level writes `applied`; only the lifter does, on a phone through /v1/sync. base_revision and base_name are frozen
-- at mint: an apply lands only while gym_routines.revision still equals base_revision, and a routine
-- that moved is superseded, never merged over. door / connection / agent are provenance; connection
-- and agent are empty from every door today.
create table if not exists gym_proposals (
  id            text primary key,                   -- client-minted 'prop_<hex>', the idempotency key
  routine_id    text not null references gym_routines(id) deferrable initially deferred,
  user_id       uuid not null references users(id) on delete cascade,
  intent        text not null check (intent in ('revise','remove')),
  base_revision int  not null,
  base_name     text not null,
  proposed_name text not null,
  summary       text not null default '',
  changes       int  not null default 0,            -- `Apply all N`: rows that move + a rename + a reorder
  state         text not null check (state in ('pending','applied','dismissed','superseded')),
  door          text not null check (door in ('mcp','ask')),
  connection    text not null default '',
  agent         text not null default '',
  created_at    timestamptz not null,
  settled_at    timestamptz
);
-- One pending proposal per (routine, door, connection): this index is the arbiter, never an
-- application check.
create unique index if not exists gym_proposals_one_pending
  on gym_proposals (routine_id, door, connection) where state = 'pending';
create index if not exists gym_proposals_routine on gym_proposals (routine_id, created_at desc);
create index if not exists gym_proposals_user on gym_proposals (user_id, state, created_at desc);

-- Successful applies outlive the proposal and routine, including a removal's own cascade.
create table if not exists gym_proposal_applies (
  id      text primary key,
  user_id uuid not null references users(id) on delete cascade
);
create index if not exists gym_proposal_applies_owner on gym_proposal_applies(user_id);

-- Rows 1..k are the run the routine takes on, in order; rows k+1..n are the lines the proposal
-- takes away. Each side is a line's scheme as jsonb — the wire's own `sets` array, null on an open
-- line — beside its rest. The whole `before` side is null on an added line and the whole `after`
-- side on a removed one; `kind` says which, never the nulls. The scheme is an immutable snapshot
-- like a session's plan, so it carries no CHECKs: a bound tightened on gym_routine_entry_sets must
-- never make an already-minted proposal unreadable.
create table if not exists gym_proposal_changes (
  proposal_id         text not null references gym_proposals(id) on delete cascade,
  position            int  not null check (position >= 1),
  user_id             uuid not null references users(id) on delete cascade,
  kind                text not null check (kind in ('kept','added','removed','retargeted')),
  exercise_id         text not null references gym_exercises(id) deferrable initially deferred,
  before_sets         jsonb,
  before_rest_seconds int,
  after_sets          jsonb,
  after_rest_seconds  int,
  primary key (proposal_id, position)
);
create index if not exists gym_proposal_changes_user on gym_proposal_changes (user_id);

-- id is client-minted ('ses_<hex>') and is the idempotency key: a double-tapped start, an offline
-- replay and a retried call all conflict on the PK and no-op. One open session per user, enforced by
-- the partial unique index: starting while another is open joins that session, unless the caller
-- states it will not join, in which case the no-op is a refusal. plan is the jsonb copy of the
-- routine a start takes (null = ad-hoc), which the lifter's own edits and an applied workout proposal
-- revise while the workout is open, never on a movement with a logged set; routine_id is
-- informational and the plan is the truth. started_at/finished_at are client wall-clock instants.
create table if not exists gym_sessions (
  id          text primary key,
  user_id     uuid not null references users(id) on delete cascade,
  routine_id  text references gym_routines(id) deferrable initially deferred,
  plan        jsonb,
  started_at  timestamptz not null,
  finished_at timestamptz,
  -- 'finish' is the lifter's own close and final; 'stale' is the four-hour guess, closed at the
  -- last landed set, and a set landing within four hours of finished_at continues that workout and
  -- moves finished_at forward. NULL reads as 'finish'.
  closed_by   text check (closed_by in ('finish', 'stale'))
);
alter table gym_sessions add column if not exists closed_by text check (closed_by in ('finish', 'stale'));

-- The one-shot carry into the scheme, each step guarded on the columns it reads still standing so
-- a database already on the scheme is left alone: a line's count becomes that many identical rows
-- of gym_routine_entry_sets, each side of a proposal change becomes its jsonb scheme (every row,
-- settled proposals included), each frozen plan entry its `sets` array — and the columns read go
-- only once their rows are across.
do $$ begin
  if exists (select 1 from information_schema.columns
             where table_name = 'gym_routine_entries' and column_name = 'target_sets') then
    insert into gym_routine_entry_sets (routine_id, position, set_index, reps, weight_kg)
      select routine_id, position, generate_series(1, target_sets), target_reps, target_weight_kg
      from gym_routine_entries
      where target_sets is not null;
    alter table gym_routine_entries
      drop column target_sets, drop column target_reps, drop column target_weight_kg;
  end if;

  if exists (select 1 from information_schema.columns
             where table_name = 'gym_proposal_changes' and column_name = 'before_sets'
               and data_type = 'integer') then
    alter table gym_proposal_changes add column before_scheme jsonb, add column after_scheme jsonb;
    update gym_proposal_changes set
      before_scheme = case when before_sets is null then null else to_jsonb(array_fill(
                        jsonb_strip_nulls(jsonb_build_object(
                          'reps', before_reps, 'weightKg', before_weight_kg::float8)),
                        array[before_sets])) end,
      after_scheme  = case when after_sets is null then null else to_jsonb(array_fill(
                        jsonb_strip_nulls(jsonb_build_object(
                          'reps', after_reps, 'weightKg', after_weight_kg::float8)),
                        array[after_sets])) end;
    alter table gym_proposal_changes
      drop column before_sets, drop column before_reps, drop column before_weight_kg,
      drop column after_sets, drop column after_reps, drop column after_weight_kg;
    alter table gym_proposal_changes rename column before_scheme to before_sets;
    alter table gym_proposal_changes rename column after_scheme to after_sets;
  end if;

  -- A plan entry whose `sets` is a count becomes that many identical sets; one whose count is
  -- absent, null or below one keeps no `sets` key at all — the open line — and its stray reps and
  -- load go with it. A plan with no entry of the old shape is not rewritten.
  update gym_sessions set plan = jsonb_set(plan, '{entries}', (
      select coalesce(jsonb_agg(
        case
          when jsonb_typeof(entry) <> 'object' then entry
          when jsonb_typeof(entry->'sets') = 'number' and (entry->>'sets')::numeric >= 1 then
            (entry - 'reps' - 'weightKg') || jsonb_build_object('sets', to_jsonb(array_fill(
              jsonb_strip_nulls(jsonb_build_object(
                'reps', entry->'reps', 'weightKg', entry->'weightKg')),
              array[(entry->>'sets')::numeric::int])))
          when jsonb_typeof(entry->'sets') = 'array' then entry
          else entry - 'sets' - 'reps' - 'weightKg'
        end order by ordinal), '[]'::jsonb)
      from jsonb_array_elements(plan->'entries') with ordinality as entries(entry, ordinal)))
    where jsonb_typeof(plan->'entries') = 'array'
      and exists (select 1 from jsonb_array_elements(plan->'entries') entry
                  where jsonb_typeof(entry->'sets') = 'number'
                     or entry ? 'reps' or entry ? 'weightKg');
end $$;
create index if not exists gym_sessions_log on gym_sessions (user_id, started_at desc);
create unique index if not exists gym_sessions_one_open on gym_sessions (user_id)
  where finished_at is null;

create table if not exists gym_write_receipts (
  kind         text not null check (kind in ('set', 'session')),
  id           text not null,
  user_id      uuid not null references users(id) on delete cascade,
  session_id   text not null,
  request_hash text not null,
  primary key (kind, id)
);
create index if not exists gym_write_receipts_owner on gym_write_receipts(user_id);

-- One row per set that currently stands; a correction rewrites the row and keeps what it replaced
-- in gym_set_revisions. The client-minted id ('set_<hex>') makes the flush queue replayable, and a
-- delete spends the id for good: an insert asks gym_set_revisions whether the id names a deleted set
-- before it writes. set_number is server-assigned max+1 per (session, exercise), never count+1, and
-- nothing renumbers after a delete. Weights are kg; negative is legal (band-assisted). Every set
-- counts toward volume.
create table if not exists gym_sets (
  id           text primary key,
  session_id   text not null references gym_sessions(id) deferrable initially deferred,
  user_id      uuid not null references users(id) on delete cascade,
  exercise_id  text not null references gym_exercises(id) deferrable initially deferred,
  set_number   int  not null check (set_number >= 1),
  weight_kg    numeric not null constraint gym_sets_load_finite_cent
    check (weight_kg not in ('NaN'::numeric, 'Infinity'::numeric, '-Infinity'::numeric)
           and weight_kg = trunc(weight_kg, 2)),
  reps         int  not null check (reps between 1 and 500),
  note         text not null default '',
  completed_at timestamptz not null
);
create index if not exists gym_sets_session  on gym_sets (session_id, set_number);
create index if not exists gym_sets_history  on gym_sets (user_id, exercise_id, completed_at desc);

-- What a correction replaced and what a delete took out of the log: a fix appends the version it
-- replaced, a delete moves the row here whole and marked `deleted`. Nothing shows this table to a
-- lifter; the one read asks whether an id names a set this account deleted. set_id carries no
-- foreign key: a deleted set's row is gone from gym_sets and this table outlives it.
create table if not exists gym_set_revisions (
  revision_id  bigserial primary key,
  set_id       text not null,
  session_id   text not null references gym_sessions(id) on delete cascade,
  user_id      uuid not null references users(id) on delete cascade,
  exercise_id  text not null references gym_exercises(id),
  set_number   int  not null,
  weight_kg    numeric not null,
  reps         int  not null,
  note         text not null default '',
  completed_at timestamptz not null,
  deleted      boolean not null default false,   -- true = the set left the log; false = it was rewritten
  replaced_at  timestamptz not null default now()
);
-- No CHECKs: a constraint tightened on gym_sets later must never make the history of a set
-- unwritable.
create index if not exists gym_set_revisions_set on gym_set_revisions (set_id, replaced_at);
create index if not exists gym_set_revisions_user on gym_set_revisions (user_id);
alter table gym_set_revisions drop column if exists kind;
alter table gym_set_revisions drop column if exists rpe;

do $$
declare
  relation text;
  check_name text;
begin
  foreach relation in array array['gym_routine_entry_sets', 'gym_sets', 'gym_set_revisions'] loop
    execute format('alter table %I drop constraint if exists %I', relation, relation || '_weight_kg_check');
    if exists (select 1 from pg_attribute where attrelid = relation::regclass
               and attname = 'weight_kg' and atttypmod <> -1) then
      execute format('alter table %I alter column weight_kg type numeric', relation);
    end if;
    if relation = 'gym_set_revisions' then continue; end if;
    check_name := relation || '_load_finite_cent';
    if not exists (select 1 from pg_constraint where conrelid = relation::regclass and conname = check_name) then
      execute format('alter table %I add constraint %I check (weight_kg not in '
                     || '(''NaN''::numeric, ''Infinity''::numeric, ''-Infinity''::numeric) '
                     || 'and weight_kg = trunc(weight_kg, 2))', relation, check_name);
    end if;
  end loop;
end $$;

-- The coach share. session_id is the primary key, so a repeated mint is idempotent and hands back
-- the same link. The token is minted by the server, never accepted from a client, and stored in the
-- clear because a repeat mint must return it. expires_at ends the capability; revocation is
-- deleting the row, and nothing is marked or swept.
create table if not exists gym_session_shares (
  session_id  text primary key references gym_sessions(id) on delete cascade,
  user_id     uuid not null references users(id) on delete cascade,
  token       text not null unique,
  created_at  timestamptz not null default now(),
  expires_at  timestamptz not null
);
create index if not exists gym_session_shares_user on gym_session_shares (user_id);

alter table gym_sessions add column if not exists display_name text;
create table if not exists gym_correction_receipts (
  id text primary key,
  user_id uuid not null references users(id) on delete cascade,
  session_id text not null,
  request_hash text not null
);
create index if not exists gym_correction_receipts_owner on gym_correction_receipts(user_id);
alter table gym_sessions add column if not exists history_routine_id text;
drop trigger if exists gym_session_routine_identity on gym_sessions;
drop function if exists gym_preserve_routine_identity();

create table if not exists gym_log_shares (
  id text primary key,
  user_id uuid not null references users(id) on delete cascade,
  token text not null unique,
  mode text not null check (mode in ('snapshot','live')),
  scope text not null check (scope in ('all','range')),
  from_ms bigint not null,
  until_ms bigint not null,
  created_ms bigint not null,
  expires_ms bigint not null,
  revoked_ms bigint,
  check (from_ms < until_ms)
);
create index if not exists gym_log_shares_owner on gym_log_shares(user_id,created_ms desc);
create table if not exists gym_log_share_sessions (
  share_id text not null references gym_log_shares(id) on delete cascade,
  id text not null,
  started_ms bigint not null,
  workout jsonb not null,
  primary key (share_id,id)
);
create index if not exists gym_log_share_sessions_history on gym_log_share_sessions(share_id,started_ms desc,id desc);

-- One row per account, not per device. `units` is a display transform and nothing else: every
-- weight in this schema is kilograms and no read is scoped by it. Every default here also sits in
-- products/gym/domain/Preferences.h, which is what a client that has never written is served: the
-- two must not disagree. rest_seconds bounds match a routine line's rest target.
create table if not exists gym_preferences (
  user_id         uuid primary key references users(id) on delete cascade,
  units           text not null default 'kg' check (units in ('kg','lb')),
  rest_seconds    int check (rest_seconds between 15 and 900),   -- null = no timer
  rest_sound      boolean not null default true,
  confirm_haptic  boolean not null default true,
  confirm_sound   boolean not null default false,
  updated_at      timestamptz not null default now()
);

alter table gym_preferences drop column if exists bar_weight_kg;
alter table gym_preferences drop column if exists plates_kg;

-- Ask's threads. title is the first message verbatim, written once at creation and never by a
-- model. asked_at is the newest turn's instant and what the list sorts and dates by; created_at
-- dates the question that named the thread. Both are the server's clock, unlike the log's instants.
create table if not exists gym_ask_threads (
  id         text primary key,                  -- client-minted 'thr_<hex>', the idempotency key
  user_id    uuid not null references users(id) on delete cascade,
  title      text not null,
  created_at timestamptz not null,
  asked_at   timestamptz not null
);
create index if not exists gym_ask_threads_user on gym_ask_threads (user_id, asked_at desc);

-- Terminal exchanges, including failed partial answers. A generation retry updates its same pair.
create table if not exists gym_ask_turns (
  thread_id   text not null references gym_ask_threads(id) on delete cascade,
  position    int  not null check (position >= 1),
  user_id     uuid not null references users(id) on delete cascade,
  from_lifter boolean not null,
  text        text not null,
  said_at     timestamptz not null,
  primary key (thread_id, position)
);
alter table gym_ask_turns add column if not exists receipt jsonb;
alter table gym_ask_turns add column if not exists generation_id text;
alter table gym_ask_turns add column if not exists results jsonb;
alter table gym_ask_turns add column if not exists request_id text;
alter table gym_ask_turns add column if not exists status text not null default 'completed';
create index if not exists gym_ask_turns_user on gym_ask_turns (user_id);
create index if not exists gym_ask_threads_page on gym_ask_threads (user_id, asked_at desc, id desc);
create table if not exists gym_ask_generations (
  id text primary key,
  thread_id text not null references gym_ask_threads(id) on delete cascade,
  user_id uuid not null references users(id) on delete cascade,
  request_id text not null,
  payload jsonb not null,
  operation jsonb,
  created_at timestamptz not null default now(),
  unique (thread_id, request_id)
);
create index if not exists gym_ask_generations_thread on gym_ask_generations(thread_id, created_at desc, id desc);
create index if not exists gym_ask_generations_user on gym_ask_generations (user_id);

alter table gym_ask_turns add column if not exists attachments jsonb;
alter table gym_ask_generations add column if not exists stop_requested boolean not null default false;
create table if not exists gym_ask_attachments (
  id text primary key,
  user_id uuid not null references users(id) on delete cascade,
  thread_id text not null,
  linked_thread_id text references gym_ask_threads(id) on delete cascade,
  media_type text not null check (media_type in ('image/jpeg','image/png')),
  width int not null check (width between 1 and 4096),
  height int not null check (height between 1 and 4096),
  data bytea not null check (octet_length(data) between 1 and 5242880),
  created_at timestamptz not null default now()
);
create index if not exists gym_ask_attachments_owner on gym_ask_attachments(user_id, created_at);
create index if not exists gym_ask_attachments_cleanup on gym_ask_attachments(created_at) where linked_thread_id is null;

create table if not exists gym_ask_deleted_threads (
  id text primary key,
  user_id uuid not null references users(id) on delete cascade,
  deleted_at timestamptz not null default now()
);
create index if not exists gym_ask_deleted_threads_owner on gym_ask_deleted_threads(user_id);
create index if not exists gym_ask_attachments_thread on gym_ask_attachments(linked_thread_id);

-- Which conversation minted this proposal: a server Coach conversation (gym_ask_threads) or an
-- engine conversation (gym_threads, engine A.2), so the column references neither. Null for every
-- MCP-door proposal and for one whose conversation was deleted; both read to a client as nothing to open.
alter table gym_proposals add column if not exists thread_id text;
alter table gym_proposals drop constraint if exists gym_proposals_thread_id_fkey;
create index if not exists gym_proposals_thread on gym_proposals (thread_id);

-- Which proposal took a pending one's slot: the id the SAME door and connection minted next on the
-- routine (one pending per (routine, door, connection)). Null on every row superseded because the
-- routine MOVED, and on every row settled before this column existed — so a settle can tell "a
-- newer proposal replaced this one" from "that routine changed" without guessing off the revision,
-- which is wrong the moment a routine also moves after the second mint.
alter table gym_proposals add column if not exists superseded_by text;

-- The notes a lifter writes FOR Coach: title-and-body pairs, stored verbatim, read by every agent
-- holding the gym read scope. Ten per account, a title of 1..60 characters, a body of at most 500
-- bytes — the same three numbers products/gym/domain/Note.h refuses against and `list_notes`
-- describes. `position` is precedence (the top note wins where two disagree) and is dense 0..n-1,
-- re-ranked from every note's `ord` on each write, so a delete closes the gap. The unique is DEFERRED
-- so a re-rank can move every row inside one transaction without walking through a collision.
create table if not exists gym_notes (
  id          text primary key,                   -- client-minted 'note_<hex>', the idempotency key
  user_id     uuid not null references users(id) on delete cascade,
  position    int  not null check (position between 0 and 9),
  title       text not null check (char_length(title) between 1 and 60),
  body        text not null check (octet_length(body) <= 500),
  created_at  timestamptz not null default now(),
  updated_at  timestamptz not null default now(),
  unique (user_id, position) deferrable initially deferred
);

-- Immutable Coach save receipts survive note edits and deletion.
create table if not exists gym_note_saves (
  id text primary key,
  user_id uuid not null references users(id) on delete cascade,
  note jsonb not null,
  created_at timestamptz not null default now()
);
create index if not exists gym_note_saves_owner on gym_note_saves(user_id);

create table if not exists gym_exercise_updates (
  user_id uuid not null references users(id) on delete cascade,
  request_id text not null,
  arguments jsonb not null,
  exercise jsonb not null,
  primary key (user_id, request_id)
);

-- A lifter's weigh-ins: one row per LOCAL calendar day, kilograms to two decimals, and the identity
-- is the day — a second write to the same day is a correction, never a second row. `recorded_at`
-- is the device's clock at the save. A weigh-in is put whole, so of two writes to one day the one
-- with the later engine stamp stands, weight and time together. The CHECK is the same band
-- products/gym/domain/Bodyweight.h refuses against. No agent writes here at any grant level: a
-- weigh-in is a fact only the lifter observed, and `list_bodyweight` is the one door.
create table if not exists gym_bodyweight (
  user_id     uuid not null references users(id) on delete cascade,
  date_local  date not null,
  weight_kg   numeric(5,2) not null check (weight_kg between 20 and 400),
  recorded_at bigint not null,
  updated_at  timestamptz not null default now(),
  primary key (user_id, date_local)
);

-- The sync engine's registers on every gym table it adopted (docs/foundation/engine.md §2.2,
-- Appendix C): each row's seq and row times, born and life stamps, one stamp per field, and the
-- presence flags that tell an absent value from a null one. The C.8 metadata registers are written by
-- the engine's rules, never sent by a client.
alter table gym_routines
  add column if not exists seq bigint,
  add column if not exists rc bigint,
  add column if not exists ru bigint,
  add column if not exists born text,
  add column if not exists life_stamp text,
  add column if not exists name_stamp text,
  add column if not exists position_stamp text,
  add column if not exists entries_stamp text,
  add column if not exists created_door_stamp text,
  add column if not exists revision_stamp text,
  add column if not exists created_entries_stamp text;
create index if not exists gym_routines_sync_feed on gym_routines (user_id, seq);

alter table gym_routine_creations
  add column if not exists seq bigint,
  add column if not exists rc bigint,
  add column if not exists ru bigint,
  add column if not exists snapshot_stamp text;
create index if not exists gym_routine_creations_sync_feed on gym_routine_creations(user_id, seq);

alter table gym_exercises
  add column if not exists load_count integer check (load_count in (1,2)),
  add column if not exists seq bigint,
  add column if not exists rc bigint,
  add column if not exists ru bigint,
  add column if not exists born text,
  add column if not exists life_stamp text,
  add column if not exists name_stamp text,
  add column if not exists pattern_stamp text,
  add column if not exists equipment_stamp text,
  add column if not exists step_kg_stamp text,
  add column if not exists aliases_stamp text;
create index if not exists gym_exercises_sync_feed on gym_exercises (created_by, seq);

alter table gym_exercise_names
  add column if not exists equipment text check (equipment in ('barbell','dumbbell','machine','cable','bodyweight','kettlebell','other')),
  add column if not exists equipment_stamp text,
  add column if not exists load_count integer check (load_count in (1,2)),
  add column if not exists load_count_stamp text,
  add column if not exists seq bigint,
  add column if not exists rc bigint,
  add column if not exists ru bigint,
  add column if not exists name_stamp text,
  add column if not exists aliases_stamp text;
do $$ begin
  if not exists (select 1 from pg_constraint where conrelid='gym_exercises'::regclass
    and conname='gym_exercises_equipment_check' and pg_get_constraintdef(oid) like '%''other''%') then
    alter table gym_exercises drop constraint if exists gym_exercises_equipment_check;
    alter table gym_exercises add constraint gym_exercises_equipment_check check (equipment in
      ('barbell','dumbbell','machine','cable','bodyweight','kettlebell','other'));
  end if;
  if not exists (select 1 from pg_constraint where conrelid='gym_exercise_names'::regclass
    and conname='gym_exercise_names_equipment_check' and pg_get_constraintdef(oid) like '%''other''%') then
    alter table gym_exercise_names drop constraint if exists gym_exercise_names_equipment_check;
    alter table gym_exercise_names add constraint gym_exercise_names_equipment_check check (equipment in
      ('barbell','dumbbell','machine','cable','bodyweight','kettlebell','other'));
  end if;
end $$;
create index if not exists gym_exercise_names_sync_feed on gym_exercise_names (user_id, seq);
alter table gym_exercise_aliases add column if not exists sync_positions jsonb;

alter table gym_sessions
  add column if not exists seq bigint,
  add column if not exists rc bigint,
  add column if not exists ru bigint,
  add column if not exists born text,
  add column if not exists life_stamp text,
  add column if not exists routine_id_stamp text,
  add column if not exists history_routine_id_stamp text,
  add column if not exists plan_stamp text,
  add column if not exists started_at_stamp text,
  add column if not exists finished_at_stamp text,
  add column if not exists closed_by_stamp text,
  add column if not exists display_name_stamp text;
create index if not exists gym_sessions_sync_feed on gym_sessions (user_id, seq);

alter table gym_sets
  add column if not exists seq bigint,
  add column if not exists rc bigint,
  add column if not exists ru bigint,
  add column if not exists born text,
  add column if not exists life_stamp text,
  add column if not exists session_id_stamp text,
  add column if not exists exercise_id_stamp text,
  add column if not exists weight_kg_stamp text,
  add column if not exists reps_stamp text,
  add column if not exists note_stamp text,
  add column if not exists completed_at_stamp text;
alter table gym_sets drop column if exists kind, drop column if exists kind_stamp;
alter table gym_sets drop column if exists rpe, drop column if exists rpe_stamp;
create index if not exists gym_sets_sync_feed on gym_sets (user_id, seq);

alter table gym_notes
  add column if not exists seq bigint,
  add column if not exists rc bigint,
  add column if not exists ru bigint,
  add column if not exists born text,
  add column if not exists life_stamp text,
  add column if not exists title_stamp text,
  add column if not exists body_stamp text,
  add column if not exists ord_stamp text,
  add column if not exists ord text,
  add column if not exists updated_at_stamp text;
create index if not exists gym_notes_sync_feed on gym_notes (user_id, seq);

alter table gym_bodyweight
  add column if not exists seq bigint,
  add column if not exists rc bigint,
  add column if not exists ru bigint,
  add column if not exists life_stamp text,
  add column if not exists kg_stamp text,
  add column if not exists recorded_at_stamp text;
create index if not exists gym_bodyweight_sync_feed on gym_bodyweight (user_id, seq);

alter table gym_preferences
  add column if not exists seq bigint,
  add column if not exists rc bigint,
  add column if not exists ru bigint,
  add column if not exists units_stamp text,
  add column if not exists rest_seconds_stamp text,
  add column if not exists rest_sound_stamp text,
  add column if not exists confirm_haptic_stamp text,
  add column if not exists confirm_sound_stamp text;
create index if not exists gym_preferences_sync_feed on gym_preferences (user_id, seq);

alter table gym_proposals
  add column if not exists seq bigint,
  add column if not exists rc bigint,
  add column if not exists ru bigint,
  add column if not exists born text,
  add column if not exists life_stamp text,
  add column if not exists routine_id_stamp text,
  add column if not exists intent_stamp text,
  add column if not exists proposed_name_stamp text,
  add column if not exists summary_stamp text,
  add column if not exists changes_stamp text,
  add column if not exists door_stamp text,
  add column if not exists connection_stamp text,
  add column if not exists agent_stamp text,
  add column if not exists thread_id_stamp text,
  add column if not exists state_stamp text,
  add column if not exists superseded_by_stamp text,
  add column if not exists settled_at_stamp text,
  add column if not exists base_revision_stamp text,
  add column if not exists base_name_stamp text,
  add column if not exists change_count_stamp text;
create index if not exists gym_proposals_sync_feed on gym_proposals (user_id, seq);

-- The open workout's plan revisions (engine A.2): plan_revision is unset until the first net change, which
-- writes 2; routine_revision is the routine revision the plan froze at.
alter table gym_sessions
  add column if not exists plan_revision int,
  add column if not exists plan_revision_stamp text,
  add column if not exists routine_revision int,
  add column if not exists routine_revision_stamp text;

-- A change to one open workout's plan an agent proposes (gym Coach §5 G-4): the diff against the plan at
-- base_revision, kept whole as the wire's `changes` array. Nothing moves until the lifter applies it, and the
-- workout's delete kills it in the same admission, which the deferred FK lets land in one transaction.
create table if not exists gym_workout_proposals (
  id                   text primary key,
  user_id              uuid not null references users(id) on delete cascade,
  session_id           text references gym_sessions(id) deferrable initially deferred,
  base_revision        int,
  change_count         int,
  summary              text,
  changes              jsonb,
  door                 text check (door in ('mcp','ask')),
  connection           text,
  agent                text,
  thread_id            text,
  state                text check (state in ('pending','applied','dismissed','superseded')),
  superseded_by        text,
  settled_at           timestamptz,
  seq                  bigint,
  rc                   bigint,
  ru                   bigint,
  born                 text,
  life_stamp           text,
  session_id_stamp     text,
  base_revision_stamp  text,
  change_count_stamp   text,
  summary_stamp        text,
  changes_stamp        text,
  door_stamp           text,
  connection_stamp     text,
  agent_stamp          text,
  thread_id_stamp      text,
  state_stamp          text,
  superseded_by_stamp  text,
  settled_at_stamp     text
);
create index if not exists gym_workout_proposals_sync_feed on gym_workout_proposals (user_id, seq);
create index if not exists gym_workout_proposals_session on gym_workout_proposals (session_id);

-- Successful workout proposal applies outlive the proposal and its workout.
create table if not exists gym_workout_proposal_applies (
  id      text primary key,
  user_id uuid not null references users(id) on delete cascade
);
create index if not exists gym_workout_proposal_applies_owner on gym_workout_proposal_applies(user_id);

-- Coach conversations on the engine (gym Coach §9.1): nullable registers with one stamp each, a message's
-- `text` in `body`, `at` in epoch milliseconds; the deferred thread FK lets a death kill its messages in one admission.
create table if not exists gym_threads (
  id          text primary key,
  user_id     uuid not null references users(id) on delete cascade,
  title       text,
  seq         bigint,
  rc          bigint,
  ru          bigint,
  born        text,
  life_stamp  text,
  title_stamp text
);
create index if not exists gym_threads_sync_feed on gym_threads (user_id, seq);

create table if not exists gym_messages (
  id              text primary key,
  user_id         uuid not null references users(id) on delete cascade,
  thread_id       text references gym_threads(id) deferrable initially deferred,
  role            text,
  replica         text,
  body            text,
  state           text,
  truncated       boolean,
  receipt         jsonb,
  calls           jsonb,
  pictures        jsonb,
  at              bigint,
  seq             bigint,
  rc              bigint,
  ru              bigint,
  born            text,
  life_stamp      text,
  thread_id_stamp text,
  role_stamp      text,
  replica_stamp   text,
  text_stamp      text,
  state_stamp     text,
  truncated_stamp text,
  receipt_stamp   text,
  calls_stamp     text,
  pictures_stamp  text,
  at_stamp        text
);
create index if not exists gym_messages_sync_feed on gym_messages (user_id, seq);
create index if not exists gym_messages_thread on gym_messages (thread_id);

alter table gym_routine_entries
  add column if not exists rest_seconds_present boolean not null default false,
  add column if not exists sets_present boolean not null default false;
alter table gym_routine_entry_sets
  add column if not exists reps_present boolean not null default false,
  add column if not exists weight_kg_present boolean not null default false;
alter table gym_proposal_changes
  add column if not exists before_present boolean not null default false,
  add column if not exists after_present boolean not null default false,
  add column if not exists before_rest_present boolean not null default false,
  add column if not exists after_rest_present boolean not null default false,
  add column if not exists before_sets_present boolean not null default false,
  add column if not exists after_sets_present boolean not null default false;

alter table gym_write_receipts
  add column if not exists sync_kind text,
  add column if not exists sync_args jsonb;
alter table gym_correction_receipts add column if not exists sync_args jsonb;
-- A receipt's stored request names only the set fields the registry declares, so a retry, which can name no other,
-- matches the request it repeats (GymRules, GymTrainingDoor).
do $$
declare
  receipts text;
begin
  foreach receipts in array array['gym_write_receipts', 'gym_correction_receipts'] loop
    execute format($update$
      update %I set sync_args = jsonb_set(sync_args, '{sets}', (
          select jsonb_agg(case when jsonb_typeof(item) = 'object' then item - 'rpe' else item end order by position)
          from jsonb_array_elements(sync_args->'sets') with ordinality as listed(item, position)))
        where jsonb_typeof(sync_args->'sets') = 'array'
          and exists (select 1 from jsonb_array_elements(sync_args->'sets') as listed(item)
                      where jsonb_typeof(item) = 'object' and item ? 'rpe')$update$, receipts);
  end loop;
end $$;

-- The catalog seed. step_kg by equipment, in kg: barbell 2.5, dumbbell 2.0, machine 5.0, cable 2.5,
-- bodyweight 2.5, kettlebell 4.0. ON CONFLICT DO NOTHING so a redeploy never clobbers a rename.
insert into gym_exercises (id, name, pattern, equipment, step_kg, load_count) values
  ('back-squat',                 'Back Squat',                 'squat',     'barbell',    2.5, null),
  ('front-squat',                'Front Squat',                'squat',     'barbell',    2.5, null),
  ('goblet-squat',               'Goblet Squat',               'squat',     'dumbbell',   2.0, 1),
  ('bulgarian-split-squat',      'Bulgarian Split Squat',      'squat',     'dumbbell',   2.0, null),
  ('walking-lunge',              'Walking Lunge',              'squat',     'dumbbell',   2.0, null),
  ('step-up',                    'Step Up',                    'squat',     'dumbbell',   2.0, null),
  ('leg-press',                  'Leg Press',                  'squat',     'machine',    5.0, null),
  ('hack-squat',                 'Hack Squat',                 'squat',     'machine',    5.0, null),
  ('deadlift',                   'Deadlift',                   'hinge',     'barbell',    2.5, null),
  ('sumo-deadlift',              'Sumo Deadlift',              'hinge',     'barbell',    2.5, null),
  ('romanian-deadlift',          'Romanian Deadlift',          'hinge',     'barbell',    2.5, null),
  ('trap-bar-deadlift',          'Trap Bar Deadlift',          'hinge',     'barbell',    2.5, null),
  ('good-morning',               'Good Morning',               'hinge',     'barbell',    2.5, null),
  ('hip-thrust',                 'Hip Thrust',                 'hinge',     'barbell',    2.5, null),
  ('back-extension',             'Back Extension',             'hinge',     'bodyweight', 2.5, null),
  ('kettlebell-swing',           'Kettlebell Swing',           'hinge',     'kettlebell', 4.0, null),
  ('bench-press',                'Bench Press',                'press',     'barbell',    2.5, null),
  ('incline-bench-press',        'Incline Bench Press',        'press',     'barbell',    2.5, null),
  ('close-grip-bench-press',     'Close Grip Bench Press',     'press',     'barbell',    2.5, null),
  ('overhead-press',             'Overhead Press',             'press',     'barbell',    2.5, null),
  ('push-press',                 'Push Press',                 'press',     'barbell',    2.5, null),
  ('dumbbell-bench-press',       'Dumbbell Bench Press',       'press',     'dumbbell',   2.0, null),
  ('incline-dumbbell-press',     'Incline Dumbbell Press',     'press',     'dumbbell',   2.0, null),
  ('dumbbell-shoulder-press',    'Dumbbell Shoulder Press',    'press',     'dumbbell',   2.0, null),
  ('machine-chest-press',        'Machine Chest Press',        'press',     'machine',    5.0, null),
  ('machine-shoulder-press',     'Machine Shoulder Press',     'press',     'machine',    5.0, null),
  ('dip',                        'Dip',                        'press',     'bodyweight', 2.5, null),
  ('push-up',                    'Push Up',                    'press',     'bodyweight', 2.5, null),
  ('pull-up',                    'Pull Up',                    'pull',      'bodyweight', 2.5, null),
  ('chin-up',                    'Chin Up',                    'pull',      'bodyweight', 2.5, null),
  ('muscle-up',                  'Muscle Up',                  'pull',      'bodyweight', 2.5, null),
  ('lat-pulldown',               'Lat Pulldown',               'pull',      'cable',      2.5, null),
  ('barbell-row',                'Barbell Row',                'pull',      'barbell',    2.5, null),
  ('dumbbell-row',               'Dumbbell Row',               'pull',      'dumbbell',   2.0, 1),
  ('chest-supported-row',        'Chest Supported Row',        'pull',      'machine',    5.0, null),
  ('seated-cable-row',           'Seated Cable Row',           'pull',      'cable',      2.5, null),
  ('face-pull',                  'Face Pull',                  'pull',      'cable',      2.5, null),
  ('barbell-shrug',              'Barbell Shrug',              'pull',      'barbell',    2.5, null),
  ('inverted-row',               'Inverted Row',               'pull',      'bodyweight', 2.5, null),
  ('farmers-carry',              'Farmers Carry',              'carry',     'dumbbell',   2.0, null),
  ('suitcase-carry',             'Suitcase Carry',             'carry',     'dumbbell',   2.0, 1),
  ('overhead-carry',             'Overhead Carry',             'carry',     'dumbbell',   2.0, null),
  ('plank',                      'Plank',                      'core',      'bodyweight', 2.5, null),
  ('hanging-leg-raise',          'Hanging Leg Raise',          'core',      'bodyweight', 2.5, null),
  ('ab-wheel-rollout',           'Ab Wheel Rollout',           'core',      'bodyweight', 2.5, null),
  ('cable-crunch',               'Cable Crunch',               'core',      'cable',      2.5, null),
  ('pallof-press',               'Pallof Press',               'core',      'cable',      2.5, null),
  ('weighted-sit-up',            'Weighted Sit Up',            'core',      'bodyweight', 2.5, null),
  ('barbell-curl',               'Barbell Curl',               'isolation', 'barbell',    2.5, null),
  ('dumbbell-curl',              'Dumbbell Curl',              'isolation', 'dumbbell',   2.0, null),
  ('hammer-curl',                'Hammer Curl',                'isolation', 'dumbbell',   2.0, null),
  ('triceps-pushdown',           'Triceps Pushdown',           'isolation', 'cable',      2.5, null),
  ('skull-crusher',              'Skull Crusher',              'isolation', 'barbell',    2.5, null),
  ('overhead-triceps-extension', 'Overhead Triceps Extension', 'isolation', 'dumbbell',   2.0, 1),
  ('lateral-raise',              'Lateral Raise',              'isolation', 'dumbbell',   2.0, null),
  ('rear-delt-fly',              'Rear Delt Fly',              'isolation', 'dumbbell',   2.0, null),
  ('dumbbell-fly',               'Dumbbell Fly',               'isolation', 'dumbbell',   2.0, null),
  ('cable-fly',                  'Cable Fly',                  'isolation', 'cable',      2.5, null),
  ('leg-extension',              'Leg Extension',              'isolation', 'machine',    5.0, null),
  ('lying-leg-curl',             'Lying Leg Curl',             'isolation', 'machine',    5.0, null),
  ('standing-calf-raise',        'Standing Calf Raise',        'isolation', 'machine',    5.0, null),
  ('seated-calf-raise',          'Seated Calf Raise',          'isolation', 'machine',    5.0, null),
  ('wrist-curl',                 'Wrist Curl',                 'isolation', 'barbell',    2.5, null),
  ('hip-abduction',              'Hip Abduction',              'isolation', 'machine',    5.0, null)
on conflict (id) do nothing;

-- Seed loading metadata describes how many dumbbells a logged repetition moves.
update gym_exercises set load_count=1 where created_by is null and id in
  ('goblet-squat','dumbbell-row','suitcase-carry','overhead-triceps-extension');
