-- When a kept text was replaced, by the clock of the admission that replaced it: a budget keeps the newest and
-- drops the old by it. A text kept before this column counts as replaced now, so its age starts here.
alter table sync.text_revisions
  add column archived_at bigint not null default (extract(epoch from now()) * 1000)::bigint;
alter table sync.text_revisions
  alter column archived_at drop default,  -- a kept text names its own time
  add column text_bytes integer not null generated always as (octet_length(text)) stored;

-- The key also carries what a budget weighs a scope's history by, so a prune reads the scope's own range of this
-- index and no kept text.
alter table sync.text_revisions
  drop constraint text_revisions_pkey,
  add constraint text_revisions_pkey primary key (scope_id, type, id, field, rev)
    include (archived_at, text_bytes);
