CREATE TABLE executor_nodes (
    node_id TEXT PRIMARY KEY CHECK (
        length(node_id) BETWEEN 1 AND 128
        AND node_id ~ '^[A-Za-z0-9][A-Za-z0-9._-]*$'
    ),
    contract_version INTEGER NOT NULL CHECK (contract_version = 3),
    slots INTEGER NOT NULL CHECK (slots BETWEEN 1 AND 16),
    kernel_digest TEXT NOT NULL CHECK (kernel_digest ~ '^[0-9a-f]{64}$'),
    project_rootfs_digest TEXT NOT NULL CHECK (project_rootfs_digest ~ '^[0-9a-f]{64}$'),
    firecracker_version TEXT NOT NULL CHECK (length(firecracker_version) BETWEEN 1 AND 128),
    jailer_version TEXT NOT NULL CHECK (length(jailer_version) BETWEEN 1 AND 128),
    inventory JSONB NOT NULL,
    first_seen_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_seen_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (jsonb_typeof(inventory) = 'object')
);

CREATE INDEX executor_nodes_last_seen_idx ON executor_nodes (last_seen_at);

CREATE TABLE executor_project_leases (
    workspace_id UUID NOT NULL,
    job_id UUID NOT NULL,
    lease_generation INTEGER NOT NULL CHECK (lease_generation > 0),
    node_id TEXT NOT NULL REFERENCES executor_nodes(node_id),
    execution_id UUID NOT NULL,
    start_snapshot JSONB NOT NULL,
    work_request JSONB NOT NULL,
    credential_digest TEXT NOT NULL CHECK (credential_digest ~ '^[0-9a-f]{64}$'),
    credential_expires_at_unix BIGINT NOT NULL CHECK (credential_expires_at_unix > 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, job_id, lease_generation),
    FOREIGN KEY (workspace_id, execution_id)
        REFERENCES tool_executions (workspace_id, id),
    CHECK (jsonb_typeof(start_snapshot) = 'object'),
    CHECK (jsonb_typeof(work_request) = 'object')
);

CREATE FUNCTION prevent_executor_project_lease_mutation() RETURNS trigger AS $$
BEGIN
    RAISE EXCEPTION 'lease de executor é imutável; use nova geração de lease';
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER executor_project_leases_no_mutation
    BEFORE UPDATE OR DELETE ON executor_project_leases
    FOR EACH ROW EXECUTE FUNCTION prevent_executor_project_lease_mutation();

ALTER TABLE executor_project_leases ENABLE ROW LEVEL SECURITY;
ALTER TABLE executor_project_leases FORCE ROW LEVEL SECURITY;
CREATE POLICY executor_project_leases_workspace_isolation ON executor_project_leases
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));
