ALTER TABLE tool_executions
    ADD COLUMN project_criterion_key TEXT NULL,
    ADD CONSTRAINT tool_executions_project_criterion_key_check
    CHECK (project_criterion_key IS NULL OR length(trim(project_criterion_key)) BETWEEN 1 AND 120);

CREATE TABLE project_execution_artifact_staging (
    workspace_id UUID NOT NULL,
    execution_id UUID NOT NULL,
    artifact_path TEXT NOT NULL,
    size_bytes INTEGER NOT NULL,
    sha256 TEXT NOT NULL,
    content BYTEA NOT NULL,
    state TEXT NOT NULL DEFAULT 'pending_import',
    import_error TEXT NOT NULL DEFAULT '',
    evidence_object_id UUID,
    created_at_unix BIGINT NOT NULL,
    updated_at_unix BIGINT NOT NULL,
    PRIMARY KEY (workspace_id, execution_id, artifact_path),
    FOREIGN KEY (workspace_id, execution_id)
        REFERENCES tool_executions (workspace_id, id),
    CHECK (length(artifact_path) BETWEEN 1 AND 240),
    CHECK (artifact_path NOT LIKE '/%' AND artifact_path !~ '(^|/)\.\.($|/)'),
    CHECK (size_bytes BETWEEN 0 AND 1048576),
    CHECK (sha256 ~ '^[0-9a-f]{64}$'),
    CHECK (state IN ('pending_import', 'imported', 'rejected')),
    CHECK (
        (state = 'pending_import' AND octet_length(content) BETWEEN 0 AND 1048576)
        OR (state <> 'pending_import' AND octet_length(content) = 0)
    ),
    CHECK (state = 'pending_import' OR import_error <> '' OR evidence_object_id IS NOT NULL)
);

CREATE INDEX project_execution_artifact_staging_state_idx
    ON project_execution_artifact_staging (workspace_id, state, updated_at_unix);

ALTER TABLE project_execution_artifact_staging ENABLE ROW LEVEL SECURITY;
ALTER TABLE project_execution_artifact_staging FORCE ROW LEVEL SECURITY;
CREATE POLICY project_execution_artifact_staging_workspace_isolation ON project_execution_artifact_staging
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));
