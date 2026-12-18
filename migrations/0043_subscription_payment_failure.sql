ALTER TABLE billing_webhook_events
    DROP CONSTRAINT IF EXISTS billing_webhook_events_event_type_check;
ALTER TABLE billing_webhook_events
    ADD CONSTRAINT billing_webhook_events_event_type_check
    CHECK (event_type IN ('checkout.completed', 'subscription.renewed', 'subscription.payment_failed'));
