-- Each text a row stores has its sha256 beside it, so a page proves its wires and reads no body.
alter table sync.rows
  drop constraint rows_check,  -- a hash for present rows alone
  add column body_hash bytea check (octet_length(body_hash) = 32);

-- A present row keeps the hash it was written with; the others had none to hold their texts to.
update sync.rows set hash = sha256(wire), body_hash = sha256(body) where state <> 'present';

alter table sync.rows
  alter column hash set not null,
  add constraint rows_body_hashed check ((body is null) = (body_hash is null));

-- As before, and each wire beside its hash.
drop function sync.read_feed(text, bigint, text, bytea, bigint, boolean, bigint);
create function sync.read_feed(
  scope_key text, after_seq bigint, after_type text, after_id bytea, through bigint,
  boot_feed boolean, budget bigint
) returns table (seq bigint, type text, id bytea, wire bytea, hash bytea)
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
        select r.seq, r.type, r.id, r.wire, r.hash from sync.rows r
        where r.scope_id = feed_scope and r.boot
          and (r.seq, r.type, r.id) >= (from_seq, from_type collate "C", from_id)
          and r.seq <= through_seq
        order by r.seq, r.type, r.id
        limit 256;
    else
      open chunk for
        select r.seq, r.type, r.id, r.wire, r.hash from sync.rows r
        where r.scope_id = feed_scope
          and (r.seq, r.type, r.id) >= (from_seq, from_type collate "C", from_id)
          and r.seq <= through_seq
        order by r.seq, r.type, r.id
        limit 256;
    end if;

    chunk_rows := 0;
    loop
      fetch chunk into seq, type, id, wire, hash;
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
