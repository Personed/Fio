ALTER TABLE human_decisions
    ADD COLUMN saved_rule_id UUID,
    ADD COLUMN saved_rule_digest CHAR(64) NOT NULL DEFAULT '';

ALTER TABLE human_decisions
    ADD CONSTRAINT human_decisions_saved_rule_fk
    FOREIGN KEY (workspace_id, saved_rule_id)
    REFERENCES memory_decisions (workspace_id, id);

ALTER TABLE human_decision_events
    DROP CONSTRAINT IF EXISTS human_decision_events_event_type_check;
ALTER TABLE human_decision_events
    ADD CONSTRAINT human_decision_events_event_type_check
    CHECK (event_type IN ('created', 'approved', 'refused', 'deferred', 'applied', 'expired', 'superseded', 'reopened', 'rule_saved'));
