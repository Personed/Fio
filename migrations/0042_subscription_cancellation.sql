ALTER TABLE billing_subscriptions
    ADD COLUMN cancel_requested_at TIMESTAMPTZ,
    ADD COLUMN cancel_requested_by_user_id UUID REFERENCES users(id),
    ADD COLUMN cancellation_reason TEXT,
    ADD COLUMN cancel_effective_date DATE;

ALTER TABLE billing_subscriptions
    ADD CONSTRAINT billing_subscription_cancellation_reason_check
    CHECK (cancellation_reason IS NULL OR (length(trim(cancellation_reason)) > 0 AND length(cancellation_reason) <= 240));

ALTER TABLE billing_subscriptions
    ADD CONSTRAINT billing_subscription_cancellation_audit_check
    CHECK (
        (status = 'cancelled' AND cancel_requested_at IS NOT NULL AND cancel_requested_by_user_id IS NOT NULL
         AND cancellation_reason IS NOT NULL AND cancel_effective_date IS NOT NULL)
        OR (status <> 'cancelled' AND cancel_requested_at IS NULL AND cancel_requested_by_user_id IS NULL
            AND cancellation_reason IS NULL AND cancel_effective_date IS NULL)
    );

CREATE OR REPLACE FUNCTION prevent_billing_subscription_terms_mutation() RETURNS trigger AS $$
BEGIN
    IF NEW.workspace_id IS DISTINCT FROM OLD.workspace_id
       OR NEW.id IS DISTINCT FROM OLD.id
       OR NEW.billing_customer_id IS DISTINCT FROM OLD.billing_customer_id
       OR NEW.provider IS DISTINCT FROM OLD.provider
       OR NEW.provider_subscription_id IS DISTINCT FROM OLD.provider_subscription_id
       OR NEW.plan_key IS DISTINCT FROM OLD.plan_key
       OR NEW.catalog_version IS DISTINCT FROM OLD.catalog_version
       OR NEW.amount_minor IS DISTINCT FROM OLD.amount_minor
       OR NEW.currency IS DISTINCT FROM OLD.currency
       OR NEW.periodicity IS DISTINCT FROM OLD.periodicity
       OR NEW.created_checkout_session_id IS DISTINCT FROM OLD.created_checkout_session_id
       OR NEW.created_at IS DISTINCT FROM OLD.created_at THEN
        RAISE EXCEPTION 'termos da assinatura são imutáveis; crie nova assinatura ou ajuste auditado';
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
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;
