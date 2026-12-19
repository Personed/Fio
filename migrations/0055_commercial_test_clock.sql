CREATE TABLE commercial_test_clock_overrides (
    workspace_id UUID PRIMARY KEY REFERENCES workspaces(id),
    commercial_date DATE NOT NULL,
    reason TEXT NOT NULL CHECK (length(trim(reason)) > 0 AND length(reason) <= 240),
    updated_by_user_id UUID NOT NULL REFERENCES users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE commercial_test_clock_events (
    workspace_id UUID NOT NULL REFERENCES workspaces(id),
    id UUID NOT NULL,
    idempotency_key TEXT NOT NULL CHECK (length(trim(idempotency_key)) > 0 AND length(idempotency_key) <= 120),
    previous_commercial_date DATE NOT NULL,
    commercial_date DATE NOT NULL,
    reason TEXT NOT NULL CHECK (length(trim(reason)) > 0 AND length(reason) <= 240),
    updated_by_user_id UUID NOT NULL REFERENCES users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, idempotency_key),
    CHECK (commercial_date >= previous_commercial_date)
);
CREATE INDEX commercial_test_clock_events_workspace_idx
    ON commercial_test_clock_events (workspace_id, created_at DESC);

CREATE OR REPLACE FUNCTION prevent_commercial_test_clock_event_mutation() RETURNS trigger AS $$
BEGIN
    RAISE EXCEPTION 'eventos do relógio comercial de teste são imutáveis';
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER commercial_test_clock_events_immutable
BEFORE UPDATE OR DELETE ON commercial_test_clock_events
FOR EACH ROW EXECUTE FUNCTION prevent_commercial_test_clock_event_mutation();

CREATE OR REPLACE FUNCTION validate_commercial_test_clock_override() RETURNS trigger AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        RAISE EXCEPTION 'overrides do relógio comercial de teste não são apagados';
    END IF;
    IF TG_OP = 'UPDATE' THEN
        IF NEW.workspace_id IS DISTINCT FROM OLD.workspace_id
           OR NEW.created_at IS DISTINCT FROM OLD.created_at THEN
            RAISE EXCEPTION 'identidade do override do relógio comercial é imutável';
        END IF;
        IF NEW.commercial_date < OLD.commercial_date THEN
            RAISE EXCEPTION 'relógio comercial de teste não retrocede';
        END IF;
    END IF;
    IF NOT EXISTS(
        SELECT 1
        FROM commercial_test_clock_events event
        WHERE event.workspace_id = NEW.workspace_id
          AND event.commercial_date = NEW.commercial_date
          AND event.reason = NEW.reason
          AND event.updated_by_user_id = NEW.updated_by_user_id
    ) THEN
        RAISE EXCEPTION 'override do relógio comercial exige evento auditado';
    END IF;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER commercial_test_clock_overrides_audited
BEFORE INSERT OR UPDATE OR DELETE ON commercial_test_clock_overrides
FOR EACH ROW EXECUTE FUNCTION validate_commercial_test_clock_override();

ALTER TABLE commercial_test_clock_overrides ENABLE ROW LEVEL SECURITY;
ALTER TABLE commercial_test_clock_overrides FORCE ROW LEVEL SECURITY;
CREATE POLICY commercial_test_clock_overrides_workspace_isolation ON commercial_test_clock_overrides
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

ALTER TABLE commercial_test_clock_events ENABLE ROW LEVEL SECURITY;
ALTER TABLE commercial_test_clock_events FORCE ROW LEVEL SECURITY;
CREATE POLICY commercial_test_clock_events_workspace_isolation ON commercial_test_clock_events
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

GRANT SELECT, INSERT, UPDATE ON commercial_test_clock_overrides TO fio_app;
GRANT SELECT, INSERT ON commercial_test_clock_events TO fio_app;

CREATE OR REPLACE FUNCTION fio_commercial_date() RETURNS date
LANGUAGE plpgsql
STABLE
SECURITY INVOKER
SET search_path = pg_catalog, public
AS $$
DECLARE
    workspace_text TEXT;
    workspace_uuid UUID;
    override_date DATE;
BEGIN
    workspace_text := nullif(current_setting('app.workspace_id', true), '');
    IF workspace_text IS NULL THEN
        RETURN CURRENT_DATE;
    END IF;
    BEGIN
        workspace_uuid := workspace_text::uuid;
    EXCEPTION WHEN invalid_text_representation THEN
        RETURN CURRENT_DATE;
    END;
    SELECT commercial_date INTO override_date
    FROM commercial_test_clock_overrides
    WHERE workspace_id = workspace_uuid;
    RETURN COALESCE(override_date, CURRENT_DATE);
END;
$$;

REVOKE ALL ON FUNCTION fio_commercial_date() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION fio_commercial_date() TO fio_app;

CREATE OR REPLACE FUNCTION fio_billing_closure_active(
    p_workspace_id UUID,
    p_provider_subscription_id TEXT
) RETURNS BOOLEAN
LANGUAGE sql
STABLE
SECURITY INVOKER
SET search_path = pg_catalog, public
AS $$
    SELECT EXISTS(
        SELECT 1
        FROM billing_subscriptions subscription
        JOIN billing_subscription_closures closure
          ON closure.workspace_id = subscription.workspace_id
         AND closure.billing_subscription_id = subscription.id
        WHERE subscription.workspace_id = p_workspace_id
          AND subscription.provider_subscription_id = p_provider_subscription_id
          AND closure.effective_date <= fio_commercial_date()
    )
$$;

REVOKE ALL ON FUNCTION fio_billing_closure_active(UUID, TEXT) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION fio_billing_closure_active(UUID, TEXT) TO fio_app;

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
        IF OLD.cancel_effective_date IS NULL OR OLD.cancel_effective_date <= fio_commercial_date() THEN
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
