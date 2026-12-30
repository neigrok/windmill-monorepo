-- A sign-in at Apple's page in a browser, from the app that sent it there and back to it.
create table apple_walks (
    state_hash text primary key,
    verifier_hash text not null,
    nonce_hash text not null,
    stage text not null check (stage in ('away', 'heard', 'proven')),
    return_hash text unique,
    subject text,
    email text,
    relay boolean not null default false,
    name text,
    seal_key text,
    refresh_token_sealed text,
    token_client text not null default 'browser' check (token_client in ('app', 'browser')),
    expires_ms bigint not null,
    version bigint not null,
    check ((stage = 'proven') = (return_hash is not null)),
    check ((stage = 'proven') = (subject is not null)),
    check ((refresh_token_sealed is null) = (seal_key is null))
);

-- Apple revokes a token only under the identifier its person signed in with, so a door keeps one for each. The columns there
-- were are the iPhone app's.
alter table user_identities add column browser_seal_key text;
alter table user_identities add column browser_refresh_token_sealed text;
alter table user_identities add constraint user_identities_browser_token_check
    check ((browser_refresh_token_sealed is null) = (browser_seal_key is null));
alter table apple_tickets add column token_client text not null default 'app' check (token_client in ('app', 'browser'));
alter table owed_apple_revokes add column token_client text not null default 'app' check (token_client in ('app', 'browser'));

create or replace function owe_apple_revoke() returns trigger language plpgsql as $$
begin
  insert into owed_apple_revokes (seal_key, refresh_token_sealed, token_client)
  select seal_key, sealed, client
  from (values (old.seal_key, old.refresh_token_sealed, 'app'),
               (old.browser_seal_key, old.browser_refresh_token_sealed, 'browser')) as kept (seal_key, sealed, client)
  where sealed is not null;
  return old;
end $$;
create or replace trigger user_identities_owe_apple_revoke after delete on user_identities
  for each row when (old.provider = 'apple'
                     and (old.refresh_token_sealed is not null or old.browser_refresh_token_sealed is not null))
  execute function owe_apple_revoke();
