-- What stays of an erased account: the sha256 of its id, which names nobody to whoever lacks the id. Account
-- ids are never used again, so a mark refuses nobody else.
create table sync.erased_accounts (
  mark bytea primary key check (octet_length(mark) = 32)
);

-- A write of an erased account refused. Its BEGIN runs this as a statement of its own after the account's
-- shared lock, so its snapshot is taken once the lock is held: an erasure that held the account whole has
-- committed its mark by then. Stable, so it reads that statement's snapshot and no other.
create function sync.refuse_erased(account_mark bytea) returns void
language plpgsql stable as $$
begin
  if exists (select from sync.erased_accounts where mark = account_mark) then
    raise exception 'the account is erased' using errcode = 'SYE01';
  end if;
end
$$;

-- What an erasure finds an account's scopes and replicas by.
create index scopes_owned on sync.scopes (owner, key);
create index replicas_owned on sync.replicas (account, id);
