ALTER TABLE goal_signal_results
    ADD COLUMN seq BIGINT GENERATED ALWAYS AS IDENTITY;

ALTER TABLE goal_signal_results
    ADD CONSTRAINT goal_signal_results_workspace_seq_key
    UNIQUE (workspace_id, seq);

CREATE INDEX goal_signal_results_goal_seq_idx
    ON goal_signal_results (workspace_id, goal_id, criterion_key, seq DESC);
