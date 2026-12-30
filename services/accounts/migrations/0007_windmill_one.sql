-- What is copied of the subscriptions' ledger, and what is owed for it, is saved over the version it was loaded at.
alter table subscription_feed_cursor add column version bigint not null default 1;
alter table period_grants add column version bigint not null default 1;
alter table owed_subscription_unbinds add column version bigint not null default 1;

-- An erasure closes an account's grants by a trigger of the schema's, which knows no version. That moves them as well.
create function move_period_grant() returns trigger language plpgsql as $$
begin
  new.version := greatest(new.version, old.version + 1);
  return new;
end $$;
create trigger period_grants_move before update on period_grants for each row execute function move_period_grant();
