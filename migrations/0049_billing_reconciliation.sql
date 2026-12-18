CREATE TABLE billing_reconciliation_runs (
    workspace_id UUID NOT NULL REFERENCES workspaces(id),
    id UUID NOT NULL,
    job_id UUID,
    trigger_kind TEXT NOT NULL CHECK (trigger_kind IN ('scheduled', 'manual')),
    status TEXT NOT NULL CHECK (status IN ('consistent', 'attention_required')),
    attention_count INTEGER NOT NULL CHECK (attention_count >= 0),
    findings JSONB NOT NULL,
    checked_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id, job_id) REFERENCES jobs (workspace_id, id)
);
CREATE INDEX billing_reconciliation_workspace_time_idx
    ON billing_reconciliation_runs (workspace_id, checked_at DESC);
CREATE UNIQUE INDEX billing_reconciliation_job_unique_idx
    ON billing_reconciliation_runs (workspace_id, job_id)
    WHERE job_id IS NOT NULL;

ALTER TABLE billing_reconciliation_runs ENABLE ROW LEVEL SECURITY;
ALTER TABLE billing_reconciliation_runs FORCE ROW LEVEL SECURITY;
CREATE POLICY billing_reconciliation_runs_isolation ON billing_reconciliation_runs
    USING (workspace_id = current_setting('app.workspace_id', true)::uuid)
    WITH CHECK (workspace_id = current_setting('app.workspace_id', true)::uuid);

REVOKE UPDATE, DELETE ON billing_reconciliation_runs FROM fio_app;
