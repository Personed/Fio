use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use sqlx::Row;
use uuid::Uuid;

use crate::AppState;
use crate::auth::{authenticate, set_context, valid_csrf};

const SERVICE_REVISION: &str = "0025-goal-dependencies-v1";

#[derive(Deserialize)]
pub struct CreateGoalDependencyRequest {
    predecessor_goal_id: Uuid,
    criterion_key: String,
    #[serde(default)]
    expected_revision: Option<i32>,
    #[serde(default)]
    fact_scope: Option<serde_json::Value>,
    #[serde(default)]
    release_mode: Option<String>,
}

fn error(status: StatusCode, code: &str, message: &str) -> Response {
    (
        status,
        Json(serde_json::json!({"error": code, "message": message})),
    )
        .into_response()
}

fn validate_fact_scope(scope: &serde_json::Value) -> Result<(), String> {
    let Some(object) = scope.as_object() else {
        return Err("fact_scope precisa ser um objeto".into());
    };
    if scope.to_string().len() > 2_000 {
        return Err("fact_scope excede o limite".into());
    }
    for (key, value) in object {
        match key.as_str() {
            "signal_types" => {
                let Some(items) = value.as_array() else {
                    return Err("signal_types precisa ser uma lista".into());
                };
                if items.is_empty() || items.len() > 5 {
                    return Err("signal_types precisa ter entre 1 e 5 tipos".into());
                }
                for item in items {
                    if !matches!(
                        item.as_str(),
                        Some("github.check_run" | "github.push" | "goal.proof")
                    ) {
                        return Err("signal_types contém tipo fora do escopo suportado".into());
                    }
                }
            }
            "project_ids" => {
                let Some(items) = value.as_array() else {
                    return Err("project_ids precisa ser uma lista".into());
                };
                if items.is_empty() || items.len() > 5 {
                    return Err("project_ids precisa ter entre 1 e 5 projetos".into());
                }
                for item in items {
                    let Some(text) = item.as_str() else {
                        return Err("project_ids precisa conter UUIDs textuais".into());
                    };
                    if Uuid::parse_str(text).is_err() {
                        return Err("project_ids contém UUID inválido".into());
                    }
                }
            }
            _ => return Err("fact_scope aceita somente signal_types e project_ids".into()),
        }
    }
    Ok(())
}

fn dependency_json(row: &sqlx::postgres::PgRow) -> serde_json::Value {
    serde_json::json!({
        "predecessor_goal_id": row.get::<Uuid, _>("predecessor_goal_id"),
        "dependent_goal_id": row.get::<Uuid, _>("dependent_goal_id"),
        "criterion_key": row.get::<String, _>("criterion_key"),
        "expected_revision": row.get::<i32, _>("expected_revision"),
        "fact_scope": row.get::<serde_json::Value, _>("fact_scope"),
        "release_condition": row.get::<serde_json::Value, _>("release_condition"),
        "release_mode": row.get::<String, _>("release_mode"),
        "revision_vector": row.get::<serde_json::Value, _>("revision_vector"),
        "status": row.get::<String, _>("status"),
        "version": row.get::<i32, _>("version"),
        "created_at": row.get::<chrono::DateTime<chrono::Utc>, _>("created_at").to_rfc3339(),
        "updated_at": row.get::<chrono::DateTime<chrono::Utc>, _>("updated_at").to_rfc3339(),
    })
}

async fn cycle_exists(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    dependent_goal_id: Uuid,
    predecessor_goal_id: Uuid,
) -> Result<bool, sqlx::Error> {
    let found = sqlx::query_scalar::<_, i32>(
        "WITH RECURSIVE chain(node) AS (
           SELECT dependent_goal_id
           FROM dependencies
           WHERE workspace_id = $1 AND predecessor_goal_id = $2 AND status = 'active'
           UNION
           SELECT d.dependent_goal_id
           FROM dependencies d
           JOIN chain c ON d.predecessor_goal_id = c.node
           WHERE d.workspace_id = $1 AND d.status = 'active'
         )
         SELECT 1 FROM chain WHERE node = $3 LIMIT 1",
    )
    .bind(workspace_id)
    .bind(dependent_goal_id)
    .bind(predecessor_goal_id)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(found.is_some())
}

#[allow(clippy::too_many_arguments)]
async fn apply_use_stable_choice_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    actor_user_id: Uuid,
    predecessor_goal_id: Uuid,
    dependent_goal_id: Uuid,
    criterion_key: &str,
    expected_revision: i32,
    revision_vector: &serde_json::Value,
) -> Result<(), sqlx::Error> {
    let dependent = sqlx::query(
        "SELECT g.id, g.state, g.version,
                (SELECT max(r.revision) FROM goal_revisions r WHERE r.workspace_id = g.workspace_id AND r.goal_id = g.id) AS revision,
                (SELECT r.interpretation FROM goal_revisions r WHERE r.workspace_id = g.workspace_id AND r.goal_id = g.id ORDER BY r.revision DESC LIMIT 1) AS interpretation
         FROM goals g
         WHERE g.workspace_id = $1 AND g.id = $2
         FOR UPDATE",
    )
    .bind(workspace_id)
    .bind(dependent_goal_id)
    .fetch_optional(&mut **tx)
    .await?;
    let Some(dependent) = dependent else {
        return Ok(());
    };
    let event_key = format!("choice:use-stable:{expected_revision}");
    let plan_affected = crate::plans::apply_dependency_signal_to_plan_waits_tx(
        tx,
        workspace_id,
        dependent_goal_id,
        predecessor_goal_id,
        criterion_key,
        "owner_choice",
        &event_key,
        "use_stable",
    )
    .await?;
    if plan_affected > 0 {
        insert_dependency_event(
            tx,
            workspace_id,
            predecessor_goal_id,
            dependent_goal_id,
            criterion_key,
            &event_key,
            "choice_applied",
            "escolha do dono aplicada: usar a versão estável nesta entrega e registrar a correção para a próxima",
            serde_json::json!({
                "release_mode": "use_stable",
                "preserved_revision": expected_revision,
                "revision_vector": revision_vector,
                "actor_user_id": actor_user_id,
                "plan_steps_resumed": plan_affected,
                "model_invocations": 0,
            }),
        )
        .await?;
        return Ok(());
    }
    if dependent.get::<String, _>("state") != "waiting_event" {
        return Ok(());
    }
    let interpretation = dependent.get::<serde_json::Value, _>("interpretation");
    let wait = interpretation
        .get("wait_condition")
        .cloned()
        .unwrap_or_default();
    let matches = wait.get("event").and_then(|value| value.as_str()) == Some("goal_dependency")
        && wait
            .get("predecessor_goal_id")
            .and_then(|value| value.as_str())
            == Some(predecessor_goal_id.to_string().as_str())
        && wait.get("criterion_key").and_then(|value| value.as_str()) == Some(criterion_key);
    if !matches {
        return Ok(());
    }
    let inserted = insert_dependency_event(
        tx,
        workspace_id,
        predecessor_goal_id,
        dependent_goal_id,
        criterion_key,
        &event_key,
        "choice_applied",
        "escolha do dono aplicada: usar a versão estável nesta entrega e registrar a correção para a próxima",
        serde_json::json!({
            "release_mode": "use_stable",
            "preserved_revision": expected_revision,
            "revision_vector": revision_vector,
            "actor_user_id": actor_user_id,
            "model_invocations": 0,
        }),
    )
    .await?;
    if inserted == 0 {
        return Ok(());
    }
    let new_version = dependent.get::<i32, _>("version") + 1;
    let updated = sqlx::query(
        "UPDATE goals SET state = 'ready', version = $4, updated_at = now()
         WHERE workspace_id = $1 AND id = $2 AND version = $3 AND state = 'waiting_event'",
    )
    .bind(workspace_id)
    .bind(dependent_goal_id)
    .bind(dependent.get::<i32, _>("version"))
    .bind(new_version)
    .execute(&mut **tx)
    .await?;
    if updated.rows_affected() == 0 {
        return Err(sqlx::Error::RowNotFound);
    }
    crate::goals::insert_goal_history(
        tx,
        workspace_id,
        dependent_goal_id,
        dependent.get::<i32, _>("revision"),
        Some("waiting_event"),
        "ready",
        Some(actor_user_id),
        "escolha use_stable aplicada; versão atual preservada e correção futura será registrada para a próxima entrega",
        serde_json::json!({
            "predecessor_goal_id": predecessor_goal_id,
            "criterion_key": criterion_key,
            "release_mode": "use_stable",
            "preserved_revision": expected_revision,
            "revision_vector": revision_vector,
            "model_invocations": 0,
        }),
    )
    .await?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn apply_wait_fix_hold_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    actor_user_id: Uuid,
    predecessor_goal_id: Uuid,
    dependent_goal_id: Uuid,
    criterion_key: &str,
    expected_revision: i32,
    revision_vector: &serde_json::Value,
) -> Result<(), sqlx::Error> {
    let dependent = sqlx::query(
        "SELECT g.id, g.state, g.version,
                (SELECT max(r.revision) FROM goal_revisions r WHERE r.workspace_id = g.workspace_id AND r.goal_id = g.id) AS revision
         FROM goals g
         WHERE g.workspace_id = $1 AND g.id = $2
         FOR UPDATE",
    )
    .bind(workspace_id)
    .bind(dependent_goal_id)
    .fetch_optional(&mut **tx)
    .await?;
    let Some(dependent) = dependent else {
        return Ok(());
    };
    let event_key = format!("choice:wait-fix:{expected_revision}");
    insert_dependency_event(
        tx,
        workspace_id,
        predecessor_goal_id,
        dependent_goal_id,
        criterion_key,
        &event_key,
        "waiting_for_fix",
        "escolha do dono registrada: aguardar a correção específica antes de retomar a entrega",
        serde_json::json!({
            "release_mode": "wait_fix",
            "expected_revision": expected_revision,
            "revision_vector": revision_vector,
            "actor_user_id": actor_user_id,
            "dependent_state": dependent.get::<String, _>("state"),
            "model_invocations": 0,
        }),
    )
    .await?;
    if dependent.get::<String, _>("state") != "ready" {
        return Ok(());
    }
    let active_plan = sqlx::query_scalar::<_, i32>(
        "SELECT 1 FROM goal_plans
         WHERE workspace_id = $1 AND goal_id = $2 AND status = 'active' LIMIT 1",
    )
    .bind(workspace_id)
    .bind(dependent_goal_id)
    .fetch_optional(&mut **tx)
    .await?;
    if active_plan.is_some() {
        return Ok(());
    }
    let new_version = dependent.get::<i32, _>("version") + 1;
    let updated = sqlx::query(
        "UPDATE goals SET state = 'waiting_event', version = $4, updated_at = now()
         WHERE workspace_id = $1 AND id = $2 AND version = $3 AND state = 'ready'",
    )
    .bind(workspace_id)
    .bind(dependent_goal_id)
    .bind(dependent.get::<i32, _>("version"))
    .bind(new_version)
    .execute(&mut **tx)
    .await?;
    if updated.rows_affected() == 0 {
        return Err(sqlx::Error::RowNotFound);
    }
    crate::goals::insert_goal_history(
        tx,
        workspace_id,
        dependent_goal_id,
        dependent.get::<i32, _>("revision"),
        Some("ready"),
        "waiting_event",
        Some(actor_user_id),
        "escolha wait_fix aplicada; entrega atual mantida em espera da dependência explícita",
        serde_json::json!({
            "predecessor_goal_id": predecessor_goal_id,
            "criterion_key": criterion_key,
            "release_mode": "wait_fix",
            "revision_vector": revision_vector,
            "model_invocations": 0,
        }),
    )
    .await?;
    Ok(())
}

pub async fn remove_dependencies_for_project_access_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    installation_id: Uuid,
    project_id: Option<Uuid>,
) -> Result<u64, sqlx::Error> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(format!("goal-dependencies:{workspace_id}"))
        .execute(&mut **tx)
        .await?;
    let rows = sqlx::query(
        "SELECT d.*, p.id AS revoked_project_id
         FROM dependencies d
         JOIN projects p
           ON p.workspace_id = d.workspace_id
          AND p.installation_id = $2
         WHERE d.workspace_id = $1
           AND d.status = 'active'
           AND ($3::uuid IS NULL OR p.id = $3)
           AND (
             d.fact_scope->'project_ids' ? p.id::text
             OR EXISTS (
               SELECT 1 FROM goal_projects gp
               WHERE gp.workspace_id = d.workspace_id
                 AND gp.project_id = p.id
                 AND (gp.goal_id = d.predecessor_goal_id OR gp.goal_id = d.dependent_goal_id)
             )
           )
         ORDER BY d.created_at, d.dependent_goal_id
         FOR UPDATE OF d",
    )
    .bind(workspace_id)
    .bind(installation_id)
    .bind(project_id)
    .fetch_all(&mut **tx)
    .await?;
    let mut removed = 0_u64;
    for row in rows {
        let predecessor_goal_id = row.get::<Uuid, _>("predecessor_goal_id");
        let dependent_goal_id = row.get::<Uuid, _>("dependent_goal_id");
        let criterion_key = row.get::<String, _>("criterion_key");
        let revoked_project_id = row.get::<Uuid, _>("revoked_project_id");
        let event_key = format!("access-revoked:{installation_id}:{revoked_project_id}");
        let updated = sqlx::query(
            "UPDATE dependencies
             SET status = 'removed', version = version + 1, updated_at = now()
             WHERE workspace_id = $1 AND predecessor_goal_id = $2 AND dependent_goal_id = $3
               AND criterion_key = $4 AND status = 'active'",
        )
        .bind(workspace_id)
        .bind(predecessor_goal_id)
        .bind(dependent_goal_id)
        .bind(&criterion_key)
        .execute(&mut **tx)
        .await?;
        if updated.rows_affected() == 0 {
            continue;
        }
        removed += 1;
        insert_dependency_event(
            tx,
            workspace_id,
            predecessor_goal_id,
            dependent_goal_id,
            &criterion_key,
            &event_key,
            "removed",
            "vínculo removido porque o acesso ao projeto foi revogado; fatos futuros não retomam o dependente",
            serde_json::json!({
                "installation_id": installation_id,
                "revoked_project_id": revoked_project_id,
                "fact_scope": row.get::<serde_json::Value, _>("fact_scope"),
                "revision_vector": row.get::<serde_json::Value, _>("revision_vector"),
                "model_invocations": 0,
            }),
        )
        .await?;
    }
    Ok(removed)
}

pub async fn create_goal_dependency(
    State(state): State<AppState>,
    Path(dependent_goal_id): Path<Uuid>,
    headers: HeaderMap,
    Json(request): Json<CreateGoalDependencyRequest>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let criterion_key = request.criterion_key.trim().to_string();
    let release_mode = request
        .release_mode
        .unwrap_or_else(|| "wait_fix".into())
        .trim()
        .to_string();
    let fact_scope = request.fact_scope.unwrap_or_else(|| serde_json::json!({}));
    if request.predecessor_goal_id == dependent_goal_id {
        return error(
            StatusCode::CONFLICT,
            "dependency_cycle",
            "um objetivo não pode depender dele mesmo",
        );
    }
    if criterion_key.is_empty() || criterion_key.chars().count() > 120 {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_criterion",
            "criterion_key precisa ter entre 1 e 120 caracteres",
        );
    }
    if !matches!(release_mode.as_str(), "wait_fix" | "use_stable") {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_release_mode",
            "release_mode precisa ser wait_fix ou use_stable",
        );
    }
    if let Err(message) = validate_fact_scope(&fact_scope) {
        return error(StatusCode::BAD_REQUEST, "invalid_fact_scope", &message);
    }

    let mut tx = match state.db.pool().begin().await {
        Ok(tx) => tx,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if set_context(&mut tx, auth.workspace_id, auth.user_id)
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(format!("goal-dependencies:{}", auth.workspace_id))
        .execute(&mut *tx)
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let goals = sqlx::query(
        "SELECT id, state, version FROM goals
         WHERE workspace_id = $1 AND id IN ($2, $3)
         ORDER BY id
         FOR UPDATE",
    )
    .bind(auth.workspace_id)
    .bind(request.predecessor_goal_id)
    .bind(dependent_goal_id)
    .fetch_all(&mut *tx)
    .await;
    let Ok(goals) = goals else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    if goals.len() != 2 {
        return error(
            StatusCode::NOT_FOUND,
            "goal_not_found",
            "objetivo predecessor ou dependente não existe neste espaço",
        );
    }
    for goal in &goals {
        let state_name = goal.get::<String, _>("state");
        if matches!(state_name.as_str(), "cancelled" | "succeeded" | "failed") {
            return error(
                StatusCode::CONFLICT,
                "goal_terminal",
                "objetivos terminais não podem receber novo vínculo",
            );
        }
    }
    let revision = sqlx::query_scalar::<_, i32>(
        "SELECT COALESCE(max(revision), 0) FROM goal_revisions
         WHERE workspace_id = $1 AND goal_id = $2",
    )
    .bind(auth.workspace_id)
    .bind(request.predecessor_goal_id)
    .fetch_one(&mut *tx)
    .await;
    let Ok(current_revision) = revision else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let expected_revision = request.expected_revision.unwrap_or(current_revision);
    if expected_revision <= 0 || expected_revision > current_revision {
        return error(
            StatusCode::CONFLICT,
            "invalid_expected_revision",
            "a revisão esperada precisa existir no predecessor atual",
        );
    }
    let criterion_exists = sqlx::query_scalar::<_, i32>(
        "SELECT 1 FROM criteria
         WHERE workspace_id = $1 AND goal_id = $2 AND revision = $3 AND criterion_key = $4",
    )
    .bind(auth.workspace_id)
    .bind(request.predecessor_goal_id)
    .bind(expected_revision)
    .bind(&criterion_key)
    .fetch_optional(&mut *tx)
    .await;
    let Ok(criterion_exists) = criterion_exists else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    if criterion_exists.is_none() {
        return error(
            StatusCode::CONFLICT,
            "criterion_not_in_predecessor_revision",
            "o critério precisa existir na revisão esperada do predecessor",
        );
    }
    let dependent_wait = sqlx::query_scalar::<_, serde_json::Value>(
        "SELECT interpretation FROM goal_revisions
         WHERE workspace_id = $1 AND goal_id = $2
         ORDER BY revision DESC LIMIT 1",
    )
    .bind(auth.workspace_id)
    .bind(dependent_goal_id)
    .fetch_optional(&mut *tx)
    .await;
    let Ok(dependent_wait) = dependent_wait else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    match cycle_exists(
        &mut tx,
        auth.workspace_id,
        dependent_goal_id,
        request.predecessor_goal_id,
    )
    .await
    {
        Ok(false) => {}
        Ok(true) => {
            return error(
                StatusCode::CONFLICT,
                "dependency_cycle",
                "o vínculo criaria um ciclo entre objetivos",
            );
        }
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }

    if let Some(interpretation) = dependent_wait {
        let wait = interpretation
            .get("wait_condition")
            .cloned()
            .unwrap_or_default();
        if !wait.is_null() && wait != serde_json::json!({}) {
            let matches_goal = wait
                .get("predecessor_goal_id")
                .and_then(|value| value.as_str())
                == Some(request.predecessor_goal_id.to_string().as_str());
            let matches_criterion = wait.get("criterion_key").and_then(|value| value.as_str())
                == Some(criterion_key.as_str());
            let matches_dependency = wait.get("event").and_then(|value| value.as_str())
                == Some("goal_dependency")
                && matches_goal
                && matches_criterion;
            if !matches_dependency {
                return error(
                    StatusCode::CONFLICT,
                    "dependency_wait_mismatch",
                    "a espera atual do dependente aponta para outro evento, predecessor ou critério",
                );
            }
        }
    }
    let dependent_revision = sqlx::query_scalar::<_, i32>(
        "SELECT COALESCE(max(revision), 0) FROM goal_revisions
         WHERE workspace_id = $1 AND goal_id = $2",
    )
    .bind(auth.workspace_id)
    .bind(dependent_goal_id)
    .fetch_one(&mut *tx)
    .await;
    let Ok(dependent_revision) = dependent_revision else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let project_rows = sqlx::query(
        "SELECT gp.goal_id, gp.revision, gp.project_id, p.head_sha
         FROM goal_projects gp
         JOIN projects p
           ON p.workspace_id = gp.workspace_id
          AND p.id = gp.project_id
         JOIN LATERAL (
           SELECT max(r.revision) AS revision
           FROM goal_revisions r
           WHERE r.workspace_id = gp.workspace_id AND r.goal_id = gp.goal_id
         ) current ON current.revision = gp.revision
         WHERE gp.workspace_id = $1 AND gp.goal_id IN ($2, $3)
         ORDER BY gp.goal_id, gp.project_id",
    )
    .bind(auth.workspace_id)
    .bind(request.predecessor_goal_id)
    .bind(dependent_goal_id)
    .fetch_all(&mut *tx)
    .await;
    let Ok(project_rows) = project_rows else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let mut predecessor_projects = Vec::new();
    let mut dependent_projects = Vec::new();
    for row in project_rows {
        let item = serde_json::json!({
            "project_id": row.get::<Uuid, _>("project_id"),
            "goal_revision": row.get::<i32, _>("revision"),
            "head_sha": row.get::<Option<String>, _>("head_sha"),
        });
        if row.get::<Uuid, _>("goal_id") == request.predecessor_goal_id {
            predecessor_projects.push(item);
        } else {
            dependent_projects.push(item);
        }
    }
    let revision_vector = serde_json::json!({
        "service": "fio-server",
        "service_revision": SERVICE_REVISION,
        "application_protocol": "goal-dependency-v1",
        "predecessor_goal_revision": expected_revision,
        "dependent_goal_revision": dependent_revision,
        "applications": {
            "predecessor": predecessor_projects,
            "dependent": dependent_projects,
        },
    });
    let release_condition = serde_json::json!({"result": "proven", "revision": "exact"});
    let inserted = sqlx::query(
        "INSERT INTO dependencies
         (workspace_id, predecessor_goal_id, dependent_goal_id, criterion_key, expected_revision,
          fact_scope, release_mode, release_condition, revision_vector, created_by_user_id)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)
         ON CONFLICT (workspace_id, predecessor_goal_id, dependent_goal_id, criterion_key) DO NOTHING
         RETURNING *",
    )
    .bind(auth.workspace_id)
    .bind(request.predecessor_goal_id)
    .bind(dependent_goal_id)
    .bind(&criterion_key)
    .bind(expected_revision)
    .bind(&fact_scope)
    .bind(&release_mode)
    .bind(&release_condition)
    .bind(&revision_vector)
    .bind(auth.user_id)
    .fetch_optional(&mut *tx)
    .await;
    let row = match inserted {
        Ok(Some(row)) => row,
        Ok(None) => {
            let existing = sqlx::query(
                "SELECT * FROM dependencies
                 WHERE workspace_id = $1 AND predecessor_goal_id = $2 AND dependent_goal_id = $3 AND criterion_key = $4",
            )
            .bind(auth.workspace_id)
            .bind(request.predecessor_goal_id)
            .bind(dependent_goal_id)
            .bind(&criterion_key)
            .fetch_optional(&mut *tx)
            .await;
            let Ok(Some(existing)) = existing else {
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            };
            let same = existing.get::<i32, _>("expected_revision") == expected_revision
                && existing.get::<serde_json::Value, _>("fact_scope") == fact_scope
                && existing.get::<String, _>("release_mode") == release_mode
                && existing.get::<String, _>("status") == "active";
            if !same {
                return error(
                    StatusCode::CONFLICT,
                    "dependency_conflict",
                    "já existe vínculo com outra revisão, escopo ou modo para esta chave",
                );
            }
            if tx.commit().await.is_err() {
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            }
            return (StatusCode::OK, Json(dependency_json(&existing))).into_response();
        }
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if release_mode == "wait_fix"
        && apply_wait_fix_hold_tx(
            &mut tx,
            auth.workspace_id,
            auth.user_id,
            request.predecessor_goal_id,
            dependent_goal_id,
            &criterion_key,
            expected_revision,
            &revision_vector,
        )
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if release_mode == "use_stable"
        && apply_use_stable_choice_tx(
            &mut tx,
            auth.workspace_id,
            auth.user_id,
            request.predecessor_goal_id,
            dependent_goal_id,
            &criterion_key,
            expected_revision,
            &revision_vector,
        )
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if apply_retroactive_dependency_signals_tx(
        &mut tx,
        auth.workspace_id,
        request.predecessor_goal_id,
        expected_revision,
        &criterion_key,
    )
    .await
    .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let body = dependency_json(&row);
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (StatusCode::CREATED, Json(body)).into_response()
}

pub async fn list_goal_dependencies(
    State(state): State<AppState>,
    Path(goal_id): Path<Uuid>,
    headers: HeaderMap,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    let mut tx = match state.db.pool().begin().await {
        Ok(tx) => tx,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if set_context(&mut tx, auth.workspace_id, auth.user_id)
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let rows = sqlx::query(
        "SELECT * FROM dependencies
         WHERE workspace_id = $1 AND (predecessor_goal_id = $2 OR dependent_goal_id = $2)
         ORDER BY created_at, criterion_key",
    )
    .bind(auth.workspace_id)
    .bind(goal_id)
    .fetch_all(&mut *tx)
    .await;
    let Ok(rows) = rows else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let events = sqlx::query(
        "SELECT predecessor_goal_id, dependent_goal_id, criterion_key, event_key, event_type, reason, payload, created_at
         FROM dependency_events
         WHERE workspace_id = $1 AND (predecessor_goal_id = $2 OR dependent_goal_id = $2)
         ORDER BY created_at, event_key
         LIMIT 100",
    )
    .bind(auth.workspace_id)
    .bind(goal_id)
    .fetch_all(&mut *tx)
    .await;
    let Ok(events) = events else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    Json(serde_json::json!({
        "dependencies": rows.iter().map(dependency_json).collect::<Vec<_>>(),
        "events": events.iter().map(|row| serde_json::json!({
            "predecessor_goal_id": row.get::<Uuid, _>("predecessor_goal_id"),
            "dependent_goal_id": row.get::<Uuid, _>("dependent_goal_id"),
            "criterion_key": row.get::<String, _>("criterion_key"),
            "event_key": row.get::<String, _>("event_key"),
            "event_type": row.get::<String, _>("event_type"),
            "reason": row.get::<String, _>("reason"),
            "payload": row.get::<serde_json::Value, _>("payload"),
            "created_at": row.get::<chrono::DateTime<chrono::Utc>, _>("created_at").to_rfc3339(),
        })).collect::<Vec<_>>(),
    }))
    .into_response()
}

async fn apply_retroactive_dependency_signals_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    predecessor_goal_id: Uuid,
    expected_revision: i32,
    criterion_key: &str,
) -> Result<(), sqlx::Error> {
    let signals = sqlx::query(
        "SELECT s.revision, s.signal_type, s.signal_key, s.result, s.source_event_id, gp.project_id
         FROM goal_signal_results s
         JOIN goal_projects gp
           ON gp.workspace_id = s.workspace_id
          AND gp.goal_id = s.goal_id
          AND gp.revision = s.revision
         WHERE s.workspace_id = $1
           AND s.goal_id = $2
           AND s.revision = $3
           AND s.criterion_key = $4
           AND s.result = 'proven'
           AND s.source_event_id IS NOT NULL
         ORDER BY s.created_at DESC
         LIMIT 10",
    )
    .bind(workspace_id)
    .bind(predecessor_goal_id)
    .bind(expected_revision)
    .bind(criterion_key)
    .fetch_all(&mut **tx)
    .await?;
    for signal in signals {
        apply_dependency_signal_tx(
            tx,
            workspace_id,
            predecessor_goal_id,
            signal.get::<i32, _>("revision"),
            signal.get::<Uuid, _>("project_id"),
            criterion_key,
            signal.get::<String, _>("signal_type").as_str(),
            signal.get::<String, _>("signal_key").as_str(),
            signal.get::<String, _>("result").as_str(),
            signal.get::<Uuid, _>("source_event_id"),
        )
        .await?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn apply_dependency_signal_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    predecessor_goal_id: Uuid,
    predecessor_revision: i32,
    project_id: Uuid,
    criterion_key: &str,
    signal_type: &str,
    signal_key: &str,
    result: &str,
    source_event_id: Uuid,
) -> Result<(), sqlx::Error> {
    let dependencies = sqlx::query(
        "SELECT * FROM dependencies
         WHERE workspace_id = $1 AND predecessor_goal_id = $2 AND criterion_key = $3 AND status = 'active'
         FOR UPDATE",
    )
    .bind(workspace_id)
    .bind(predecessor_goal_id)
    .bind(criterion_key)
    .fetch_all(&mut **tx)
    .await?;
    for dependency in dependencies {
        let dependent_goal_id = dependency.get::<Uuid, _>("dependent_goal_id");
        let expected_revision = dependency.get::<i32, _>("expected_revision");
        let release_mode = dependency.get::<String, _>("release_mode");
        let fact_scope = dependency.get::<serde_json::Value, _>("fact_scope");
        let revision_vector = dependency.get::<serde_json::Value, _>("revision_vector");
        if expected_revision != predecessor_revision {
            insert_dependency_event(
                tx,
                workspace_id,
                predecessor_goal_id,
                dependent_goal_id,
                criterion_key,
                signal_key,
                "rejected",
                "revisão da prova não corresponde à revisão escolhida pelo dono",
                serde_json::json!({
                    "expected_revision": expected_revision,
                    "observed_revision": predecessor_revision,
                    "signal_type": signal_type,
                    "result": result,
                    "source_event_id": source_event_id,
                }),
            )
            .await?;
            continue;
        }
        if result != "proven" {
            continue;
        }
        if let Some(types) = fact_scope
            .get("signal_types")
            .and_then(|value| value.as_array())
        {
            let allowed = types
                .iter()
                .filter_map(|value| value.as_str())
                .any(|value| value == signal_type);
            if !allowed {
                continue;
            }
        }
        if let Some(projects) = fact_scope
            .get("project_ids")
            .and_then(|value| value.as_array())
        {
            let project_text = project_id.to_string();
            let allowed = projects
                .iter()
                .filter_map(|value| value.as_str())
                .any(|value| value == project_text);
            if !allowed {
                continue;
            }
        }
        let dependent = sqlx::query(
            "SELECT g.id, g.state, g.version,
                    (SELECT max(r.revision) FROM goal_revisions r WHERE r.workspace_id = g.workspace_id AND r.goal_id = g.id) AS revision,
                    (SELECT r.interpretation FROM goal_revisions r WHERE r.workspace_id = g.workspace_id AND r.goal_id = g.id ORDER BY r.revision DESC LIMIT 1) AS interpretation
             FROM goals g
             WHERE g.workspace_id = $1 AND g.id = $2
             FOR UPDATE",
        )
        .bind(workspace_id)
        .bind(dependent_goal_id)
        .fetch_optional(&mut **tx)
        .await?;
        let Some(dependent) = dependent else {
            continue;
        };
        let plan_affected = crate::plans::apply_dependency_signal_to_plan_waits_tx(
            tx,
            workspace_id,
            dependent_goal_id,
            predecessor_goal_id,
            criterion_key,
            signal_type,
            signal_key,
            &release_mode,
        )
        .await?;
        if plan_affected > 0 {
            insert_dependency_event(
                tx,
                workspace_id,
                predecessor_goal_id,
                dependent_goal_id,
                criterion_key,
                signal_key,
                "released",
                "prova compatível recebida; plano dependente retomado sem chamada de modelo",
                serde_json::json!({
                    "signal_type": signal_type,
                    "result": result,
                    "source_event_id": source_event_id,
                    "release_mode": release_mode,
                    "revision_vector": revision_vector,
                    "plan_steps_resumed": plan_affected,
                    "model_invocations": 0,
                }),
            )
            .await?;
            continue;
        }
        if dependent.get::<String, _>("state") != "waiting_event" {
            if release_mode == "use_stable" {
                insert_dependency_event(
                    tx,
                    workspace_id,
                    predecessor_goal_id,
                    dependent_goal_id,
                    criterion_key,
                    signal_key,
                    "correction_registered",
                    "correção compatível registrada para a próxima entrega; versão estável atual preservada",
                    serde_json::json!({
                        "signal_type": signal_type,
                        "result": result,
                        "source_event_id": source_event_id,
                        "release_mode": release_mode,
                        "revision_vector": revision_vector,
                        "dependent_state": dependent.get::<String, _>("state"),
                        "model_invocations": 0,
                    }),
                )
                .await?;
            }
            continue;
        }
        let interpretation = dependent.get::<serde_json::Value, _>("interpretation");
        let wait = interpretation
            .get("wait_condition")
            .cloned()
            .unwrap_or_default();
        let mismatches_explicit_dependency = wait.get("event").and_then(|value| value.as_str())
            == Some("goal_dependency")
            && (wait
                .get("predecessor_goal_id")
                .and_then(|value| value.as_str())
                != Some(predecessor_goal_id.to_string().as_str())
                || wait.get("criterion_key").and_then(|value| value.as_str())
                    != Some(criterion_key));
        if mismatches_explicit_dependency {
            continue;
        }
        let inserted = insert_dependency_event(
            tx,
            workspace_id,
            predecessor_goal_id,
            dependent_goal_id,
            criterion_key,
            signal_key,
            "released",
            "prova compatível recebida; dependente elegível retomado sem chamada de modelo",
            serde_json::json!({
                "signal_type": signal_type,
                "result": result,
                "source_event_id": source_event_id,
                "release_mode": release_mode,
                "revision_vector": revision_vector,
                "model_invocations": 0,
            }),
        )
        .await?;
        if inserted == 0 {
            continue;
        }
        let new_version = dependent.get::<i32, _>("version") + 1;
        let updated = sqlx::query(
            "UPDATE goals SET state = 'ready', version = $4, updated_at = now()
             WHERE workspace_id = $1 AND id = $2 AND version = $3 AND state = 'waiting_event'",
        )
        .bind(workspace_id)
        .bind(dependent_goal_id)
        .bind(dependent.get::<i32, _>("version"))
        .bind(new_version)
        .execute(&mut **tx)
        .await?;
        if updated.rows_affected() == 0 {
            return Err(sqlx::Error::RowNotFound);
        }
        crate::goals::insert_goal_history(
            tx,
            workspace_id,
            dependent_goal_id,
            dependent.get::<i32, _>("revision"),
            Some("waiting_event"),
            "ready",
            None,
            "dependência específica comprovada; retomada sem nova inferência",
            serde_json::json!({
                "predecessor_goal_id": predecessor_goal_id,
                "criterion_key": criterion_key,
                "signal_type": signal_type,
                "signal_key": signal_key,
                "release_mode": release_mode,
                "revision_vector": revision_vector,
                "model_invocations": 0,
            }),
        )
        .await?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn insert_dependency_event(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    predecessor_goal_id: Uuid,
    dependent_goal_id: Uuid,
    criterion_key: &str,
    event_key: &str,
    event_type: &str,
    reason: &str,
    payload: serde_json::Value,
) -> Result<u64, sqlx::Error> {
    let dependency_event_id = Uuid::new_v4();
    let inserted = sqlx::query(
        "INSERT INTO dependency_events
         (workspace_id, id, predecessor_goal_id, dependent_goal_id, criterion_key, event_key, event_type, reason, payload)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)
         ON CONFLICT (workspace_id, predecessor_goal_id, dependent_goal_id, criterion_key, event_key, event_type) DO NOTHING",
    )
    .bind(workspace_id)
    .bind(dependency_event_id)
    .bind(predecessor_goal_id)
    .bind(dependent_goal_id)
    .bind(criterion_key)
    .bind(event_key)
    .bind(event_type)
    .bind(reason)
    .bind(&payload)
    .execute(&mut **tx)
    .await?;
    if inserted.rows_affected() == 1 && event_type == "released" {
        crate::agent_routines::enqueue_agent_event_routines_tx(
            tx,
            workspace_id,
            "dependency_released",
            &format!("dependency-event:{dependency_event_id}"),
            serde_json::json!({
                "dependency_event_id": dependency_event_id,
                "predecessor_goal_id": predecessor_goal_id,
                "dependent_goal_id": dependent_goal_id,
                "criterion_key": criterion_key,
                "event_key": event_key,
                "reason": reason,
            }),
        )
        .await?;
    }
    Ok(inserted.rows_affected())
}
