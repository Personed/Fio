DROP INDEX IF EXISTS usage_periods_provider_subscription_unique_idx;

ALTER TABLE billing_webhook_events
    ADD COLUMN processing_error TEXT;

ALTER TABLE billing_webhook_events
    DROP CONSTRAINT IF EXISTS billing_webhook_events_event_type_check;
ALTER TABLE billing_webhook_events
    ADD CONSTRAINT billing_webhook_events_event_type_check
    CHECK (event_type IN ('checkout.completed', 'subscription.renewed'));

CREATE TABLE billing_subscriptions (
    workspace_id UUID NOT NULL REFERENCES workspaces(id),
    id UUID NOT NULL,
    billing_customer_id UUID NOT NULL,
    provider TEXT NOT NULL CHECK (provider IN ('test-local')),
    provider_subscription_id TEXT NOT NULL CHECK (length(trim(provider_subscription_id)) > 0),
    plan_key TEXT NOT NULL,
    catalog_version INTEGER NOT NULL,
    amount_minor BIGINT NOT NULL CHECK (amount_minor >= 0),
    currency CHAR(3) NOT NULL,
    periodicity TEXT NOT NULL CHECK (periodicity IN ('monthly', 'fixed')),
    status TEXT NOT NULL CHECK (status IN ('active', 'past_due', 'cancelled')),
    created_checkout_session_id UUID NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (provider, provider_subscription_id),
    UNIQUE (workspace_id, created_checkout_session_id),
    FOREIGN KEY (workspace_id, billing_customer_id)
        REFERENCES billing_customers (workspace_id, id),
    FOREIGN KEY (workspace_id, created_checkout_session_id)
        REFERENCES checkout_sessions (workspace_id, id),
    FOREIGN KEY (plan_key, catalog_version)
        REFERENCES plan_catalog_versions (plan_key, version)
);


CREATE TABLE billing_subscription_provider_index (
    provider TEXT NOT NULL,
    provider_subscription_id TEXT NOT NULL,
    workspace_id UUID NOT NULL REFERENCES workspaces(id),
    billing_subscription_id UUID NOT NULL,
    PRIMARY KEY (provider, provider_subscription_id),
    FOREIGN KEY (workspace_id, billing_subscription_id)
        REFERENCES billing_subscriptions (workspace_id, id)
);

REVOKE UPDATE, DELETE ON billing_subscription_provider_index FROM fio_app;

ALTER TABLE billing_subscriptions ENABLE ROW LEVEL SECURITY;
ALTER TABLE billing_subscriptions FORCE ROW LEVEL SECURITY;
CREATE POLICY billing_subscriptions_workspace_isolation ON billing_subscriptions
    USING (workspace_id = current_setting('app.workspace_id', true)::uuid)
    WITH CHECK (workspace_id = current_setting('app.workspace_id', true)::uuid);

CREATE FUNCTION prevent_billing_subscription_terms_mutation() RETURNS trigger AS $$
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
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER billing_subscriptions_immutable_terms
    BEFORE UPDATE ON billing_subscriptions
    FOR EACH ROW EXECUTE FUNCTION prevent_billing_subscription_terms_mutation();

REVOKE DELETE ON billing_subscriptions FROM fio_app;

CREATE OR REPLACE FUNCTION fill_usage_period_plan_contract() RETURNS trigger AS $$
DECLARE
    catalog plan_catalog_versions%ROWTYPE;
    commercial_backed BOOLEAN := false;
BEGIN
    IF NEW.catalog_version IS NULL THEN
        SELECT version INTO NEW.catalog_version
        FROM plan_catalog_versions
        WHERE plan_key = NEW.plan_key AND lifecycle_status = 'active'
        ORDER BY version DESC
        LIMIT 1;
        IF NEW.catalog_version IS NULL THEN
            RAISE EXCEPTION 'não há versão ativa do catálogo para o plano %', NEW.plan_key;
        END IF;
    END IF;
    SELECT * INTO catalog
    FROM plan_catalog_versions
    WHERE plan_key = NEW.plan_key AND version = NEW.catalog_version
    FOR SHARE;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'catálogo de plano inexistente para o período';
    END IF;
    IF catalog.lifecycle_status <> 'active' THEN
        SELECT EXISTS(
            SELECT 1
            FROM checkout_sessions
            WHERE workspace_id = NEW.workspace_id
              AND plan_key = NEW.plan_key
              AND catalog_version = NEW.catalog_version
              AND 'test-checkout:' || id::text = NEW.provider_subscription_id
        ) OR EXISTS(
            SELECT 1
            FROM billing_subscriptions
            WHERE workspace_id = NEW.workspace_id
              AND plan_key = NEW.plan_key
              AND catalog_version = NEW.catalog_version
              AND provider_subscription_id = NEW.provider_subscription_id
        ) INTO commercial_backed;
        IF NOT commercial_backed THEN
            RAISE EXCEPTION 'catálogo de plano inativo não pode iniciar novo período';
        END IF;
    END IF;
    IF NEW.currency <> catalog.currency THEN
        RAISE EXCEPTION 'moeda do período diverge do contrato do catálogo';
    END IF;
    IF NEW.access_state = 'active' AND catalog.plan_key = 'trial' THEN
        NEW.access_state := 'trialing';
    END IF;
    NEW.contract := jsonb_build_object(
            'schema', 'fio-plan-contract-v1',
            'plan_key', catalog.plan_key,
            'catalog_version', catalog.version,
            'display_name', catalog.display_name,
            'currency', catalog.currency,
            'periodicity', catalog.periodicity,
            'provider_price_id', catalog.provider_price_id,
            'provider_subscription_id', NEW.provider_subscription_id,
            'period_start', NEW.period_start,
            'period_end', NEW.period_end,
            'status_at_copy', NEW.access_state,
            'limits', jsonb_build_object(
                'active_projects', catalog.active_projects,
                'concurrent_operations', catalog.concurrent_operations,
                'included_units', catalog.included_units,
                'granted_units', NEW.limit_amount,
                'execution_minutes', catalog.execution_minutes,
                'media_retention_days', catalog.media_retention_days,
                'message_units', catalog.message_units,
                'integration_units', catalog.integration_units
            ),
            'included_tools', catalog.included_tools,
            'conversion', catalog.conversion,
            'external_cost_policy', jsonb_build_object(
                'visible_separately', true,
                'never_double_debited', true
            )
        );
    NEW.contract_digest := encode(sha256(convert_to(NEW.contract::text, 'UTF8')), 'hex');
    RETURN NEW;
END;
$$ LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public;
