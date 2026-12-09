-- Each chat told that the service writes to it (spec §8), by the digest the domain names ChatDigest: HMAC-SHA256 keyed by
-- the bot's token over the chat's id, so no chat id is kept and a new token or chat is told once more. The sender writes
-- it on the lock's session once Telegram took the message, and never again for that digest.
CREATE TABLE telegram_connected (
    chat_digest bytea PRIMARY KEY CHECK (octet_length(chat_digest) = 32),
    told_at_ms bigint NOT NULL
);
