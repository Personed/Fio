CREATE TABLE inbox_events (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    source TEXT NOT NULL CHECK (length(trim(source)) > 0),
    source_delivery_id TEXT NOT NULL CHECK (length(trim(source_delivery_id)) > 0),
    event_type TEXT NOT NULL CHECK (length(trim(event_type)) > 0),
    payload JSONB NOT NULL,
    received_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, source, source_delivery_id)
);

CREATE TABLE jobs (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    kind TEXT NOT NULL CHECK (length(trim(kind)) > 0),
    dedupe_key TEXT NOT NULL CHECK (length(trim(dedupe_key)) > 0),
    payload JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, kind, dedupe_key)
);

CREATE TABLE job_queue_index (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('pending', 'running', 'done', 'dead', 'cancelled')),
    priority INTEGER NOT NULL DEFAULT 100,
    run_at_unix BIGINT NOT NULL,
    lease_owner TEXT,
    lease_generation INTEGER NOT NULL DEFAULT 0 CHECK (lease_generation >= 0),
    lease_expires_at_unix BIGINT,
    attempts INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    max_attempts INTEGER NOT NULL DEFAULT 3 CHECK (max_attempts > 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id, id) REFERENCES jobs (workspace_id, id) ON DELETE CASCADE,
    CHECK (state <> 'running' OR (lease_owner IS NOT NULL AND lease_expires_at_unix IS NOT NULL))
);
CREATE INDEX job_queue_claim_idx
    ON job_queue_index (state, run_at_unix, priority)
    WHERE state = 'pending';
CREATE INDEX job_queue_lease_idx
    ON job_queue_index (state, lease_expires_at_unix)
    WHERE state = 'running';

CREATE TABLE work_transitions (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    inbox_event_id UUID,
    job_id UUID NOT NULL,
    from_state TEXT,
    to_state TEXT NOT NULL,
    reason TEXT NOT NULL DEFAULT '',
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id, inbox_event_id)
        REFERENCES inbox_events (workspace_id, id),
    FOREIGN KEY (workspace_id, job_id)
        REFERENCES jobs (workspace_id, id)
);
CREATE INDEX work_transitions_job_idx
    ON work_transitions (workspace_id, job_id, created_at);

CREATE TABLE outbox_messages (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    channel TEXT NOT NULL CHECK (length(trim(channel)) > 0),
    destination TEXT NOT NULL CHECK (length(trim(destination)) > 0),
    transport_dedupe_key TEXT NOT NULL CHECK (length(trim(transport_dedupe_key)) > 0),
    business_effect_key TEXT CHECK (business_effect_key IS NULL OR length(trim(business_effect_key)) > 0),
    payload JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, channel, transport_dedupe_key)
);
CREATE UNIQUE INDEX outbox_business_effect_unique
    ON outbox_messages (workspace_id, business_effect_key)
    WHERE business_effect_key IS NOT NULL;

CREATE TABLE outbox_queue_index (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('pending', 'running', 'sent', 'failed', 'uncertain', 'cancelled')),
    remote_id TEXT,
    run_at_unix BIGINT NOT NULL,
    lease_owner TEXT,
    lease_generation INTEGER NOT NULL DEFAULT 0 CHECK (lease_generation >= 0),
    lease_expires_at_unix BIGINT,
    attempts INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    max_attempts INTEGER NOT NULL DEFAULT 3 CHECK (max_attempts > 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id, id) REFERENCES outbox_messages (workspace_id, id) ON DELETE CASCADE,
    CHECK (state <> 'running' OR (lease_owner IS NOT NULL AND lease_expires_at_unix IS NOT NULL))
);
CREATE INDEX outbox_queue_claim_idx
    ON outbox_queue_index (state, run_at_unix)
    WHERE state = 'pending';
CREATE INDEX outbox_remote_idx
    ON outbox_queue_index (remote_id)
    WHERE remote_id IS NOT NULL;

CREATE TABLE outbox_receipts (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    outbox_id UUID NOT NULL,
    provider TEXT NOT NULL,
    provider_receipt_id TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('sent', 'delivered', 'read', 'failed', 'uncertain')),
    payload JSONB NOT NULL DEFAULT '{}'::jsonb,
    received_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (provider, provider_receipt_id),
    FOREIGN KEY (workspace_id, outbox_id)
        REFERENCES outbox_messages (workspace_id, id)
);

ALTER TABLE inbox_events ENABLE ROW LEVEL SECURITY;
ALTER TABLE inbox_events FORCE ROW LEVEL SECURITY;
CREATE POLICY inbox_events_workspace_isolation ON inbox_events
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

ALTER TABLE jobs ENABLE ROW LEVEL SECURITY;
ALTER TABLE jobs FORCE ROW LEVEL SECURITY;
CREATE POLICY jobs_workspace_isolation ON jobs
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

ALTER TABLE work_transitions ENABLE ROW LEVEL SECURITY;
ALTER TABLE work_transitions FORCE ROW LEVEL SECURITY;
CREATE POLICY work_transitions_workspace_isolation ON work_transitions
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

ALTER TABLE outbox_messages ENABLE ROW LEVEL SECURITY;
ALTER TABLE outbox_messages FORCE ROW LEVEL SECURITY;
CREATE POLICY outbox_messages_workspace_isolation ON outbox_messages
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

ALTER TABLE outbox_receipts ENABLE ROW LEVEL SECURITY;
ALTER TABLE outbox_receipts FORCE ROW LEVEL SECURITY;
CREATE POLICY outbox_receipts_workspace_isolation ON outbox_receipts
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

COMMENT ON TABLE job_queue_index IS
    'Índice global mínimo de aquisição de trabalho, sem payload ou conteúdo de negócio. O detalhe permanece sob RLS em jobs.';
COMMENT ON TABLE outbox_queue_index IS
    'Índice global mínimo de envio, sem destino, payload ou conteúdo. O detalhe permanece sob RLS em outbox_messages.';

GRANT SELECT, INSERT, UPDATE, DELETE ON job_queue_index, outbox_queue_index TO fio_app;
GRANT SELECT, INSERT, UPDATE, DELETE ON inbox_events, jobs, work_transitions, outbox_messages, outbox_receipts TO fio_app;
REVOKE ALL PRIVILEGES ON _sqlx_migrations FROM fio_app;
