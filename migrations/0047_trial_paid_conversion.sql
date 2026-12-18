ALTER TABLE checkout_sessions
    ADD COLUMN conversion_trial_provider_subscription_id TEXT,
    ADD COLUMN conversion_trial_period_end DATE,
    ADD CONSTRAINT checkout_sessions_trial_conversion_pair_check
        CHECK (
            (conversion_trial_provider_subscription_id IS NULL AND conversion_trial_period_end IS NULL)
            OR (conversion_trial_provider_subscription_id IS NOT NULL
                AND length(trim(conversion_trial_provider_subscription_id)) > 0
                AND conversion_trial_period_end IS NOT NULL)
        );

CREATE UNIQUE INDEX checkout_sessions_one_trial_conversion_idx
    ON checkout_sessions (workspace_id, conversion_trial_provider_subscription_id)
    WHERE conversion_trial_provider_subscription_id IS NOT NULL
      AND status IN ('created', 'returned', 'completed');

CREATE UNIQUE INDEX billing_subscriptions_one_live_per_workspace_idx
    ON billing_subscriptions (workspace_id)
    WHERE status IN ('active', 'past_due');

CREATE FUNCTION prevent_usage_period_access_overlap() RETURNS trigger AS $$
BEGIN
    IF NEW.access_state IN ('trialing', 'active', 'read_only', 'suspended')
       AND EXISTS(
           SELECT 1
           FROM usage_periods existing
           WHERE existing.workspace_id = NEW.workspace_id
             AND existing.period_start <> NEW.period_start
             AND existing.access_state IN ('trialing', 'active', 'read_only', 'suspended')
             AND existing.period_start < NEW.period_end
             AND existing.period_end > NEW.period_start
       ) THEN
        RAISE EXCEPTION 'períodos com acesso não podem se sobrepor no mesmo espaço';
    END IF;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER usage_periods_no_access_overlap
    BEFORE INSERT OR UPDATE OF access_state, period_start, period_end ON usage_periods
    FOR EACH ROW EXECUTE FUNCTION prevent_usage_period_access_overlap();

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
       OR NEW.conversion_trial_provider_subscription_id IS DISTINCT FROM OLD.conversion_trial_provider_subscription_id
       OR NEW.conversion_trial_period_end IS DISTINCT FROM OLD.conversion_trial_period_end
       OR NEW.created_by_user_id IS DISTINCT FROM OLD.created_by_user_id
       OR NEW.created_at IS DISTINCT FROM OLD.created_at
       OR NEW.expires_at IS DISTINCT FROM OLD.expires_at THEN
        RAISE EXCEPTION 'termos da sessão de checkout são imutáveis';
    END IF;
    RETURN NEW;
END;
$$;
