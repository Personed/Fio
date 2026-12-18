ALTER TABLE agent_routines ADD COLUMN event_key TEXT;
ALTER TABLE agent_routines ALTER COLUMN next_run_at DROP NOT NULL;

ALTER TABLE agent_routines ADD CONSTRAINT agent_routines_event_key_valid
    CHECK (event_key IS NULL OR event_key IN ('goal_changed', 'goal_waiting', 'decision_requested', 'dependency_released'));
ALTER TABLE agent_routines ADD CONSTRAINT agent_routines_event_shape
    CHECK ((schedule_kind = 'event' AND event_key IS NOT NULL AND local_time IS NULL) OR (schedule_kind <> 'event' AND event_key IS NULL));

CREATE INDEX agent_routines_event_idx ON agent_routines (workspace_id, event_key)
    WHERE schedule_kind = 'event' AND NOT paused;
