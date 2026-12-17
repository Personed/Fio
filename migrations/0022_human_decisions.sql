CREATE TABLE human_decisions (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    decision_key TEXT NOT NULL CHECK (length(trim(decision_key)) > 0 AND length(decision_key) <= 180),
    kind TEXT NOT NULL CHECK (kind IN ('scope', 'send')),
    status TEXT NOT NULL CHECK (status IN ('pending', 'approved', 'refused', 'deferred', 'applied', 'expired', 'superseded', 'cancelled')),
    title TEXT NOT NULL CHECK (length(trim(title)) > 0 AND length(title) <= 180),
    question TEXT NOT NULL CHECK (length(trim(question)) > 0 AND length(question) <= 600),
    alternatives JSONB NOT NULL,
    recommendation_key TEXT NOT NULL DEFAULT '',
    affected_projects JSONB NOT NULL DEFAULT '[]'::jsonb,
    evidence JSONB NOT NULL DEFAULT '{}'::jsonb,
    cost_delta_amount BIGINT NOT NULL DEFAULT 0,
    currency CHAR(3) NOT NULL DEFAULT 'USD',
    refusal_effect TEXT NOT NULL DEFAULT '',
    target_type TEXT NOT NULL CHECK (target_type IN ('goal_plan_step', 'message_send')),
    target_id UUID NOT NULL,
    target_version INTEGER NOT NULL CHECK (target_version > 0),
    target_revision INTEGER NOT NULL CHECK (target_revision > 0),
    target_digest CHAR(64) NOT NULL,
    goal_id UUID,
    plan_id UUID,
    plan_step_id UUID,
    valid_from TIMESTAMPTZ NOT NULL DEFAULT now(),
    valid_until TIMESTAMPTZ NOT NULL,
    deferred_until TIMESTAMPTZ,
    created_by_user_id UUID REFERENCES users(id),
    responded_by_user_id UUID REFERENCES users(id),
    response_action TEXT NOT NULL DEFAULT '' CHECK (response_action IN ('', 'approve', 'refuse', 'defer')),
    response_alternative_key TEXT NOT NULL DEFAULT '',
    response_reason TEXT NOT NULL DEFAULT '',
    response_version INTEGER,
    response_digest CHAR(64) NOT NULL DEFAULT '',
    responded_at TIMESTAMPTZ,
    applied_at TIMESTAMPTZ,
    application_result JSONB NOT NULL DEFAULT '{}'::jsonb,
    version INTEGER NOT NULL CHECK (version > 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, decision_key),
    FOREIGN KEY (workspace_id, goal_id) REFERENCES goals (workspace_id, id),
    FOREIGN KEY (workspace_id, plan_id) REFERENCES goal_plans (workspace_id, id),
    FOREIGN KEY (workspace_id, plan_step_id) REFERENCES goal_plan_steps (workspace_id, id),
    CHECK (valid_until > valid_from),
    CHECK (status <> 'applied' OR applied_at IS NOT NULL),
    CHECK (status <> 'deferred' OR deferred_until IS NOT NULL)
);
CREATE INDEX human_decisions_status_idx
    ON human_decisions (workspace_id, status, valid_until, created_at);
CREATE INDEX human_decisions_goal_idx
    ON human_decisions (workspace_id, goal_id, created_at);

ALTER TABLE human_decisions ENABLE ROW LEVEL SECURITY;
ALTER TABLE human_decisions FORCE ROW LEVEL SECURITY;
CREATE POLICY human_decisions_workspace_isolation ON human_decisions
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

CREATE TABLE human_decision_events (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    decision_id UUID NOT NULL,
    event_type TEXT NOT NULL CHECK (event_type IN ('created', 'approved', 'refused', 'deferred', 'applied', 'expired', 'superseded', 'reopened')),
    actor_user_id UUID REFERENCES users(id),
    payload JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id, decision_id) REFERENCES human_decisions (workspace_id, id)
);
CREATE INDEX human_decision_events_decision_idx
    ON human_decision_events (workspace_id, decision_id, created_at, id);

ALTER TABLE human_decision_events ENABLE ROW LEVEL SECURITY;
ALTER TABLE human_decision_events FORCE ROW LEVEL SECURITY;
CREATE POLICY human_decision_events_workspace_isolation ON human_decision_events
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

GRANT SELECT, INSERT, UPDATE ON human_decisions TO fio_app;
GRANT SELECT, INSERT ON human_decision_events TO fio_app;
