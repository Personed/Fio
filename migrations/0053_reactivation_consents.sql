CREATE TABLE billing_reactivation_consents (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    prior_billing_subscription_id UUID NOT NULL,
    consented_by_user_id UUID NOT NULL REFERENCES users(id),
    consent_version TEXT NOT NULL CHECK (consent_version = 'fio-reactivation-consent-v1'),
    notice TEXT NOT NULL CHECK (length(trim(notice)) > 0 AND length(notice) <= 500),
    consent_source TEXT NOT NULL CHECK (consent_source = 'account_owner_confirmation'),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at TIMESTAMPTZ NOT NULL,
    consumed_at TIMESTAMPTZ,
    consumed_checkout_session_id UUID,
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id, prior_billing_subscription_id)
        REFERENCES billing_subscriptions (workspace_id, id),
    FOREIGN KEY (workspace_id, consumed_checkout_session_id)
        REFERENCES checkout_sessions (workspace_id, id),
    CHECK (expires_at > created_at),
    CHECK (expires_at <= created_at + interval '30 minutes'),
    CHECK (
        (consumed_at IS NULL AND consumed_checkout_session_id IS NULL)
        OR (consumed_at IS NOT NULL AND consumed_checkout_session_id IS NOT NULL)
    )
);
CREATE INDEX billing_reactivation_consents_subscription_idx
    ON billing_reactivation_consents (workspace_id, prior_billing_subscription_id, created_at DESC);
CREATE INDEX billing_reactivation_consents_active_idx
    ON billing_reactivation_consents (workspace_id, prior_billing_subscription_id, expires_at)
    WHERE consumed_at IS NULL;

CREATE OR REPLACE FUNCTION prevent_billing_reactivation_consent_mutation() RETURNS trigger AS $$
DECLARE
    checkout_created_at TIMESTAMPTZ;
    checkout_created_by UUID;
BEGIN
    IF TG_OP = 'DELETE' THEN
        RAISE EXCEPTION 'consentimentos de reativação são imutáveis';
    END IF;
    IF NEW.workspace_id IS DISTINCT FROM OLD.workspace_id
       OR NEW.id IS DISTINCT FROM OLD.id
       OR NEW.prior_billing_subscription_id IS DISTINCT FROM OLD.prior_billing_subscription_id
       OR NEW.consented_by_user_id IS DISTINCT FROM OLD.consented_by_user_id
       OR NEW.consent_version IS DISTINCT FROM OLD.consent_version
       OR NEW.notice IS DISTINCT FROM OLD.notice
       OR NEW.consent_source IS DISTINCT FROM OLD.consent_source
       OR NEW.created_at IS DISTINCT FROM OLD.created_at
       OR NEW.expires_at IS DISTINCT FROM OLD.expires_at THEN
        RAISE EXCEPTION 'consentimento de reativação é imutável';
    END IF;
    IF OLD.consumed_at IS NOT NULL OR OLD.consumed_checkout_session_id IS NOT NULL THEN
        RAISE EXCEPTION 'consumo do consentimento de reativação é final';
    END IF;
    IF (NEW.consumed_at IS NULL) <> (NEW.consumed_checkout_session_id IS NULL) THEN
        RAISE EXCEPTION 'consumo do consentimento exige checkout vinculado';
    END IF;
    IF NEW.consumed_at IS NOT NULL AND NEW.consumed_at > OLD.expires_at THEN
        RAISE EXCEPTION 'consentimento expirado não pode ser consumido';
    END IF;
    IF NEW.consumed_at IS NOT NULL THEN
        SELECT checkout.created_at, checkout.created_by_user_id
        INTO checkout_created_at, checkout_created_by
        FROM checkout_sessions checkout
        WHERE checkout.workspace_id = NEW.workspace_id
          AND checkout.id = NEW.consumed_checkout_session_id;
        IF NOT FOUND OR checkout_created_at < OLD.created_at OR checkout_created_by <> OLD.consented_by_user_id THEN
            RAISE EXCEPTION 'consumo do consentimento exige checkout posterior do mesmo dono';
        END IF;
    END IF;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER billing_reactivation_consents_immutable
BEFORE UPDATE OR DELETE ON billing_reactivation_consents
FOR EACH ROW EXECUTE FUNCTION prevent_billing_reactivation_consent_mutation();

CREATE OR REPLACE FUNCTION prevent_billing_reactivation_consent_preconsumed() RETURNS trigger AS $$
BEGIN
    IF NEW.consumed_at IS NOT NULL OR NEW.consumed_checkout_session_id IS NOT NULL THEN
        RAISE EXCEPTION 'consentimento de reativação não pode nascer consumido';
    END IF;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER billing_reactivation_consents_no_preconsumed
BEFORE INSERT ON billing_reactivation_consents
FOR EACH ROW EXECUTE FUNCTION prevent_billing_reactivation_consent_preconsumed();

ALTER TABLE billing_reactivation_consents ENABLE ROW LEVEL SECURITY;
ALTER TABLE billing_reactivation_consents FORCE ROW LEVEL SECURITY;
CREATE POLICY billing_reactivation_consents_workspace_isolation ON billing_reactivation_consents
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

GRANT SELECT, INSERT, UPDATE ON billing_reactivation_consents TO fio_app;

ALTER TABLE cost_reservations
    ADD COLUMN provider_subscription_id TEXT;
ALTER TABLE usage_entries
    ADD COLUMN provider_subscription_id TEXT;

UPDATE cost_reservations reservation
SET provider_subscription_id = period.provider_subscription_id
FROM usage_periods period
WHERE period.workspace_id = reservation.workspace_id
  AND period.period_start = reservation.period_start
  AND reservation.provider_subscription_id IS NULL;
UPDATE usage_entries entry
SET provider_subscription_id = reservation.provider_subscription_id
FROM cost_reservations reservation
WHERE reservation.workspace_id = entry.workspace_id
  AND reservation.id = entry.reservation_id
  AND entry.provider_subscription_id IS NULL;

ALTER TABLE cost_reservations
    ALTER COLUMN provider_subscription_id SET NOT NULL;
ALTER TABLE usage_entries
    ALTER COLUMN provider_subscription_id SET NOT NULL;

ALTER TABLE cost_reservations
    DROP CONSTRAINT cost_reservations_workspace_id_period_start_fkey;
ALTER TABLE usage_entries
    DROP CONSTRAINT usage_entries_workspace_id_period_start_fkey;
ALTER TABLE usage_periods
    DROP CONSTRAINT usage_periods_pkey;
ALTER TABLE usage_periods
    ADD PRIMARY KEY (workspace_id, period_start, provider_subscription_id);
ALTER TABLE cost_reservations
    ADD FOREIGN KEY (workspace_id, period_start, provider_subscription_id)
        REFERENCES usage_periods (workspace_id, period_start, provider_subscription_id);
ALTER TABLE usage_entries
    ADD FOREIGN KEY (workspace_id, period_start, provider_subscription_id)
        REFERENCES usage_periods (workspace_id, period_start, provider_subscription_id);

CREATE OR REPLACE FUNCTION fill_cost_period_subscription() RETURNS trigger AS $$
DECLARE
    matching_periods INTEGER := 0;
BEGIN
    IF NEW.provider_subscription_id IS NULL THEN
        IF TG_TABLE_NAME = 'usage_entries' THEN
            SELECT reservation.provider_subscription_id INTO NEW.provider_subscription_id
            FROM cost_reservations reservation
            WHERE reservation.workspace_id = NEW.workspace_id
              AND reservation.id = NEW.reservation_id;
        ELSE
            SELECT count(*) INTO matching_periods
            FROM usage_periods period
            WHERE period.workspace_id = NEW.workspace_id
              AND period.period_start = NEW.period_start;
            IF matching_periods > 1 THEN
                RAISE EXCEPTION 'período de custo ambíguo; informe a assinatura comercial';
            END IF;
            SELECT period.provider_subscription_id INTO NEW.provider_subscription_id
            FROM usage_periods period
            WHERE period.workspace_id = NEW.workspace_id
              AND period.period_start = NEW.period_start;
        END IF;
    END IF;
    IF NEW.provider_subscription_id IS NULL THEN
        RAISE EXCEPTION 'assinatura do período de custo não identificada';
    END IF;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER cost_reservations_fill_period_subscription
    BEFORE INSERT ON cost_reservations
    FOR EACH ROW EXECUTE FUNCTION fill_cost_period_subscription();
CREATE TRIGGER usage_entries_fill_period_subscription
    BEFORE INSERT ON usage_entries
    FOR EACH ROW EXECUTE FUNCTION fill_cost_period_subscription();

ALTER TABLE outbox_messages
    ADD COLUMN provider_subscription_id TEXT;
UPDATE outbox_messages outbox
SET provider_subscription_id = period.provider_subscription_id
FROM usage_periods period
WHERE outbox.message_unit_key IS NOT NULL
  AND period.workspace_id = outbox.workspace_id
  AND period.period_start <= outbox.created_at::date
  AND period.period_end > outbox.created_at::date;
ALTER TABLE outbox_messages
    ADD CONSTRAINT outbox_messages_counted_unit_subscription_check
    CHECK (message_unit_key IS NULL OR provider_subscription_id IS NOT NULL);
CREATE INDEX outbox_messages_plan_period_units_idx
    ON outbox_messages (workspace_id, provider_subscription_id, created_at)
    WHERE message_unit_key IS NOT NULL;

CREATE OR REPLACE FUNCTION validate_outbox_message_unit_period() RETURNS trigger AS $$
BEGIN
    IF NEW.message_unit_key IS NOT NULL
       AND NOT EXISTS(
           SELECT 1
           FROM usage_periods period
           WHERE period.workspace_id = NEW.workspace_id
             AND period.provider_subscription_id = NEW.provider_subscription_id
             AND period.period_start <= NEW.created_at::date
             AND period.period_end > NEW.created_at::date
       ) THEN
        RAISE EXCEPTION 'envio tarifado não corresponde ao período da assinatura informada';
    END IF;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER outbox_messages_validate_unit_period
    BEFORE INSERT OR UPDATE OF message_unit_key, provider_subscription_id, created_at ON outbox_messages
    FOR EACH ROW EXECUTE FUNCTION validate_outbox_message_unit_period();

CREATE OR REPLACE FUNCTION prevent_usage_period_access_overlap() RETURNS trigger AS $$
BEGIN
    IF NEW.access_state IN ('trialing', 'active', 'read_only', 'suspended')
       AND EXISTS(
           SELECT 1
           FROM usage_periods existing
           WHERE existing.workspace_id = NEW.workspace_id
             AND (existing.period_start IS DISTINCT FROM NEW.period_start
                  OR existing.provider_subscription_id IS DISTINCT FROM NEW.provider_subscription_id)
             AND existing.access_state IN ('trialing', 'active', 'read_only', 'suspended')
             AND NOT fio_billing_closure_active(existing.workspace_id, existing.provider_subscription_id)
             AND existing.period_start < NEW.period_end
             AND existing.period_end > NEW.period_start
       ) THEN
        RAISE EXCEPTION 'períodos com acesso não podem se sobrepor no mesmo espaço';
    END IF;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;
