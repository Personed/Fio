CREATE TABLE workspace_notification_preferences (
    workspace_id UUID PRIMARY KEY REFERENCES workspaces(id),
    timezone TEXT NOT NULL DEFAULT 'UTC' CHECK (length(trim(timezone)) <= 80),
    quiet_start_local TEXT CHECK (quiet_start_local IS NULL OR quiet_start_local ~ '^([01][0-9]|2[0-3]):[0-5][0-9]$'),
    quiet_end_local TEXT CHECK (quiet_end_local IS NULL OR quiet_end_local ~ '^([01][0-9]|2[0-3]):[0-5][0-9]$'),
    summary_local_time TEXT NOT NULL DEFAULT '09:00' CHECK (summary_local_time ~ '^([01][0-9]|2[0-3]):[0-5][0-9]$'),
    simultaneous_limit INTEGER NOT NULL DEFAULT 2 CHECK (simultaneous_limit > 0 AND simultaneous_limit <= 20),
    pause_all BOOLEAN NOT NULL DEFAULT false,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

ALTER TABLE workspace_notification_preferences ENABLE ROW LEVEL SECURITY;
ALTER TABLE workspace_notification_preferences FORCE ROW LEVEL SECURITY;
CREATE POLICY workspace_notification_preferences_isolation ON workspace_notification_preferences
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

CREATE TABLE agent_routines (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    routine_key TEXT NOT NULL CHECK (length(trim(routine_key)) > 0 AND length(routine_key) <= 120),
    kind TEXT NOT NULL CHECK (kind IN ('project_summary', 'pending_third_party', 'client_followup')),
    schedule_kind TEXT NOT NULL CHECK (schedule_kind IN ('local_time', 'event')),
    local_time TEXT CHECK (local_time IS NULL OR local_time ~ '^([01][0-9]|2[0-3]):[0-5][0-9]$'),
    timezone TEXT NOT NULL CHECK (length(trim(timezone)) <= 80),
    paused BOOLEAN NOT NULL DEFAULT false,
    silent_until TIMESTAMPTZ,
    next_run_at TIMESTAMPTZ NOT NULL,
    current_job_id UUID,
    cursor JSONB NOT NULL DEFAULT '{}'::jsonb,
    version INTEGER NOT NULL DEFAULT 1 CHECK (version > 0),
    created_by_user_id UUID NOT NULL REFERENCES users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, routine_key),
    FOREIGN KEY (workspace_id, current_job_id) REFERENCES jobs (workspace_id, id),
    CHECK (schedule_kind <> 'local_time' OR local_time IS NOT NULL)
);
CREATE INDEX agent_routines_due_idx ON agent_routines (workspace_id, next_run_at) WHERE NOT paused;

ALTER TABLE agent_routines ENABLE ROW LEVEL SECURITY;
ALTER TABLE agent_routines FORCE ROW LEVEL SECURITY;
CREATE POLICY agent_routines_workspace_isolation ON agent_routines
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

CREATE TABLE agent_notifications (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    routine_id UUID,
    cause_key TEXT NOT NULL CHECK (length(trim(cause_key)) > 0 AND length(cause_key) <= 180),
    revision_key TEXT NOT NULL CHECK (length(trim(revision_key)) > 0 AND length(revision_key) <= 180),
    kind TEXT NOT NULL CHECK (kind IN ('project_summary', 'relevant_change', 'deadline_risk', 'decision_request', 'stale_source', 'client_followup')),
    title TEXT NOT NULL CHECK (length(trim(title)) > 0 AND length(title) <= 240),
    body TEXT NOT NULL CHECK (length(trim(body)) > 0 AND length(body) <= 4000),
    payload JSONB NOT NULL DEFAULT '{}'::jsonb,
    state TEXT NOT NULL CHECK (state IN ('queued', 'published', 'suppressed', 'cancelled')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    published_at TIMESTAMPTZ,
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, cause_key, revision_key),
    FOREIGN KEY (workspace_id, routine_id) REFERENCES agent_routines (workspace_id, id)
);
CREATE INDEX agent_notifications_workspace_idx ON agent_notifications (workspace_id, created_at DESC);

ALTER TABLE agent_notifications ENABLE ROW LEVEL SECURITY;
ALTER TABLE agent_notifications FORCE ROW LEVEL SECURITY;
CREATE POLICY agent_notifications_workspace_isolation ON agent_notifications
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

GRANT SELECT, INSERT, UPDATE ON workspace_notification_preferences TO fio_app;
GRANT SELECT, INSERT, UPDATE ON agent_routines TO fio_app;
GRANT SELECT, INSERT, UPDATE ON agent_notifications TO fio_app;
