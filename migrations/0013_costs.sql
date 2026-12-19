CREATE TABLE usage_periods (
    workspace_id UUID NOT NULL,
    period_start DATE NOT NULL,
    period_end DATE NOT NULL,
    limit_amount BIGINT NOT NULL CHECK (limit_amount >= 0),
    currency CHAR(3) NOT NULL DEFAULT 'USD',
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, period_start),
    CHECK (period_end > period_start)
);

ALTER TABLE usage_periods ENABLE ROW LEVEL SECURITY;
ALTER TABLE usage_periods FORCE ROW LEVEL SECURITY;
CREATE POLICY usage_periods_workspace_isolation ON usage_periods
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

CREATE TABLE cost_reservations (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    goal_id UUID NOT NULL,
    period_start DATE NOT NULL,
    operation_kind TEXT NOT NULL CHECK (operation_kind IN (
        'transcription', 'paid_review', 'microvm', 'media', 'message', 'model', 'other'
    )),
    operation_key TEXT NOT NULL CHECK (length(trim(operation_key)) > 0),
    worst_case_amount BIGINT NOT NULL CHECK (worst_case_amount > 0),
    currency CHAR(3) NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('reserved', 'settled', 'released', 'uncertain')),
    covered_externally BOOLEAN NOT NULL DEFAULT false,
    reason TEXT NOT NULL DEFAULT '',
    created_by_user_id UUID NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, operation_kind, operation_key),
    FOREIGN KEY (workspace_id, goal_id) REFERENCES goals (workspace_id, id),
    FOREIGN KEY (workspace_id, period_start) REFERENCES usage_periods (workspace_id, period_start)
);
CREATE INDEX cost_reservations_goal_idx
    ON cost_reservations (workspace_id, goal_id, state);
CREATE INDEX cost_reservations_period_idx
    ON cost_reservations (workspace_id, period_start, state);

ALTER TABLE cost_reservations ENABLE ROW LEVEL SECURITY;
ALTER TABLE cost_reservations FORCE ROW LEVEL SECURITY;
CREATE POLICY cost_reservations_workspace_isolation ON cost_reservations
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));

CREATE TABLE usage_entries (
    workspace_id UUID NOT NULL,
    id UUID NOT NULL,
    reservation_id UUID NOT NULL,
    goal_id UUID NOT NULL,
    period_start DATE NOT NULL,
    receipt_key TEXT NOT NULL CHECK (length(trim(receipt_key)) > 0),
    entry_kind TEXT NOT NULL CHECK (entry_kind IN ('debit', 'credit_adjustment')),
    amount BIGINT NOT NULL CHECK (amount >= 0),
    external_amount BIGINT NOT NULL DEFAULT 0 CHECK (external_amount >= 0),
    currency CHAR(3) NOT NULL,
    reason TEXT NOT NULL DEFAULT '',
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, receipt_key),
    FOREIGN KEY (workspace_id, reservation_id) REFERENCES cost_reservations (workspace_id, id),
    FOREIGN KEY (workspace_id, goal_id) REFERENCES goals (workspace_id, id),
    FOREIGN KEY (workspace_id, period_start) REFERENCES usage_periods (workspace_id, period_start)
);
CREATE INDEX usage_entries_goal_idx ON usage_entries (workspace_id, goal_id, created_at);
CREATE INDEX usage_entries_period_idx ON usage_entries (workspace_id, period_start);

CREATE FUNCTION prevent_usage_entry_mutation() RETURNS trigger AS $$
BEGIN
    RAISE EXCEPTION 'usage_entries são imutáveis; use lançamento compensatório';
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER usage_entries_no_update
    BEFORE UPDATE OR DELETE ON usage_entries
    FOR EACH ROW EXECUTE FUNCTION prevent_usage_entry_mutation();

ALTER TABLE usage_entries ENABLE ROW LEVEL SECURITY;
ALTER TABLE usage_entries FORCE ROW LEVEL SECURITY;
CREATE POLICY usage_entries_workspace_isolation ON usage_entries
    USING (fio_workspace_matches(workspace_id))
    WITH CHECK (fio_workspace_matches(workspace_id));
