CREATE TABLE send_requests (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    idempotency_key TEXT NOT NULL CHECK (length(trim(idempotency_key)) > 0 AND length(idempotency_key) <= 180),
    goal_id UUID NOT NULL,
    project_id UUID NOT NULL,
    client_id UUID NOT NULL,
    recipient_id UUID NOT NULL,
    environment TEXT NOT NULL CHECK (environment IN ('test')),
    purpose TEXT NOT NULL CHECK (length(trim(purpose)) > 0 AND length(purpose) <= 120),
    exact_text TEXT NOT NULL CHECK (length(trim(exact_text)) > 0 AND length(exact_text) <= 2000),
    media JSONB NOT NULL DEFAULT '[]'::jsonb CHECK (jsonb_typeof(media) = 'array'),
    estimated_cost_amount BIGINT NOT NULL CHECK (estimated_cost_amount >= 0),
    currency CHAR(3) NOT NULL,
    reservation_key TEXT NOT NULL CHECK (length(trim(reservation_key)) > 0),
    status TEXT NOT NULL CHECK (status IN ('pending_approval', 'queued', 'cancelled', 'superseded')),
    revision INTEGER NOT NULL CHECK (revision > 0),
    content_digest CHAR(64) NOT NULL,
    created_by_user_id UUID NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, idempotency_key),
    FOREIGN KEY (workspace_id, goal_id) REFERENCES goals (workspace_id, id),
    FOREIGN KEY (workspace_id, project_id) REFERENCES projects (workspace_id, id),
    FOREIGN KEY (workspace_id, client_id) REFERENCES clients (workspace_id, id),
    FOREIGN KEY (workspace_id, client_id, recipient_id) REFERENCES recipients (workspace_id, client_id, id)
);
CREATE INDEX send_requests_goal_idx
    ON send_requests (workspace_id, goal_id, status, created_at);

ALTER TABLE send_requests ENABLE ROW LEVEL SECURITY;
ALTER TABLE send_requests FORCE ROW LEVEL SECURITY;
CREATE POLICY send_requests_workspace_isolation ON send_requests
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

GRANT SELECT, INSERT, UPDATE ON send_requests TO fio_app;
