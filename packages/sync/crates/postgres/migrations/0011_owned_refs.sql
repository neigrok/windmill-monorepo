-- Owner-wide ref entries come out of records, which SQL cannot read: a store holding overlay refs refuses this one.
do $$
begin
  if exists (select from sync.rows r join sync.scopes s on s.id = r.scope_id
             where s.kind = 'overlay' and r.refs is not null) then
    raise exception 'sync.rows holds overlay rows with refs: 0011 derives their owner''s entries from their records, which SQL cannot; cut over into a fresh store';
  end if;
end
$$;
