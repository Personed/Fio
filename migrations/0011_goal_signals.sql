CREATE TABLE goal_signal_results (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    goal_id UUID NOT NULL,
    revision INTEGER NOT NULL,
    criterion_key TEXT NOT NULL,
    signal_type TEXT NOT NULL,
    signal_key TEXT NOT NULL,
    sha TEXT,
    result TEXT NOT NULL CHECK (result IN ('unknown', 'outdated', 'blocked', 'proven')),
    evidence_kind TEXT NOT NULL CHECK (evidence_kind IN ('check', 'functional_test', 'independent_review', 'publication')),
    proof JSONB NOT NULL DEFAULT '{}'::jsonb,
    source_event_id UUID,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, goal_id, criterion_key, signal_key),
    FOREIGN KEY (workspace_id, goal_id) REFERENCES goals (workspace_id, id),
    FOREIGN KEY (workspace_id, source_event_id) REFERENCES github_events (workspace_id, id)
);
CREATE INDEX goal_signal_results_goal_idx
    ON goal_signal_results (workspace_id, goal_id, criterion_key, result);

ALTER TABLE goal_signal_results ENABLE ROW LEVEL SECURITY;
ALTER TABLE goal_signal_results FORCE ROW LEVEL SECURITY;
CREATE POLICY goal_signal_results_workspace_isolation ON goal_signal_results
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));
