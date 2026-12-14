-- What a row's write derives for the reads that answer only some rows; SQL cannot derive either,
-- so neither has a default and a store that already holds rows refuses this migration.
do $$
begin
  if exists (select from sync.rows) then
    raise exception 'sync.rows holds rows: 0002 derives boot and visible from each row''s record, which SQL cannot; cut over into a fresh store';
  end if;
end
$$;

alter table sync.rows
  add column boot    boolean not null,  -- a boot keeps it: present, or dead or spent and derived
  add column visible boolean not null,  -- its record is visible, as a hello counts it
  add constraint rows_present_boot check (state <> 'present' or boot),
  add constraint rows_visible_present check (state = 'present' or not visible);
create index rows_boot on sync.rows (scope_id, seq, type, id) where boot;
create index rows_visible on sync.rows (scope_id, type, ru) where visible;

-- A boot reads its page from `rows_boot`, a live page from `rows_feed`: one query each, so a plan
-- never filters a row it does not answer with.
drop function sync.read_feed(text, bigint, text, bytea, bigint, text[], bigint);
create function sync.read_feed(
  scope_key text, after_seq bigint, after_type text, after_id bytea, through bigint,
  boot_feed boolean, budget bigint
) returns table (seq bigint, type text, id bytea, wire bytea)
language plpgsql stable as $$
declare
  feed_scope bigint := (select s.id from sync.scopes s where s.key = scope_key);
  from_seq bigint := 0;
  from_type text := '';
  from_id bytea := '\x';
  through_seq bigint := coalesce(through, 9223372036854775807);
  chunk refcursor;
  chunk_rows integer;
  taken_rows bigint := 0;
  taken_bytes bigint := 0;
begin
  if after_seq is not null and after_type is null then
    from_seq := after_seq + 1;
  elsif after_seq is not null then
    from_seq := after_seq;
    from_type := after_type;
    from_id := after_id || '\x00'::bytea;
  end if;

  loop
    if boot_feed then
      open chunk for
        select r.seq, r.type, r.id, r.wire from sync.rows r
        where r.scope_id = feed_scope and r.boot
          and (r.seq, r.type, r.id) >= (from_seq, from_type collate "C", from_id)
          and r.seq <= through_seq
        order by r.seq, r.type, r.id
        limit 256;
    else
      open chunk for
        select r.seq, r.type, r.id, r.wire from sync.rows r
        where r.scope_id = feed_scope
          and (r.seq, r.type, r.id) >= (from_seq, from_type collate "C", from_id)
          and r.seq <= through_seq
        order by r.seq, r.type, r.id
        limit 256;
    end if;

    chunk_rows := 0;
    loop
      fetch chunk into seq, type, id, wire;
      exit when not found;

      return next;
      chunk_rows := chunk_rows + 1;
      taken_rows := taken_rows + 1;
      taken_bytes := taken_bytes + octet_length(wire);
      if taken_rows > 1 and taken_bytes > budget then
        close chunk;
        return;
      end if;

      from_seq := seq;
      from_type := type;
      from_id := id || '\x00'::bytea;
    end loop;
    close chunk;

    exit when chunk_rows < 256;
  end loop;
end
$$;
