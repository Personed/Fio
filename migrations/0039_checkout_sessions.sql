CREATE TABLE billing_test_prices (
    provider_price_id TEXT PRIMARY KEY,
    amount_minor BIGINT NOT NULL CHECK (amount_minor >= 0),
    currency CHAR(3) NOT NULL,
    active BOOLEAN NOT NULL DEFAULT true
);
INSERT INTO billing_test_prices (provider_price_id, amount_minor, currency, active) VALUES
    ('test_trial_v1', 0, 'USD', true),
    ('test_solo_v1', 2900, 'USD', true),
    ('test_pro_v1', 9900, 'USD', true);

CREATE TABLE checkout_sessions (
    workspace_id UUID NOT NULL REFERENCES workspaces(id),
    id UUID NOT NULL,
    billing_customer_id UUID NOT NULL,
    idempotency_key TEXT NOT NULL CHECK (length(trim(idempotency_key)) > 0 AND length(idempotency_key) <= 120),
    provider TEXT NOT NULL CHECK (provider IN ('test-local')),
    provider_session_id TEXT NOT NULL CHECK (length(trim(provider_session_id)) > 0),
    plan_key TEXT NOT NULL,
    catalog_version INTEGER NOT NULL,
    amount_minor BIGINT NOT NULL CHECK (amount_minor >= 0),
    currency CHAR(3) NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('created', 'returned', 'expired', 'cancelled', 'completed')),
    created_by_user_id UUID NOT NULL REFERENCES users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at TIMESTAMPTZ NOT NULL DEFAULT (now() + interval '1 hour'),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, idempotency_key),
    UNIQUE (provider, provider_session_id),
    FOREIGN KEY (workspace_id, billing_customer_id)
        REFERENCES billing_customers (workspace_id, id),
    FOREIGN KEY (plan_key, catalog_version)
        REFERENCES plan_catalog_versions (plan_key, version)
);
CREATE INDEX checkout_sessions_workspace_status_idx
    ON checkout_sessions (workspace_id, status, created_at DESC);

ALTER TABLE checkout_sessions ENABLE ROW LEVEL SECURITY;
ALTER TABLE checkout_sessions FORCE ROW LEVEL SECURITY;
CREATE POLICY checkout_sessions_isolation ON checkout_sessions
    USING (workspace_id = current_setting('app.workspace_id', true)::uuid)
    WITH CHECK (workspace_id = current_setting('app.workspace_id', true)::uuid);

REVOKE INSERT, UPDATE, DELETE ON billing_test_prices FROM fio_app;
GRANT SELECT ON billing_test_prices TO fio_app;

CREATE OR REPLACE FUNCTION fio_checkout_session_immutable()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    IF NEW.status IS DISTINCT FROM OLD.status
       AND NOT (
           (OLD.status = 'created' AND NEW.status IN ('returned', 'expired', 'cancelled', 'completed'))
           OR (OLD.status = 'returned' AND NEW.status IN ('expired', 'cancelled', 'completed'))
       ) THEN
        RAISE EXCEPTION 'transição de estado de checkout não permitida: % -> %', OLD.status, NEW.status;
    END IF;
    IF NEW.workspace_id IS DISTINCT FROM OLD.workspace_id
       OR NEW.id IS DISTINCT FROM OLD.id
       OR NEW.billing_customer_id IS DISTINCT FROM OLD.billing_customer_id
       OR NEW.idempotency_key IS DISTINCT FROM OLD.idempotency_key
       OR NEW.provider IS DISTINCT FROM OLD.provider
       OR NEW.provider_session_id IS DISTINCT FROM OLD.provider_session_id
       OR NEW.plan_key IS DISTINCT FROM OLD.plan_key
       OR NEW.catalog_version IS DISTINCT FROM OLD.catalog_version
       OR NEW.amount_minor IS DISTINCT FROM OLD.amount_minor
       OR NEW.currency IS DISTINCT FROM OLD.currency
       OR NEW.created_by_user_id IS DISTINCT FROM OLD.created_by_user_id
       OR NEW.created_at IS DISTINCT FROM OLD.created_at
       OR NEW.expires_at IS DISTINCT FROM OLD.expires_at THEN
        RAISE EXCEPTION 'termos da sessão de checkout são imutáveis';
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER checkout_sessions_immutable
    BEFORE UPDATE ON checkout_sessions
    FOR EACH ROW EXECUTE FUNCTION fio_checkout_session_immutable();
