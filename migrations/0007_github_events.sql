CREATE TABLE github_events (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    inbox_event_id UUID NOT NULL,
    installation_id UUID NOT NULL,
    repository_id UUID,
    delivery_id TEXT NOT NULL,
    event_type TEXT NOT NULL,
    action TEXT,
    entity_key TEXT NOT NULL,
    event_time_unix BIGINT NOT NULL,
    sha TEXT,
    payload JSONB NOT NULL,
    normalized JSONB NOT NULL,
    obsolete BOOLEAN NOT NULL DEFAULT false,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, delivery_id),
    FOREIGN KEY (workspace_id, inbox_event_id)
        REFERENCES inbox_events (workspace_id, id),
    FOREIGN KEY (workspace_id, installation_id)
        REFERENCES installations (workspace_id, id),
    FOREIGN KEY (workspace_id, repository_id)
        REFERENCES projects (workspace_id, id)
);

CREATE INDEX github_events_entity_idx
    ON github_events (workspace_id, entity_key, event_time_unix DESC);
CREATE INDEX github_events_repo_type_idx
    ON github_events (workspace_id, repository_id, event_type, event_time_unix DESC);

ALTER TABLE github_events ENABLE ROW LEVEL SECURITY;
ALTER TABLE github_events FORCE ROW LEVEL SECURITY;
CREATE POLICY github_events_workspace_isolation ON github_events
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

CREATE TABLE integration_cursors (
    workspace_id UUID NOT NULL,
    installation_id UUID NOT NULL,
    resource TEXT NOT NULL,
    cursor TEXT NOT NULL DEFAULT '',
    page INTEGER NOT NULL DEFAULT 1 CHECK (page > 0),
    calls_in_window INTEGER NOT NULL DEFAULT 0 CHECK (calls_in_window >= 0),
    window_started_at_unix BIGINT NOT NULL DEFAULT 0,
    backoff_until_unix BIGINT NOT NULL DEFAULT 0,
    last_error TEXT,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, installation_id, resource),
    FOREIGN KEY (workspace_id, installation_id)
        REFERENCES installations (workspace_id, id)
);

ALTER TABLE integration_cursors ENABLE ROW LEVEL SECURITY;
ALTER TABLE integration_cursors FORCE ROW LEVEL SECURITY;
CREATE POLICY integration_cursors_workspace_isolation ON integration_cursors
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

ALTER TABLE job_queue_index
    ADD COLUMN kind TEXT;

UPDATE job_queue_index queue
SET kind = jobs.kind
FROM jobs
WHERE jobs.workspace_id = queue.workspace_id
  AND jobs.id = queue.id;

ALTER TABLE job_queue_index
    ALTER COLUMN kind SET NOT NULL;

CREATE INDEX job_queue_claim_kind_idx
    ON job_queue_index (kind, state, run_at_unix, priority)
    WHERE state = 'pending';
