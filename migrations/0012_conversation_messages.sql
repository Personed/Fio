CREATE TABLE conversation_messages (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    seq BIGINT GENERATED ALWAYS AS IDENTITY,
    user_id UUID NOT NULL,
    idempotency_key TEXT NOT NULL,
    body TEXT NOT NULL CHECK (length(trim(body)) > 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, user_id, idempotency_key)
);
CREATE INDEX conversation_messages_workspace_idx
    ON conversation_messages (workspace_id, created_at, id);

ALTER TABLE conversation_messages ENABLE ROW LEVEL SECURITY;
ALTER TABLE conversation_messages FORCE ROW LEVEL SECURITY;
CREATE POLICY conversation_messages_workspace_isolation ON conversation_messages
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));
