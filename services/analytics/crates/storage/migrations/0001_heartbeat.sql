-- The process holding the service's advisory lock proves its session here (ARCHITECTURE.md, "The lock").
CREATE TABLE heartbeat (
    singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    beat_at timestamptz NOT NULL
);
