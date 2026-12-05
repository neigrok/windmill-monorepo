ALTER TABLE ai_thresholds ADD COLUMN limit_nanos BIGINT;
UPDATE ai_thresholds t SET limit_nanos = b.limit_nanos FROM ai_budgets b WHERE b.id = t.budget_id;
ALTER TABLE ai_thresholds ALTER COLUMN limit_nanos SET NOT NULL;
ALTER TABLE ai_thresholds DROP CONSTRAINT ai_thresholds_pkey;
ALTER TABLE ai_thresholds ADD PRIMARY KEY (budget_id, limit_nanos, percent);

ALTER TABLE ai_threshold_outbox ADD COLUMN limit_nanos BIGINT;
UPDATE ai_threshold_outbox o SET limit_nanos = b.limit_nanos FROM ai_budgets b WHERE b.id = o.budget_id;
ALTER TABLE ai_threshold_outbox ALTER COLUMN limit_nanos SET NOT NULL;
ALTER TABLE ai_threshold_outbox DROP CONSTRAINT ai_threshold_outbox_pkey;
ALTER TABLE ai_threshold_outbox ADD PRIMARY KEY (budget_id, limit_nanos, percent);
