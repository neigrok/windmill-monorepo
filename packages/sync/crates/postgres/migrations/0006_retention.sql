-- What a sweep finds its expired keys by, the oldest first: a replica by when it was seen, a request by
-- its start, a dead scope by its death while it keeps its rows.
alter table sync.replicas
  add column last_seen bigint not null default (extract(epoch from now()) * 1000)::bigint;
alter table sync.replicas
  alter column last_seen drop default;  -- a replica bound before this column was seen when it came
create index replicas_seen on sync.replicas (last_seen, id);

create index requests_started on sync.requests (started_at, account, request_id);

-- A purged scope is a dead one whose rows are gone.
alter type sync.scope_state add value 'purged';
alter table sync.scopes
  drop constraint scopes_check3,  -- a time of death for dead scopes alone
  add constraint scopes_died check ((state = 'alive') = (dead_at is null));
create index scopes_dead on sync.scopes (dead_at, key) where state = 'dead';

-- A row's delete has the server look for a serial that still names it, by the keys of this table's own
-- indexes: the group comes first in one, so only the primary key serves, and not a walk of every serial the
-- scope has. `restrict` asks nothing else. Without it the server also looks for another row of the same key,
-- which it may do by type and id alone, through every scope that has the id.
drop index sync.row_serials_groups;
create index row_serials_groups on sync.row_serials (grp, scope_id, type, field, serial);
alter table sync.row_serials
  drop constraint row_serials_scope_id_type_id_fkey,
  add foreign key (scope_id, type, id) references sync.rows (scope_id, type, id) on delete restrict;

-- A bind locks the replica, and one by its own account dates it where its date is a stale one: through
-- `stale_through` (`Replica::seen`). Any other bind writes nothing.
drop function sync.bind_replica(text, text);
create function sync.bind_replica(bound_id text, bound_account text, seen_at bigint, stale_through bigint)
returns table (id text, account text, last_n bigint, last_seen bigint, inserted boolean)
language plpgsql as $$
declare
  bound sync.replicas;
begin
  loop
    return query
      insert into sync.replicas as r (id, account, last_n, last_seen)
      values (bound_id, bound_account, 0, seen_at)
      on conflict on constraint replicas_pkey do nothing
      returning r.id::text, r.account::text, r.last_n, r.last_seen, true;
    if found then
      return;
    end if;

    select * into bound from sync.replicas r where r.id = bound_id for update;
    continue when not found;

    if bound.account = bound_account and bound.last_seen <= stale_through then
      update sync.replicas r set last_seen = seen_at where r.id = bound_id;
      bound.last_seen := seen_at;
    end if;
    return query
      select bound.id::text, bound.account::text, bound.last_n, bound.last_seen, false;
    return;
  end loop;
end
$$;

-- The request's own lock gives two calls of one request their turns. A sweep does not take it, so the row is
-- held against the sweep: in `key share`, the weakest mode, which only a delete or a `for update` waits for.
create or replace function sync.lock_request(locked_account text, locked_request_id text)
returns setof sync.requests
language plpgsql as $$
begin
  perform pg_advisory_xact_lock(
    hashtextextended('request ' || locked_account || ' ' || locked_request_id, 0));

  return query
    select * from sync.requests r
    where r.account = locked_account and r.request_id = locked_request_id
    for key share;
end
$$;
