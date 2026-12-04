CREATE TABLE ai_sweep_outbox (
    call_id BIGINT PRIMARY KEY REFERENCES ai_calls(id) ON DELETE CASCADE,
    state TEXT NOT NULL CHECK (state IN ('unconsumed', 'assumed'))
);

CREATE INDEX ai_spend_events_call ON ai_spend_events(call_id);

ALTER TABLE ai_calls ADD COLUMN attempt TEXT;
