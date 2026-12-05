ALTER TABLE ai_grants ADD COLUMN requested_start BIGINT CHECK (requested_start = period_start);

ALTER TABLE ai_call_budgets ADD COLUMN reserved_before BIGINT NOT NULL DEFAULT 0
    CHECK (reserved_before >= 0);
ALTER TABLE ai_call_budgets DROP CONSTRAINT ai_call_budgets_pkey;
ALTER TABLE ai_call_budgets ADD PRIMARY KEY (call_id, reserved_before, budget_id);
