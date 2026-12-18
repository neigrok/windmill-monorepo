-- A write of a service whose epoch the store no longer holds refused, with the epoch it does hold. Its BEGIN
-- runs this after the store's shared lock, which a rotation and an import take whole: the epoch it proves
-- stays until the write ends. Stable, so it reads that statement's snapshot and no other.
create function sync.refuse_other_epoch(held text) returns void
language plpgsql stable as $$
declare
  stored text := (select epoch from sync.meta);
begin
  if stored is distinct from held then
    raise exception 'the store holds another epoch' using errcode = 'SYE02', detail = coalesce(stored, '');
  end if;
end
$$;
