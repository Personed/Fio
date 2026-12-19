ALTER TABLE tool_executions DROP CONSTRAINT tool_executions_status_check;
ALTER TABLE tool_executions
    ADD CONSTRAINT tool_executions_status_check
    CHECK (status IN ('admitting', 'queued', 'running', 'waiting_executor', 'completed', 'failed', 'uncertain', 'denied', 'cancelled'));

CREATE TABLE project_execution_packages (
    workspace_id UUID NOT NULL,
    execution_id UUID NOT NULL,
    package_format TEXT NOT NULL CHECK (package_format IN ('executable', 'tar_static', 'node22_script')),
    entry_name TEXT NOT NULL CHECK (length(trim(entry_name)) > 0),
    command_args JSONB NOT NULL DEFAULT '[]'::jsonb,
    package BYTEA NOT NULL CHECK (octet_length(package) > 0 AND octet_length(package) <= 1048576),
    package_digest TEXT NOT NULL CHECK (package_digest ~ '^[0-9a-f]{64}$'),
    source_manifest JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, execution_id),
    FOREIGN KEY (workspace_id, execution_id)
        REFERENCES tool_executions (workspace_id, id)
);


CREATE FUNCTION prevent_project_execution_package_mutation() RETURNS trigger AS $$
BEGIN
    RAISE EXCEPTION 'pacote de execução é imutável; crie nova intenção idempotente';
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER project_execution_packages_no_mutation
    BEFORE UPDATE OR DELETE ON project_execution_packages
    FOR EACH ROW EXECUTE FUNCTION prevent_project_execution_package_mutation();

ALTER TABLE project_execution_packages ENABLE ROW LEVEL SECURITY;
ALTER TABLE project_execution_packages FORCE ROW LEVEL SECURITY;
CREATE POLICY project_execution_packages_workspace_isolation ON project_execution_packages
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

CREATE INDEX tool_executions_project_running_idx
    ON tool_executions (workspace_id, status)
    WHERE tool_key = 'project.test_run' AND status IN ('queued', 'running');
