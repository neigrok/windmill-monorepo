-- The key a phone makes for the next one. A session keeps one at a time, and it goes with the session's row.
create table restore_keys (
    session_id uuid primary key references sessions (id) on delete cascade,
    key_id text not null unique,
    public_half bytea not null check (octet_length(public_half) = 65),
    version bigint not null
);

-- What Google or a restore key signs into its statement, so that one made for another sign-in opens nothing. Each is taken
-- once. Google's were in google_nonces, which stays for a server that is rolled back, and nothing is written there any more.
create table challenges (
    challenge_hash text primary key,
    signer text not null check (signer in ('google', 'restore-key')),
    expires_ms bigint not null
);
