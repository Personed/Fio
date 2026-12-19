CREATE TABLE billing_subscription_cancellation_events (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    billing_subscription_id UUID NOT NULL,
    requested_at TIMESTAMPTZ NOT NULL,
    requested_by_user_id UUID NOT NULL REFERENCES users(id),
    reason TEXT NOT NULL CHECK (length(trim(reason)) > 0 AND length(reason) <= 240),
    effective_date DATE NOT NULL,
    status_before_cancellation TEXT NOT NULL CHECK (status_before_cancellation IN ('active', 'past_due')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, id, billing_subscription_id),
    FOREIGN KEY (workspace_id, billing_subscription_id)
        REFERENCES billing_subscriptions (workspace_id, id)
);
CREATE INDEX billing_cancellation_events_subscription_idx
    ON billing_subscription_cancellation_events (workspace_id, billing_subscription_id, requested_at DESC);

CREATE TABLE billing_subscription_cancellation_reversals (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    billing_subscription_id UUID NOT NULL,
    cancellation_event_id UUID NOT NULL,
    reversed_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    reversed_by_user_id UUID NOT NULL REFERENCES users(id),
    reason TEXT NOT NULL CHECK (length(trim(reason)) > 0 AND length(reason) <= 240),
    confirmation_source TEXT NOT NULL CHECK (confirmation_source = 'test_local_control_plane'),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, cancellation_event_id),
    FOREIGN KEY (workspace_id, billing_subscription_id)
        REFERENCES billing_subscriptions (workspace_id, id),
    FOREIGN KEY (workspace_id, cancellation_event_id, billing_subscription_id)
        REFERENCES billing_subscription_cancellation_events (workspace_id, id, billing_subscription_id)
);
CREATE INDEX billing_cancellation_reversals_subscription_idx
    ON billing_subscription_cancellation_reversals (workspace_id, billing_subscription_id, reversed_at DESC);

CREATE OR REPLACE FUNCTION prevent_billing_cancellation_event_mutation() RETURNS trigger AS $$
BEGIN
    RAISE EXCEPTION 'eventos de cancelamento e reversão são imutáveis';
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER billing_cancellation_events_immutable
BEFORE UPDATE OR DELETE ON billing_subscription_cancellation_events
FOR EACH ROW EXECUTE FUNCTION prevent_billing_cancellation_event_mutation();
CREATE TRIGGER billing_cancellation_reversals_immutable
BEFORE UPDATE OR DELETE ON billing_subscription_cancellation_reversals
FOR EACH ROW EXECUTE FUNCTION prevent_billing_cancellation_event_mutation();

ALTER TABLE billing_subscription_cancellation_events ENABLE ROW LEVEL SECURITY;
ALTER TABLE billing_subscription_cancellation_events FORCE ROW LEVEL SECURITY;
CREATE POLICY billing_cancellation_events_workspace_isolation ON billing_subscription_cancellation_events
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

ALTER TABLE billing_subscription_cancellation_reversals ENABLE ROW LEVEL SECURITY;
ALTER TABLE billing_subscription_cancellation_reversals FORCE ROW LEVEL SECURITY;
CREATE POLICY billing_cancellation_reversals_workspace_isolation ON billing_subscription_cancellation_reversals
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

ALTER TABLE billing_subscriptions
    DROP CONSTRAINT billing_subscription_cancellation_audit_check;
ALTER TABLE billing_subscriptions
    ADD CONSTRAINT billing_subscription_cancellation_audit_check
    CHECK (
        (cancel_requested_at IS NULL AND cancel_requested_by_user_id IS NULL
         AND cancellation_reason IS NULL AND cancel_effective_date IS NULL)
        OR (status IN ('cancelled', 'closed') AND cancel_requested_at IS NOT NULL
            AND cancel_requested_by_user_id IS NOT NULL
            AND cancellation_reason IS NOT NULL AND cancel_effective_date IS NOT NULL)
    );

CREATE OR REPLACE FUNCTION prevent_billing_subscription_terms_mutation() RETURNS trigger AS $$
DECLARE
    audited_plan_change BOOLEAN := false;
    cancellation_event_recorded BOOLEAN := false;
    cancellation_reversal_recorded BOOLEAN := false;
    cancellation_fields_changed BOOLEAN := false;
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

    cancellation_fields_changed :=
        NEW.cancel_requested_at IS DISTINCT FROM OLD.cancel_requested_at
        OR NEW.cancel_requested_by_user_id IS DISTINCT FROM OLD.cancel_requested_by_user_id
        OR NEW.cancellation_reason IS DISTINCT FROM OLD.cancellation_reason
        OR NEW.cancel_effective_date IS DISTINCT FROM OLD.cancel_effective_date;

    IF NEW.status IS DISTINCT FROM OLD.status
       AND NOT (
           (OLD.status = 'active' AND NEW.status IN ('past_due', 'cancelled', 'closed'))
           OR (OLD.status = 'past_due' AND NEW.status IN ('active', 'cancelled', 'closed'))
           OR (OLD.status = 'cancelled' AND NEW.status IN ('active', 'past_due', 'closed'))
       ) THEN
        RAISE EXCEPTION 'transição de estado da assinatura não permitida: % -> %', OLD.status, NEW.status;
    END IF;

    IF cancellation_fields_changed
       AND NOT (
           (OLD.status IN ('active', 'past_due') AND NEW.status = 'cancelled')
           OR (OLD.status = 'cancelled' AND NEW.status IN ('active', 'past_due'))
       ) THEN
        RAISE EXCEPTION 'projeção de cancelamento só muda com evento auditado de cancelamento ou reversão';
    END IF;

    IF OLD.status IN ('active', 'past_due') AND NEW.status = 'cancelled' THEN
        IF NEW.cancel_requested_at IS NULL
           OR NEW.cancel_requested_by_user_id IS NULL
           OR NEW.cancellation_reason IS NULL
           OR NEW.cancel_effective_date IS NULL THEN
            RAISE EXCEPTION 'cancelamento exige projeção completa';
        END IF;
        SELECT EXISTS(
            SELECT 1
            FROM billing_subscription_cancellation_events event
            WHERE event.workspace_id = NEW.workspace_id
              AND event.billing_subscription_id = NEW.id
              AND event.requested_at = NEW.cancel_requested_at
              AND event.requested_by_user_id = NEW.cancel_requested_by_user_id
              AND event.reason = NEW.cancellation_reason
              AND event.effective_date = NEW.cancel_effective_date
              AND NOT EXISTS(
                  SELECT 1
                  FROM billing_subscription_cancellation_reversals reversal
                  WHERE reversal.workspace_id = event.workspace_id
                    AND reversal.cancellation_event_id = event.id
              )
        ) INTO cancellation_event_recorded;
        IF NOT cancellation_event_recorded THEN
            RAISE EXCEPTION 'cancelamento exige evento auditado não revertido';
        END IF;
    END IF;

    IF OLD.status = 'cancelled' AND NEW.status IN ('active', 'past_due') THEN
        IF NEW.cancel_requested_at IS NOT NULL
           OR NEW.cancel_requested_by_user_id IS NOT NULL
           OR NEW.cancellation_reason IS NOT NULL
           OR NEW.cancel_effective_date IS NOT NULL THEN
            RAISE EXCEPTION 'reversão limpa a projeção de cancelamento sem apagar o evento auditado';
        END IF;
        IF OLD.cancel_effective_date IS NULL OR OLD.cancel_effective_date <= CURRENT_DATE THEN
            RAISE EXCEPTION 'cancelamento não pode ser revertido após a data efetiva';
        END IF;
        SELECT EXISTS(
            SELECT 1
            FROM billing_subscription_cancellation_events event
            JOIN billing_subscription_cancellation_reversals reversal
              ON reversal.workspace_id = event.workspace_id
             AND reversal.cancellation_event_id = event.id
            WHERE event.workspace_id = NEW.workspace_id
              AND event.billing_subscription_id = NEW.id
              AND event.requested_at = OLD.cancel_requested_at
              AND event.requested_by_user_id = OLD.cancel_requested_by_user_id
              AND event.reason = OLD.cancellation_reason
              AND event.effective_date = OLD.cancel_effective_date
              AND event.status_before_cancellation = NEW.status
        ) INTO cancellation_reversal_recorded;
        IF NOT cancellation_reversal_recorded THEN
            RAISE EXCEPTION 'reversão de cancelamento exige evento auditado';
        END IF;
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

GRANT SELECT, INSERT ON billing_subscription_cancellation_events TO fio_app;
GRANT SELECT, INSERT ON billing_subscription_cancellation_reversals TO fio_app;
