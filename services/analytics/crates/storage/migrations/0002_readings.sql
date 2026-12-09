-- Every value a reading that succeeded produced, at the reading's instant in Unix milliseconds (spec §4). A metric
-- without a subject has a null one; metric and subject names are the domain's closed sets.
CREATE TABLE samples (
    metric text NOT NULL,
    subject text,
    read_at_ms bigint NOT NULL,
    value bigint NOT NULL,
    UNIQUE NULLS NOT DISTINCT (metric, subject, read_at_ms)
);

-- Each source's last reading that succeeded, by which it is judged stale (spec §5.2), and its last that failed.
CREATE TABLE sources (
    source text PRIMARY KEY,
    last_ok_ms bigint,
    last_failed_ms bigint,
    last_cause text,
    CHECK ((last_failed_ms IS NULL) = (last_cause IS NULL))
);
