-- The id a row's parent field names, as its write carries it; SQL cannot read it out of a record,
-- so a store that already holds rows refuses this migration.
do $$
begin
  if exists (select from sync.rows) then
    raise exception 'sync.rows holds rows: 0003 derives each row''s parent from its record, which SQL cannot; cut over into a fresh store';
  end if;
end
$$;

alter table sync.rows
  add column parent bytea;  -- the canonical id its parent field names, while it names one
create index rows_children on sync.rows (scope_id, type, parent, id) where parent is not null;
