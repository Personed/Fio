CREATE TABLE billing_portal_sessions (
    workspace_id UUID NOT NULL REFERENCES workspaces(id),
    id UUID NOT NULL,
    billing_customer_id UUID NOT NULL,
    provider TEXT NOT NULL CHECK (provider IN ('test-local')),
    provider_portal_session_id TEXT NOT NULL CHECK (length(trim(provider_portal_session_id)) > 0),
    expires_at TIMESTAMPTZ NOT NULL,
    revoked_at TIMESTAMPTZ,
    created_by_user_id UUID NOT NULL REFERENCES users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (provider, provider_portal_session_id),
    CHECK (expires_at > created_at),
    FOREIGN KEY (workspace_id, billing_customer_id)
        REFERENCES billing_customers (workspace_id, id)
);

CREATE TABLE billing_portal_token_index (
    provider TEXT NOT NULL,
    token_digest CHAR(64) NOT NULL,
    workspace_id UUID NOT NULL REFERENCES workspaces(id),
    billing_portal_session_id UUID NOT NULL,
    expires_at TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (provider, token_digest),
    FOREIGN KEY (workspace_id, billing_portal_session_id)
        REFERENCES billing_portal_sessions (workspace_id, id)
);

ALTER TABLE billing_portal_sessions ENABLE ROW LEVEL SECURITY;
ALTER TABLE billing_portal_sessions FORCE ROW LEVEL SECURITY;
CREATE POLICY billing_portal_sessions_workspace_isolation ON billing_portal_sessions
    USING (workspace_id = current_setting('app.workspace_id', true)::uuid)
    WITH CHECK (workspace_id = current_setting('app.workspace_id', true)::uuid);

REVOKE UPDATE, DELETE ON billing_portal_sessions FROM fio_app;
GRANT UPDATE (revoked_at) ON billing_portal_sessions TO fio_app;
REVOKE UPDATE, DELETE ON billing_portal_token_index FROM fio_app;
