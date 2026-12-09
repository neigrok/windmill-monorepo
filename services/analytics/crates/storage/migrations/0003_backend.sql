-- Each closed day's counts from the backend (spec §3.2, §7), by the day in the owner's time zone they count: one row for
-- each metric and subject a day is counted by, written once by the reading that counted it, at that reading's instant.
CREATE TABLE day_counts (
    day date NOT NULL,
    metric text NOT NULL,
    subject text,
    value bigint NOT NULL,
    read_at_ms bigint NOT NULL,
    UNIQUE NULLS NOT DISTINCT (day, metric, subject)
);

-- How far the backend's events are counted (spec §3.2): the id of the last event the last step counted up to. It moves
-- in the transaction that keeps the step's counts, and only from where that step began.
CREATE TABLE events_cursor (
    singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    event_id bigint NOT NULL
);
