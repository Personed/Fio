ALTER TABLE projects
    ADD COLUMN head_sha TEXT,
    ADD COLUMN source_updated_at_unix BIGINT;

CREATE TABLE project_facts (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    project_id UUID NOT NULL,
    fact_type TEXT NOT NULL CHECK (fact_type IN (
        'branch', 'pull_request', 'review', 'check', 'issue', 'deployment', 'source'
    )),
    fact_key TEXT NOT NULL,
    state TEXT NOT NULL,
    sha TEXT,
    author_kind TEXT NOT NULL DEFAULT 'unknown',
    event_time_unix BIGINT NOT NULL,
    observed_at_unix BIGINT NOT NULL,
    source_event_id UUID,
    obsolete BOOLEAN NOT NULL DEFAULT false,
    payload JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, project_id, fact_type, fact_key),
    FOREIGN KEY (workspace_id, project_id)
        REFERENCES projects (workspace_id, id)
);
CREATE INDEX project_facts_project_idx
    ON project_facts (workspace_id, project_id, fact_type, fact_key);
CREATE INDEX project_facts_sha_idx
    ON project_facts (workspace_id, project_id, sha);

ALTER TABLE project_facts ENABLE ROW LEVEL SECURITY;
ALTER TABLE project_facts FORCE ROW LEVEL SECURITY;
CREATE POLICY project_facts_workspace_isolation ON project_facts
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));
