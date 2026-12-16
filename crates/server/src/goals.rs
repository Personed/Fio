use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use uuid::Uuid;

use crate::AppState;
use crate::auth::{authenticate, now_unix, set_context, sha256_hex, valid_csrf};

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct CriterionInput {
    pub key: String,
    pub description: String,
    #[serde(default = "default_true")]
    pub required: bool,
    #[serde(default)]
    pub expected_proof: serde_json::Value,
    #[serde(default = "default_review_policy")]
    pub review_policy: String,
    #[serde(default)]
    pub source_versions: serde_json::Value,
}

fn default_true() -> bool {
    true
}
fn default_review_policy() -> String {
    "standard".into()
}

#[derive(Debug, Deserialize, Serialize)]
pub struct CreateGoalRequest {
    pub idempotency_key: Option<String>,
    pub title: String,
    pub action: String,
    pub success_condition: String,
    pub project_id: Uuid,
    #[serde(default = "default_priority")]
    pub priority: i32,
    #[serde(default)]
    pub budget_amount: i64,
    #[serde(default = "default_currency")]
    pub budget_currency: String,
    pub wait_condition: Option<serde_json::Value>,
    #[serde(default)]
    pub criteria: Vec<CriterionInput>,
}

fn default_priority() -> i32 {
    100
}
fn default_currency() -> String {
    "USD".into()
}

#[derive(Debug, Deserialize, Serialize)]
pub struct PatchGoalRequest {
    pub idempotency_key: Option<String>,
    pub expected_version: i32,
    pub title: Option<String>,
    pub action: Option<String>,
    pub success_condition: Option<String>,
    pub project_id: Option<Uuid>,
    pub priority: Option<i32>,
    pub budget_amount: Option<i64>,
    pub budget_currency: Option<String>,
    pub wait_condition: Option<serde_json::Value>,
    pub criteria: Option<Vec<CriterionInput>>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct TransitionGoalRequest {
    pub idempotency_key: Option<String>,
    pub expected_version: i32,
    pub reason: Option<String>,
}

#[derive(Debug, Serialize, Clone)]
pub struct GoalResponse {
    pub id: Uuid,
    pub title: String,
    pub state: String,
    pub version: i32,
    pub revision: i32,
    pub priority: i32,
    pub budget_amount: i64,
    pub budget_currency: String,
    pub action: String,
    pub success_condition: String,
    pub project_id: Uuid,
    pub wait_condition: Option<serde_json::Value>,
    pub criteria: Vec<CriterionInput>,
    pub next_step: String,
    pub created_at_unix: i64,
    pub updated_at_unix: i64,
}

pub async fn create_goal(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<CreateGoalRequest>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(idempotency_key) = request
        .idempotency_key
        .clone()
        .filter(|value| !value.trim().is_empty())
    else {
        return (StatusCode::BAD_REQUEST, "idempotency_key obrigatória").into_response();
    };
    if let Err(error) = validate_goal_input(
        &request.title,
        &request.action,
        &request.success_condition,
        request.budget_amount,
        request.wait_condition.as_ref(),
        &request.criteria,
    ) {
        return (StatusCode::BAD_REQUEST, error).into_response();
    }
    let canonical = serde_json::to_vec(&request).unwrap_or_default();
    if let Some(response) = match load_idempotent_response(
        &state,
        auth.workspace_id,
        auth.user_id,
        "goal_create",
        &idempotency_key,
        &canonical,
    )
    .await
    {
        Ok(response) => response,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    } {
        if response.0 {
            return Json(response.1).into_response();
        }
        return (StatusCode::CONFLICT, Json(response.1)).into_response();
    }

    let goal_id = Uuid::new_v4();
    let now = now_unix();
    let initial_state = initial_state_for_wait(request.wait_condition.as_ref());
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
    if !project_exists(&mut tx, auth.workspace_id, request.project_id).await {
        return (StatusCode::NOT_FOUND, "projeto não encontrado no espaço").into_response();
    }
    let inserted = sqlx::query(
        "INSERT INTO goals (workspace_id, id, title, state, version, priority, budget_amount, budget_currency)
         VALUES ($1, $2, $3, $4, 1, $5, $6, $7)",
    )
    .bind(auth.workspace_id)
    .bind(goal_id)
    .bind(&request.title)
    .bind(initial_state)
    .bind(request.priority)
    .bind(request.budget_amount)
    .bind(&request.budget_currency)
    .execute(&mut *tx)
    .await;
    if inserted.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let interpretation = goal_interpretation(
        &request.action,
        &request.success_condition,
        request.wait_condition.as_ref(),
    );
    if sqlx::query(
        "INSERT INTO goal_revisions (workspace_id, goal_id, revision, title, interpretation, created_by_user_id)
         VALUES ($1, $2, 1, $3, $4, $5)",
    )
    .bind(auth.workspace_id)
    .bind(goal_id)
    .bind(&request.title)
    .bind(&interpretation)
    .bind(auth.user_id)
    .execute(&mut *tx)
    .await
    .is_err()
        || insert_revision_details(
            &mut tx,
            auth.workspace_id,
            goal_id,
            1,
            request.project_id,
            &request.criteria,
        )
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if insert_history(
        &mut tx,
        auth.workspace_id,
        goal_id,
        1,
        None,
        initial_state,
        auth.user_id,
        "objetivo criado",
        serde_json::json!({"idempotency_key": idempotency_key}),
    )
    .await
    .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let response = GoalResponse {
        id: goal_id,
        title: request.title.clone(),
        state: initial_state.into(),
        version: 1,
        revision: 1,
        priority: request.priority,
        budget_amount: request.budget_amount,
        budget_currency: request.budget_currency.clone(),
        action: request.action.clone(),
        success_condition: request.success_condition.clone(),
        project_id: request.project_id,
        wait_condition: request.wait_condition.clone(),
        criteria: request.criteria.clone(),
        next_step: next_step(initial_state, request.wait_condition.as_ref()),
        created_at_unix: now,
        updated_at_unix: now,
    };
    let response_value = serde_json::to_value(&response).unwrap_or_else(|_| serde_json::json!({}));
    if persist_idempotent_response(
        &mut tx,
        auth.workspace_id,
        "goal_create",
        &idempotency_key,
        &canonical,
        &response_value,
    )
    .await
    .is_err()
        || tx.commit().await.is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (StatusCode::CREATED, Json(response_value)).into_response()
}

pub async fn list_goals(State(state): State<AppState>, headers: HeaderMap) -> Response {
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
        "SELECT goal.id, goal.title, goal.state, goal.version, goal.priority, goal.budget_amount, goal.budget_currency,
                link.project_id
         FROM goals goal
         LEFT JOIN LATERAL (
           SELECT project_link.project_id
           FROM goal_projects project_link
           WHERE project_link.workspace_id = goal.workspace_id
             AND project_link.goal_id = goal.id
             AND project_link.role = 'target'
           ORDER BY project_link.revision DESC
           LIMIT 1
         ) link ON true
         ORDER BY goal.priority, goal.created_at LIMIT 200",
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
                    "project_id": row.get::<Option<Uuid>, _>("project_id"),
                    "title": row.get::<String, _>("title"),
                    "state": row.get::<String, _>("state"),
                    "version": row.get::<i32, _>("version"),
                    "priority": row.get::<i32, _>("priority"),
                    "budget_amount": row.get::<i64, _>("budget_amount"),
                    "budget_currency": row.get::<String, _>("budget_currency"),
                })
            })
            .collect::<Vec<_>>(),
    )
    .into_response()
}

pub async fn get_goal(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(goal_id): Path<Uuid>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    match load_goal(&state, auth.workspace_id, auth.user_id, goal_id).await {
        Ok(Some(goal)) => Json(goal).into_response(),
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(_) => StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
}

pub async fn patch_goal(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(goal_id): Path<Uuid>,
    Json(request): Json<PatchGoalRequest>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(idempotency_key) = request
        .idempotency_key
        .clone()
        .filter(|value| !value.trim().is_empty())
    else {
        return (StatusCode::BAD_REQUEST, "idempotency_key obrigatória").into_response();
    };
    let canonical = serde_json::to_vec(&request).unwrap_or_default();
    if let Some(response) = match load_idempotent_response(
        &state,
        auth.workspace_id,
        auth.user_id,
        "goal_patch",
        &idempotency_key,
        &canonical,
    )
    .await
    {
        Ok(response) => response,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    } {
        if response.0 {
            return Json(response.1).into_response();
        }
        return (StatusCode::CONFLICT, Json(response.1)).into_response();
    }

    let current = match load_goal(&state, auth.workspace_id, auth.user_id, goal_id).await {
        Ok(Some(goal)) => goal,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if current.version != request.expected_version {
        return (
            StatusCode::CONFLICT,
            format!(
                "versão atual {}, esperada {}",
                current.version, request.expected_version
            ),
        )
            .into_response();
    }
    if current.state == "cancelled" {
        return (
            StatusCode::CONFLICT,
            "evento tardio após cancelamento ignorado",
        )
            .into_response();
    }

    let title = request.title.clone().unwrap_or(current.title.clone());
    let action = request.action.clone().unwrap_or(current.action.clone());
    let success = request
        .success_condition
        .clone()
        .unwrap_or(current.success_condition.clone());
    let project_id = request.project_id.unwrap_or(current.project_id);
    let priority = request.priority.unwrap_or(current.priority);
    let budget = request.budget_amount.unwrap_or(current.budget_amount);
    let currency = request
        .budget_currency
        .clone()
        .unwrap_or(current.budget_currency.clone());
    let wait_condition = request
        .wait_condition
        .clone()
        .or(current.wait_condition.clone());
    let criteria = request.criteria.clone().unwrap_or(current.criteria.clone());
    if let Err(error) = validate_goal_input(
        &title,
        &action,
        &success,
        budget,
        wait_condition.as_ref(),
        &criteria,
    ) {
        return (StatusCode::BAD_REQUEST, error).into_response();
    }

    let new_version = current.version + 1;
    let new_revision = current.revision + 1;
    let mut tx = match state.db.pool().begin().await {
        Ok(tx) => tx,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if set_context(&mut tx, auth.workspace_id, auth.user_id)
        .await
        .is_err()
        || !project_exists(&mut tx, auth.workspace_id, project_id).await
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let updated = sqlx::query(
        "UPDATE goals
         SET title = $4, version = $5, priority = $6, budget_amount = $7, budget_currency = $8, updated_at = now()
         WHERE workspace_id = $1 AND id = $2 AND version = $3 AND state <> 'cancelled'",
    )
    .bind(auth.workspace_id)
    .bind(goal_id)
    .bind(request.expected_version)
    .bind(&title)
    .bind(new_version)
    .bind(priority)
    .bind(budget)
    .bind(&currency)
    .execute(&mut *tx)
    .await;
    let Ok(result) = updated else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    if result.rows_affected() == 0 {
        return (StatusCode::CONFLICT, "versão alterada por outra aba").into_response();
    }
    let interpretation = goal_interpretation(&action, &success, wait_condition.as_ref());
    if sqlx::query(
        "INSERT INTO goal_revisions (workspace_id, goal_id, revision, title, interpretation, created_by_user_id)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(auth.workspace_id)
    .bind(goal_id)
    .bind(new_revision)
    .bind(&title)
    .bind(&interpretation)
    .bind(auth.user_id)
    .execute(&mut *tx)
    .await
    .is_err()
        || insert_revision_details(
            &mut tx,
            auth.workspace_id,
            goal_id,
            new_revision,
            project_id,
            &criteria,
        )
        .await
        .is_err()
        || insert_history(
            &mut tx,
            auth.workspace_id,
            goal_id,
            new_revision,
            Some(&current.state),
            &current.state,
            auth.user_id,
            "objetivo editado",
            serde_json::json!({"version": new_version}),
        )
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let response = GoalResponse {
        id: goal_id,
        title,
        state: current.state.clone(),
        version: new_version,
        revision: new_revision,
        priority,
        budget_amount: budget,
        budget_currency: currency,
        action,
        success_condition: success,
        project_id,
        wait_condition: wait_condition.clone(),
        criteria,
        next_step: next_step(&current.state, wait_condition.as_ref()),
        created_at_unix: current.created_at_unix,
        updated_at_unix: now_unix(),
    };
    let response_value = serde_json::to_value(&response).unwrap_or_else(|_| serde_json::json!({}));
    if persist_idempotent_response(
        &mut tx,
        auth.workspace_id,
        "goal_patch",
        &idempotency_key,
        &canonical,
        &response_value,
    )
    .await
    .is_err()
        || tx.commit().await.is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    Json(response_value).into_response()
}

pub async fn pause_goal(
    state: State<AppState>,
    headers: HeaderMap,
    path: Path<Uuid>,
    request: Json<TransitionGoalRequest>,
) -> Response {
    transition_goal(state, headers, path, request, "pause").await
}
pub async fn resume_goal(
    state: State<AppState>,
    headers: HeaderMap,
    path: Path<Uuid>,
    request: Json<TransitionGoalRequest>,
) -> Response {
    transition_goal(state, headers, path, request, "resume").await
}
pub async fn cancel_goal(
    state: State<AppState>,
    headers: HeaderMap,
    path: Path<Uuid>,
    request: Json<TransitionGoalRequest>,
) -> Response {
    transition_goal(state, headers, path, request, "cancel").await
}

async fn transition_goal(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(goal_id): Path<Uuid>,
    Json(request): Json<TransitionGoalRequest>,
    transition: &str,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(idempotency_key) = request
        .idempotency_key
        .clone()
        .filter(|value| !value.trim().is_empty())
    else {
        return (StatusCode::BAD_REQUEST, "idempotency_key obrigatória").into_response();
    };
    let canonical = serde_json::to_vec(&(&request, transition)).unwrap_or_default();
    let operation = format!("goal_{transition}");
    if let Some(response) = match load_idempotent_response(
        &state,
        auth.workspace_id,
        auth.user_id,
        &operation,
        &idempotency_key,
        &canonical,
    )
    .await
    {
        Ok(response) => response,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    } {
        if response.0 {
            return Json(response.1).into_response();
        }
        return (StatusCode::CONFLICT, Json(response.1)).into_response();
    }
    let current = match load_goal(&state, auth.workspace_id, auth.user_id, goal_id).await {
        Ok(Some(goal)) => goal,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if current.version != request.expected_version {
        return (
            StatusCode::CONFLICT,
            format!(
                "versão atual {}, esperada {}",
                current.version, request.expected_version
            ),
        )
            .into_response();
    }
    let target = match (transition, current.state.as_str()) {
        ("pause", "ready" | "running" | "waiting_event" | "waiting_decision" | "verifying") => {
            "paused"
        }
        ("resume", "paused") => initial_state_for_wait(current.wait_condition.as_ref()),
        (
            "cancel",
            "draft" | "ready" | "running" | "waiting_event" | "waiting_decision" | "paused"
            | "verifying",
        ) => "cancelled",
        ("cancel", "cancelled") => "cancelled",
        _ => {
            return (
                StatusCode::CONFLICT,
                format!("transição {transition} inválida em {}", current.state),
            )
                .into_response();
        }
    };
    let new_version = current.version + 1;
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
    let updated = sqlx::query(
        "UPDATE goals SET state = $4, version = $5, updated_at = now()
         WHERE workspace_id = $1 AND id = $2 AND version = $3",
    )
    .bind(auth.workspace_id)
    .bind(goal_id)
    .bind(request.expected_version)
    .bind(target)
    .bind(new_version)
    .execute(&mut *tx)
    .await;
    let Ok(result) = updated else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    if result.rows_affected() == 0 {
        return (StatusCode::CONFLICT, "versão alterada por outra aba").into_response();
    }
    let reason = request.reason.clone().unwrap_or_else(|| transition.into());
    if insert_history(
        &mut tx,
        auth.workspace_id,
        goal_id,
        current.revision,
        Some(&current.state),
        target,
        auth.user_id,
        &reason,
        serde_json::json!({"transition": transition}),
    )
    .await
    .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let mut response = current.clone();
    response.state = target.into();
    response.version = new_version;
    response.updated_at_unix = now_unix();
    response.next_step = next_step(target, response.wait_condition.as_ref());
    let response_value = serde_json::to_value(&response).unwrap_or_else(|_| serde_json::json!({}));
    if persist_idempotent_response(
        &mut tx,
        auth.workspace_id,
        &operation,
        &idempotency_key,
        &canonical,
        &response_value,
    )
    .await
    .is_err()
        || tx.commit().await.is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    Json(response_value).into_response()
}

async fn load_goal(
    state: &AppState,
    workspace_id: Uuid,
    user_id: Uuid,
    goal_id: Uuid,
) -> Result<Option<GoalResponse>, sqlx::Error> {
    let mut tx = state.db.pool().begin().await?;
    set_context(&mut tx, workspace_id, user_id).await?;
    let Some(goal) = sqlx::query(
        "SELECT id, title, state, version, priority, budget_amount, budget_currency,
                extract(epoch from created_at)::bigint AS created_at_unix,
                extract(epoch from updated_at)::bigint AS updated_at_unix
         FROM goals WHERE workspace_id = $1 AND id = $2",
    )
    .bind(workspace_id)
    .bind(goal_id)
    .fetch_optional(&mut *tx)
    .await?
    else {
        tx.commit().await?;
        return Ok(None);
    };
    let version = goal.get::<i32, _>("version");
    let Some(revision_row) = sqlx::query(
        "SELECT revision, title, interpretation FROM goal_revisions
         WHERE workspace_id = $1 AND goal_id = $2 AND revision <= $3
         ORDER BY revision DESC LIMIT 1",
    )
    .bind(workspace_id)
    .bind(goal_id)
    .bind(version)
    .fetch_optional(&mut *tx)
    .await?
    else {
        tx.commit().await?;
        return Ok(None);
    };
    let revision = revision_row.get::<i32, _>("revision");
    let interpretation = revision_row.get::<serde_json::Value, _>("interpretation");
    let project_id = sqlx::query(
        "SELECT project_id FROM goal_projects
         WHERE workspace_id = $1 AND goal_id = $2 AND revision = $3 AND role = 'target'
         ORDER BY project_id LIMIT 1",
    )
    .bind(workspace_id)
    .bind(goal_id)
    .bind(revision)
    .fetch_optional(&mut *tx)
    .await?
    .map(|row| row.get::<Uuid, _>("project_id"))
    .unwrap_or_default();
    let criteria_rows = sqlx::query(
        "SELECT criterion_key, description, required, expected_proof, review_policy, source_versions
         FROM criteria WHERE workspace_id = $1 AND goal_id = $2 AND revision = $3 ORDER BY criterion_key",
    )
    .bind(workspace_id)
    .bind(goal_id)
    .bind(revision)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    let wait_condition = interpretation.get("wait_condition").cloned();
    let state = goal.get::<String, _>("state");
    Ok(Some(GoalResponse {
        id: goal.get("id"),
        title: goal.get("title"),
        state: state.clone(),
        version,
        revision,
        priority: goal.get("priority"),
        budget_amount: goal.get("budget_amount"),
        budget_currency: goal.get("budget_currency"),
        action: interpretation
            .get("action")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .into(),
        success_condition: interpretation
            .get("success_condition")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .into(),
        project_id,
        wait_condition: wait_condition.clone(),
        criteria: criteria_rows
            .into_iter()
            .map(|row| CriterionInput {
                key: row.get("criterion_key"),
                description: row.get("description"),
                required: row.get("required"),
                expected_proof: row.get("expected_proof"),
                review_policy: row.get("review_policy"),
                source_versions: row.get("source_versions"),
            })
            .collect(),
        next_step: next_step(&state, wait_condition.as_ref()),
        created_at_unix: goal.get("created_at_unix"),
        updated_at_unix: goal.get("updated_at_unix"),
    }))
}

async fn load_idempotent_response(
    state: &AppState,
    workspace_id: Uuid,
    user_id: Uuid,
    operation: &str,
    key: &str,
    canonical: &[u8],
) -> Result<Option<(bool, serde_json::Value)>, sqlx::Error> {
    let mut tx = state.db.pool().begin().await?;
    set_context(&mut tx, workspace_id, user_id).await?;
    let row = sqlx::query(
        "SELECT request_hash, response FROM goal_idempotency_keys
         WHERE workspace_id = $1 AND operation = $2 AND idempotency_key = $3",
    )
    .bind(workspace_id)
    .bind(operation)
    .bind(key)
    .fetch_optional(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(row.map(|row| {
        let expected = row.get::<Vec<u8>, _>("request_hash");
        if expected == sha256_hex(&hex::encode(canonical)) {
            (true, row.get::<serde_json::Value, _>("response"))
        } else {
            (
                false,
                serde_json::json!({"error": "idempotency_key reutilizada com payload diferente"}),
            )
        }
    }))
}

async fn persist_idempotent_response(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    operation: &str,
    key: &str,
    canonical: &[u8],
    response: &serde_json::Value,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO goal_idempotency_keys (workspace_id, id, operation, idempotency_key, request_hash, response)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(workspace_id)
    .bind(Uuid::new_v4())
    .bind(operation)
    .bind(key)
    .bind(sha256_hex(&hex::encode(canonical)))
    .bind(response)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn project_exists(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    project_id: Uuid,
) -> bool {
    sqlx::query(
        "SELECT 1 AS found FROM projects WHERE workspace_id = $1 AND id = $2 AND status = 'active'",
    )
    .bind(workspace_id)
    .bind(project_id)
    .fetch_optional(&mut **tx)
    .await
    .ok()
    .flatten()
    .is_some()
}

async fn insert_revision_details(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    goal_id: Uuid,
    revision: i32,
    project_id: Uuid,
    criteria: &[CriterionInput],
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO goal_projects (workspace_id, goal_id, revision, project_id, role)
         VALUES ($1, $2, $3, $4, 'target')",
    )
    .bind(workspace_id)
    .bind(goal_id)
    .bind(revision)
    .bind(project_id)
    .execute(&mut **tx)
    .await?;
    for criterion in criteria {
        sqlx::query(
            "INSERT INTO criteria
             (workspace_id, goal_id, revision, criterion_key, description, required, expected_proof, review_policy, source_versions)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
        )
        .bind(workspace_id)
        .bind(goal_id)
        .bind(revision)
        .bind(&criterion.key)
        .bind(&criterion.description)
        .bind(criterion.required)
        .bind(&criterion.expected_proof)
        .bind(&criterion.review_policy)
        .bind(&criterion.source_versions)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn insert_history(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    goal_id: Uuid,
    revision: i32,
    from_state: Option<&str>,
    to_state: &str,
    actor_user_id: Uuid,
    reason: &str,
    payload: serde_json::Value,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO goal_history (workspace_id, id, goal_id, revision, from_state, to_state, actor_user_id, reason, payload)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(workspace_id)
    .bind(Uuid::new_v4())
    .bind(goal_id)
    .bind(revision)
    .bind(from_state)
    .bind(to_state)
    .bind(actor_user_id)
    .bind(reason)
    .bind(payload)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

fn validate_goal_input(
    title: &str,
    action: &str,
    success: &str,
    budget: i64,
    wait_condition: Option<&serde_json::Value>,
    criteria: &[CriterionInput],
) -> Result<(), String> {
    if title.trim().is_empty() || action.trim().is_empty() || success.trim().is_empty() {
        return Err("título, ação permitida e condição de sucesso são obrigatórios".into());
    }
    if budget < 0 {
        return Err("orçamento não pode ser negativo".into());
    }
    if let Some(wait) = wait_condition {
        let kind = wait
            .get("type")
            .and_then(|value| value.as_str())
            .unwrap_or("");
        let valid = match kind {
            "event" => wait.get("event").and_then(|value| value.as_str()).is_some(),
            "deadline" => wait
                .get("deadline_unix")
                .and_then(|value| value.as_i64())
                .is_some(),
            _ => false,
        };
        if !valid {
            return Err("condição de espera precisa ser evento ou prazo válido".into());
        }
    }
    let mut keys = std::collections::HashSet::new();
    for criterion in criteria {
        if criterion.key.trim().is_empty() || criterion.description.trim().is_empty() {
            return Err("critério precisa de identificador e descrição".into());
        }
        if !keys.insert(criterion.key.clone()) {
            return Err("critério duplicado na mesma revisão".into());
        }
    }
    Ok(())
}

fn goal_interpretation(
    action: &str,
    success: &str,
    wait: Option<&serde_json::Value>,
) -> serde_json::Value {
    serde_json::json!({
        "action": action,
        "success_condition": success,
        "wait_condition": wait,
    })
}

fn initial_state_for_wait(wait: Option<&serde_json::Value>) -> &'static str {
    if wait.is_some() {
        "waiting_event"
    } else {
        "ready"
    }
}

fn next_step(state: &str, wait: Option<&serde_json::Value>) -> String {
    match state {
        "waiting_event" => {
            if let Some(wait) = wait {
                if wait.get("type").and_then(|v| v.as_str()) == Some("deadline") {
                    return "aguardar prazo persistido".into();
                }
            }
            "aguardar evento persistido".into()
        }
        "paused" => "aguardar retomada autorizada".into(),
        "cancelled" => "nenhum; eventos tardios são ignorados".into(),
        "ready" => "iniciar execução dentro do orçamento".into(),
        _ => "acompanhar execução".into(),
    }
}

pub async fn goal_history(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(goal_id): Path<Uuid>,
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
    let exists = sqlx::query("SELECT 1 AS found FROM goals WHERE workspace_id = $1 AND id = $2")
        .bind(auth.workspace_id)
        .bind(goal_id)
        .fetch_optional(&mut *tx)
        .await;
    match exists {
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        Ok(Some(_)) => {}
    }
    let rows = sqlx::query(
        "SELECT revision, from_state, to_state, reason, payload,
                extract(epoch from created_at)::bigint AS created_at_unix
         FROM goal_history
         WHERE workspace_id = $1 AND goal_id = $2
         ORDER BY created_at, revision",
    )
    .bind(auth.workspace_id)
    .bind(goal_id)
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
                    "revision": row.get::<i32, _>("revision"),
                    "from_state": row.get::<Option<String>, _>("from_state"),
                    "to_state": row.get::<String, _>("to_state"),
                    "reason": row.get::<String, _>("reason"),
                    "payload": row.get::<serde_json::Value, _>("payload"),
                    "created_at_unix": row.get::<i64, _>("created_at_unix"),
                })
            })
            .collect::<Vec<_>>(),
    )
    .into_response()
}

pub async fn goal_signals(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(goal_id): Path<Uuid>,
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
    let exists = sqlx::query("SELECT 1 AS found FROM goals WHERE workspace_id = $1 AND id = $2")
        .bind(auth.workspace_id)
        .bind(goal_id)
        .fetch_optional(&mut *tx)
        .await;
    match exists {
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        Ok(Some(_)) => {}
    }
    let rows = sqlx::query(
        "SELECT revision, criterion_key, signal_type, signal_key, sha, result, evidence_kind, proof,
                extract(epoch from created_at)::bigint AS created_at_unix
         FROM goal_signal_results
         WHERE workspace_id = $1 AND goal_id = $2
         ORDER BY created_at, signal_key",
    )
    .bind(auth.workspace_id)
    .bind(goal_id)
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
                    "revision": row.get::<i32, _>("revision"),
                    "criterion_key": row.get::<String, _>("criterion_key"),
                    "signal_type": row.get::<String, _>("signal_type"),
                    "signal_key": row.get::<String, _>("signal_key"),
                    "sha": row.get::<Option<String>, _>("sha"),
                    "result": row.get::<String, _>("result"),
                    "evidence_kind": row.get::<String, _>("evidence_kind"),
                    "proof": row.get::<serde_json::Value, _>("proof"),
                    "created_at_unix": row.get::<i64, _>("created_at_unix"),
                })
            })
            .collect::<Vec<_>>(),
    )
    .into_response()
}
