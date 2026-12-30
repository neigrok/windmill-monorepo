-- The top-level roadmaps closed over a report: each, with all under it, is its owner's alone while its row stands.
create table roadmap.closed_roadmaps (
  root  text collate "C" primary key,
  owner text collate "C" not null,
  at    bigint not null
);
-- An erased account's closings go with it.
create index closed_roadmaps_owner on roadmap.closed_roadmaps (owner);
