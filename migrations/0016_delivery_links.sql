ALTER TABLE goal_revisions
    ADD COLUMN request_text TEXT NOT NULL DEFAULT '',
    ADD COLUMN expected_outcome TEXT NOT NULL DEFAULT '',
    ADD COLUMN request_origin TEXT NOT NULL DEFAULT 'internal';

CREATE UNIQUE INDEX recipients_workspace_client_id_key
    ON recipients (workspace_id, client_id, id);

CREATE TABLE goal_clients (
    workspace_id UUID NOT NULL,
    goal_id UUID NOT NULL,
    revision INTEGER NOT NULL,
    client_id UUID NOT NULL,
    recipient_id UUID,
    role TEXT NOT NULL CHECK (role IN ('primary', 'beneficiary')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, goal_id, revision, client_id),
    FOREIGN KEY (workspace_id, goal_id, revision)
        REFERENCES goal_revisions (workspace_id, goal_id, revision),
    FOREIGN KEY (workspace_id, client_id)
        REFERENCES clients (workspace_id, id),
    FOREIGN KEY (workspace_id, client_id, recipient_id)
        REFERENCES recipients (workspace_id, client_id, id)
);
CREATE INDEX goal_clients_client_idx
    ON goal_clients (workspace_id, client_id, goal_id, revision);

CREATE TABLE goal_revision_sources (
    workspace_id UUID NOT NULL,
    goal_id UUID NOT NULL,
    revision INTEGER NOT NULL,
    source_key TEXT NOT NULL CHECK (length(trim(source_key)) > 0),
    source_kind TEXT NOT NULL CHECK (source_kind IN (
        'document', 'conversation', 'issue', 'pull_request', 'file', 'audio', 'other'
    )),
    source_version TEXT NOT NULL,
    source_origin TEXT NOT NULL,
    content_digest TEXT,
    metadata JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, goal_id, revision, source_key),
    FOREIGN KEY (workspace_id, goal_id, revision)
        REFERENCES goal_revisions (workspace_id, goal_id, revision)
);

CREATE TABLE goal_criterion_links (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    goal_id UUID NOT NULL,
    revision INTEGER NOT NULL,
    criterion_key TEXT NOT NULL,
    project_id UUID NOT NULL,
    fact_type TEXT NOT NULL CHECK (fact_type IN ('issue', 'pull_request')),
    fact_key TEXT NOT NULL CHECK (fact_key ~ '^(issue|pull_request):[0-9]+$'),
    link_role TEXT NOT NULL CHECK (link_role IN ('coverage', 'evidence', 'reference')),
    linked_sha TEXT CHECK (linked_sha IS NULL OR linked_sha ~ '^[0-9a-f]{7,64}$'),
    created_by_user_id UUID REFERENCES users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, goal_id, revision, criterion_key, project_id, fact_type, fact_key),
    FOREIGN KEY (workspace_id, goal_id, revision, criterion_key)
        REFERENCES criteria (workspace_id, goal_id, revision, criterion_key),
    FOREIGN KEY (workspace_id, project_id)
        REFERENCES projects (workspace_id, id)
);
CREATE INDEX goal_criterion_links_fact_idx
    ON goal_criterion_links (workspace_id, project_id, fact_type, fact_key);
CREATE INDEX goal_criterion_links_goal_idx
    ON goal_criterion_links (workspace_id, goal_id, revision, criterion_key);

ALTER TABLE goal_clients ENABLE ROW LEVEL SECURITY;
ALTER TABLE goal_clients FORCE ROW LEVEL SECURITY;
CREATE POLICY goal_clients_workspace_isolation ON goal_clients
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

ALTER TABLE goal_revision_sources ENABLE ROW LEVEL SECURITY;
ALTER TABLE goal_revision_sources FORCE ROW LEVEL SECURITY;
CREATE POLICY goal_revision_sources_workspace_isolation ON goal_revision_sources
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

ALTER TABLE goal_criterion_links ENABLE ROW LEVEL SECURITY;
ALTER TABLE goal_criterion_links FORCE ROW LEVEL SECURITY;
CREATE POLICY goal_criterion_links_workspace_isolation ON goal_criterion_links
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

ALTER TABLE goal_revisions
    ADD CONSTRAINT goal_revisions_request_origin_check
    CHECK (request_origin IN ('internal', 'manual_paste', 'whatsapp', 'import'));

ALTER TABLE goal_criterion_links
    ADD CONSTRAINT goal_criterion_links_fact_type_key_check
    CHECK (fact_type = split_part(fact_key, ':', 1));
