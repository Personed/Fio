ALTER TABLE billing_webhook_events
    DROP CONSTRAINT IF EXISTS billing_webhook_events_event_type_check;
ALTER TABLE billing_webhook_events
    ADD CONSTRAINT billing_webhook_events_event_type_check
    CHECK (event_type IN (
        'checkout.completed',
        'subscription.renewed',
        'subscription.payment_failed',
        'subscription.refunded',
        'subscription.closed'
    ));

ALTER TABLE billing_subscriptions
    DROP CONSTRAINT IF EXISTS billing_subscriptions_status_check;
ALTER TABLE billing_subscriptions
    ADD CONSTRAINT billing_subscriptions_status_check
    CHECK (status IN ('active', 'past_due', 'cancelled', 'closed'));

ALTER TABLE billing_subscriptions
    DROP CONSTRAINT IF EXISTS billing_subscription_cancellation_audit_check;
ALTER TABLE billing_subscriptions
    ADD CONSTRAINT billing_subscription_cancellation_audit_check
    CHECK (
        (cancel_requested_at IS NULL AND cancel_requested_by_user_id IS NULL
         AND cancellation_reason IS NULL AND cancel_effective_date IS NULL)
        OR (status IN ('cancelled', 'closed') AND cancel_requested_at IS NOT NULL
            AND cancel_requested_by_user_id IS NOT NULL AND cancellation_reason IS NOT NULL
            AND cancel_effective_date IS NOT NULL)
    );

CREATE TABLE billing_payment_adjustments (
    workspace_id UUID NOT NULL REFERENCES workspaces(id),
    id UUID NOT NULL,
    billing_subscription_id UUID NOT NULL,
    webhook_event_id UUID NOT NULL,
    provider TEXT NOT NULL CHECK (provider IN ('test-local')),
    provider_refund_id TEXT NOT NULL CHECK (length(trim(provider_refund_id)) > 0 AND length(provider_refund_id) <= 120),
    adjustment_kind TEXT NOT NULL CHECK (adjustment_kind IN ('refund')),
    amount_minor BIGINT NOT NULL CHECK (amount_minor > 0),
    currency CHAR(3) NOT NULL,
    period_start DATE NOT NULL,
    reason TEXT NOT NULL CHECK (length(trim(reason)) > 0 AND length(reason) <= 240),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (provider, provider_refund_id),
    FOREIGN KEY (workspace_id, billing_subscription_id)
        REFERENCES billing_subscriptions (workspace_id, id),
    FOREIGN KEY (workspace_id, webhook_event_id)
        REFERENCES billing_webhook_events (workspace_id, id)
);
CREATE INDEX billing_payment_adjustments_subscription_period_idx
    ON billing_payment_adjustments (workspace_id, billing_subscription_id, period_start);

CREATE TABLE billing_subscription_closures (
    workspace_id UUID NOT NULL REFERENCES workspaces(id),
    id UUID NOT NULL,
    billing_subscription_id UUID NOT NULL,
    webhook_event_id UUID NOT NULL,
    provider TEXT NOT NULL CHECK (provider IN ('test-local')),
    provider_subscription_id TEXT NOT NULL,
    effective_date DATE NOT NULL,
    reason TEXT NOT NULL CHECK (length(trim(reason)) > 0 AND length(reason) <= 240),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, billing_subscription_id),
    FOREIGN KEY (workspace_id, billing_subscription_id)
        REFERENCES billing_subscriptions (workspace_id, id),
    FOREIGN KEY (workspace_id, webhook_event_id)
        REFERENCES billing_webhook_events (workspace_id, id)
);

ALTER TABLE billing_payment_adjustments ENABLE ROW LEVEL SECURITY;
ALTER TABLE billing_payment_adjustments FORCE ROW LEVEL SECURITY;
CREATE POLICY billing_payment_adjustments_isolation ON billing_payment_adjustments
    USING (workspace_id = current_setting('app.workspace_id', true)::uuid)
    WITH CHECK (workspace_id = current_setting('app.workspace_id', true)::uuid);

ALTER TABLE billing_subscription_closures ENABLE ROW LEVEL SECURITY;
ALTER TABLE billing_subscription_closures FORCE ROW LEVEL SECURITY;
CREATE POLICY billing_subscription_closures_isolation ON billing_subscription_closures
    USING (workspace_id = current_setting('app.workspace_id', true)::uuid)
    WITH CHECK (workspace_id = current_setting('app.workspace_id', true)::uuid);

REVOKE UPDATE, DELETE ON billing_payment_adjustments FROM fio_app;
REVOKE UPDATE, DELETE ON billing_subscription_closures FROM fio_app;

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
           (OLD.status = 'active' AND NEW.status IN ('past_due', 'cancelled', 'closed'))
           OR (OLD.status = 'past_due' AND NEW.status IN ('active', 'cancelled', 'closed'))
           OR (OLD.status = 'cancelled' AND NEW.status = 'closed')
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
