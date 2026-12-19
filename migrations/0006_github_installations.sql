ALTER TABLE installations
    ADD COLUMN account_login TEXT,
    ADD COLUMN permissions JSONB NOT NULL DEFAULT '{}'::jsonb,
    ADD COLUMN access_state TEXT NOT NULL DEFAULT 'active'
        CHECK (access_state IN ('active', 'suspended', 'revoked')),
    ADD COLUMN access_state_reason TEXT;

CREATE TABLE installation_setup_states (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    installer_user_id UUID NOT NULL,
    nonce_hash BYTEA NOT NULL,
    return_to TEXT NOT NULL DEFAULT '/',
    expires_at_unix BIGINT NOT NULL,
    consumed_at_unix BIGINT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, nonce_hash)
);

ALTER TABLE installation_setup_states ENABLE ROW LEVEL SECURITY;
ALTER TABLE installation_setup_states FORCE ROW LEVEL SECURITY;
CREATE POLICY installation_setup_states_workspace_isolation ON installation_setup_states
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

CREATE TABLE installation_provider_index (
    provider TEXT NOT NULL,
    external_id TEXT NOT NULL,
    workspace_id UUID NOT NULL,
    installation_id UUID NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (provider, external_id)
);

COMMENT ON TABLE installation_provider_index IS
'Índice interno mínimo para rotear webhooks ao espaço sem payload, token ou conteúdo de cliente.';

CREATE TABLE installation_repositories (
    workspace_id UUID NOT NULL,
    installation_id UUID NOT NULL,
    external_id TEXT NOT NULL,
    owner_login TEXT NOT NULL,
    name TEXT NOT NULL,
    full_name TEXT NOT NULL,
    default_branch TEXT NOT NULL DEFAULT 'main',
    access_state TEXT NOT NULL DEFAULT 'active'
        CHECK (access_state IN ('active', 'removed', 'renamed')),
    permissions JSONB NOT NULL DEFAULT '{}'::jsonb,
    metadata JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, installation_id, external_id),
    FOREIGN KEY (workspace_id, installation_id)
        REFERENCES installations (workspace_id, id)
);

CREATE INDEX installation_repositories_lookup_idx
    ON installation_repositories (workspace_id, installation_id, access_state);

ALTER TABLE installation_repositories ENABLE ROW LEVEL SECURITY;
ALTER TABLE installation_repositories FORCE ROW LEVEL SECURITY;
CREATE POLICY installation_repositories_workspace_isolation ON installation_repositories
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

