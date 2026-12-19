ALTER TABLE github_events
    ADD CONSTRAINT github_events_project_fk
    FOREIGN KEY (workspace_id, repository_id)
    REFERENCES projects (workspace_id, id);
