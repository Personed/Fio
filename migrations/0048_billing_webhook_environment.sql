ALTER TABLE billing_webhook_events
    ADD COLUMN environment TEXT;

UPDATE billing_webhook_events
SET environment = 'test'
WHERE environment IS NULL;

ALTER TABLE billing_webhook_events
    ALTER COLUMN environment SET NOT NULL;

ALTER TABLE billing_webhook_events
    ADD CONSTRAINT billing_webhook_events_environment_check
        CHECK (length(trim(environment)) > 0);
