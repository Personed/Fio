ALTER TABLE tool_policy_audit DROP CONSTRAINT tool_policy_audit_phase_check;
ALTER TABLE tool_policy_audit
    ADD CONSTRAINT tool_policy_audit_phase_check
    CHECK (phase IN ('admission', 'preparation', 'execution'));

CREATE TABLE project_execution_package_sources (
    workspace_id UUID NOT NULL,
    execution_id UUID NOT NULL,
    package_format TEXT NOT NULL CHECK (package_format IN ('executable', 'tar_static', 'node22_script')),
    entry_name TEXT NOT NULL CHECK (length(trim(entry_name)) > 0),
    command_args JSONB NOT NULL DEFAULT '[]'::jsonb,
    commands JSONB NOT NULL,
    dependencies JSONB NOT NULL DEFAULT '[]'::jsonb,
    source_kind TEXT NOT NULL CHECK (source_kind = 'github_repository_archive'),
    installation_external_id TEXT NOT NULL CHECK (length(trim(installation_external_id)) > 0),
    repository_full_name TEXT NOT NULL CHECK (
        length(repository_full_name) > 2
        AND repository_full_name !~ '[[:space:]]'
        AND length(repository_full_name) - length(replace(repository_full_name, '/', '')) = 1
        AND NOT repository_full_name LIKE '/%'
        AND NOT repository_full_name LIKE '%/'
    ),
    revision TEXT NOT NULL CHECK (revision ~ '^[0-9a-f]{40}$'),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, execution_id),
    FOREIGN KEY (workspace_id, execution_id)
        REFERENCES tool_executions (workspace_id, id),
    CHECK (jsonb_typeof(command_args) = 'array'),
    CHECK (jsonb_typeof(commands) = 'array' AND jsonb_array_length(commands) BETWEEN 1 AND 4),
    CHECK (jsonb_typeof(dependencies) = 'array' AND jsonb_array_length(dependencies) <= 8)
);

CREATE FUNCTION prevent_project_execution_package_source_mutation() RETURNS trigger AS $$
BEGIN
    RAISE EXCEPTION 'fonte de pacote de execução é imutável; crie nova intenção idempotente';
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER project_execution_package_sources_no_mutation
    BEFORE UPDATE OR DELETE ON project_execution_package_sources
    FOR EACH ROW EXECUTE FUNCTION prevent_project_execution_package_source_mutation();

ALTER TABLE project_execution_package_sources ENABLE ROW LEVEL SECURITY;
ALTER TABLE project_execution_package_sources FORCE ROW LEVEL SECURITY;
CREATE POLICY project_execution_package_sources_workspace_isolation ON project_execution_package_sources
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));
