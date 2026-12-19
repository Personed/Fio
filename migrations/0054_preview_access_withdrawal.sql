CREATE TABLE preview_access_withdrawals (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    idempotency_key TEXT NOT NULL CHECK (length(trim(idempotency_key)) > 0 AND length(idempotency_key) <= 120),
    requested_by_user_id UUID NOT NULL,
    confirmation_version TEXT NOT NULL CHECK (confirmation_version = 'fio-preview-access-withdrawal-v1'),
    reason TEXT NOT NULL CHECK (reason = 'owner_requested_preview_access_withdrawal_test_mode'),
    unrevoked_before INTEGER NOT NULL CHECK (unrevoked_before >= 0),
    already_revoked INTEGER NOT NULL CHECK (already_revoked >= 0),
    revoked_now INTEGER NOT NULL CHECK (revoked_now >= 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, idempotency_key),
    FOREIGN KEY (workspace_id, requested_by_user_id)
        REFERENCES memberships (workspace_id, user_id)
);

CREATE TABLE preview_access_withdrawal_sessions (
    workspace_id UUID NOT NULL,
    withdrawal_id UUID NOT NULL,
    preview_session_id UUID NOT NULL,
    expired_before_withdrawal BOOLEAN NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, withdrawal_id, preview_session_id),
    FOREIGN KEY (workspace_id, withdrawal_id)
        REFERENCES preview_access_withdrawals (workspace_id, id),
    FOREIGN KEY (workspace_id, preview_session_id)
        REFERENCES preview_sessions (workspace_id, id)
);

CREATE OR REPLACE FUNCTION prevent_preview_access_withdrawal_mutation() RETURNS trigger AS $$
BEGIN
    RAISE EXCEPTION 'retiradas de acesso a prévias são imutáveis';
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER preview_access_withdrawals_immutable
    BEFORE UPDATE OR DELETE ON preview_access_withdrawals
    FOR EACH ROW EXECUTE FUNCTION prevent_preview_access_withdrawal_mutation();
CREATE TRIGGER preview_access_withdrawal_sessions_immutable
    BEFORE UPDATE OR DELETE ON preview_access_withdrawal_sessions
    FOR EACH ROW EXECUTE FUNCTION prevent_preview_access_withdrawal_mutation();

CREATE OR REPLACE FUNCTION prevent_preview_session_unrevoke() RETURNS trigger AS $$
BEGIN
    IF OLD.revoked_at_unix IS NOT NULL
       AND (NEW.revoked_at_unix IS NULL OR NEW.revoked_at_unix IS DISTINCT FROM OLD.revoked_at_unix) THEN
        RAISE EXCEPTION 'revogação de sessão de prévia não pode ser desfeita';
    END IF;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER preview_sessions_no_unrevoke
    BEFORE UPDATE OF revoked_at_unix ON preview_sessions
    FOR EACH ROW EXECUTE FUNCTION prevent_preview_session_unrevoke();

ALTER TABLE preview_access_withdrawals ENABLE ROW LEVEL SECURITY;
ALTER TABLE preview_access_withdrawals FORCE ROW LEVEL SECURITY;
CREATE POLICY preview_access_withdrawals_workspace_isolation ON preview_access_withdrawals
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

ALTER TABLE preview_access_withdrawal_sessions ENABLE ROW LEVEL SECURITY;
ALTER TABLE preview_access_withdrawal_sessions FORCE ROW LEVEL SECURITY;
CREATE POLICY preview_access_withdrawal_sessions_workspace_isolation ON preview_access_withdrawal_sessions
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

GRANT SELECT, INSERT ON preview_access_withdrawals TO fio_app;
GRANT SELECT, INSERT ON preview_access_withdrawal_sessions TO fio_app;
