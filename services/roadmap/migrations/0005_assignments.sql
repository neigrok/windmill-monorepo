-- Which agent took which step: one row for each step, so of two agents that take it at once the database lets one in.
create table roadmap.assignments (
  tree     text collate "C" not null,
  step     text collate "C" not null,
  owner    text collate "C" not null,
  agent    text collate "C" not null,
  taken_at bigint not null,
  version  bigint not null,
  primary key (tree, step)
);
create index assignments_owner on roadmap.assignments (owner);

-- Every assignment draws its version here, so no version is ever held twice, one forgotten and taken again included.
create sequence roadmap.assignment_versions;
