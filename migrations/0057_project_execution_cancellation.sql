ALTER TABLE tool_executions
    ADD COLUMN cancel_requested_at TIMESTAMPTZ NULL;
