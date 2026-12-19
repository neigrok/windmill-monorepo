-- An account fenced while the platform links it away, by the same mark its erasure keeps: until the fence is
-- released or the account erased, no write of it opens.
create table sync.account_fences (
  mark bytea primary key check (octet_length(mark) = 32)
);

-- A write of an erased or fenced account refused. Its BEGIN runs this as a statement of its own after the
-- account's shared lock, so its snapshot is taken once the lock is held: an erasure or a fence that held the
-- account whole has committed its row by then. Stable, so it reads that statement's snapshot and no other.
create function sync.refuse_closed(account_mark bytea) returns void
language plpgsql stable as $$
begin
  if exists (select from sync.erased_accounts where mark = account_mark) then
    raise exception 'the account is erased' using errcode = 'SYE01';
  end if;
  if exists (select from sync.account_fences where mark = account_mark) then
    raise exception 'the account is fenced' using errcode = 'SYE04';
  end if;
end
$$;

drop function sync.refuse_erased(bytea);

-- The order the platform named each account in: a put keeps its name only over one named before it.
alter table sync.accounts add column name_order bigint not null default 0 check (name_order >= 0);
