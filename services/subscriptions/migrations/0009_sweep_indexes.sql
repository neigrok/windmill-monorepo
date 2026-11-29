-- Supports the hourly sweep's reads (spec §7): non-terminal subscriptions ordered oldest verified first,
-- and the newest inbox delivery per store and environment for notification history replay.
create index subscriptions_unended_verified
    on subscriptions (verified_at asc nulls first, id)
    where state not in ('expired', 'revoked');

create index inbox_by_environment_received
    on inbox (store, environment, received_at desc);
