-- What the probe's commands find an alive record by, projected from each admission's rows; SQL
-- cannot read it out of a record, so a store that already holds rows refuses this migration.
do $$
begin
  if exists (select from sync.rows) then
    raise exception 'sync.rows holds rows: probe 0002 derives what its commands find them by from each row''s record, which SQL cannot; cut over into a fresh store';
  end if;
end
$$;

create table probe.findings (
  scope      text collate "C" not null,
  type       text collate "C" not null,
  id         bytea not null,   -- the canonical record id
  value      bytea,            -- the canonical value a board or a tag is found by; none for a run
  started_at bigint,           -- when an open run started, where it says
  primary key (scope, type, id),
  check (value is null or started_at is null)
);
create index findings_value on probe.findings (scope, type, value, id) where value is not null;
create index findings_started on probe.findings (scope, type, started_at, id) where started_at is not null;
