CREATE TABLE plan_catalog_versions (
    plan_key TEXT NOT NULL,
    version INTEGER NOT NULL,
    display_name TEXT NOT NULL,
    lifecycle_status TEXT NOT NULL CHECK (lifecycle_status IN ('draft', 'active', 'retired')),
    currency CHAR(3) NOT NULL,
    periodicity TEXT NOT NULL CHECK (periodicity IN ('once', 'monthly')),
    provider_price_id TEXT NOT NULL,
    active_projects INTEGER NOT NULL CHECK (active_projects BETWEEN 1 AND 1000),
    concurrent_operations INTEGER NOT NULL CHECK (concurrent_operations BETWEEN 1 AND 16),
    included_units BIGINT NOT NULL CHECK (included_units >= 0),
    execution_minutes INTEGER NOT NULL CHECK (execution_minutes >= 0),
    media_retention_days INTEGER NOT NULL CHECK (media_retention_days BETWEEN 1 AND 365),
    message_units INTEGER NOT NULL CHECK (message_units >= 0),
    integration_units INTEGER NOT NULL CHECK (integration_units >= 0),
    included_tools JSONB NOT NULL,
    conversion JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (plan_key, version),
    CHECK (jsonb_typeof(included_tools) = 'array'),
    CHECK (jsonb_typeof(conversion) = 'object')
);

CREATE FUNCTION prevent_plan_catalog_term_mutation() RETURNS trigger AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        RAISE EXCEPTION 'versões de catálogo são imutáveis; insira nova versão';
    END IF;
    IF NEW.plan_key <> OLD.plan_key
       OR NEW.version <> OLD.version
       OR NEW.display_name <> OLD.display_name
       OR NEW.currency <> OLD.currency
       OR NEW.periodicity <> OLD.periodicity
       OR NEW.provider_price_id <> OLD.provider_price_id
       OR NEW.active_projects <> OLD.active_projects
       OR NEW.concurrent_operations <> OLD.concurrent_operations
       OR NEW.included_units <> OLD.included_units
       OR NEW.execution_minutes <> OLD.execution_minutes
       OR NEW.media_retention_days <> OLD.media_retention_days
       OR NEW.message_units <> OLD.message_units
       OR NEW.integration_units <> OLD.integration_units
       OR NEW.included_tools <> OLD.included_tools
       OR NEW.conversion <> OLD.conversion THEN
        RAISE EXCEPTION 'termos de catálogo são imutáveis; insira nova versão';
    END IF;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER plan_catalog_versions_immutable_terms
    BEFORE UPDATE OR DELETE ON plan_catalog_versions
    FOR EACH ROW EXECUTE FUNCTION prevent_plan_catalog_term_mutation();

INSERT INTO plan_catalog_versions (
    plan_key, version, display_name, lifecycle_status, currency, periodicity, provider_price_id,
    active_projects, concurrent_operations, included_units, execution_minutes, media_retention_days,
    message_units, integration_units, included_tools, conversion
) VALUES
(
    'trial', 1, 'Avaliação controlada', 'active', 'USD', 'once', 'test_trial_v1',
    1, 1, 30, 30, 3, 0, 1,
    '["model.inference", "project.read", "evidence.read"]'::jsonb,
    '{"schema":"fio-plan-conversion-v1","credits_per_execution_minute":1,"rounding":"per_operation_ceiling","external_costs":"visible_never_double_debited"}'::jsonb
),
(
    'solo', 1, 'Solo (hipótese de teste)', 'active', 'USD', 'monthly', 'test_solo_v1',
    3, 1, 300, 300, 14, 50, 3,
    '["model.inference", "project.read", "evidence.read", "message.send.test"]'::jsonb,
    '{"schema":"fio-plan-conversion-v1","credits_per_execution_minute":1,"rounding":"per_operation_ceiling","external_costs":"visible_never_double_debited"}'::jsonb
),
(
    'pro', 1, 'Pro (hipótese de teste)', 'active', 'USD', 'monthly', 'test_pro_v1',
    10, 2, 1200, 1200, 30, 200, 5,
    '["model.inference", "project.read", "evidence.read", "message.send.test", "review.request.test"]'::jsonb,
    '{"schema":"fio-plan-conversion-v1","credits_per_execution_minute":1,"rounding":"per_operation_ceiling","external_costs":"visible_never_double_debited"}'::jsonb
);

ALTER TABLE usage_periods
    ADD COLUMN plan_key TEXT NOT NULL DEFAULT 'trial',
    ADD COLUMN catalog_version INTEGER NOT NULL DEFAULT 1,
    ADD COLUMN provider_subscription_id TEXT NOT NULL DEFAULT 'local-test-none',
    ADD COLUMN access_state TEXT NOT NULL DEFAULT 'active',
    ADD COLUMN contract JSONB NOT NULL DEFAULT '{}'::jsonb,
    ADD COLUMN contract_digest TEXT NOT NULL DEFAULT '',
    ADD COLUMN contracted_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    ADD CONSTRAINT usage_periods_access_state_check
        CHECK (access_state IN ('trialing', 'active', 'read_only', 'suspended', 'cancelled', 'expired')),
    ADD CONSTRAINT usage_periods_catalog_fk
        FOREIGN KEY (plan_key, catalog_version)
        REFERENCES plan_catalog_versions (plan_key, version);

CREATE FUNCTION fill_usage_period_plan_contract() RETURNS trigger AS $$
DECLARE
    catalog plan_catalog_versions%ROWTYPE;
BEGIN
    SELECT * INTO catalog
    FROM plan_catalog_versions
    WHERE plan_key = NEW.plan_key AND version = NEW.catalog_version;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'catálogo de plano inexistente para o período';
    END IF;
    IF catalog.lifecycle_status <> 'active' THEN
        RAISE EXCEPTION 'catálogo de plano inativo não pode iniciar novo período';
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
$$ LANGUAGE plpgsql;

CREATE TRIGGER usage_periods_fill_plan_contract
    BEFORE INSERT ON usage_periods
    FOR EACH ROW EXECUTE FUNCTION fill_usage_period_plan_contract();

UPDATE usage_periods up
SET contract = jsonb_build_object(
        'schema', 'fio-plan-contract-v1',
        'plan_key', catalog.plan_key,
        'catalog_version', catalog.version,
        'display_name', catalog.display_name,
        'currency', catalog.currency,
        'periodicity', catalog.periodicity,
        'provider_price_id', catalog.provider_price_id,
        'provider_subscription_id', up.provider_subscription_id,
        'period_start', up.period_start,
        'period_end', up.period_end,
        'status_at_copy', up.access_state,
        'limits', jsonb_build_object(
            'active_projects', catalog.active_projects,
            'concurrent_operations', catalog.concurrent_operations,
            'included_units', catalog.included_units,
            'granted_units', up.limit_amount,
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
    ),
    contract_digest = encode(sha256(convert_to((
        jsonb_build_object(
            'schema', 'fio-plan-contract-v1',
            'plan_key', catalog.plan_key,
            'catalog_version', catalog.version,
            'display_name', catalog.display_name,
            'currency', catalog.currency,
            'periodicity', catalog.periodicity,
            'provider_price_id', catalog.provider_price_id,
            'provider_subscription_id', up.provider_subscription_id,
            'period_start', up.period_start,
            'period_end', up.period_end,
            'status_at_copy', up.access_state,
            'limits', jsonb_build_object(
                'active_projects', catalog.active_projects,
                'concurrent_operations', catalog.concurrent_operations,
                'included_units', catalog.included_units,
                'granted_units', up.limit_amount,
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
        )
    )::text, 'UTF8')), 'hex')
FROM plan_catalog_versions catalog
WHERE catalog.plan_key = up.plan_key
  AND catalog.version = up.catalog_version
  AND up.contract = '{}'::jsonb;

CREATE FUNCTION prevent_usage_period_contract_mutation() RETURNS trigger AS $$
BEGIN
    IF NEW.plan_key <> OLD.plan_key
       OR NEW.catalog_version <> OLD.catalog_version
       OR NEW.period_start <> OLD.period_start
       OR NEW.period_end <> OLD.period_end
       OR NEW.currency <> OLD.currency
       OR NEW.provider_subscription_id <> OLD.provider_subscription_id
       OR NEW.contract <> OLD.contract
       OR NEW.contract_digest <> OLD.contract_digest
       OR NEW.contracted_at <> OLD.contracted_at THEN
        RAISE EXCEPTION 'contrato aplicado ao período é imutável; crie novo período ou ajuste auditado';
    END IF;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER usage_periods_immutable_contract
    BEFORE UPDATE ON usage_periods
    FOR EACH ROW EXECUTE FUNCTION prevent_usage_period_contract_mutation();

GRANT SELECT ON plan_catalog_versions TO fio_app;
