ALTER TABLE projects
    ADD COLUMN plan_state TEXT NOT NULL DEFAULT 'included',
    ADD CONSTRAINT projects_plan_state_check
        CHECK (plan_state IN ('included', 'plan_limited'));

CREATE INDEX projects_plan_state_idx
    ON projects (workspace_id, status, plan_state);
