CREATE TABLE evidence_manifests (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    goal_id UUID NOT NULL,
    criterion_key TEXT NOT NULL,
    repositories JSONB NOT NULL,
    base_revision TEXT NOT NULL,
    tree_revision TEXT NOT NULL,
    environment TEXT NOT NULL,
    environment_details JSONB NOT NULL DEFAULT '{}'::jsonb,
    test_name TEXT NOT NULL,
    test_digest TEXT NOT NULL,
    test_result TEXT NOT NULL,
    output_summary TEXT NOT NULL,
    origin TEXT NOT NULL,
    clock_source TEXT NOT NULL,
    retention_days INTEGER NOT NULL,
    assertions JSONB NOT NULL,
    sanitization_report JSONB NOT NULL DEFAULT '{}'::jsonb,
    status TEXT NOT NULL DEFAULT 'active',
    idempotency_key TEXT NOT NULL,
    request_hash TEXT NOT NULL,
    created_by UUID NOT NULL,
    created_at_unix BIGINT NOT NULL,
    updated_at_unix BIGINT NOT NULL,
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id, goal_id) REFERENCES goals (workspace_id, id),
    UNIQUE (workspace_id, idempotency_key),
    CHECK (test_result IN ('passed','failed','blocked')),
    CHECK (origin IN ('unit','integration','browser','kvm','ci','manual')),
    CHECK (status IN ('active','superseded','expired','deleted')),
    CHECK (retention_days BETWEEN 1 AND 365),
    CHECK (jsonb_typeof(repositories) = 'array' AND jsonb_array_length(repositories) BETWEEN 1 AND 8),
    CHECK (jsonb_typeof(assertions) = 'array')
);
CREATE INDEX evidence_manifests_goal_idx
    ON evidence_manifests (workspace_id, goal_id, criterion_key, created_at_unix);

ALTER TABLE evidence_manifests ENABLE ROW LEVEL SECURITY;
ALTER TABLE evidence_manifests FORCE ROW LEVEL SECURITY;
CREATE POLICY evidence_manifests_workspace_isolation ON evidence_manifests
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

CREATE TABLE evidence_objects (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    manifest_id UUID NOT NULL,
    object_kind TEXT NOT NULL,
    artifact_format TEXT NOT NULL,
    file_name TEXT NOT NULL,
    media_type TEXT NOT NULL,
    size_bytes INTEGER NOT NULL,
    sha256 TEXT NOT NULL,
    storage_key TEXT NOT NULL,
    state TEXT NOT NULL DEFAULT 'pending',
    sanitization_status TEXT NOT NULL,
    sanitization_report JSONB NOT NULL DEFAULT '{}'::jsonb,
    idempotency_key TEXT NOT NULL,
    request_hash TEXT NOT NULL,
    created_by UUID NOT NULL,
    created_at_unix BIGINT NOT NULL,
    expires_at_unix BIGINT NOT NULL,
    deleted_at_unix BIGINT,
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id, manifest_id) REFERENCES evidence_manifests (workspace_id, id),
    UNIQUE (workspace_id, idempotency_key),
    CHECK (object_kind IN ('technical_original','client_media')),
    CHECK (artifact_format IN ('text','json','image','video')),
    CHECK (state IN ('pending','active','quarantined','expired','deleted')),
    CHECK (sanitization_status IN ('passed','redacted','restricted_original')),
    CHECK (size_bytes BETWEEN 1 AND 2097152),
    CHECK (sha256 ~ '^[0-9a-f]{64}$')
);
CREATE INDEX evidence_objects_manifest_idx
    ON evidence_objects (workspace_id, manifest_id, created_at_unix);
CREATE INDEX evidence_objects_expiry_idx
    ON evidence_objects (workspace_id, expires_at_unix)
    WHERE state = 'active';

ALTER TABLE evidence_objects ENABLE ROW LEVEL SECURITY;
ALTER TABLE evidence_objects FORCE ROW LEVEL SECURITY;
CREATE POLICY evidence_objects_workspace_isolation ON evidence_objects
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

CREATE TABLE evidence_links (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    object_id UUID NOT NULL,
    token_hash TEXT NOT NULL,
    created_by UUID NOT NULL,
    created_at_unix BIGINT NOT NULL,
    expires_at_unix BIGINT NOT NULL,
    revoked_at_unix BIGINT,
    last_accessed_at_unix BIGINT,
    access_count INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id, object_id) REFERENCES evidence_objects (workspace_id, id),
    UNIQUE (workspace_id, token_hash),
    CHECK (token_hash ~ '^[0-9a-f]{64}$')
);
CREATE INDEX evidence_links_object_idx
    ON evidence_links (workspace_id, object_id, created_at_unix);

ALTER TABLE evidence_links ENABLE ROW LEVEL SECURITY;
ALTER TABLE evidence_links FORCE ROW LEVEL SECURITY;
CREATE POLICY evidence_links_workspace_isolation ON evidence_links
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));
