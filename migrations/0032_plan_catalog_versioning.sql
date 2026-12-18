REVOKE INSERT, UPDATE, DELETE ON plan_catalog_versions FROM fio_app;

ALTER TABLE usage_periods ALTER COLUMN catalog_version DROP DEFAULT;

CREATE UNIQUE INDEX plan_catalog_one_active_version_idx
    ON plan_catalog_versions (plan_key)
    WHERE lifecycle_status = 'active';

CREATE OR REPLACE FUNCTION prevent_plan_catalog_term_mutation() RETURNS trigger AS $$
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
    IF NEW.lifecycle_status <> OLD.lifecycle_status
       AND NOT (
           (OLD.lifecycle_status = 'draft' AND NEW.lifecycle_status IN ('active', 'retired'))
           OR (OLD.lifecycle_status = 'active' AND NEW.lifecycle_status = 'retired')
       ) THEN
        RAISE EXCEPTION 'transição de ciclo de vida do catálogo não permitida: % -> %', OLD.lifecycle_status, NEW.lifecycle_status;
    END IF;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE OR REPLACE FUNCTION fill_usage_period_plan_contract() RETURNS trigger AS $$
DECLARE
    catalog plan_catalog_versions%ROWTYPE;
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
$$ LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public;
