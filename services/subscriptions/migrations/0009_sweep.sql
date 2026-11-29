-- Supports the hourly sweep's reads and history watermark (spec §7): non-terminal subscriptions ordered
-- oldest verified first, the newest inbox delivery per store and environment, and the persisted instant
-- through which notification history has been cleanly synced.
create index subscriptions_unended_verified
    on subscriptions (verified_at asc nulls first, id)
    where state not in ('expired', 'revoked');

create index inbox_by_environment_received
    on inbox (store, environment, received_at desc);

create table history_watermarks (
    store text not null check (store in ('app_store', 'play_store', 'paddle')),
    environment text not null check (environment in ('production', 'sandbox')),
    synced_through bigint not null,
    primary key (store, environment)
);
