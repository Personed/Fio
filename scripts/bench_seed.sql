\set ON_ERROR_STOP on

DO $$
DECLARE
    w INTEGER;
    p INTEGER;
    g INTEGER;
    workspace UUID;
    owner UUID;
    installation UUID;
    project UUID;
    goal UUID;
BEGIN
    FOR w IN 1..100 LOOP
        workspace := ('00000000-0000-0000-0000-' || lpad(to_hex(w), 12, '0'))::uuid;
        owner := ('10000000-0000-0000-0000-' || lpad(to_hex(w), 12, '0'))::uuid;
        installation := ('20000000-0000-0000-0000-' || lpad(to_hex(w), 12, '0'))::uuid;

        PERFORM set_config('app.workspace_id', workspace::text, false);
        PERFORM set_config('app.user_id', owner::text, false);

        INSERT INTO users (id, external_id, display_name)
        VALUES (owner, 'bench-user-' || w, 'Usuário sintético ' || w);

        INSERT INTO workspaces (id, slug, name, owner_user_id)
        VALUES (workspace, 'bench-' || w, 'Espaço sintético ' || w, owner);

        INSERT INTO memberships (workspace_id, user_id, role)
        VALUES (workspace, owner, 'owner');

        INSERT INTO installations (workspace_id, id, provider, external_id, status)
        VALUES (workspace, installation, 'github', 'bench-installation-' || w, 'active');

        FOR p IN 1..3 LOOP
            project := ('30000000-0000-0000-0000-' || lpad(to_hex(w * 10 + p), 12, '0'))::uuid;
            INSERT INTO projects
                (workspace_id, id, installation_id, external_id, name, sync_state, status)
            VALUES
                (workspace, project, installation, 'bench-repo-' || w || '-' || p,
                 'Projeto sintético ' || w || '-' || p, 'ready', 'active');
        END LOOP;

        FOR g IN 1..10 LOOP
            goal := ('40000000-0000-0000-0000-' || lpad(to_hex(w * 100 + g), 12, '0'))::uuid;
            INSERT INTO goals
                (workspace_id, id, title, state, version, priority, budget_amount, budget_currency)
            VALUES
                (workspace, goal, 'Objetivo sintético ' || w || '-' || g,
                 'waiting_event', 1, 100 + g, 0, 'USD');
            INSERT INTO goal_revisions
                (workspace_id, goal_id, revision, title, interpretation, created_by_user_id)
            VALUES
                (workspace, goal, 1, 'Objetivo sintético ' || w || '-' || g,
                 jsonb_build_object('seed', 'capacity-v1'), owner);
            INSERT INTO criteria
                (workspace_id, goal_id, revision, criterion_key, description, required)
            VALUES
                (workspace, goal, 1, 'c1', 'Critério sintético de capacidade', true);
        END LOOP;

        INSERT INTO inbox_events
            (workspace_id, id, source, source_delivery_id, event_type, payload)
        SELECT
            workspace,
            ('50000000-0000-0000-0000-' || lpad(to_hex(w * 1000000 + n), 12, '0'))::uuid,
            'benchmark-history',
            'w' || w || '-event-' || n,
            'historical_synthetic',
            jsonb_build_object('seed', 'capacity-v1', 'workspace', w, 'sequence', n)
        FROM generate_series(1, 1000) AS n;
    END LOOP;
END $$;

ANALYZE inbox_events;
ANALYZE jobs;
ANALYZE job_queue_index;
ANALYZE goals;
ANALYZE projects;
