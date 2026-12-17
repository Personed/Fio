ALTER TABLE dependencies
    ADD COLUMN status TEXT NOT NULL DEFAULT 'active',
    ADD COLUMN release_mode TEXT NOT NULL DEFAULT 'wait_fix',
    ADD COLUMN release_condition JSONB NOT NULL DEFAULT '{"result":"proven","revision":"exact"}'::jsonb,
    ADD COLUMN revision_vector JSONB NOT NULL DEFAULT '{}'::jsonb,
    ADD COLUMN version INTEGER NOT NULL DEFAULT 1,
    ADD COLUMN created_by_user_id UUID REFERENCES users(id),
    ADD COLUMN updated_at TIMESTAMPTZ NOT NULL DEFAULT now();

ALTER TABLE dependencies
    ADD CONSTRAINT dependencies_status_check CHECK (status IN ('active', 'released', 'rejected', 'removed')),
    ADD CONSTRAINT dependencies_release_mode_check CHECK (release_mode IN ('wait_fix', 'use_stable')),
    ADD CONSTRAINT dependencies_version_check CHECK (version > 0),
    ADD CONSTRAINT dependencies_fact_scope_object_check CHECK (jsonb_typeof(fact_scope) = 'object'),
    ADD CONSTRAINT dependencies_release_condition_object_check CHECK (jsonb_typeof(release_condition) = 'object'),
    ADD CONSTRAINT dependencies_revision_vector_object_check CHECK (jsonb_typeof(revision_vector) = 'object');

CREATE TABLE dependency_events (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    predecessor_goal_id UUID NOT NULL,
    dependent_goal_id UUID NOT NULL,
    criterion_key TEXT NOT NULL,
    event_key TEXT NOT NULL CHECK (length(trim(event_key)) > 0 AND length(event_key) <= 180),
    event_type TEXT NOT NULL CHECK (event_type IN ('released', 'rejected', 'waiting_for_fix', 'removed', 'choice_applied', 'correction_registered')),
    reason TEXT NOT NULL DEFAULT '',
    payload JSONB NOT NULL DEFAULT '{}'::jsonb CHECK (jsonb_typeof(payload) = 'object'),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, predecessor_goal_id, dependent_goal_id, criterion_key, event_key, event_type),
    FOREIGN KEY (workspace_id, predecessor_goal_id, dependent_goal_id, criterion_key)
        REFERENCES dependencies (workspace_id, predecessor_goal_id, dependent_goal_id, criterion_key)
);
CREATE INDEX dependency_events_dependent_idx
    ON dependency_events (workspace_id, dependent_goal_id, created_at);

ALTER TABLE dependency_events ENABLE ROW LEVEL SECURITY;
ALTER TABLE dependency_events FORCE ROW LEVEL SECURITY;
CREATE POLICY dependency_events_workspace_isolation ON dependency_events
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

GRANT SELECT, INSERT, UPDATE ON dependencies TO fio_app;
GRANT SELECT, INSERT ON dependency_events TO fio_app;
