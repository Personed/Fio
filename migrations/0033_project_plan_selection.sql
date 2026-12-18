CREATE TABLE project_plan_selection_events (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    project_id UUID NOT NULL,
    idempotency_key TEXT NOT NULL CHECK (length(trim(idempotency_key)) > 0 AND length(idempotency_key) <= 120),
    action TEXT NOT NULL CHECK (action IN ('include', 'exclude')),
    from_state TEXT NOT NULL CHECK (from_state IN ('included', 'plan_limited')),
    to_state TEXT NOT NULL CHECK (to_state IN ('included', 'plan_limited')),
    reason TEXT NOT NULL DEFAULT '',
    actor_user_id UUID NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, idempotency_key),
    FOREIGN KEY (workspace_id, project_id) REFERENCES projects (workspace_id, id)
);
CREATE INDEX project_plan_selection_project_idx
    ON project_plan_selection_events (workspace_id, project_id, created_at DESC);

ALTER TABLE project_plan_selection_events ENABLE ROW LEVEL SECURITY;
ALTER TABLE project_plan_selection_events FORCE ROW LEVEL SECURITY;
CREATE POLICY project_plan_selection_workspace_isolation ON project_plan_selection_events
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));
