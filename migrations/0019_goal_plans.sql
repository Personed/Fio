ALTER TABLE model_invocations
    ADD COLUMN plan JSONB NOT NULL DEFAULT '{}'::jsonb,
    ADD COLUMN goal_version INTEGER CHECK (goal_version IS NULL OR goal_version > 0),
    ADD COLUMN goal_revision INTEGER CHECK (goal_revision IS NULL OR goal_revision > 0);

CREATE TABLE goal_plans (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    goal_id UUID NOT NULL,
    model_invocation_id UUID NOT NULL,
    goal_version INTEGER NOT NULL CHECK (goal_version > 0),
    goal_revision INTEGER NOT NULL CHECK (goal_revision > 0),
    idempotency_key TEXT NOT NULL CHECK (length(trim(idempotency_key)) > 0 AND length(idempotency_key) <= 140),
    revision INTEGER NOT NULL CHECK (revision > 0),
    status TEXT NOT NULL CHECK (status IN ('draft', 'active', 'paused', 'completed', 'cancelled', 'superseded')),
    schema_version INTEGER NOT NULL CHECK (schema_version = 1),
    intent TEXT NOT NULL CHECK (length(trim(intent)) > 0 AND length(intent) <= 240),
    extraction JSONB NOT NULL,
    questions JSONB NOT NULL DEFAULT '[]'::jsonb,
    plan JSONB NOT NULL,
    cursor JSONB NOT NULL DEFAULT '{}'::jsonb,
    activation_notes JSONB NOT NULL DEFAULT '{}'::jsonb,
    max_duration_ms BIGINT NOT NULL CHECK (max_duration_ms > 0 AND max_duration_ms <= 3600000),
    max_repetitions INTEGER NOT NULL CHECK (max_repetitions > 0 AND max_repetitions <= 100),
    created_by_user_id UUID NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    activated_at TIMESTAMPTZ,
    completed_at TIMESTAMPTZ,
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, idempotency_key),
    FOREIGN KEY (workspace_id, goal_id) REFERENCES goals (workspace_id, id),
    FOREIGN KEY (workspace_id, model_invocation_id) REFERENCES model_invocations (workspace_id, id),
    CHECK (status <> 'active' OR activated_at IS NOT NULL),
    CHECK (status <> 'completed' OR completed_at IS NOT NULL)
);
CREATE UNIQUE INDEX goal_plans_one_active_idx
    ON goal_plans (workspace_id, goal_id)
    WHERE status = 'active';
CREATE INDEX goal_plans_goal_idx
    ON goal_plans (workspace_id, goal_id, created_at DESC);

CREATE TABLE goal_plan_revisions (
    workspace_id UUID NOT NULL,
    plan_id UUID NOT NULL,
    revision INTEGER NOT NULL,
    intent TEXT NOT NULL,
    extraction JSONB NOT NULL,
    questions JSONB NOT NULL,
    plan JSONB NOT NULL,
    created_by_user_id UUID NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, plan_id, revision),
    FOREIGN KEY (workspace_id, plan_id) REFERENCES goal_plans (workspace_id, id)
);

CREATE TABLE goal_plan_steps (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    plan_id UUID NOT NULL,
    seq INTEGER NOT NULL CHECK (seq > 0),
    step_key TEXT NOT NULL CHECK (length(trim(step_key)) > 0 AND length(step_key) <= 80),
    action TEXT NOT NULL CHECK (action IN ('observe', 'propose', 'validate', 'act', 'verify', 'wait')),
    tool TEXT,
    target TEXT,
    expected_revision TEXT,
    max_units BIGINT NOT NULL DEFAULT 0 CHECK (max_units >= 0),
    required_evidence JSONB NOT NULL DEFAULT '[]'::jsonb,
    wait_condition TEXT,
    status TEXT NOT NULL CHECK (status IN ('pending', 'running', 'waiting', 'succeeded', 'failed', 'blocked', 'skipped')),
    attempts INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    no_progress_count INTEGER NOT NULL DEFAULT 0 CHECK (no_progress_count >= 0),
    result JSONB NOT NULL DEFAULT '{}'::jsonb,
    last_error TEXT NOT NULL DEFAULT '',
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    started_at TIMESTAMPTZ,
    finished_at TIMESTAMPTZ,
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, plan_id, seq),
    UNIQUE (workspace_id, plan_id, step_key),
    FOREIGN KEY (workspace_id, plan_id) REFERENCES goal_plans (workspace_id, id)
);
CREATE INDEX goal_plan_steps_plan_idx
    ON goal_plan_steps (workspace_id, plan_id, seq);

ALTER TABLE goal_plans ENABLE ROW LEVEL SECURITY;
ALTER TABLE goal_plans FORCE ROW LEVEL SECURITY;
CREATE POLICY goal_plans_workspace_isolation ON goal_plans
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

ALTER TABLE goal_plan_revisions ENABLE ROW LEVEL SECURITY;
ALTER TABLE goal_plan_revisions FORCE ROW LEVEL SECURITY;
CREATE POLICY goal_plan_revisions_workspace_isolation ON goal_plan_revisions
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

ALTER TABLE goal_plan_steps ENABLE ROW LEVEL SECURITY;
ALTER TABLE goal_plan_steps FORCE ROW LEVEL SECURITY;
CREATE POLICY goal_plan_steps_workspace_isolation ON goal_plan_steps
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

GRANT SELECT, INSERT, UPDATE, DELETE ON goal_plans TO fio_app;
GRANT SELECT, INSERT ON goal_plan_revisions TO fio_app;
GRANT SELECT, INSERT, UPDATE, DELETE ON goal_plan_steps TO fio_app;
