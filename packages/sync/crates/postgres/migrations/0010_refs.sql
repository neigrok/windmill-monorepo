-- The entries a read by ref finds an alive row by, one per id a ref of it names that is not its parent: the JCS of
-- `[scope, type, field, id]`. Each names its scope and type, so a read asks the one index that can answer it, and
-- never a range of the scope that the planner costs for the average one. Only an alive row holds any, and one that
-- holds none stores null, so the index holds the rows a read may answer and no other. SQL cannot read them out of a
-- record, so a store that already holds alive rows refuses this migration.
do $$
begin
  if exists (select from sync.rows where state = 'present') then
    raise exception 'sync.rows holds alive rows: 0010 derives each alive row''s refs from its record, which SQL cannot; cut over into a fresh store';
  end if;
end
$$;

alter table sync.rows
  add column refs bytea[],  -- an alive row's entries, while its refs name any
  add constraint rows_refs_present check (refs is null or (state = 'present' and cardinality(refs) > 0));
create index rows_refs on sync.rows using gin (refs) with (fastupdate = off) where refs is not null;
