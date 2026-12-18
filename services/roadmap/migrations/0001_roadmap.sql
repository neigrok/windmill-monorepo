-- Roadmap's read models: activity and forks written in the admitting transaction, and
-- listings marked stale there and refreshed by the worker. The engine reads none of them.

create table roadmap.activity (
  tree    text collate "C" not null,
  seq     bigint not null,
  gesture text collate "C",
  actor   text collate "C" not null,
  deeds   jsonb not null,
  at      bigint not null,
  primary key (tree, seq)
);
-- A gesture's later intents fold into its one row of each tree.
create unique index activity_gesture on roadmap.activity (tree, gesture) where gesture is not null;

create table roadmap.forks (
  fork   text collate "C" primary key,
  source text collate "C" not null,
  owner  text collate "C" not null
);
create index forks_source on roadmap.forks (source);
create index forks_owner on roadmap.forks (owner);

create table roadmap.listings (
  tree          text collate "C" primary key,
  owner         text collate "C" not null,
  title         text not null,
  done          bigint not null check (done >= 0),
  total         bigint not null check (total >= done),
  dominant_kind text,
  forks         bigint not null check (forks >= 0),
  updated_at    bigint not null,
  source        text collate "C",
  reach         text not null check (reach in ('private', 'public'))
);
-- The gallery's page, in `Listing::rank` order: forks, then the newest update, then the tree.
create index listings_gallery on roadmap.listings (forks desc, updated_at desc, tree) where reach = 'public';
create index listings_owner on roadmap.listings (owner);

-- Every write of a refresh draws its version here, so no version is ever held twice, a purged tree's included.
create sequence roadmap.refresh_versions;

-- `stale_since` is the version a fresh row turned stale at, kept by every later mark until a refresh finishes.
create table roadmap.refreshes (
  tree          text collate "C" primary key,
  state         text not null check (state in ('stale', 'claimed', 'fresh')),
  counted       boolean not null,
  claimed_until bigint,
  version       bigint not null,
  stale_since   bigint,
  check ((state = 'claimed') = (claimed_until is not null)),
  check ((state = 'fresh') = (stale_since is null))
);
-- What a worker claims, the longest stale first.
create index refreshes_claimable on roadmap.refreshes (stale_since, tree) where state <> 'fresh';
