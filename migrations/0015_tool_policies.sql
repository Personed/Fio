CREATE TABLE tool_registry (
    key TEXT PRIMARY KEY,
    capability TEXT NOT NULL CHECK (capability IN ('read', 'transcribe', 'test', 'propose_pr', 'request_review', 'create_preview', 'send_message', 'merge', 'publish')),
    destination TEXT NOT NULL,
    effect TEXT NOT NULL,
    operation_kind TEXT NOT NULL CHECK (operation_kind IN ('transcription','paid_review','microvm','media','message','model','other')),
    estimated_cost_amount BIGINT NOT NULL DEFAULT 0 CHECK (estimated_cost_amount >= 0),
    currency CHAR(3) NOT NULL DEFAULT 'USD',
    required_scope JSONB NOT NULL,
    pilot_allowed BOOLEAN NOT NULL DEFAULT true,
    enabled BOOLEAN NOT NULL DEFAULT true,
    registry_revision INTEGER NOT NULL CHECK (registry_revision > 0),
    description TEXT NOT NULL DEFAULT ''
);

INSERT INTO tool_registry (
  key, capability, destination, effect, operation_kind, estimated_cost_amount,
  currency, required_scope, pilot_allowed, registry_revision, description
) VALUES
 ('project.read', 'read', 'postgresql', 'ler metadados autorizados do projeto', 'other', 0, 'USD', '["project"]', true, 1, 'leitura mínima oferecida por padrão'),
 ('media.transcribe', 'transcribe', 'executor', 'transcrever mídia autorizada em ambiente isolado', 'transcription', 1, 'USD', '["project","goal","client"]', true, 1, 'capacidade separada de transcrição'),
 ('project.test_run', 'test', 'executor', 'testar árvore autorizada em microVM descartável', 'microvm', 1, 'USD', '["project","goal"]', true, 1, 'execução descartável, nunca no host'),
 ('pr.propose', 'propose_pr', 'github', 'criar branch e rascunho de PR dentro do escopo autorizado', 'other', 0, 'USD', '["project","goal"]', true, 1, 'proposta de PR, não merge'),
 ('review.request', 'request_review', 'coderabbit', 'solicitar revisão independente autorizada', 'paid_review', 1, 'USD', '["project","goal"]', true, 1, 'revisão externa paga'),
 ('preview.create', 'create_preview', 'portal', 'criar prévia externa saneada e revogável', 'other', 0, 'USD', '["project","goal","client"]', true, 1, 'projeção externa'),
 ('message.send', 'send_message', 'whatsapp', 'enviar mensagem autorizada a destinatário verificado', 'message', 1, 'USD', '["project","goal","client"]', true, 1, 'envio externo'),
 ('repo.merge', 'merge', 'github', 'mesclar alteração no repositório', 'other', 0, 'USD', '["project","goal"]', false, 1, 'indisponível no piloto'),
 ('deployment.publish', 'publish', 'deployment', 'publicar ou implantar versão', 'other', 0, 'USD', '["project","goal"]', false, 1, 'indisponível no piloto')
ON CONFLICT (key) DO NOTHING;

CREATE TABLE tool_grants (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    capability TEXT NOT NULL CHECK (capability IN ('read', 'transcribe', 'test', 'propose_pr', 'request_review', 'create_preview', 'send_message', 'merge', 'publish')),
    project_id UUID,
    goal_id UUID,
    client_key TEXT NOT NULL DEFAULT '',
    max_cost_amount BIGINT CHECK (max_cost_amount IS NULL OR max_cost_amount >= 0),
    currency CHAR(3) NOT NULL DEFAULT 'USD',
    uses_allowed INTEGER NOT NULL CHECK (uses_allowed > 0),
    uses_consumed INTEGER NOT NULL DEFAULT 0 CHECK (uses_consumed >= 0),
    valid_from TIMESTAMPTZ NOT NULL DEFAULT now(),
    valid_until TIMESTAMPTZ,
    revoked_at TIMESTAMPTZ,
    revoke_reason TEXT NOT NULL DEFAULT '',
    revision INTEGER NOT NULL CHECK (revision > 0),
    created_by_user_id UUID NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id, project_id) REFERENCES projects (workspace_id, id),
    FOREIGN KEY (workspace_id, goal_id) REFERENCES goals (workspace_id, id),
    CHECK (uses_consumed <= uses_allowed)
);
CREATE INDEX tool_grants_match_idx
    ON tool_grants (workspace_id, capability, project_id, goal_id, client_key, valid_until);

ALTER TABLE tool_grants ENABLE ROW LEVEL SECURITY;
ALTER TABLE tool_grants FORCE ROW LEVEL SECURITY;
CREATE POLICY tool_grants_workspace_isolation ON tool_grants
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

CREATE TABLE tool_policy_audit (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    tool_key TEXT NOT NULL,
    capability TEXT NOT NULL,
    grant_id UUID,
    execution_id UUID,
    project_id UUID,
    goal_id UUID,
    client_key TEXT NOT NULL DEFAULT '',
    phase TEXT NOT NULL CHECK (phase IN ('admission', 'execution')),
    decision TEXT NOT NULL CHECK (decision IN ('allowed', 'denied')),
    deny_reason TEXT NOT NULL DEFAULT '',
    policy_revision INTEGER NOT NULL,
    grant_revision INTEGER,
    reason TEXT NOT NULL DEFAULT '',
    result TEXT NOT NULL DEFAULT '',
    context JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_by_user_id UUID NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id)
);
CREATE INDEX tool_policy_audit_workspace_idx
    ON tool_policy_audit (workspace_id, created_at, id);
CREATE INDEX tool_policy_audit_execution_idx
    ON tool_policy_audit (workspace_id, execution_id, created_at);

ALTER TABLE tool_policy_audit ENABLE ROW LEVEL SECURITY;
ALTER TABLE tool_policy_audit FORCE ROW LEVEL SECURITY;
CREATE POLICY tool_policy_audit_workspace_isolation ON tool_policy_audit
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

CREATE TABLE tool_executions (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    idempotency_key TEXT NOT NULL CHECK (length(trim(idempotency_key)) > 0),
    tool_key TEXT NOT NULL REFERENCES tool_registry (key),
    project_id UUID,
    goal_id UUID,
    client_key TEXT NOT NULL DEFAULT '',
    reservation_key TEXT NOT NULL DEFAULT '',
    grant_id UUID,
    reason TEXT NOT NULL,
    request_hash BYTEA NOT NULL,
    arguments_summary JSONB NOT NULL DEFAULT '{}'::jsonb,
    status TEXT NOT NULL CHECK (status IN ('admitting', 'queued', 'waiting_executor', 'completed', 'denied', 'cancelled')),
    terminal_reason TEXT NOT NULL DEFAULT '',
    result JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_by_user_id UUID NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, created_by_user_id, idempotency_key),
    FOREIGN KEY (workspace_id, project_id) REFERENCES projects (workspace_id, id),
    FOREIGN KEY (workspace_id, goal_id) REFERENCES goals (workspace_id, id),
    FOREIGN KEY (workspace_id, grant_id) REFERENCES tool_grants (workspace_id, id)
);
CREATE INDEX tool_executions_status_idx ON tool_executions (workspace_id, status, created_at);

ALTER TABLE tool_executions ENABLE ROW LEVEL SECURITY;
ALTER TABLE tool_executions FORCE ROW LEVEL SECURITY;
CREATE POLICY tool_executions_workspace_isolation ON tool_executions
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

CREATE UNIQUE INDEX tool_executions_reservation_active_unique
    ON tool_executions (workspace_id, reservation_key)
    WHERE reservation_key <> '' AND status IN ('queued', 'waiting_executor', 'completed');
