ALTER TABLE goal_plans
    ADD COLUMN tool_revisions JSONB NOT NULL DEFAULT '{}'::jsonb
    CHECK (jsonb_typeof(tool_revisions) = 'object');
