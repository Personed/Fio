ALTER TABLE job_queue_index
    ADD COLUMN last_claimed_at_unix BIGINT;

CREATE INDEX job_queue_workspace_claimed_idx
    ON job_queue_index (workspace_id, last_claimed_at_unix)
    WHERE last_claimed_at_unix IS NOT NULL;
