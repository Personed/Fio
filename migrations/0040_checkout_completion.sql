CREATE TABLE checkout_provider_index (
    provider TEXT NOT NULL,
    provider_session_id TEXT NOT NULL,
    workspace_id UUID NOT NULL REFERENCES workspaces(id),
    checkout_session_id UUID NOT NULL,
    PRIMARY KEY (provider, provider_session_id)
);

CREATE TABLE billing_webhook_events (
    workspace_id UUID NOT NULL REFERENCES workspaces(id),
    id UUID NOT NULL,
    provider TEXT NOT NULL CHECK (provider IN ('test-local')),
    provider_event_id TEXT NOT NULL CHECK (length(trim(provider_event_id)) > 0),
    event_type TEXT NOT NULL CHECK (event_type IN ('checkout.completed')),
    payload_digest CHAR(64) NOT NULL,
    payload JSONB NOT NULL,
    processed_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (provider, provider_event_id)
);

ALTER TABLE billing_webhook_events ENABLE ROW LEVEL SECURITY;
ALTER TABLE billing_webhook_events FORCE ROW LEVEL SECURITY;
CREATE POLICY billing_webhook_events_isolation ON billing_webhook_events
    USING (workspace_id = current_setting('app.workspace_id', true)::uuid)
    WITH CHECK (workspace_id = current_setting('app.workspace_id', true)::uuid);

CREATE UNIQUE INDEX usage_periods_provider_subscription_unique_idx
    ON usage_periods (provider_subscription_id)
    WHERE provider_subscription_id <> 'local-test-none';

CREATE OR REPLACE FUNCTION fill_usage_period_plan_contract() RETURNS trigger AS $$
DECLARE
    catalog plan_catalog_versions%ROWTYPE;
    checkout_backed BOOLEAN := false;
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
        ) INTO checkout_backed;
        IF NOT checkout_backed THEN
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

REVOKE UPDATE, DELETE ON checkout_provider_index FROM fio_app;
REVOKE DELETE ON billing_webhook_events FROM fio_app;
