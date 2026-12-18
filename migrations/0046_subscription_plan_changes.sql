CREATE TABLE billing_subscription_plan_changes (
    workspace_id UUID NOT NULL REFERENCES workspaces(id),
    id UUID NOT NULL,
    billing_subscription_id UUID NOT NULL,
    billing_customer_id UUID NOT NULL,
    provider TEXT NOT NULL CHECK (provider IN ('test-local')),
    provider_subscription_id TEXT NOT NULL CHECK (length(trim(provider_subscription_id)) > 0),
    idempotency_key TEXT NOT NULL CHECK (length(trim(idempotency_key)) > 0 AND length(idempotency_key) <= 120),
    from_plan_key TEXT NOT NULL,
    from_catalog_version INTEGER NOT NULL,
    to_plan_key TEXT NOT NULL,
    to_catalog_version INTEGER NOT NULL,
    from_amount_minor BIGINT NOT NULL CHECK (from_amount_minor >= 0),
    to_amount_minor BIGINT NOT NULL CHECK (to_amount_minor >= 0),
    currency CHAR(3) NOT NULL,
    periodicity TEXT NOT NULL CHECK (periodicity IN ('monthly', 'fixed')),
    effective_period_start DATE NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('scheduled', 'cancelled', 'applied')),
    requested_by_user_id UUID NOT NULL REFERENCES users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    cancelled_at TIMESTAMPTZ,
    cancelled_by_user_id UUID REFERENCES users(id),
    cancel_reason TEXT,
    applied_at TIMESTAMPTZ,
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, idempotency_key),
    FOREIGN KEY (workspace_id, billing_subscription_id)
        REFERENCES billing_subscriptions (workspace_id, id),
    FOREIGN KEY (workspace_id, billing_customer_id)
        REFERENCES billing_customers (workspace_id, id),
    FOREIGN KEY (from_plan_key, from_catalog_version)
        REFERENCES plan_catalog_versions (plan_key, version),
    FOREIGN KEY (to_plan_key, to_catalog_version)
        REFERENCES plan_catalog_versions (plan_key, version),
    CHECK (from_plan_key <> to_plan_key OR from_catalog_version <> to_catalog_version),
    CHECK (
        (status = 'scheduled' AND cancelled_at IS NULL AND cancelled_by_user_id IS NULL AND cancel_reason IS NULL AND applied_at IS NULL)
        OR (status = 'cancelled' AND cancelled_at IS NOT NULL AND cancelled_by_user_id IS NOT NULL AND cancel_reason IS NOT NULL AND applied_at IS NULL)
        OR (status = 'applied' AND cancelled_at IS NULL AND cancelled_by_user_id IS NULL AND cancel_reason IS NULL AND applied_at IS NOT NULL)
    )
);

CREATE UNIQUE INDEX billing_plan_change_one_scheduled_idx
    ON billing_subscription_plan_changes (workspace_id, billing_subscription_id)
    WHERE status = 'scheduled';

ALTER TABLE billing_subscription_plan_changes ENABLE ROW LEVEL SECURITY;
ALTER TABLE billing_subscription_plan_changes FORCE ROW LEVEL SECURITY;
CREATE POLICY billing_plan_changes_workspace_isolation ON billing_subscription_plan_changes
    USING (workspace_id = current_setting('app.workspace_id', true)::uuid)
    WITH CHECK (workspace_id = current_setting('app.workspace_id', true)::uuid);

CREATE FUNCTION prevent_billing_plan_change_mutation() RETURNS trigger AS $$
BEGIN
    IF NEW.workspace_id IS DISTINCT FROM OLD.workspace_id
       OR NEW.id IS DISTINCT FROM OLD.id
       OR NEW.billing_subscription_id IS DISTINCT FROM OLD.billing_subscription_id
       OR NEW.billing_customer_id IS DISTINCT FROM OLD.billing_customer_id
       OR NEW.provider IS DISTINCT FROM OLD.provider
       OR NEW.provider_subscription_id IS DISTINCT FROM OLD.provider_subscription_id
       OR NEW.idempotency_key IS DISTINCT FROM OLD.idempotency_key
       OR NEW.from_plan_key IS DISTINCT FROM OLD.from_plan_key
       OR NEW.from_catalog_version IS DISTINCT FROM OLD.from_catalog_version
       OR NEW.to_plan_key IS DISTINCT FROM OLD.to_plan_key
       OR NEW.to_catalog_version IS DISTINCT FROM OLD.to_catalog_version
       OR NEW.from_amount_minor IS DISTINCT FROM OLD.from_amount_minor
       OR NEW.to_amount_minor IS DISTINCT FROM OLD.to_amount_minor
       OR NEW.currency IS DISTINCT FROM OLD.currency
       OR NEW.periodicity IS DISTINCT FROM OLD.periodicity
       OR NEW.effective_period_start IS DISTINCT FROM OLD.effective_period_start
       OR NEW.requested_by_user_id IS DISTINCT FROM OLD.requested_by_user_id
       OR NEW.created_at IS DISTINCT FROM OLD.created_at THEN
        RAISE EXCEPTION 'termos da mudança de plano são imutáveis';
    END IF;
    IF OLD.status <> 'scheduled'
       AND (NEW.status IS DISTINCT FROM OLD.status
            OR NEW.cancelled_at IS DISTINCT FROM OLD.cancelled_at
            OR NEW.cancelled_by_user_id IS DISTINCT FROM OLD.cancelled_by_user_id
            OR NEW.cancel_reason IS DISTINCT FROM OLD.cancel_reason
            OR NEW.applied_at IS DISTINCT FROM OLD.applied_at
            OR NEW.updated_at IS DISTINCT FROM OLD.updated_at) THEN
        RAISE EXCEPTION 'mudança de plano terminal é imutável';
    END IF;
    IF OLD.status = 'scheduled'
       AND NEW.status <> OLD.status
       AND NEW.status NOT IN ('cancelled', 'applied') THEN
        RAISE EXCEPTION 'transição de mudança de plano não permitida';
    END IF;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER billing_plan_changes_controlled_mutation
    BEFORE UPDATE ON billing_subscription_plan_changes
    FOR EACH ROW EXECUTE FUNCTION prevent_billing_plan_change_mutation();

REVOKE DELETE ON billing_subscription_plan_changes FROM fio_app;

CREATE OR REPLACE FUNCTION prevent_billing_subscription_terms_mutation() RETURNS trigger AS $$
DECLARE
    audited_plan_change BOOLEAN := false;
BEGIN
    IF NEW.workspace_id IS DISTINCT FROM OLD.workspace_id
       OR NEW.id IS DISTINCT FROM OLD.id
       OR NEW.billing_customer_id IS DISTINCT FROM OLD.billing_customer_id
       OR NEW.provider IS DISTINCT FROM OLD.provider
       OR NEW.provider_subscription_id IS DISTINCT FROM OLD.provider_subscription_id
       OR NEW.created_checkout_session_id IS DISTINCT FROM OLD.created_checkout_session_id
       OR NEW.created_at IS DISTINCT FROM OLD.created_at THEN
        RAISE EXCEPTION 'identidade da assinatura é imutável';
    END IF;
    IF NEW.status IS DISTINCT FROM OLD.status
       AND NOT (
           (OLD.status = 'active' AND NEW.status IN ('past_due', 'cancelled'))
           OR (OLD.status = 'past_due' AND NEW.status IN ('active', 'cancelled'))
       ) THEN
        RAISE EXCEPTION 'transição de estado da assinatura não permitida: % -> %', OLD.status, NEW.status;
    END IF;
    IF OLD.cancel_requested_at IS NOT NULL
       AND (NEW.cancel_requested_at IS DISTINCT FROM OLD.cancel_requested_at
            OR NEW.cancel_requested_by_user_id IS DISTINCT FROM OLD.cancel_requested_by_user_id
            OR NEW.cancellation_reason IS DISTINCT FROM OLD.cancellation_reason
            OR NEW.cancel_effective_date IS DISTINCT FROM OLD.cancel_effective_date) THEN
        RAISE EXCEPTION 'auditoria de cancelamento da assinatura é imutável';
    END IF;
    IF NEW.plan_key IS DISTINCT FROM OLD.plan_key
       OR NEW.catalog_version IS DISTINCT FROM OLD.catalog_version
       OR NEW.amount_minor IS DISTINCT FROM OLD.amount_minor
       OR NEW.currency IS DISTINCT FROM OLD.currency
       OR NEW.periodicity IS DISTINCT FROM OLD.periodicity THEN
        SELECT EXISTS(
            SELECT 1
            FROM billing_subscription_plan_changes pc
            WHERE pc.workspace_id = NEW.workspace_id
              AND pc.billing_subscription_id = NEW.id
              AND pc.status = 'applied'
              AND pc.to_plan_key = NEW.plan_key
              AND pc.to_catalog_version = NEW.catalog_version
              AND pc.to_amount_minor = NEW.amount_minor
              AND pc.currency = NEW.currency
              AND pc.periodicity = NEW.periodicity
        ) INTO audited_plan_change;
        IF NOT audited_plan_change THEN
            RAISE EXCEPTION 'termos da assinatura são imutáveis fora de mudança de plano aplicada';
        END IF;
    END IF;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;
