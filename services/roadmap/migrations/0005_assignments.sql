-- Which agent took which step: one row for each step, so of two agents that take it at once the database lets one in.
create table roadmap.assignments (
  owner    text collate "C" not null,
  tree     text collate "C" not null,
  step     text collate "C" not null,
  agent    text collate "C" not null,
  taken_at bigint not null,
  version  bigint not null,
  primary key (owner, tree, step),
  -- What an agent took goes with it, whatever deletes it.
  foreign key (owner, agent) references roadmap.agents (owner, id) on delete cascade
);
-- What a purge takes, by its roadmap alone.
create index assignments_tree on roadmap.assignments (tree, step);

-- Every assignment draws its version here, so no version is ever held twice, one forgotten and taken again included.
create sequence roadmap.assignment_versions;
