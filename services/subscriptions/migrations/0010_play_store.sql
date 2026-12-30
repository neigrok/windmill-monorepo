-- Google Play names each purchase by a token of its own and sells one lineage under several, each saying which one it
-- took the place of (spec §8a). One row per purchase the ledger has heard of; the first names its lineage, and the one
-- not replaced is the one to read. A row names no account: whose it is, its lineage's subscription says.
create table play_store_purchases (
    token text primary key,
    lineage text not null references play_store_purchases,
    environment text not null check (environment in ('production', 'sandbox')),
    started_at bigint not null,
    replaced boolean not null default false,
    -- The ended purchase whose plan the person bought again in Google Play itself, of another lineage. Google says so
    -- only until this one is acknowledged.
    bought_again_after text,
    -- Since when Google waits for a word of ours on a purchase that runs: it gives the money back after three days
    -- without one. Owed once the lineage is bound; a word Google did not take waits until next_attempt_at.
    unacknowledged_since bigint,
    next_attempt_at bigint
);

-- A lineage has one purchase in force.
create unique index play_store_purchase_in_force on play_store_purchases (lineage) where not replaced;

create index play_store_purchases_unacknowledged on play_store_purchases (unacknowledged_since, token)
    where unacknowledged_since is not null;

-- Google Play's messages do not say which environment they are about: a reading of the purchase does.
alter table inbox
    alter column environment drop not null,
    add check (environment is not null or store = 'play_store');
