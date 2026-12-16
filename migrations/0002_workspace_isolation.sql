CREATE OR REPLACE FUNCTION fio_workspace_matches(row_workspace_id UUID)
RETURNS BOOLEAN
LANGUAGE SQL
STABLE
AS $$
    SELECT row_workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid
$$;

CREATE OR REPLACE FUNCTION fio_user_matches(row_user_id UUID)
RETURNS BOOLEAN
LANGUAGE SQL
STABLE
AS $$
    SELECT row_user_id = NULLIF(current_setting('app.user_id', true), '')::uuid
$$;

CREATE TABLE users (
    id UUID PRIMARY KEY,
    external_id TEXT NOT NULL UNIQUE,
    display_name TEXT NOT NULL CHECK (length(trim(display_name)) > 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE workspaces (
    id UUID PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE CHECK (slug ~ '^[a-z0-9][a-z0-9-]{1,62}$'),
    name TEXT NOT NULL CHECK (length(trim(name)) > 0),
    owner_user_id UUID NOT NULL REFERENCES users(id),
    version INTEGER NOT NULL DEFAULT 1 CHECK (version > 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE memberships (
    workspace_id UUID NOT NULL REFERENCES workspaces(id),
    user_id UUID NOT NULL REFERENCES users(id),
    role TEXT NOT NULL CHECK (role IN ('owner')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, user_id)
);

CREATE TABLE installations (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    provider TEXT NOT NULL CHECK (provider IN ('github')),
    external_id TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('active', 'suspended', 'removed')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, provider, external_id)
);

CREATE TABLE projects (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    installation_id UUID NOT NULL,
    external_id TEXT NOT NULL,
    name TEXT NOT NULL CHECK (length(trim(name)) > 0),
    default_branch TEXT NOT NULL DEFAULT 'main',
    sync_state TEXT NOT NULL CHECK (sync_state IN ('pending', 'syncing', 'ready', 'error')),
    status TEXT NOT NULL CHECK (status IN ('active', 'archived')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id, installation_id)
        REFERENCES installations (workspace_id, id)
);

CREATE UNIQUE INDEX projects_one_active_repo_idx
    ON projects (workspace_id, installation_id, external_id)
    WHERE status = 'active';
CREATE INDEX projects_sync_idx ON projects (workspace_id, sync_state);

CREATE TABLE goals (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    title TEXT NOT NULL CHECK (length(trim(title)) > 0),
    state TEXT NOT NULL CHECK (state IN (
        'draft', 'ready', 'running', 'waiting_event', 'waiting_decision',
        'paused', 'verifying', 'succeeded', 'failed', 'cancelled'
    )),
    version INTEGER NOT NULL CHECK (version > 0),
    priority INTEGER NOT NULL DEFAULT 100,
    budget_amount BIGINT NOT NULL DEFAULT 0 CHECK (budget_amount >= 0),
    budget_currency CHAR(3) NOT NULL DEFAULT 'USD',
    due_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id)
);
CREATE INDEX goals_state_priority_idx ON goals (workspace_id, state, priority);

CREATE TABLE goal_revisions (
    workspace_id UUID NOT NULL,
    goal_id UUID NOT NULL,
    revision INTEGER NOT NULL CHECK (revision > 0),
    title TEXT NOT NULL CHECK (length(trim(title)) > 0),
    interpretation JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_by_user_id UUID REFERENCES users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, goal_id, revision),
    FOREIGN KEY (workspace_id, goal_id)
        REFERENCES goals (workspace_id, id)
);
CREATE INDEX goal_revisions_current_idx
    ON goal_revisions (workspace_id, goal_id, revision DESC);

CREATE TABLE goal_projects (
    workspace_id UUID NOT NULL,
    goal_id UUID NOT NULL,
    revision INTEGER NOT NULL,
    project_id UUID NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('target', 'dependency', 'reference')),
    PRIMARY KEY (workspace_id, goal_id, revision, project_id),
    FOREIGN KEY (workspace_id, goal_id, revision)
        REFERENCES goal_revisions (workspace_id, goal_id, revision),
    FOREIGN KEY (workspace_id, project_id)
        REFERENCES projects (workspace_id, id)
);

CREATE TABLE criteria (
    workspace_id UUID NOT NULL,
    goal_id UUID NOT NULL,
    revision INTEGER NOT NULL,
    criterion_key TEXT NOT NULL CHECK (length(trim(criterion_key)) > 0),
    description TEXT NOT NULL,
    required BOOLEAN NOT NULL DEFAULT true,
    PRIMARY KEY (workspace_id, goal_id, revision, criterion_key),
    FOREIGN KEY (workspace_id, goal_id, revision)
        REFERENCES goal_revisions (workspace_id, goal_id, revision)
);

CREATE TABLE dependencies (
    workspace_id UUID NOT NULL,
    predecessor_goal_id UUID NOT NULL,
    dependent_goal_id UUID NOT NULL,
    criterion_key TEXT NOT NULL,
    expected_revision INTEGER NOT NULL CHECK (expected_revision > 0),
    fact_scope JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, predecessor_goal_id, dependent_goal_id, criterion_key),
    CHECK (predecessor_goal_id <> dependent_goal_id),
    FOREIGN KEY (workspace_id, predecessor_goal_id)
        REFERENCES goals (workspace_id, id),
    FOREIGN KEY (workspace_id, dependent_goal_id)
        REFERENCES goals (workspace_id, id)
);

CREATE TABLE clients (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    external_ref TEXT NOT NULL,
    display_name TEXT NOT NULL CHECK (length(trim(display_name)) > 0),
    responsible_user_id UUID NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, external_ref),
    FOREIGN KEY (workspace_id, responsible_user_id)
        REFERENCES memberships (workspace_id, user_id)
);

CREATE TABLE recipients (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    client_id UUID NOT NULL,
    display_name TEXT NOT NULL CHECK (length(trim(display_name)) > 0),
    email TEXT NOT NULL,
    channel TEXT NOT NULL CHECK (channel IN ('email')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, client_id, email),
    FOREIGN KEY (workspace_id, client_id)
        REFERENCES clients (workspace_id, id)
);

CREATE TABLE deliveries (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    project_id UUID NOT NULL,
    source TEXT NOT NULL CHECK (source IN ('goal', 'manual', 'schedule')),
    client_id UUID NOT NULL,
    recipient_id UUID NOT NULL,
    title TEXT NOT NULL CHECK (length(trim(title)) > 0),
    status TEXT NOT NULL CHECK (status IN ('pending', 'sent', 'failed', 'cancelled')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, project_id, source, client_id, recipient_id),
    FOREIGN KEY (workspace_id, project_id)
        REFERENCES projects (workspace_id, id),
    FOREIGN KEY (workspace_id, client_id)
        REFERENCES clients (workspace_id, id),
    FOREIGN KEY (workspace_id, recipient_id)
        REFERENCES recipients (workspace_id, id)
);
CREATE INDEX deliveries_project_status_idx
    ON deliveries (workspace_id, project_id, status);

ALTER TABLE users ENABLE ROW LEVEL SECURITY;
ALTER TABLE users FORCE ROW LEVEL SECURITY;
CREATE POLICY users_workspace_isolation ON users
    USING (
        fio_user_matches(id)
        OR EXISTS (
            SELECT 1 FROM memberships
            WHERE memberships.user_id = users.id
              AND fio_workspace_matches(memberships.workspace_id)
        )
    )
    WITH CHECK (fio_user_matches(id));

ALTER TABLE workspaces ENABLE ROW LEVEL SECURITY;
ALTER TABLE workspaces FORCE ROW LEVEL SECURITY;
CREATE POLICY workspaces_workspace_isolation ON workspaces
    USING (fio_workspace_matches(id))
    WITH CHECK (fio_workspace_matches(id) AND fio_user_matches(owner_user_id));

ALTER TABLE memberships ENABLE ROW LEVEL SECURITY;
ALTER TABLE memberships FORCE ROW LEVEL SECURITY;
CREATE POLICY memberships_workspace_isolation ON memberships
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

ALTER TABLE installations ENABLE ROW LEVEL SECURITY;
ALTER TABLE installations FORCE ROW LEVEL SECURITY;
CREATE POLICY installations_workspace_isolation ON installations
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

ALTER TABLE projects ENABLE ROW LEVEL SECURITY;
ALTER TABLE projects FORCE ROW LEVEL SECURITY;
CREATE POLICY projects_workspace_isolation ON projects
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

ALTER TABLE goals ENABLE ROW LEVEL SECURITY;
ALTER TABLE goals FORCE ROW LEVEL SECURITY;
CREATE POLICY goals_workspace_isolation ON goals
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

ALTER TABLE goal_revisions ENABLE ROW LEVEL SECURITY;
ALTER TABLE goal_revisions FORCE ROW LEVEL SECURITY;
CREATE POLICY goal_revisions_workspace_isolation ON goal_revisions
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

ALTER TABLE goal_projects ENABLE ROW LEVEL SECURITY;
ALTER TABLE goal_projects FORCE ROW LEVEL SECURITY;
CREATE POLICY goal_projects_workspace_isolation ON goal_projects
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

ALTER TABLE criteria ENABLE ROW LEVEL SECURITY;
ALTER TABLE criteria FORCE ROW LEVEL SECURITY;
CREATE POLICY criteria_workspace_isolation ON criteria
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

ALTER TABLE dependencies ENABLE ROW LEVEL SECURITY;
ALTER TABLE dependencies FORCE ROW LEVEL SECURITY;
CREATE POLICY dependencies_workspace_isolation ON dependencies
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

ALTER TABLE clients ENABLE ROW LEVEL SECURITY;
ALTER TABLE clients FORCE ROW LEVEL SECURITY;
CREATE POLICY clients_workspace_isolation ON clients
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

ALTER TABLE recipients ENABLE ROW LEVEL SECURITY;
ALTER TABLE recipients FORCE ROW LEVEL SECURITY;
CREATE POLICY recipients_workspace_isolation ON recipients
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

ALTER TABLE deliveries ENABLE ROW LEVEL SECURITY;
ALTER TABLE deliveries FORCE ROW LEVEL SECURITY;
CREATE POLICY deliveries_workspace_isolation ON deliveries
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

GRANT USAGE ON SCHEMA public TO fio_app;
GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA public TO fio_app;
ALTER DEFAULT PRIVILEGES IN SCHEMA public
    GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO fio_app;
REVOKE ALL PRIVILEGES ON _sqlx_migrations FROM fio_app;
