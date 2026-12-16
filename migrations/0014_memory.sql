CREATE TABLE memory_facts (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    project_id UUID,
    project_scope_key TEXT NOT NULL DEFAULT '',
    goal_id UUID,
    client_key TEXT NOT NULL DEFAULT '',
    fact_key TEXT NOT NULL CHECK (length(trim(fact_key)) > 0),
    content TEXT NOT NULL,
    source_type TEXT NOT NULL CHECK (source_type IN ('conversation', 'document', 'github_event', 'preference', 'decision', 'client_report', 'review')),
    source_ref TEXT NOT NULL,
    source_revision TEXT NOT NULL,
    classification TEXT NOT NULL CHECK (classification IN ('workspace', 'project', 'client', 'private')),
    scope TEXT NOT NULL CHECK (scope IN ('workspace', 'project', 'client', 'goal')),
    revision INTEGER NOT NULL CHECK (revision > 0),
    reusable_preference BOOLEAN NOT NULL DEFAULT false,
    valid_from TIMESTAMPTZ NOT NULL DEFAULT now(),
    valid_until TIMESTAMPTZ,
    invalidated_at TIMESTAMPTZ,
    forgotten_at TIMESTAMPTZ,
    revoked_at TIMESTAMPTZ,
    evidence JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_by_user_id UUID NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, project_scope_key, client_key, fact_key),
    FOREIGN KEY (workspace_id, project_id) REFERENCES projects (workspace_id, id),
    FOREIGN KEY (workspace_id, goal_id) REFERENCES goals (workspace_id, id)
);
CREATE INDEX memory_facts_context_idx
    ON memory_facts (workspace_id, project_id, client_key, scope, updated_at);
CREATE INDEX memory_facts_source_idx
    ON memory_facts (workspace_id, source_type, source_ref, source_revision);

ALTER TABLE memory_facts ENABLE ROW LEVEL SECURITY;
ALTER TABLE memory_facts FORCE ROW LEVEL SECURITY;
CREATE POLICY memory_facts_workspace_isolation ON memory_facts
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

CREATE TABLE memory_fact_history (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    fact_id UUID NOT NULL,
    revision INTEGER NOT NULL,
    action TEXT NOT NULL CHECK (action IN ('create', 'correct', 'invalidate', 'forget', 'revoke')),
    content_before TEXT NOT NULL DEFAULT '',
    content_after TEXT NOT NULL DEFAULT '',
    reason TEXT NOT NULL DEFAULT '',
    created_by_user_id UUID NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id, fact_id) REFERENCES memory_facts (workspace_id, id)
);
CREATE INDEX memory_fact_history_fact_idx ON memory_fact_history (workspace_id, fact_id, created_at);

ALTER TABLE memory_fact_history ENABLE ROW LEVEL SECURITY;
ALTER TABLE memory_fact_history FORCE ROW LEVEL SECURITY;
CREATE POLICY memory_fact_history_workspace_isolation ON memory_fact_history
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

CREATE TABLE memory_decisions (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    project_id UUID NOT NULL,
    goal_id UUID,
    client_key TEXT NOT NULL DEFAULT '',
    approved_excerpt TEXT NOT NULL CHECK (length(trim(approved_excerpt)) > 0),
    excerpt_hash BYTEA NOT NULL,
    decision TEXT NOT NULL CHECK (length(trim(decision)) > 0),
    source_revision TEXT NOT NULL,
    valid_from TIMESTAMPTZ NOT NULL DEFAULT now(),
    valid_until TIMESTAMPTZ,
    revoked_at TIMESTAMPTZ,
    created_by_user_id UUID NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id, project_id) REFERENCES projects (workspace_id, id),
    FOREIGN KEY (workspace_id, goal_id) REFERENCES goals (workspace_id, id)
);
CREATE INDEX memory_decisions_context_idx
    ON memory_decisions (workspace_id, project_id, client_key, goal_id, valid_from);

ALTER TABLE memory_decisions ENABLE ROW LEVEL SECURITY;
ALTER TABLE memory_decisions FORCE ROW LEVEL SECURITY;
CREATE POLICY memory_decisions_workspace_isolation ON memory_decisions
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));
