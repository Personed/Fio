ALTER TABLE installations
    ADD COLUMN plan_state TEXT NOT NULL DEFAULT 'plan_limited'
    CHECK (plan_state IN ('included', 'plan_limited'));

WITH trial_limit AS (
    SELECT integration_units
    FROM plan_catalog_versions
    WHERE plan_key = 'trial' AND lifecycle_status = 'active'
    ORDER BY version DESC
    LIMIT 1
), current_limits AS (
    SELECT up.workspace_id, catalog.integration_units
    FROM usage_periods up
    JOIN plan_catalog_versions catalog
      ON catalog.plan_key = up.plan_key AND catalog.version = up.catalog_version
    WHERE up.period_start <= CURRENT_DATE
      AND up.period_end > CURRENT_DATE
      AND up.access_state IN ('trialing', 'active')
), ranked AS (
    SELECT workspace_id, id,
           row_number() OVER (PARTITION BY workspace_id ORDER BY created_at, id) AS position
    FROM installations
    WHERE status = 'active'
)
UPDATE installations target
SET plan_state = CASE
    WHEN ranked.position <= COALESCE(current_limits.integration_units, trial_limit.integration_units, 0)
        THEN 'included'
    ELSE 'plan_limited'
END
FROM ranked
LEFT JOIN current_limits ON current_limits.workspace_id = ranked.workspace_id
CROSS JOIN trial_limit
WHERE target.workspace_id = ranked.workspace_id
  AND target.id = ranked.id;

CREATE INDEX installations_plan_state_idx
    ON installations (workspace_id, status, plan_state);

CREATE TABLE integration_plan_selection_events (
    workspace_id UUID NOT NULL REFERENCES workspaces(id),
    id UUID NOT NULL,
    installation_id UUID NOT NULL,
    idempotency_key TEXT NOT NULL,
    action TEXT NOT NULL CHECK (action IN ('include', 'exclude')),
    from_state TEXT NOT NULL,
    to_state TEXT NOT NULL,
    reason TEXT NOT NULL DEFAULT '',
    actor_user_id UUID NOT NULL REFERENCES users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, idempotency_key),
    FOREIGN KEY (workspace_id, installation_id)
        REFERENCES installations (workspace_id, id)
);

ALTER TABLE integration_plan_selection_events ENABLE ROW LEVEL SECURITY;
ALTER TABLE integration_plan_selection_events FORCE ROW LEVEL SECURITY;
CREATE POLICY integration_plan_selection_events_isolation ON integration_plan_selection_events
    USING (workspace_id = current_setting('app.workspace_id', true)::uuid)
    WITH CHECK (workspace_id = current_setting('app.workspace_id', true)::uuid);
