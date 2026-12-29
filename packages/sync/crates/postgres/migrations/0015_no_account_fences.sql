-- No account is linked away any more, so none is fenced: an account's writes open until its erasure is marked.
create or replace function sync.account_state(account_mark bytea) returns text
language sql stable as $$
  select case
    when exists (select from sync.erased_accounts where mark = account_mark) then 'erased'
    else 'open'
  end
$$;

create or replace function sync.refuse_closed(account_mark bytea) returns void
language plpgsql stable as $$
begin
  if sync.account_state(account_mark) = 'erased' then
    raise exception 'the account is erased' using errcode = 'SYE01';
  end if;
end
$$;

drop table sync.account_fences;
