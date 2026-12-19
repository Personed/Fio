ALTER TABLE criteria
    ADD COLUMN expected_proof JSONB NOT NULL DEFAULT '{}'::jsonb,
    ADD COLUMN review_policy TEXT NOT NULL DEFAULT 'standard',
    ADD COLUMN source_versions JSONB NOT NULL DEFAULT '{}'::jsonb;

CREATE TABLE goal_idempotency_keys (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    operation TEXT NOT NULL,
    idempotency_key TEXT NOT NULL,
    request_hash BYTEA NOT NULL,
    response JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, operation, idempotency_key)
);

ALTER TABLE goal_idempotency_keys ENABLE ROW LEVEL SECURITY;
ALTER TABLE goal_idempotency_keys FORCE ROW LEVEL SECURITY;
CREATE POLICY goal_idempotency_keys_workspace_isolation ON goal_idempotency_keys
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

CREATE TABLE goal_history (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    goal_id UUID NOT NULL,
    revision INTEGER NOT NULL,
    from_state TEXT,
    to_state TEXT NOT NULL,
    actor_user_id UUID,
    reason TEXT NOT NULL DEFAULT '',
    payload JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id, goal_id) REFERENCES goals (workspace_id, id)
);
CREATE INDEX goal_history_goal_idx ON goal_history (workspace_id, goal_id, created_at);

ALTER TABLE goal_history ENABLE ROW LEVEL SECURITY;
ALTER TABLE goal_history FORCE ROW LEVEL SECURITY;
CREATE POLICY goal_history_workspace_isolation ON goal_history
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));
