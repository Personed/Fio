CREATE TABLE auth_identities (
    provider TEXT NOT NULL CHECK (provider IN ('github')),
    external_id TEXT NOT NULL CHECK (length(trim(external_id)) > 0),
    user_id UUID NOT NULL REFERENCES users(id),
    workspace_id UUID NOT NULL REFERENCES workspaces(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (provider, external_id),
    UNIQUE (user_id)
);

CREATE TABLE auth_states (
    nonce_hash BYTEA PRIMARY KEY,
    return_to TEXT NOT NULL,
    expires_at_unix BIGINT NOT NULL,
    consumed_at_unix BIGINT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE auth_sessions (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    user_id UUID NOT NULL,
    created_at_unix BIGINT NOT NULL,
    authenticated_at_unix BIGINT NOT NULL,
    expires_at_unix BIGINT NOT NULL,
    revoked_at_unix BIGINT,
    last_used_at_unix BIGINT,
    revoke_reason TEXT,
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id, user_id)
        REFERENCES memberships (workspace_id, user_id),
    CHECK (expires_at_unix > created_at_unix),
    CHECK (authenticated_at_unix <= expires_at_unix)
);

CREATE TABLE auth_session_index (
    token_hash BYTEA PRIMARY KEY,
    workspace_id UUID NOT NULL,
    session_id UUID NOT NULL,
    user_id UUID NOT NULL,
    csrf_hash BYTEA NOT NULL,
    expires_at_unix BIGINT NOT NULL,
    revoked_at_unix BIGINT,
    FOREIGN KEY (workspace_id, session_id)
        REFERENCES auth_sessions (workspace_id, id)
);

CREATE INDEX auth_session_index_workspace_idx
    ON auth_session_index (workspace_id, session_id);

CREATE TABLE preview_sessions (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    delivery_id UUID NOT NULL,
    token_hash BYTEA NOT NULL UNIQUE,
    expires_at_unix BIGINT NOT NULL,
    revoked_at_unix BIGINT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id, delivery_id) REFERENCES deliveries (workspace_id, id)
);

CREATE TABLE security_events (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    user_id UUID REFERENCES users(id),
    event_type TEXT NOT NULL CHECK (event_type IN (
        'login_created', 'login_state_consumed', 'logout', 'session_expired',
        'session_revoked', 'csrf_rejected', 'preview_panel_rejected'
    )),
    details JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id)
);
CREATE INDEX security_events_type_idx ON security_events (workspace_id, event_type, created_at DESC);

ALTER TABLE auth_sessions ENABLE ROW LEVEL SECURITY;
ALTER TABLE auth_sessions FORCE ROW LEVEL SECURITY;
CREATE POLICY auth_sessions_workspace_isolation ON auth_sessions
    USING (fio_workspace_matches(workspace_id) AND fio_user_matches(user_id))
    WITH CHECK (fio_workspace_matches(workspace_id) AND fio_user_matches(user_id));

ALTER TABLE preview_sessions ENABLE ROW LEVEL SECURITY;
ALTER TABLE preview_sessions FORCE ROW LEVEL SECURITY;
CREATE POLICY preview_sessions_workspace_isolation ON preview_sessions
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

ALTER TABLE security_events ENABLE ROW LEVEL SECURITY;
ALTER TABLE security_events FORCE ROW LEVEL SECURITY;
CREATE POLICY security_events_workspace_isolation ON security_events
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

GRANT SELECT, INSERT, UPDATE, DELETE ON auth_identities, auth_states, auth_session_index TO fio_app;
GRANT SELECT, INSERT, UPDATE, DELETE ON auth_sessions, preview_sessions, security_events TO fio_app;
REVOKE ALL PRIVILEGES ON _sqlx_migrations FROM fio_app;
