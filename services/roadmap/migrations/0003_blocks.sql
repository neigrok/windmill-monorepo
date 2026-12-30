-- Whom an account blocked: the owner of the roadmap it pressed the block on, whose roadmaps are then as absent to it.
create table roadmap.blocks (
  reader text collate "C" not null,
  owner  text collate "C" not null,
  tree   text collate "C" not null,
  at     bigint not null,
  primary key (reader, owner),
  check (reader <> owner)
);
-- An erased account's rows are those it holds and, by this index, those on it.
create index blocks_owner on roadmap.blocks (owner);
