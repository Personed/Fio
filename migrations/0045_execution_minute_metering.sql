ALTER TABLE model_invocations
    ADD COLUMN model_cost_amount BIGINT CHECK (model_cost_amount IS NULL OR model_cost_amount >= 0),
    ADD COLUMN execution_ms BIGINT CHECK (execution_ms IS NULL OR execution_ms >= 0),
    ADD COLUMN execution_credit_amount BIGINT CHECK (execution_credit_amount IS NULL OR execution_credit_amount >= 0),
    ADD COLUMN execution_conversion JSONB;

ALTER TABLE model_invocations
    ADD CONSTRAINT model_invocations_execution_metering_pair_check
    CHECK ((execution_ms IS NULL) = (execution_credit_amount IS NULL));

CREATE OR REPLACE FUNCTION prevent_execution_metering_mutation() RETURNS trigger AS $$
BEGIN
    IF OLD.execution_conversion IS NOT NULL
       AND NEW.execution_conversion IS DISTINCT FROM OLD.execution_conversion THEN
        RAISE EXCEPTION 'conversão de execução da operação é imutável';
    END IF;
    IF OLD.model_cost_amount IS NOT NULL
       AND NEW.model_cost_amount IS DISTINCT FROM OLD.model_cost_amount THEN
        RAISE EXCEPTION 'custo de modelo liquidado é imutável';
    END IF;
    IF OLD.execution_ms IS NOT NULL AND NEW.execution_ms IS DISTINCT FROM OLD.execution_ms THEN
        RAISE EXCEPTION 'medição de execução liquidada é imutável';
    END IF;
    IF OLD.execution_credit_amount IS NOT NULL
       AND NEW.execution_credit_amount IS DISTINCT FROM OLD.execution_credit_amount THEN
        RAISE EXCEPTION 'créditos de execução liquidados são imutáveis';
    END IF;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER model_invocations_execution_metering_immutable
    BEFORE UPDATE ON model_invocations
    FOR EACH ROW EXECUTE FUNCTION prevent_execution_metering_mutation();
