-- What a phone puts in Google's statement, so that one made for another sign-in opens nothing. Each is taken once.
create table google_nonces (
    nonce_hash text primary key,
    expires_ms bigint not null
);
