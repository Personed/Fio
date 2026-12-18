ALTER TABLE outbox_messages
    ADD COLUMN message_unit_key TEXT;

UPDATE outbox_messages
SET message_unit_key = business_effect_key
WHERE business_effect_key LIKE 'send-decision:%'
  AND message_unit_key IS NULL;

CREATE INDEX outbox_message_units_period_idx
    ON outbox_messages (workspace_id, created_at)
    WHERE message_unit_key IS NOT NULL;
