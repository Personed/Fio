use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use uuid::Uuid;

use crate::AppState;
use crate::auth::{authenticate, now_unix, set_context, sha256_hex, valid_csrf};

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq)]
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

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
pub struct ClientLinkInput {
    pub client_id: Uuid,
    pub recipient_id: Option<Uuid>,
    #[serde(default = "default_client_role")]
    pub role: String,
}

fn default_client_role() -> String {
    "primary".into()
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq)]
pub struct SourceInput {
    pub key: String,
    pub kind: String,
    pub version: String,
    pub origin: String,
    pub digest: Option<String>,
    #[serde(default)]
    pub metadata: serde_json::Value,
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
pub struct CriterionLinkInput {
    pub criterion_key: String,
    pub project_id: Uuid,
    pub fact_key: String,
    #[serde(default = "default_link_role")]
    pub role: String,
    pub sha: Option<String>,
}

fn default_link_role() -> String {
    "coverage".into()
}

#[derive(Debug, Serialize, Clone)]
pub struct CriterionLinkResponse {
    pub id: Uuid,
    pub criterion_key: String,
    pub project_id: Uuid,
    pub fact_type: String,
    pub fact_key: String,
    pub role: String,
    pub sha: Option<String>,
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
    #[serde(default)]
    pub request_text: String,
    #[serde(default)]
    pub expected_outcome: String,
    #[serde(default = "default_request_origin")]
    pub request_origin: String,
    #[serde(default)]
    pub clients: Vec<ClientLinkInput>,
    #[serde(default)]
    pub sources: Vec<SourceInput>,
    #[serde(default)]
    pub criterion_links: Vec<CriterionLinkInput>,
}

fn default_request_origin() -> String {
    "internal".into()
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
    pub request_text: Option<String>,
    pub expected_outcome: Option<String>,
    pub request_origin: Option<String>,
    pub clients: Option<Vec<ClientLinkInput>>,
    pub sources: Option<Vec<SourceInput>>,
    pub criterion_links: Option<Vec<CriterionLinkInput>>,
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
    pub request_text: String,
    pub expected_outcome: String,
    pub request_origin: String,
    pub clients: Vec<ClientLinkInput>,
    pub sources: Vec<SourceInput>,
    pub criterion_links: Vec<CriterionLinkResponse>,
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
    )
    .and_then(|_| {
        validate_delivery_shape(
            &request.request_text,
            &request.expected_outcome,
            &request.request_origin,
            &request.clients,
            &request.sources,
            &request.criterion_links,
            &request.criteria,
        )
    }) {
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
    match project_plan_state(&mut tx, auth.workspace_id, request.project_id).await {
        Some(state) if state == "included" => {}
        Some(_) => {
            return (
                StatusCode::FORBIDDEN,
                "projeto excede a franquia ativa do plano",
            )
                .into_response();
        }
        None => {
            return (StatusCode::NOT_FOUND, "projeto não encontrado no espaço").into_response();
        }
    }
    if let Err(error) = validate_delivery_relationships(
        &mut tx,
        auth.workspace_id,
        &request.clients,
        &request.criterion_links,
    )
    .await
    {
        return (StatusCode::BAD_REQUEST, error).into_response();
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
    let revision_inserted = sqlx::query(
        "INSERT INTO goal_revisions
         (workspace_id, goal_id, revision, title, interpretation, created_by_user_id, request_text, expected_outcome, request_origin)
         VALUES ($1, $2, 1, $3, $4, $5, $6, $7, $8)",
    )
    .bind(auth.workspace_id)
    .bind(goal_id)
    .bind(&request.title)
    .bind(&interpretation)
    .bind(auth.user_id)
    .bind(&request.request_text)
    .bind(&request.expected_outcome)
    .bind(&request.request_origin)
    .execute(&mut *tx)
    .await;
    if revision_inserted.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if insert_revision_details(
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
    let criterion_links = match insert_delivery_details(
        &mut tx,
        auth.workspace_id,
        goal_id,
        1,
        DeliveryDetailsInput {
            clients: &request.clients,
            sources: &request.sources,
            links: &request.criterion_links,
        },
        auth.user_id,
    )
    .await
    {
        Ok(links) => links,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if insert_goal_history(
        &mut tx,
        auth.workspace_id,
        goal_id,
        1,
        None,
        initial_state,
        Some(auth.user_id),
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
        request_text: request.request_text.clone(),
        expected_outcome: request.expected_outcome.clone(),
        request_origin: request.request_origin.clone(),
        clients: request.clients.clone(),
        sources: request.sources.clone(),
        criterion_links,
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
    let request_text = request
        .request_text
        .clone()
        .unwrap_or(current.request_text.clone());
    let expected_outcome = request
        .expected_outcome
        .clone()
        .unwrap_or(current.expected_outcome.clone());
    let request_origin = request
        .request_origin
        .clone()
        .unwrap_or(current.request_origin.clone());
    let clients = request.clients.clone().unwrap_or(current.clients.clone());
    let sources = request.sources.clone().unwrap_or(current.sources.clone());
    let criterion_links = request
        .criterion_links
        .clone()
        .unwrap_or(criterion_links_as_inputs(&current.criterion_links));
    if let Err(error) = validate_goal_input(
        &title,
        &action,
        &success,
        budget,
        wait_condition.as_ref(),
        &criteria,
    )
    .and_then(|_| {
        validate_delivery_shape(
            &request_text,
            &expected_outcome,
            &request_origin,
            &clients,
            &sources,
            &criterion_links,
            &criteria,
        )
    }) {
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
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    match project_plan_state(&mut tx, auth.workspace_id, project_id).await {
        Some(state) if state == "included" => {}
        Some(_) => {
            return (
                StatusCode::FORBIDDEN,
                "projeto excede a franquia ativa do plano",
            )
                .into_response();
        }
        None => {
            return (StatusCode::NOT_FOUND, "projeto não encontrado no espaço").into_response();
        }
    }
    if let Err(error) =
        validate_delivery_relationships(&mut tx, auth.workspace_id, &clients, &criterion_links)
            .await
    {
        return (StatusCode::BAD_REQUEST, error).into_response();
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
    let revision_inserted = sqlx::query(
        "INSERT INTO goal_revisions
         (workspace_id, goal_id, revision, title, interpretation, created_by_user_id, request_text, expected_outcome, request_origin)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(auth.workspace_id)
    .bind(goal_id)
    .bind(new_revision)
    .bind(&title)
    .bind(&interpretation)
    .bind(auth.user_id)
    .bind(&request_text)
    .bind(&expected_outcome)
    .bind(&request_origin)
    .execute(&mut *tx)
    .await;
    if revision_inserted.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if insert_revision_details(
        &mut tx,
        auth.workspace_id,
        goal_id,
        new_revision,
        project_id,
        &criteria,
    )
    .await
    .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let inserted_links = match insert_delivery_details(
        &mut tx,
        auth.workspace_id,
        goal_id,
        new_revision,
        DeliveryDetailsInput {
            clients: &clients,
            sources: &sources,
            links: &criterion_links,
        },
        auth.user_id,
    )
    .await
    {
        Ok(links) => links,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let mut proof_keys = affected_proof_keys(
        &current,
        &criteria,
        &criterion_links,
        request.criteria.is_some(),
        request.criterion_links.is_some(),
    );
    let scope_changed = (request.request_text.is_some() && current.request_text != request_text)
        || (request.expected_outcome.is_some() && current.expected_outcome != expected_outcome)
        || (request.sources.is_some() && current.sources != sources);
    if scope_changed {
        proof_keys = criteria
            .iter()
            .map(|criterion| criterion.key.clone())
            .collect();
    }
    let invalidated_proofs = match invalidate_proofs_for_criteria(
        &mut tx,
        auth.workspace_id,
        goal_id,
        &proof_keys,
    )
    .await
    {
        Ok(count) => count,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if insert_goal_history(
        &mut tx,
        auth.workspace_id,
        goal_id,
        new_revision,
        Some(&current.state),
        &current.state,
        Some(auth.user_id),
        "objetivo editado",
        serde_json::json!({
            "version": new_version,
            "proof_keys_invalidated": proof_keys,
            "proofs_invalidated": invalidated_proofs,
        }),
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
        request_text,
        expected_outcome,
        request_origin,
        clients,
        sources,
        criterion_links: inserted_links,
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
    if insert_goal_history(
        &mut tx,
        auth.workspace_id,
        goal_id,
        current.revision,
        Some(&current.state),
        target,
        Some(auth.user_id),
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

pub(crate) async fn load_goal(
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
        "SELECT revision, title, interpretation, request_text, expected_outcome, request_origin FROM goal_revisions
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
    let (clients, sources, criterion_links) =
        load_delivery_details(&mut tx, workspace_id, goal_id, revision).await?;
    tx.commit().await?;
    let wait_condition = interpretation
        .get("wait_condition")
        .cloned()
        .filter(|value| !value.is_null());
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
        request_text: revision_row.get("request_text"),
        expected_outcome: revision_row.get("expected_outcome"),
        request_origin: revision_row.get("request_origin"),
        clients,
        sources,
        criterion_links,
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

async fn project_plan_state(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    project_id: Uuid,
) -> Option<String> {
    sqlx::query_scalar::<_, String>(
        "SELECT plan_state FROM projects WHERE workspace_id = $1 AND id = $2 AND status = 'active'",
    )
    .bind(workspace_id)
    .bind(project_id)
    .fetch_optional(&mut **tx)
    .await
    .ok()
    .flatten()
}

fn fact_type_for_key(fact_key: &str) -> Option<&str> {
    fact_key.split(':').next().filter(|kind| {
        matches!(*kind, "issue" | "pull_request")
            && fact_key
                .split_once(':')
                .and_then(|(_, number)| number.parse::<u64>().ok())
                .is_some()
    })
}

fn criterion_links_as_inputs(links: &[CriterionLinkResponse]) -> Vec<CriterionLinkInput> {
    links
        .iter()
        .map(|link| CriterionLinkInput {
            criterion_key: link.criterion_key.clone(),
            project_id: link.project_id,
            fact_key: link.fact_key.clone(),
            role: link.role.clone(),
            sha: link.sha.clone(),
        })
        .collect()
}

fn validate_delivery_shape(
    request_text: &str,
    expected_outcome: &str,
    request_origin: &str,
    clients: &[ClientLinkInput],
    sources: &[SourceInput],
    links: &[CriterionLinkInput],
    criteria: &[CriterionInput],
) -> Result<(), String> {
    if request_text.len() > 20_000 || expected_outcome.len() > 4_000 {
        return Err("pedido ou resultado esperado excede o limite".into());
    }
    if !matches!(
        request_origin,
        "internal" | "manual_paste" | "whatsapp" | "import"
    ) {
        return Err("origem do pedido inválida".into());
    }
    let delivery_requested = request_origin != "internal"
        || !clients.is_empty()
        || !sources.is_empty()
        || !links.is_empty();
    if delivery_requested && (request_text.trim().is_empty() || expected_outcome.trim().is_empty())
    {
        return Err("entrega vinculada precisa de pedido e resultado esperado".into());
    }
    let mut primary = 0;
    let mut client_ids = std::collections::HashSet::new();
    for client in clients {
        if !matches!(client.role.as_str(), "primary" | "beneficiary") {
            return Err("papel do cliente inválido".into());
        }
        if client.role == "primary" {
            primary += 1;
        }
        if !client_ids.insert(client.client_id) {
            return Err("cliente duplicado na entrega".into());
        }
    }
    if primary > 1 {
        return Err("somente um cliente principal é permitido".into());
    }
    let mut source_keys = std::collections::HashSet::new();
    for source in sources {
        if source.key.trim().is_empty()
            || source.kind.trim().is_empty()
            || source.version.trim().is_empty()
            || source.origin.trim().is_empty()
            || source.key.len() > 120
            || source.version.len() > 160
            || source.origin.len() > 160
        {
            return Err("fonte precisa de chave, versão e origem limitadas".into());
        }
        if !matches!(
            source.kind.as_str(),
            "document" | "conversation" | "issue" | "pull_request" | "file" | "audio" | "other"
        ) {
            return Err("tipo de fonte inválido".into());
        }
        if let Some(digest) = &source.digest {
            if digest.len() != 64 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return Err("digest da fonte precisa ser hexadecimal de 64 caracteres".into());
            }
        }
        if !source.metadata.is_object() || source.metadata.to_string().len() > 4_000 {
            return Err("metadados da fonte precisam ser um objeto limitado".into());
        }
        if let Some(excerpt) = source.metadata.get("excerpt") {
            let Some(excerpt) = excerpt.as_str() else {
                return Err("trecho da fonte precisa ser texto".into());
            };
            if excerpt.trim().is_empty() || excerpt.chars().count() > 600 {
                return Err("trecho da fonte precisa ter entre 1 e 600 caracteres".into());
            }
            if source.digest.is_none() {
                return Err("fonte com trecho precisa de digest do conteúdo".into());
            }
        }
        if !source_keys.insert(source.key.clone()) {
            return Err("fonte duplicada na mesma revisão".into());
        }
    }
    let criterion_keys = criteria
        .iter()
        .map(|criterion| criterion.key.as_str())
        .collect::<std::collections::HashSet<_>>();
    let mut link_keys = std::collections::HashSet::new();
    for link in links {
        if !criterion_keys.contains(link.criterion_key.as_str()) {
            return Err("vínculo aponta para critério inexistente".into());
        }
        if fact_type_for_key(&link.fact_key).is_none() {
            return Err("vínculo precisa usar issue:N ou pull_request:N".into());
        }
        if !matches!(link.role.as_str(), "coverage" | "evidence" | "reference") {
            return Err("papel do vínculo inválido".into());
        }
        if let Some(sha) = &link.sha {
            if sha.len() < 7
                || sha.len() > 64
                || !sha
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
            {
                return Err("SHA do vínculo precisa ser hexadecimal minúsculo".into());
            }
        }
        if !link_keys.insert((
            link.criterion_key.clone(),
            link.project_id,
            link.fact_key.clone(),
        )) {
            return Err("vínculo duplicado na mesma revisão".into());
        }
    }
    Ok(())
}

async fn validate_delivery_relationships(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    clients: &[ClientLinkInput],
    links: &[CriterionLinkInput],
) -> Result<(), String> {
    for client in clients {
        let exists =
            sqlx::query("SELECT 1 AS found FROM clients WHERE workspace_id = $1 AND id = $2")
                .bind(workspace_id)
                .bind(client.client_id)
                .fetch_optional(&mut **tx)
                .await
                .ok()
                .flatten()
                .is_some();
        if !exists {
            return Err("cliente não encontrado no espaço".into());
        }
        if let Some(recipient_id) = client.recipient_id {
            let valid = sqlx::query(
                "SELECT 1 AS found FROM recipients
                 WHERE workspace_id = $1 AND id = $2 AND client_id = $3",
            )
            .bind(workspace_id)
            .bind(recipient_id)
            .bind(client.client_id)
            .fetch_optional(&mut **tx)
            .await
            .ok()
            .flatten()
            .is_some();
            if !valid {
                return Err("contato não pertence ao cliente informado".into());
            }
        }
    }
    for link in links {
        match project_plan_state(tx, workspace_id, link.project_id).await {
            Some(state) if state == "included" => {}
            Some(_) => {
                return Err("projeto do vínculo excede a franquia ativa do plano".into());
            }
            None => {
                return Err("projeto do vínculo não encontrado no espaço".into());
            }
        }
    }
    Ok(())
}

struct DeliveryDetailsInput<'a> {
    clients: &'a [ClientLinkInput],
    sources: &'a [SourceInput],
    links: &'a [CriterionLinkInput],
}

async fn insert_delivery_details(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    goal_id: Uuid,
    revision: i32,
    details: DeliveryDetailsInput<'_>,
    actor_user_id: Uuid,
) -> Result<Vec<CriterionLinkResponse>, sqlx::Error> {
    for client in details.clients {
        sqlx::query(
            "INSERT INTO goal_clients (workspace_id, goal_id, revision, client_id, recipient_id, role)
             VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(workspace_id)
        .bind(goal_id)
        .bind(revision)
        .bind(client.client_id)
        .bind(client.recipient_id)
        .bind(&client.role)
        .execute(&mut **tx)
        .await?;
    }
    for source in details.sources {
        sqlx::query(
            "INSERT INTO goal_revision_sources
             (workspace_id, goal_id, revision, source_key, source_kind, source_version, source_origin, content_digest, metadata)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
        )
        .bind(workspace_id)
        .bind(goal_id)
        .bind(revision)
        .bind(&source.key)
        .bind(&source.kind)
        .bind(&source.version)
        .bind(&source.origin)
        .bind(&source.digest)
        .bind(&source.metadata)
        .execute(&mut **tx)
        .await?;
    }
    let mut responses = Vec::new();
    for link in details.links {
        let id = Uuid::new_v4();
        let fact_type = fact_type_for_key(&link.fact_key).unwrap_or("issue");
        sqlx::query(
            "INSERT INTO goal_criterion_links
             (workspace_id, id, goal_id, revision, criterion_key, project_id, fact_type, fact_key, link_role, linked_sha, created_by_user_id)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
        )
        .bind(workspace_id)
        .bind(id)
        .bind(goal_id)
        .bind(revision)
        .bind(&link.criterion_key)
        .bind(link.project_id)
        .bind(fact_type)
        .bind(&link.fact_key)
        .bind(&link.role)
        .bind(&link.sha)
        .bind(actor_user_id)
        .execute(&mut **tx)
        .await?;
        responses.push(CriterionLinkResponse {
            id,
            criterion_key: link.criterion_key.clone(),
            project_id: link.project_id,
            fact_type: fact_type.into(),
            fact_key: link.fact_key.clone(),
            role: link.role.clone(),
            sha: link.sha.clone(),
        });
    }
    Ok(responses)
}

async fn load_delivery_details(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    goal_id: Uuid,
    revision: i32,
) -> Result<
    (
        Vec<ClientLinkInput>,
        Vec<SourceInput>,
        Vec<CriterionLinkResponse>,
    ),
    sqlx::Error,
> {
    let clients = sqlx::query(
        "SELECT client_id, recipient_id, role FROM goal_clients
         WHERE workspace_id = $1 AND goal_id = $2 AND revision = $3
         ORDER BY role, client_id",
    )
    .bind(workspace_id)
    .bind(goal_id)
    .bind(revision)
    .fetch_all(&mut **tx)
    .await?
    .into_iter()
    .map(|row| ClientLinkInput {
        client_id: row.get("client_id"),
        recipient_id: row.get("recipient_id"),
        role: row.get("role"),
    })
    .collect::<Vec<_>>();
    let sources = sqlx::query(
        "SELECT source_key, source_kind, source_version, source_origin, content_digest, metadata
         FROM goal_revision_sources
         WHERE workspace_id = $1 AND goal_id = $2 AND revision = $3
         ORDER BY source_key",
    )
    .bind(workspace_id)
    .bind(goal_id)
    .bind(revision)
    .fetch_all(&mut **tx)
    .await?
    .into_iter()
    .map(|row| SourceInput {
        key: row.get("source_key"),
        kind: row.get("source_kind"),
        version: row.get("source_version"),
        origin: row.get("source_origin"),
        digest: row.get("content_digest"),
        metadata: row.get("metadata"),
    })
    .collect::<Vec<_>>();
    let links = sqlx::query(
        "SELECT id, criterion_key, project_id, fact_type, fact_key, link_role, linked_sha
         FROM goal_criterion_links
         WHERE workspace_id = $1 AND goal_id = $2 AND revision = $3
         ORDER BY criterion_key, fact_key",
    )
    .bind(workspace_id)
    .bind(goal_id)
    .bind(revision)
    .fetch_all(&mut **tx)
    .await?
    .into_iter()
    .map(|row| CriterionLinkResponse {
        id: row.get("id"),
        criterion_key: row.get("criterion_key"),
        project_id: row.get("project_id"),
        fact_type: row.get("fact_type"),
        fact_key: row.get("fact_key"),
        role: row.get("link_role"),
        sha: row.get("linked_sha"),
    })
    .collect::<Vec<_>>();
    Ok((clients, sources, links))
}

fn affected_proof_keys(
    current: &GoalResponse,
    criteria: &[CriterionInput],
    links: &[CriterionLinkInput],
    criteria_changed: bool,
    links_changed: bool,
) -> Vec<String> {
    let mut affected = std::collections::BTreeSet::new();
    if criteria_changed {
        let current_map = current
            .criteria
            .iter()
            .map(|criterion| (criterion.key.clone(), criterion))
            .collect::<std::collections::BTreeMap<_, _>>();
        let new_map = criteria
            .iter()
            .map(|criterion| (criterion.key.clone(), criterion))
            .collect::<std::collections::BTreeMap<_, _>>();
        for key in current_map.keys().chain(new_map.keys()) {
            if current_map.get(key) != new_map.get(key) {
                affected.insert(key.clone());
            }
        }
    }
    if links_changed {
        let group = |items: &[CriterionLinkInput]| {
            let mut grouped: std::collections::BTreeMap<String, Vec<CriterionLinkInput>> =
                std::collections::BTreeMap::new();
            for link in items {
                grouped
                    .entry(link.criterion_key.clone())
                    .or_default()
                    .push(link.clone());
            }
            for values in grouped.values_mut() {
                values.sort_by_key(|link| {
                    (link.project_id, link.fact_key.clone(), link.role.clone())
                });
            }
            grouped
        };
        let before = group(&criterion_links_as_inputs(&current.criterion_links));
        let after = group(links);
        for key in before.keys().chain(after.keys()) {
            if before.get(key) != after.get(key) {
                affected.insert(key.clone());
            }
        }
    }
    affected.into_iter().collect()
}

async fn invalidate_proofs_for_criteria(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    goal_id: Uuid,
    keys: &[String],
) -> Result<u64, sqlx::Error> {
    if keys.is_empty() {
        return Ok(0);
    }
    let result = sqlx::query(
        "UPDATE goal_signal_results
         SET result = 'outdated'
         WHERE workspace_id = $1 AND goal_id = $2 AND criterion_key = ANY($3) AND result <> 'outdated'",
    )
    .bind(workspace_id)
    .bind(goal_id)
    .bind(keys)
    .execute(&mut **tx)
    .await?;
    Ok(result.rows_affected())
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
pub(crate) async fn insert_goal_history(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    goal_id: Uuid,
    revision: i32,
    from_state: Option<&str>,
    to_state: &str,
    actor_user_id: Option<Uuid>,
    reason: &str,
    payload: serde_json::Value,
) -> Result<(), sqlx::Error> {
    let history_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO goal_history (workspace_id, id, goal_id, revision, from_state, to_state, actor_user_id, reason, payload)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(workspace_id)
    .bind(history_id)
    .bind(goal_id)
    .bind(revision)
    .bind(from_state)
    .bind(to_state)
    .bind(actor_user_id)
    .bind(reason)
    .bind(payload)
    .execute(&mut **tx)
    .await?;
    let event_payload = serde_json::json!({
        "goal_id": goal_id,
        "history_id": history_id,
        "revision": revision,
        "from_state": from_state,
        "to_state": to_state,
        "reason": reason,
    });
    crate::agent_routines::enqueue_agent_event_routines_tx(
        tx,
        workspace_id,
        "goal_changed",
        &format!("goal-history:{history_id}"),
        event_payload.clone(),
    )
    .await?;
    if matches!(to_state, "waiting_event" | "waiting_decision") {
        crate::agent_routines::enqueue_agent_event_routines_tx(
            tx,
            workspace_id,
            "goal_waiting",
            &format!("goal-waiting:{history_id}"),
            event_payload,
        )
        .await?;
    }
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
