use fio_adapters::PostgresAdapter;
use sqlx::PgConnection;
use uuid::Uuid;

fn id(byte: u8) -> Uuid {
    Uuid::from_bytes([byte; 16])
}

struct Fixture {
    user: Uuid,
    workspace: Uuid,
    installation: Uuid,
    project: Uuid,
    goal: Uuid,
    client: Uuid,
    recipient_one: Uuid,
    recipient_two: Uuid,
    delivery_one: Uuid,
    delivery_two: Uuid,
    suffix: &'static str,
}

fn fixture_a() -> Fixture {
    Fixture {
        user: id(0x11),
        workspace: id(0x21),
        installation: id(0x31),
        project: id(0x41),
        goal: id(0x51),
        client: id(0x61),
        recipient_one: id(0x71),
        recipient_two: id(0x72),
        delivery_one: id(0x81),
        delivery_two: id(0x82),
        suffix: "a",
    }
}

fn fixture_b() -> Fixture {
    Fixture {
        user: id(0x12),
        workspace: id(0x22),
        installation: id(0x32),
        project: id(0x42),
        goal: id(0x52),
        client: id(0x62),
        recipient_one: id(0x73),
        recipient_two: id(0x74),
        delivery_one: id(0x83),
        delivery_two: id(0x84),
        suffix: "b",
    }
}

async fn begin_context(
    conn: &mut PgConnection,
    workspace: Uuid,
    user: Uuid,
) -> Result<(), sqlx::Error> {
    sqlx::query("BEGIN").execute(&mut *conn).await?;
    sqlx::query(
        "SELECT set_config('app.workspace_id', $1, true), set_config('app.user_id', $2, true)",
    )
    .bind(workspace.to_string())
    .bind(user.to_string())
    .execute(&mut *conn)
    .await?;
    Ok(())
}

async fn commit(conn: &mut PgConnection) -> Result<(), sqlx::Error> {
    sqlx::query("COMMIT").execute(&mut *conn).await?;
    Ok(())
}

async fn rollback(conn: &mut PgConnection) {
    let _ = sqlx::query("ROLLBACK").execute(&mut *conn).await;
}

async fn seed_fixture(conn: &mut PgConnection, fixture: &Fixture) -> Result<(), sqlx::Error> {
    begin_context(conn, fixture.workspace, fixture.user).await?;

    sqlx::query("INSERT INTO users (id, external_id, display_name) VALUES ($1, $2, $3)")
        .bind(fixture.user)
        .bind(format!("github-user-{}", fixture.suffix))
        .bind(format!("Dono {}", fixture.suffix))
        .execute(&mut *conn)
        .await?;
    sqlx::query("INSERT INTO workspaces (id, slug, name, owner_user_id) VALUES ($1, $2, $3, $4)")
        .bind(fixture.workspace)
        .bind(format!("workspace-{}", fixture.suffix))
        .bind(format!("Workspace {}", fixture.suffix))
        .bind(fixture.user)
        .execute(&mut *conn)
        .await?;
    sqlx::query("INSERT INTO memberships (workspace_id, user_id, role) VALUES ($1, $2, 'owner')")
        .bind(fixture.workspace)
        .bind(fixture.user)
        .execute(&mut *conn)
        .await?;
    sqlx::query(
        "INSERT INTO installations (workspace_id, id, provider, external_id, status) VALUES ($1, $2, 'github', $3, 'active')",
    )
    .bind(fixture.workspace)
    .bind(fixture.installation)
    .bind(format!("installation-{}", fixture.suffix))
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "INSERT INTO projects (workspace_id, id, installation_id, external_id, name, sync_state, status)
         VALUES ($1, $2, $3, $4, $5, 'ready', 'active')",
    )
    .bind(fixture.workspace)
    .bind(fixture.project)
    .bind(fixture.installation)
    .bind(format!("repo-{}", fixture.suffix))
    .bind(format!("projeto-{}", fixture.suffix))
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "INSERT INTO goals (workspace_id, id, title, state, version, priority) VALUES ($1, $2, $3, 'draft', 1, 100)",
    )
    .bind(fixture.workspace)
    .bind(fixture.goal)
    .bind(format!("objetivo-{}", fixture.suffix))
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "INSERT INTO goal_revisions (workspace_id, goal_id, revision, title, created_by_user_id)
         VALUES ($1, $2, 1, $3, $4)",
    )
    .bind(fixture.workspace)
    .bind(fixture.goal)
    .bind(format!("objetivo-{}", fixture.suffix))
    .bind(fixture.user)
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "INSERT INTO goal_projects (workspace_id, goal_id, revision, project_id, role)
         VALUES ($1, $2, 1, $3, 'target')",
    )
    .bind(fixture.workspace)
    .bind(fixture.goal)
    .bind(fixture.project)
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "INSERT INTO criteria (workspace_id, goal_id, revision, criterion_key, description)
         VALUES ($1, $2, 1, 'c1', 'critério sintético')",
    )
    .bind(fixture.workspace)
    .bind(fixture.goal)
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "INSERT INTO clients (workspace_id, id, external_ref, display_name, responsible_user_id)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(fixture.workspace)
    .bind(fixture.client)
    .bind(format!("client-{}", fixture.suffix))
    .bind(format!("Cliente {}", fixture.suffix))
    .bind(fixture.user)
    .execute(&mut *conn)
    .await?;
    for (recipient, email) in [
        (
            fixture.recipient_one,
            format!("um-{}@example.test", fixture.suffix),
        ),
        (
            fixture.recipient_two,
            format!("dois-{}@example.test", fixture.suffix),
        ),
    ] {
        sqlx::query(
            "INSERT INTO recipients (workspace_id, id, client_id, display_name, email, channel)
             VALUES ($1, $2, $3, $4, $5, 'email')",
        )
        .bind(fixture.workspace)
        .bind(recipient)
        .bind(fixture.client)
        .bind(format!("Destinatário {}", email))
        .bind(email)
        .execute(&mut *conn)
        .await?;
    }
    for (delivery, recipient) in [
        (fixture.delivery_one, fixture.recipient_one),
        (fixture.delivery_two, fixture.recipient_two),
    ] {
        sqlx::query(
            "INSERT INTO deliveries (workspace_id, id, project_id, source, client_id, recipient_id, title, status)
             VALUES ($1, $2, $3, 'goal', $4, $5, 'entrega sintética', 'pending')",
        )
        .bind(fixture.workspace)
        .bind(delivery)
        .bind(fixture.project)
        .bind(fixture.client)
        .bind(recipient)
        .execute(&mut *conn)
        .await?;
    }

    commit(conn).await
}

async fn scalar_in_context(
    conn: &mut PgConnection,
    fixture: &Fixture,
    sql: &str,
) -> Result<i64, sqlx::Error> {
    begin_context(conn, fixture.workspace, fixture.user).await?;
    let value = sqlx::query_scalar::<_, i64>(sql)
        .fetch_one(&mut *conn)
        .await?;
    commit(conn).await?;
    Ok(value)
}

#[tokio::test]
async fn isola_workspaces_em_postgresql_real_com_pool_de_tamanho_um()
-> Result<(), Box<dyn std::error::Error>> {
    let Ok(database_url) = std::env::var("FIO_TEST_DATABASE_URL") else {
        eprintln!("pulando: defina FIO_TEST_DATABASE_URL");
        return Ok(());
    };
    let migration_url = std::env::var("FIO_TEST_MIGRATION_DATABASE_URL")
        .expect("defina FIO_TEST_MIGRATION_DATABASE_URL");

    let migrator = PostgresAdapter::lazy(&migration_url, 1)?;
    migrator.migrate().await?;
    let adapter = PostgresAdapter::lazy(&database_url, 1)?;
    let mut conn = adapter.pool().acquire().await?;

    let fixture_a = fixture_a();
    let fixture_b = fixture_b();
    seed_fixture(&mut conn, &fixture_a).await?;
    seed_fixture(&mut conn, &fixture_b).await?;

    assert_eq!(
        scalar_in_context(&mut conn, &fixture_a, "SELECT count(*) FROM projects").await?,
        1
    );
    assert_eq!(
        scalar_in_context(&mut conn, &fixture_b, "SELECT count(*) FROM projects").await?,
        1
    );
    assert_eq!(
        scalar_in_context(
            &mut conn,
            &fixture_a,
            "SELECT count(*) FROM projects WHERE workspace_id = '22222222-2222-2222-2222-222222222222'"
        )
        .await?,
        0
    );

    sqlx::query("BEGIN").execute(&mut *conn).await?;
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM projects")
            .fetch_one(&mut *conn)
            .await?,
        0
    );
    assert_eq!(
        sqlx::query("UPDATE projects SET name = 'indevido'")
            .execute(&mut *conn)
            .await?
            .rows_affected(),
        0
    );
    assert_eq!(
        sqlx::query("DELETE FROM projects")
            .execute(&mut *conn)
            .await?
            .rows_affected(),
        0
    );
    commit(&mut conn).await?;

    begin_context(&mut conn, fixture_b.workspace, fixture_b.user).await?;
    assert_eq!(
        sqlx::query("UPDATE projects SET name = 'indevido' WHERE workspace_id = $1 AND id = $2")
            .bind(fixture_a.workspace)
            .bind(fixture_a.project)
            .execute(&mut *conn)
            .await?
            .rows_affected(),
        0
    );
    assert_eq!(
        sqlx::query("DELETE FROM projects WHERE workspace_id = $1 AND id = $2")
            .bind(fixture_a.workspace)
            .bind(fixture_a.project)
            .execute(&mut *conn)
            .await?
            .rows_affected(),
        0
    );
    commit(&mut conn).await?;

    begin_context(&mut conn, fixture_a.workspace, fixture_a.user).await?;
    let cross_reference = sqlx::query(
        "INSERT INTO projects (workspace_id, id, installation_id, external_id, name, sync_state, status)
         VALUES ($1, $2, $3, 'cross-repo', 'referência cruzada', 'pending', 'active')",
    )
    .bind(fixture_a.workspace)
    .bind(id(0x99))
    .bind(fixture_b.installation)
    .execute(&mut *conn)
    .await;
    assert!(cross_reference.is_err());
    rollback(&mut conn).await;

    begin_context(&mut conn, fixture_a.workspace, fixture_a.user).await?;
    let duplicate_delivery = sqlx::query(
        "INSERT INTO deliveries (workspace_id, id, project_id, source, client_id, recipient_id, title, status)
         VALUES ($1, $2, $3, 'goal', $4, $5, 'duplicada', 'pending')",
    )
    .bind(fixture_a.workspace)
    .bind(id(0x98))
    .bind(fixture_a.project)
    .bind(fixture_a.client)
    .bind(fixture_a.recipient_one)
    .execute(&mut *conn)
    .await;
    assert!(duplicate_delivery.is_err());
    rollback(&mut conn).await;

    assert_eq!(
        scalar_in_context(&mut conn, &fixture_a, "SELECT count(*) FROM clients").await?,
        1
    );
    assert_eq!(
        scalar_in_context(&mut conn, &fixture_a, "SELECT count(*) FROM recipients").await?,
        2
    );
    assert_eq!(
        scalar_in_context(&mut conn, &fixture_a, "SELECT count(*) FROM deliveries").await?,
        2
    );
    assert_eq!(
        scalar_in_context(&mut conn, &fixture_a, "SELECT count(*) FROM goal_projects").await?,
        1
    );
    assert_eq!(
        scalar_in_context(&mut conn, &fixture_b, "SELECT count(*) FROM goal_projects").await?,
        1
    );

    Ok(())
}
