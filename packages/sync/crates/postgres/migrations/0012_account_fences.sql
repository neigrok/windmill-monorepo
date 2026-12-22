-- Each account's fence by the same mark its erasure keeps, at the order the platform drew for the link that asked it.
-- A standing fence opens no write of the account; a released one stays as the order's high-water mark, so a fence
-- or a release the platform drew before it changes nothing. The account's erasure deletes the row: its mark refuses
-- every write after it, whatever fence or release comes late.
create table sync.account_fences (
  mark bytea primary key check (octet_length(mark) = 32),
  fence_order bigint not null check (fence_order > 0),
  standing boolean not null
);

-- Whether the account's writes open: 'erased' once its erasure is marked, 'fenced' while its fence stands, else
-- 'open'. Stable, so it reads its calling statement's snapshot and no other.
create function sync.account_state(account_mark bytea) returns text
language sql stable as $$
  select case
    when exists (select from sync.erased_accounts where mark = account_mark) then 'erased'
    when exists (select from sync.account_fences where mark = account_mark and standing) then 'fenced'
    else 'open'
  end
$$;

-- A write of an erased or fenced account refused. Its BEGIN runs this as a statement of its own after the
-- account's shared lock, so its snapshot is taken once the lock is held: an erasure or a fence that held the
-- account whole has committed its row by then.
create function sync.refuse_closed(account_mark bytea) returns void
language plpgsql stable as $$
declare
  state text := sync.account_state(account_mark);
begin
  if state = 'erased' then
    raise exception 'the account is erased' using errcode = 'SYE01';
  end if;
  if state = 'fenced' then
    raise exception 'the account is fenced' using errcode = 'SYE04';
  end if;
end
$$;

drop function sync.refuse_erased(bytea);

-- The order the platform named each account in: a put keeps its name only over one named before it.
alter table sync.accounts add column name_order bigint not null default 0 check (name_order >= 0);
