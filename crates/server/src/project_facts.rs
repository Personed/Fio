use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use fio_adapters::plan_entitlements::active_project_limit;
use serde::Deserialize;
use sqlx::Row;
use uuid::Uuid;

use crate::AppState;
use crate::auth::{authenticate, now_unix, set_context, valid_csrf};

pub struct ProjectFactInput<'a> {
    pub project_id: Uuid,
    pub github_event: &'a str,
    pub action: Option<&'a str>,
    pub payload: &'a serde_json::Value,
    pub normalized: &'a serde_json::Value,
    pub source_event_id: Uuid,
}

pub async fn upsert_fact_in_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    input: ProjectFactInput<'_>,
) -> Result<(), sqlx::Error> {
    let Some(projection) = project_fact(
        input.github_event,
        input.action,
        input.payload,
        input.normalized,
    ) else {
        return Ok(());
    };
    let event_time = input
        .normalized
        .get("event_time_unix")
        .and_then(|value| value.as_i64())
        .unwrap_or_else(now_unix);
    sqlx::query(
        "INSERT INTO project_facts
         (workspace_id, id, project_id, fact_type, fact_key, state, sha, author_kind,
          event_time_unix, observed_at_unix, source_event_id, obsolete, payload)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, false, $12)
         ON CONFLICT (workspace_id, project_id, fact_type, fact_key) DO UPDATE
         SET state = EXCLUDED.state,
             sha = EXCLUDED.sha,
             author_kind = EXCLUDED.author_kind,
             event_time_unix = EXCLUDED.event_time_unix,
             observed_at_unix = EXCLUDED.observed_at_unix,
             source_event_id = EXCLUDED.source_event_id,
             obsolete = false,
             payload = EXCLUDED.payload,
             updated_at = now()
         WHERE project_facts.event_time_unix <= EXCLUDED.event_time_unix",
    )
    .bind(workspace_id)
    .bind(Uuid::new_v4())
    .bind(input.project_id)
    .bind(projection.fact_type)
    .bind(projection.fact_key)
    .bind(projection.state)
    .bind(projection.sha.clone())
    .bind(projection.author_kind)
    .bind(event_time)
    .bind(now_unix())
    .bind(input.source_event_id)
    .bind(projection.details)
    .execute(&mut **tx)
    .await?;
    if input.github_event == "push" {
        if let Some(sha) = projection.sha.clone() {
            sqlx::query(
                "UPDATE projects SET head_sha = $3, source_updated_at_unix = $4, sync_state = 'ready', updated_at = now()
                 WHERE workspace_id = $1 AND id = $2",
            )
            .bind(workspace_id)
            .bind(input.project_id)
            .bind(sha)
            .bind(event_time)
            .execute(&mut **tx)
            .await?;
        }
    }
    Ok(())
}

pub async fn revoke_project_facts_in_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    project_id: Option<Uuid>,
    installation_id: Uuid,
) -> Result<(), sqlx::Error> {
    let mut query = String::from(
        "UPDATE project_facts facts
         SET obsolete = true, updated_at = now()
         FROM projects
         WHERE projects.workspace_id = facts.workspace_id
           AND projects.id = facts.project_id
           AND projects.installation_id = $2
           AND facts.workspace_id = $1",
    );
    if project_id.is_some() {
        query.push_str(" AND facts.project_id = $3");
    }
    let mut built = sqlx::query(&query).bind(workspace_id).bind(installation_id);
    if let Some(project_id) = project_id {
        built = built.bind(project_id);
    }
    built.execute(&mut **tx).await?;
    Ok(())
}

struct FactProjection {
    fact_type: &'static str,
    fact_key: String,
    state: String,
    sha: Option<String>,
    author_kind: String,
    details: serde_json::Value,
}

fn project_fact(
    github_event: &str,
    action: Option<&str>,
    payload: &serde_json::Value,
    normalized: &serde_json::Value,
) -> Option<FactProjection> {
    let sha = normalized
        .get("sha")
        .and_then(|value| value.as_str())
        .map(str::to_string);
    let author_kind = payload
        .get("sender")
        .and_then(|sender| sender.get("type"))
        .and_then(|value| value.as_str())
        .map(|kind| if kind == "Bot" { "automation" } else { "human" })
        .unwrap_or("unknown")
        .to_string();
    let details = normalized
        .get("details")
        .cloned()
        .unwrap_or_else(|| serde_json::json!({}));
    match github_event {
        "push" => {
            let reference = normalized
                .get("details")
                .and_then(|v| v.get("ref"))
                .and_then(|v| v.as_str())
                .unwrap_or("unknown");
            let branch = reference.strip_prefix("refs/heads/").unwrap_or(reference);
            Some(FactProjection {
                fact_type: "branch",
                fact_key: format!("branch:{branch}"),
                state: "updated".into(),
                sha,
                author_kind,
                details,
            })
        }
        "pull_request" => {
            let number = payload.get("number").and_then(|value| value.as_i64())?;
            let merged = payload
                .get("pull_request")
                .and_then(|pr| pr.get("merged"))
                .and_then(|value| value.as_bool())
                .unwrap_or(false);
            let state = match action {
                Some("closed") if merged => "merged",
                Some("closed") => "closed_unmerged",
                Some("open") | Some("opened") | Some("reopened") | Some("synchronize")
                | Some("edited") => "open",
                Some(other) => other,
                None => "unknown",
            };
            Some(FactProjection {
                fact_type: "pull_request",
                fact_key: format!("pull_request:{number}"),
                state: state.into(),
                sha,
                author_kind,
                details,
            })
        }
        "pull_request_review" => {
            let review_id = payload
                .get("review")
                .and_then(|review| review.get("id"))
                .and_then(|value| value.as_i64())
                .map(|value| value.to_string())
                .unwrap_or_else(|| "sem-id".into());
            let state = payload
                .get("review")
                .and_then(|review| review.get("state"))
                .and_then(|value| value.as_str())
                .unwrap_or("unknown");
            Some(FactProjection {
                fact_type: "review",
                fact_key: format!("review:{review_id}"),
                state: state.into(),
                sha,
                author_kind,
                details,
            })
        }
        "check_run" => {
            let check = payload.get("check_run")?;
            let name = check
                .get("name")
                .and_then(|value| value.as_str())
                .unwrap_or("sem-nome");
            let state = check
                .get("conclusion")
                .and_then(|value| value.as_str())
                .or_else(|| check.get("status").and_then(|value| value.as_str()))
                .unwrap_or("unknown");
            Some(FactProjection {
                fact_type: "check",
                fact_key: format!("check:{name}"),
                state: state.into(),
                sha,
                author_kind,
                details,
            })
        }
        "issues" => {
            let number = payload
                .get("issue")
                .and_then(|issue| issue.get("number"))
                .and_then(|value| value.as_i64())
                .or_else(|| payload.get("number").and_then(|value| value.as_i64()))?;
            let state = match action {
                Some("closed") => "closed",
                Some("reopened") | Some("opened") => "open",
                Some(other) => other,
                None => "unknown",
            };
            Some(FactProjection {
                fact_type: "issue",
                fact_key: format!("issue:{number}"),
                state: state.into(),
                sha,
                author_kind,
                details,
            })
        }
        "deployment_status" => {
            let environment = payload
                .get("deployment")
                .and_then(|deployment| deployment.get("environment"))
                .and_then(|value| value.as_str())
                .unwrap_or("desconhecido");
            let state = payload
                .get("deployment_status")
                .and_then(|deployment| deployment.get("state"))
                .and_then(|value| value.as_str())
                .unwrap_or("unknown");
            Some(FactProjection {
                fact_type: "deployment",
                fact_key: format!("deployment:{environment}"),
                state: state.into(),
                sha,
                author_kind,
                details,
            })
        }
        _ => None,
    }
}

pub async fn facts_summary(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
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
    let project = sqlx::query(
        "SELECT id, name, default_branch, head_sha, source_updated_at_unix, sync_state
         FROM projects WHERE workspace_id = $1 AND id = $2",
    )
    .bind(auth.workspace_id)
    .bind(project_id)
    .fetch_optional(&mut *tx)
    .await;
    let Ok(Some(project)) = project else {
        return match project {
            Ok(None) => StatusCode::NOT_FOUND.into_response(),
            _ => StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
    };
    let rows = sqlx::query(
        "SELECT fact_type, fact_key, state, sha, author_kind, event_time_unix, observed_at_unix, obsolete, payload
         FROM project_facts
         WHERE workspace_id = $1 AND project_id = $2
         ORDER BY fact_type, fact_key",
    )
    .bind(auth.workspace_id)
    .bind(project_id)
    .fetch_all(&mut *tx)
    .await;
    let Ok(rows) = rows else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let _ = tx.commit().await;
    let mut facts = Vec::new();
    for row in rows {
        facts.push(serde_json::json!({
            "type": row.get::<String, _>("fact_type"),
            "key": row.get::<String, _>("fact_key"),
            "state": row.get::<String, _>("state"),
            "sha": row.get::<Option<String>, _>("sha"),
            "author_kind": row.get::<String, _>("author_kind"),
            "event_time_unix": row.get::<i64, _>("event_time_unix"),
            "observed_at_unix": row.get::<i64, _>("observed_at_unix"),
            "obsolete": row.get::<bool, _>("obsolete"),
            "details": row.get::<serde_json::Value, _>("payload"),
        }));
    }
    let head_sha = project.get::<Option<String>, _>("head_sha");
    let active_facts = facts
        .iter()
        .filter(|fact| fact.get("obsolete").and_then(|value| value.as_bool()) == Some(false))
        .collect::<Vec<_>>();
    let current_checks = active_facts
        .iter()
        .filter(|fact| {
            fact.get("type").and_then(|value| value.as_str()) == Some("check")
                && fact.get("sha").and_then(|value| value.as_str()) == head_sha.as_deref()
        })
        .collect::<Vec<_>>();
    let old_green_checks = active_facts
        .iter()
        .filter(|fact| {
            fact.get("type").and_then(|value| value.as_str()) == Some("check")
                && fact.get("state").and_then(|value| value.as_str()) == Some("success")
                && fact.get("sha").and_then(|value| value.as_str()) != head_sha.as_deref()
        })
        .count();
    let check_state = if head_sha.is_none() || current_checks.is_empty() {
        "unknown"
    } else if current_checks.iter().any(|fact| {
        matches!(
            fact.get("state").and_then(|value| value.as_str()),
            Some(
                "failure"
                    | "cancelled"
                    | "timed_out"
                    | "action_required"
                    | "in_progress"
                    | "queued"
            )
        )
    }) {
        "blocked"
    } else if current_checks
        .iter()
        .all(|fact| fact.get("state").and_then(|value| value.as_str()) == Some("success"))
    {
        "proven"
    } else {
        "outdated"
    };
    let open_prs = active_facts
        .iter()
        .filter(|fact| {
            fact.get("type").and_then(|value| value.as_str()) == Some("pull_request")
                && fact.get("state").and_then(|value| value.as_str()) == Some("open")
        })
        .count();
    let open_issues = active_facts
        .iter()
        .filter(|fact| {
            fact.get("type").and_then(|value| value.as_str()) == Some("issue")
                && fact.get("state").and_then(|value| value.as_str()) == Some("open")
        })
        .count();
    let missing = if current_checks.is_empty() && head_sha.is_some() {
        vec!["resultado de check para HEAD atual"]
    } else {
        Vec::new()
    };
    let next_action = match check_state {
        "unknown" => "aguardar ou solicitar check da revisão HEAD",
        "blocked" => "investigar check pendente ou falho antes de comprovar",
        "outdated" => "revalidar checks da revisão atual",
        "proven" if open_prs > 0 => "revisar PR aberto e evidências",
        "proven" => "consolidar evidência da revisão atual",
        _ => "aguardar sincronização",
    };
    Json(serde_json::json!({
        "project": {
            "id": project.get::<Uuid, _>("id"),
            "name": project.get::<String, _>("name"),
            "default_branch": project.get::<String, _>("default_branch"),
            "head_sha": head_sha,
            "sync_state": project.get::<String, _>("sync_state"),
            "source_updated_at_unix": project.get::<Option<i64>, _>("source_updated_at_unix"),
        },
        "facts": facts,
        "evaluation": {
            "check_state": check_state,
            "head_sha": project.get::<Option<String>, _>("head_sha"),
            "open_pull_requests": open_prs,
            "open_issues": open_issues,
            "outdated_green_checks": old_green_checks,
            "missing": missing,
            "next_action": next_action,
            "partial": true,
            "links_expected": true,
        }
    }))
    .into_response()
}

#[derive(Debug, Deserialize)]
pub struct ProjectPlanSelectionRequest {
    pub idempotency_key: String,
    pub include: bool,
    #[serde(default)]
    pub reason: String,
}

fn plan_selection_error(status: StatusCode, code: &str, message: &str) -> Response {
    (
        status,
        Json(serde_json::json!({"error": code, "message": message})),
    )
        .into_response()
}

async fn included_project_count(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar::<_, i64>(
        "SELECT count(*) FROM projects
         WHERE workspace_id = $1 AND status = 'active' AND plan_state = 'included'",
    )
    .bind(workspace_id)
    .fetch_one(&mut **tx)
    .await
}

pub async fn select_project_plan(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
    Json(request): Json<ProjectPlanSelectionRequest>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let idempotency_key = request.idempotency_key.trim();
    if idempotency_key.is_empty() || idempotency_key.len() > 120 {
        return plan_selection_error(
            StatusCode::BAD_REQUEST,
            "invalid_idempotency_key",
            "idempotency_key é obrigatória e deve ter no máximo 120 caracteres",
        );
    }
    if request.reason.len() > 500 {
        return plan_selection_error(
            StatusCode::BAD_REQUEST,
            "invalid_reason",
            "motivo deve ter no máximo 500 caracteres",
        );
    }
    let action = if request.include {
        "include"
    } else {
        "exclude"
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
    if sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1), hashtext('project-plan'))")
        .bind(auth.workspace_id.to_string())
        .execute(&mut *tx)
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }

    let existing = match sqlx::query(
        "SELECT project_id, action FROM project_plan_selection_events
         WHERE workspace_id = $1 AND idempotency_key = $2",
    )
    .bind(auth.workspace_id)
    .bind(idempotency_key)
    .fetch_optional(&mut *tx)
    .await
    {
        Ok(row) => row,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if let Some(existing) = existing {
        let existing_project = existing.get::<Uuid, _>("project_id");
        let existing_action = existing.get::<String, _>("action");
        if existing_project != project_id || existing_action != action {
            let _ = tx.rollback().await;
            return plan_selection_error(
                StatusCode::CONFLICT,
                "idempotency_key_conflict",
                "idempotency_key já foi usada em outra escolha de franquia",
            );
        }
        let current_state = match sqlx::query_scalar::<_, String>(
            "SELECT plan_state FROM projects WHERE workspace_id = $1 AND id = $2",
        )
        .bind(auth.workspace_id)
        .bind(project_id)
        .fetch_optional(&mut *tx)
        .await
        {
            Ok(Some(state)) => state,
            Ok(None) => {
                let _ = tx.rollback().await;
                return StatusCode::NOT_FOUND.into_response();
            }
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
        let limit = match active_project_limit(&mut tx, auth.workspace_id).await {
            Ok(limit) => limit,
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
        let included_count = match included_project_count(&mut tx, auth.workspace_id).await {
            Ok(count) => count,
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
        if tx.commit().await.is_err() {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        return Json(serde_json::json!({
            "schema": "fio-project-plan-selection-v1",
            "project_id": project_id,
            "plan_state": current_state,
            "active_project_limit": limit,
            "included_projects": included_count,
            "idempotent_replay": true
        }))
        .into_response();
    }

    let project = match sqlx::query(
        "SELECT projects.status, projects.plan_state, installations.plan_state AS installation_plan_state
         FROM projects
         JOIN installations ON installations.workspace_id = projects.workspace_id
           AND installations.id = projects.installation_id
         WHERE projects.workspace_id = $1 AND projects.id = $2
         FOR UPDATE",
    )
    .bind(auth.workspace_id)
    .bind(project_id)
    .fetch_optional(&mut *tx)
    .await
    {
        Ok(row) => row,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let Some(project) = project else {
        let _ = tx.rollback().await;
        return StatusCode::NOT_FOUND.into_response();
    };
    if project.get::<String, _>("status") != "active" {
        let _ = tx.rollback().await;
        return plan_selection_error(
            StatusCode::CONFLICT,
            "project_not_active",
            "projeto arquivado não pode mudar de franquia",
        );
    }
    let from_state = project.get::<String, _>("plan_state");
    let target_state = if request.include {
        "included"
    } else {
        "plan_limited"
    };
    if request.include
        && from_state != "included"
        && project.get::<String, _>("installation_plan_state") != "included"
    {
        let _ = tx.rollback().await;
        return plan_selection_error(
            StatusCode::CONFLICT,
            "integration_plan_limited",
            "a integração deste projeto está fora da franquia; inclua a integração antes do projeto",
        );
    }
    if request.include && from_state != "included" {
        let project_limit = match active_project_limit(&mut tx, auth.workspace_id).await {
            Ok(limit) => limit,
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
        let included_count = match included_project_count(&mut tx, auth.workspace_id).await {
            Ok(count) => count,
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
        if included_count >= i64::from(project_limit) {
            let _ = tx.rollback().await;
            return (
                StatusCode::CONFLICT,
                Json(serde_json::json!({
                    "error": "project_plan_capacity",
                    "message": "a franquia de projetos do plano está ocupada; remova outro projeto explicitamente antes de incluir este",
                    "active_project_limit": project_limit,
                    "included_projects": included_count
                })),
            )
                .into_response();
        }
    }
    if from_state != target_state
        && sqlx::query(
            "UPDATE projects SET plan_state = $3, updated_at = now()
             WHERE workspace_id = $1 AND id = $2",
        )
        .bind(auth.workspace_id)
        .bind(project_id)
        .bind(target_state)
        .execute(&mut *tx)
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if sqlx::query(
        "INSERT INTO project_plan_selection_events
         (workspace_id, id, project_id, idempotency_key, action, from_state, to_state, reason, actor_user_id)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(auth.workspace_id)
    .bind(Uuid::new_v4())
    .bind(project_id)
    .bind(idempotency_key)
    .bind(action)
    .bind(&from_state)
    .bind(target_state)
    .bind(&request.reason)
    .bind(auth.user_id)
    .execute(&mut *tx)
    .await
    .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let project_limit = match active_project_limit(&mut tx, auth.workspace_id).await {
        Ok(limit) => limit,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let included_count = match included_project_count(&mut tx, auth.workspace_id).await {
        Ok(count) => count,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    Json(serde_json::json!({
        "schema": "fio-project-plan-selection-v1",
        "project_id": project_id,
        "plan_state": target_state,
        "active_project_limit": project_limit,
        "included_projects": included_count,
        "idempotent_replay": false
    }))
    .into_response()
}

pub async fn list_projects(State(state): State<AppState>, headers: HeaderMap) -> Response {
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
        "SELECT project.id, project.name, project.default_branch, project.head_sha, project.sync_state,
                project.status, project.plan_state, installation.provider, installation.external_id AS installation_external_id,
                count(fact.id) FILTER (WHERE NOT fact.obsolete) AS active_facts
         FROM projects project
         JOIN installations installation
           ON installation.workspace_id = project.workspace_id
          AND installation.id = project.installation_id
         LEFT JOIN project_facts fact
           ON fact.workspace_id = project.workspace_id
          AND fact.project_id = project.id
         GROUP BY project.workspace_id, project.id, installation.workspace_id, installation.id
         ORDER BY project.name
         LIMIT 100",
    )
    .fetch_all(&mut *tx)
    .await;
    let Ok(rows) = rows else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let _ = tx.commit().await;
    Json(
        rows.into_iter()
            .map(|row| {
                serde_json::json!({
                    "id": row.get::<Uuid, _>("id"),
                    "name": row.get::<String, _>("name"),
                    "default_branch": row.get::<String, _>("default_branch"),
                    "head_sha": row.get::<Option<String>, _>("head_sha"),
                    "sync_state": row.get::<String, _>("sync_state"),
                    "status": row.get::<String, _>("status"),
                    "plan_state": row.get::<String, _>("plan_state"),
                    "provider": row.get::<String, _>("provider"),
                    "installation_external_id": row.get::<String, _>("installation_external_id"),
                    "active_facts": row.get::<i64, _>("active_facts"),
                })
            })
            .collect::<Vec<_>>(),
    )
    .into_response()
}
