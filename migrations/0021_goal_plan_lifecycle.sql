ALTER TABLE goal_plans
    ADD COLUMN interruption JSONB NOT NULL DEFAULT '{}'::jsonb
        CHECK (jsonb_typeof(interruption) = 'object'),
    ADD COLUMN cancelled_at TIMESTAMPTZ,
    ADD CONSTRAINT goal_plans_cancelled_at_required
        CHECK (status <> 'cancelled' OR cancelled_at IS NOT NULL);
