CREATE TABLE plan_activation_invites (
    id UUID PRIMARY KEY,
    token_hash BYTEA NOT NULL UNIQUE,
    plan_key TEXT NOT NULL,
    catalog_version INTEGER NOT NULL,
    period_days INTEGER NOT NULL CHECK (period_days BETWEEN 1 AND 30),
    expires_at_unix BIGINT NOT NULL,
    consumed_workspace_id UUID REFERENCES workspaces(id),
    consumed_by_user_id UUID REFERENCES users(id),
    consumed_at_unix BIGINT,
    created_by TEXT NOT NULL CHECK (length(trim(created_by)) > 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    FOREIGN KEY (plan_key, catalog_version)
        REFERENCES plan_catalog_versions (plan_key, version),
    CHECK (expires_at_unix > 0),
    CHECK (
        (consumed_workspace_id IS NULL AND consumed_by_user_id IS NULL AND consumed_at_unix IS NULL)
        OR (consumed_workspace_id IS NOT NULL AND consumed_by_user_id IS NOT NULL AND consumed_at_unix IS NOT NULL)
    )
);
CREATE INDEX plan_activation_invites_consumed_workspace_idx
    ON plan_activation_invites (consumed_workspace_id)
    WHERE consumed_workspace_id IS NOT NULL;

REVOKE INSERT, UPDATE, DELETE ON plan_activation_invites FROM fio_app;
GRANT SELECT ON plan_activation_invites TO fio_app;
GRANT UPDATE (consumed_workspace_id, consumed_by_user_id, consumed_at_unix)
    ON plan_activation_invites TO fio_app;
