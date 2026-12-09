-- A severity (spec D-7), as the domain names it.
CREATE DOMAIN severity AS text CHECK (VALUE IN ('warning', 'critical'));

-- One rule firing for one subject, from when it opened until it resolved (spec D-6, §6.1), and what the sink was last
-- given for it (§6.2). Its id is the callback data of the Acknowledge button on its messages (§8). The evaluation writes
-- its life, an acknowledgement its acknowledged columns, and the sender only what was sent.
CREATE TABLE alerts (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    rule text NOT NULL,
    metric text NOT NULL,
    subject text,
    opened_at_ms bigint NOT NULL,
    changed_at_ms bigint NOT NULL,
    -- How its rule last fired: the severity it holds, the reading it judged, and the readings in a row toward a fall and
    -- toward the clear, so a restart neither judges a reading twice nor loses the count (spec §5.1).
    severity severity NOT NULL,
    read_at_ms bigint NOT NULL,
    lower_readings smallint NOT NULL CHECK (lower_readings BETWEEN 0 AND 255),
    clear_readings smallint NOT NULL CHECK (clear_readings BETWEEN 0 AND 255),
    -- What the firing read, by the kind of its rule, in its metrics' units.
    facts text NOT NULL CHECK (facts IN ('level', 'runway', 'flag', 'count')),
    spent_nano_usd bigint,
    held_nano_usd bigint,
    limit_nano_usd bigint,
    resets_at_ms bigint,
    reaches_at_ms bigint,
    counted bigint,
    peak severity NOT NULL,
    acknowledged_at_ms bigint,
    acknowledged_severity severity,
    resolved_at_ms bigint,
    -- What the sink was last given (the domain's Sent), and the sink's id of the message an edit changes.
    sent_state text CHECK (sent_state IN ('open', 'acknowledged', 'resolved')),
    sent_severity severity,
    sent_highest severity,
    sent_repeat_at_ms bigint,
    message_id bigint,
    CHECK (CASE facts
        WHEN 'level' THEN num_nulls(spent_nano_usd, held_nano_usd, limit_nano_usd, resets_at_ms) = 0
            AND num_nonnulls(reaches_at_ms, counted) = 0
        WHEN 'runway' THEN num_nulls(spent_nano_usd, limit_nano_usd, resets_at_ms) = 0
            AND num_nonnulls(held_nano_usd, counted) = 0
        WHEN 'flag' THEN num_nonnulls(spent_nano_usd, held_nano_usd, limit_nano_usd, resets_at_ms, reaches_at_ms, counted) = 0
        WHEN 'count' THEN counted IS NOT NULL
            AND num_nonnulls(spent_nano_usd, held_nano_usd, limit_nano_usd, resets_at_ms, reaches_at_ms) = 0
        ELSE false
    END),
    CHECK (num_nulls(acknowledged_at_ms, acknowledged_severity) IN (0, 2)),
    CHECK (num_nulls(sent_state, sent_severity, sent_highest) IN (0, 3)),
    CHECK (sent_state IS NOT NULL OR num_nonnulls(sent_repeat_at_ms, message_id) = 0),
    CHECK (sent_state IS DISTINCT FROM 'resolved' OR resolved_at_ms IS NOT NULL)
);

-- INV-7: at most one alert is open for a rule and a subject.
CREATE UNIQUE INDEX alerts_open ON alerts (rule, metric, subject) NULLS NOT DISTINCT WHERE resolved_at_ms IS NULL;

-- Every message sent for an alert with its Acknowledge button, and the severity it last showed, which an
-- acknowledgement pressed on it covers (spec §6.1). An edit changes what its message shows.
CREATE TABLE alert_messages (
    alert bigint NOT NULL REFERENCES alerts (id),
    message_id bigint NOT NULL,
    severity severity NOT NULL,
    PRIMARY KEY (alert, message_id)
);

-- Where the Telegram poller resumes: one past the highest update id it has taken (spec §8). It moves in the transaction
-- that keeps the acknowledgements it took.
CREATE TABLE telegram_offset (
    singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    next_update bigint NOT NULL
);

-- Each whole UTC day's daily row of every metric samples keeps (spec §4): its last value, or for a metric that counts
-- what happened, the day's sum. Kept for as long as the service runs; raw samples go after SAMPLE_RETENTION.
CREATE TABLE daily_samples (
    day date NOT NULL,
    metric text NOT NULL,
    subject text,
    value bigint NOT NULL,
    UNIQUE NULLS NOT DISTINCT (day, metric, subject)
);

-- Retention deletes and rolls up samples by their instant alone.
CREATE INDEX samples_read_at ON samples (read_at_ms);
