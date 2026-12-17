CREATE TABLE model_invocations (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    goal_id UUID NOT NULL,
    job_id UUID NOT NULL,
    reservation_id UUID NOT NULL,
    operation_key TEXT NOT NULL CHECK (length(trim(operation_key)) > 0 AND length(operation_key) <= 180),
    selected_model TEXT NOT NULL CHECK (length(trim(selected_model)) > 0 AND length(selected_model) <= 160),
    provider TEXT NOT NULL CHECK (provider IN ('deterministic-test', 'openai-compatible')),
    price_version TEXT NOT NULL CHECK (length(trim(price_version)) > 0),
    status TEXT NOT NULL CHECK (status IN ('pending', 'running', 'succeeded', 'failed', 'uncertain', 'cancelled')),
    input_digest CHAR(64),
    output_digest CHAR(64),
    latency_ms BIGINT CHECK (latency_ms IS NULL OR latency_ms >= 0),
    input_units BIGINT CHECK (input_units IS NULL OR input_units >= 0),
    output_units BIGINT CHECK (output_units IS NULL OR output_units >= 0),
    usage_unit TEXT,
    estimated_cost_amount BIGINT CHECK (estimated_cost_amount IS NULL OR estimated_cost_amount >= 0),
    currency CHAR(3) NOT NULL,
    microvm_id UUID,
    error_kind TEXT,
    attempt INTEGER NOT NULL DEFAULT 1 CHECK (attempt > 0),
    retry_of UUID,
    proposal JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_by_user_id UUID NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    started_at TIMESTAMPTZ,
    finished_at TIMESTAMPTZ,
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, operation_key),
    UNIQUE (workspace_id, job_id),
    UNIQUE (workspace_id, reservation_id),
    FOREIGN KEY (workspace_id, goal_id) REFERENCES goals (workspace_id, id),
    FOREIGN KEY (workspace_id, job_id) REFERENCES jobs (workspace_id, id),
    FOREIGN KEY (workspace_id, reservation_id) REFERENCES cost_reservations (workspace_id, id),
    FOREIGN KEY (workspace_id, retry_of) REFERENCES model_invocations (workspace_id, id),
    CHECK (status NOT IN ('succeeded', 'failed', 'uncertain', 'cancelled') OR finished_at IS NOT NULL),
    CHECK ((attempt = 1 AND retry_of IS NULL) OR (attempt > 1 AND retry_of IS NOT NULL)),
    CHECK (
        status <> 'succeeded'
        OR (input_digest IS NOT NULL AND output_digest IS NOT NULL
            AND latency_ms IS NOT NULL AND input_units IS NOT NULL
            AND output_units IS NOT NULL AND usage_unit IS NOT NULL
            AND estimated_cost_amount IS NOT NULL AND microvm_id IS NOT NULL)
    )
);
CREATE INDEX model_invocations_goal_idx
    ON model_invocations (workspace_id, goal_id, created_at DESC);

ALTER TABLE model_invocations ENABLE ROW LEVEL SECURITY;
ALTER TABLE model_invocations FORCE ROW LEVEL SECURITY;
CREATE POLICY model_invocations_workspace_isolation ON model_invocations
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

GRANT SELECT, INSERT, UPDATE ON model_invocations TO fio_app;
