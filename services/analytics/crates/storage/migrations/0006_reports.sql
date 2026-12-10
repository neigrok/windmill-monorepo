-- Each report built (spec §7), one for each kind and period: the owner's date a daily report covers, the instant it was
-- built and the numbers it showed, which the store encodes. Its id names it on the sender's lines. What was sent: how
-- many of its parts the sink took, the latest when; and once nothing more is owed, how it finished: sent whole, spared
-- while the sink was not configured, or found undecodable by a later build. Kept for as long as the service runs.
CREATE TABLE reports (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    kind text NOT NULL CHECK (kind IN ('daily')),
    period date NOT NULL,
    built_at_ms bigint NOT NULL,
    numbers jsonb NOT NULL,
    parts_sent smallint NOT NULL DEFAULT 0 CHECK (parts_sent >= 0),
    sent_at_ms bigint,
    finished text CHECK (finished IN ('sent', 'spared', 'undecodable')),
    finished_at_ms bigint,
    UNIQUE (kind, period),
    CHECK ((parts_sent = 0) = (sent_at_ms IS NULL)),
    CHECK ((finished IS NULL) = (finished_at_ms IS NULL))
);
