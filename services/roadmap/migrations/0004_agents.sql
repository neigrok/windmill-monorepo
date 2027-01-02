-- The agents that ask for steps: each as its runner last sent it, and the lease until whose end it counts as running.
create table roadmap.agents (
  owner         text collate "C" not null,
  id            text collate "C" not null,
  name          text not null,
  folder        text collate "C" not null,
  kinds         text[] not null,
  running_since bigint not null,
  lease_ends_at bigint not null,
  version       bigint not null,
  primary key (owner, id)
);

-- Every write of an agent draws its version here, so no version is ever held twice, a replaced agent's included.
create sequence roadmap.agent_versions;
