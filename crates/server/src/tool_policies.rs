use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use sqlx::{Postgres, Row, Transaction};
use std::sync::OnceLock;

use uuid::Uuid;

use crate::AppState;
use crate::auth::{authenticate, set_context, valid_csrf};

const CAPABILITIES: &[&str] = &[
    "read",
    "transcribe",
    "test",
    "propose_pr",
    "request_review",
    "create_preview",
    "send_message",
    "merge",
    "publish",
];

#[derive(Deserialize)]
pub struct CreateGrantRequest {
    capability: String,
    project_id: Option<Uuid>,
    goal_id: Option<Uuid>,
    client_key: Option<String>,
    max_cost_amount: Option<i64>,
    currency: Option<String>,
    uses_allowed: i32,
    valid_until_unix: i64,
}

#[derive(Deserialize)]
pub struct ExecuteToolRequest {
    idempotency_key: String,
    tool_key: String,
    project_id: Option<Uuid>,
    goal_id: Option<Uuid>,
    client_key: Option<String>,
    reservation_key: Option<String>,
    reason: String,
    delay_seconds: Option<i64>,
    arguments: Option<serde_json::Value>,
    package: Option<ProjectExecutionPackageRequest>,
}

#[derive(Deserialize)]
pub struct ProjectExecutionCommandRequest {
    entry_name: String,
    command_args: Option<Vec<String>>,
}

#[derive(Deserialize)]
pub struct ProjectExecutionDependencyRequest {
    name: String,
    version: String,
    source: String,
}

#[derive(Deserialize)]
pub struct ProjectExecutionPackageRequest {
    format: String,
    entry_name: String,
    command_args: Option<Vec<String>>,
    commands: Option<Vec<ProjectExecutionCommandRequest>>,
    dependencies: Option<Vec<ProjectExecutionDependencyRequest>>,
    content_base64: String,
}

#[derive(Clone)]
struct ValidatedProjectCommand {
    entry_name: String,
    command_args: Vec<String>,
}

#[derive(Clone, Deserialize)]
struct RuntimeDependencyCatalogEntry {
    name: String,
    version: String,
    source: String,
    origin: String,
    sha256: String,
}

#[derive(Deserialize)]
struct RuntimeDependencyCatalog {
    dependencies: Vec<RuntimeDependencyCatalogEntry>,
}

type ValidatedProjectDependency = RuntimeDependencyCatalogEntry;

struct ValidatedProjectPackage {
    format: String,
    entry_name: String,
    command_args: Vec<String>,
    commands: Vec<ValidatedProjectCommand>,
    commands_explicit: bool,
    dependencies: Vec<ValidatedProjectDependency>,
    dependencies_explicit: bool,
    bytes: Vec<u8>,
    digest: String,
}

#[derive(Deserialize)]
pub struct AuditQuery {
    execution_id: Option<Uuid>,
}

#[derive(Clone)]
struct ExecutionContext {
    tool_key: String,
    project_id: Option<Uuid>,
    goal_id: Option<Uuid>,
    client_key: String,
    reservation_key: String,
    execution_id: Option<Uuid>,
    expected_grant_id: Option<Uuid>,
    reason: String,
    arguments: serde_json::Value,
}

struct PolicyEvaluation {
    allowed: bool,
    deny_reason: String,
    capability: String,
    policy_revision: i32,
    grant_id: Option<Uuid>,
    grant_revision: Option<i32>,
    estimated_cost: i64,
    operation_kind: String,
}

fn policy_db_error(error: sqlx::Error) -> StatusCode {
    tracing::warn!(%error, "falha de banco ao aplicar política de ferramenta");
    StatusCode::SERVICE_UNAVAILABLE
}

fn error(status: StatusCode, code: &str, message: &str) -> Response {
    (
        status,
        Json(serde_json::json!({"error": code, "message": message})),
    )
        .into_response()
}

async fn begin_policy_tx<'a>(
    state: &'a AppState,
    workspace_id: Uuid,
    user_id: Uuid,
) -> Result<Transaction<'a, Postgres>, StatusCode> {
    let mut tx = state.db.pool().begin().await.map_err(policy_db_error)?;
    set_context(&mut tx, workspace_id, user_id)
        .await
        .map_err(policy_db_error)?;
    Ok(tx)
}

fn find_ascii_marker(value: &str, marker: &str, from: usize) -> Option<usize> {
    value
        .as_bytes()
        .get(from..)?
        .windows(marker.len())
        .position(|window| window.eq_ignore_ascii_case(marker.as_bytes()))
        .map(|position| from + position)
}

fn redact_reason(value: &str) -> String {
    let mut redacted = value.chars().take(500).collect::<String>();
    for marker in ["token=", "secret=", "password=", "key="] {
        let mut output = String::new();
        let mut cursor = 0usize;
        while let Some(position) = find_ascii_marker(&redacted, marker, cursor) {
            let start = position + marker.len();
            let end = redacted[start..]
                .find(char::is_whitespace)
                .map(|offset| start + offset)
                .unwrap_or(redacted.len());
            output.push_str(&redacted[cursor..start]);
            output.push_str("[redigido]");
            cursor = end;
        }
        output.push_str(&redacted[cursor..]);
        redacted = output;
    }
    redacted
}

fn sanitize_json(value: &serde_json::Value, depth: usize) -> serde_json::Value {
    if depth > 5 {
        return serde_json::json!({"type":"truncated"});
    }
    match value {
        serde_json::Value::Null => serde_json::json!({"type":"null"}),
        serde_json::Value::Bool(value) => serde_json::json!({"type":"boolean","value":value}),
        serde_json::Value::Number(value) => serde_json::json!({"type":"number","value":value}),
        serde_json::Value::String(value) => {
            serde_json::json!({"type":"string","length":value.chars().count()})
        }
        serde_json::Value::Array(values) => serde_json::json!({
            "type":"array",
            "length":values.len(),
            "items":values.iter().take(10).map(|item| sanitize_json(item, depth + 1)).collect::<Vec<_>>()
        }),
        serde_json::Value::Object(values) => serde_json::json!({
            "type":"object",
            "keys":values.keys().take(30).collect::<Vec<_>>(),
            "values":values.iter().take(30).map(|(key,item)| (key.clone(), sanitize_json(item, depth + 1))).collect::<serde_json::Map<_,_>>()
        }),
    }
}

fn required_scopes(value: &serde_json::Value) -> Vec<String> {
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn denied_evaluation(
    capability: String,
    policy_revision: i32,
    deny_reason: &str,
    estimated_cost: i64,
    operation_kind: String,
) -> PolicyEvaluation {
    PolicyEvaluation {
        allowed: false,
        deny_reason: deny_reason.into(),
        capability,
        policy_revision,
        grant_id: None,
        grant_revision: None,
        estimated_cost,
        operation_kind,
    }
}

async fn evaluate_policy(
    tx: &mut Transaction<'_, Postgres>,
    workspace_id: Uuid,
    context: &ExecutionContext,
    phase: &'static str,
) -> Result<PolicyEvaluation, StatusCode> {
    let tool = sqlx::query("SELECT * FROM tool_registry WHERE key = $1")
        .bind(&context.tool_key)
        .fetch_optional(&mut **tx)
        .await
        .map_err(policy_db_error)?;
    let Some(tool) = tool else {
        return Ok(denied_evaluation(
            String::new(),
            0,
            "tool_not_registered",
            0,
            "other".into(),
        ));
    };
    let capability = tool.get::<String, _>("capability");
    let policy_revision = tool.get::<i32, _>("registry_revision");
    let estimated_cost = tool.get::<i64, _>("estimated_cost_amount");
    let operation_kind = tool.get::<String, _>("operation_kind");
    if !tool.get::<bool, _>("enabled") {
        return Ok(denied_evaluation(
            capability,
            policy_revision,
            "tool_disabled",
            estimated_cost,
            operation_kind,
        ));
    }
    if !tool.get::<bool, _>("pilot_allowed") {
        return Ok(denied_evaluation(
            capability,
            policy_revision,
            "unavailable_in_pilot",
            estimated_cost,
            operation_kind,
        ));
    }
    let required = required_scopes(&tool.get::<serde_json::Value, _>("required_scope"));
    if required.contains(&"project".into()) && context.project_id.is_none() {
        return Ok(denied_evaluation(
            capability,
            policy_revision,
            "missing_project_scope",
            estimated_cost,
            operation_kind,
        ));
    }
    if required.contains(&"goal".into()) && context.goal_id.is_none() {
        return Ok(denied_evaluation(
            capability,
            policy_revision,
            "missing_goal_scope",
            estimated_cost,
            operation_kind,
        ));
    }
    if required.contains(&"client".into()) && context.client_key.is_empty() {
        return Ok(denied_evaluation(
            capability,
            policy_revision,
            "missing_client_scope",
            estimated_cost,
            operation_kind,
        ));
    }

    if let Some(project_id) = context.project_id {
        let project = sqlx::query(
            "SELECT p.status AS project_status, i.status AS installation_status
             FROM projects p
             JOIN installations i ON i.workspace_id = p.workspace_id AND i.id = p.installation_id
             WHERE p.workspace_id = $1 AND p.id = $2",
        )
        .bind(workspace_id)
        .bind(project_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(policy_db_error)?;
        let Some(project) = project else {
            return Ok(denied_evaluation(
                capability,
                policy_revision,
                "project_out_of_scope",
                estimated_cost,
                operation_kind,
            ));
        };
        if project.get::<String, _>("project_status") != "active" {
            return Ok(denied_evaluation(
                capability,
                policy_revision,
                "project_not_active",
                estimated_cost,
                operation_kind,
            ));
        }
        if project.get::<String, _>("installation_status") != "active" {
            return Ok(denied_evaluation(
                capability,
                policy_revision,
                "installation_not_active",
                estimated_cost,
                operation_kind,
            ));
        }
    }
    if let Some(goal_id) = context.goal_id {
        let goal = sqlx::query(
            "SELECT goals.state, project_link.project_id
             FROM goals
             LEFT JOIN LATERAL (
               SELECT project_id FROM goal_projects
               WHERE workspace_id = goals.workspace_id AND goal_id = goals.id
               ORDER BY revision DESC LIMIT 1
             ) project_link ON true
             WHERE goals.workspace_id = $1 AND goals.id = $2",
        )
        .bind(workspace_id)
        .bind(goal_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(policy_db_error)?;
        let Some(goal) = goal else {
            return Ok(denied_evaluation(
                capability,
                policy_revision,
                "goal_out_of_scope",
                estimated_cost,
                operation_kind,
            ));
        };
        if goal.get::<Option<Uuid>, _>("project_id") != context.project_id {
            return Ok(denied_evaluation(
                capability,
                policy_revision,
                "goal_project_mismatch",
                estimated_cost,
                operation_kind,
            ));
        }
        let goal_state = goal.get::<String, _>("state");
        if capability != "read"
            && !matches!(
                goal_state.as_str(),
                "ready" | "running" | "waiting_event" | "waiting_decision" | "verifying"
            )
        {
            return Ok(denied_evaluation(
                capability,
                policy_revision,
                "goal_not_actionable",
                estimated_cost,
                operation_kind,
            ));
        }
    }

    if estimated_cost > 0 {
        if context.reservation_key.is_empty() {
            return Ok(denied_evaluation(
                capability,
                policy_revision,
                "missing_cost_reservation",
                estimated_cost,
                operation_kind,
            ));
        }
        let reservation = sqlx::query(
            "SELECT goal_id, state, worst_case_amount, currency FROM cost_reservations
             WHERE workspace_id = $1 AND operation_kind = $2 AND operation_key = $3
             FOR UPDATE",
        )
        .bind(workspace_id)
        .bind(&operation_kind)
        .bind(&context.reservation_key)
        .fetch_optional(&mut **tx)
        .await
        .map_err(policy_db_error)?;
        let Some(reservation) = reservation else {
            return Ok(denied_evaluation(
                capability,
                policy_revision,
                "cost_reservation_not_found",
                estimated_cost,
                operation_kind,
            ));
        };
        if reservation.get::<Uuid, _>("goal_id") != context.goal_id.unwrap_or(Uuid::nil())
            || reservation.get::<String, _>("state") != "reserved"
            || reservation.get::<i64, _>("worst_case_amount") < estimated_cost
            || reservation.get::<String, _>("currency") != tool.get::<String, _>("currency")
        {
            return Ok(denied_evaluation(
                capability,
                policy_revision,
                "cost_reservation_mismatch",
                estimated_cost,
                operation_kind,
            ));
        }
    }

    if estimated_cost > 0 {
        let allocated = sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM tool_executions
             WHERE workspace_id = $1 AND reservation_key = $2
               AND status IN ('queued', 'waiting_executor', 'completed')
               AND ($3::uuid IS NULL OR id <> $3)",
        )
        .bind(workspace_id)
        .bind(&context.reservation_key)
        .bind(context.execution_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(policy_db_error)?;
        if allocated > 0 {
            return Ok(denied_evaluation(
                capability,
                policy_revision,
                "cost_reservation_already_allocated",
                estimated_cost,
                operation_kind,
            ));
        }
    }

    if capability == "read" {
        return Ok(PolicyEvaluation {
            allowed: true,
            deny_reason: String::new(),
            capability,
            policy_revision,
            grant_id: None,
            grant_revision: None,
            estimated_cost,
            operation_kind,
        });
    }

    let grants = sqlx::query(
        "SELECT id, revision, max_cost_amount, currency, uses_allowed, uses_consumed
         FROM tool_grants
         WHERE workspace_id = $1
           AND capability = $2
           AND revoked_at IS NULL
           AND valid_from <= now()
           AND valid_until > now()
           AND (project_id IS NULL OR project_id = $3)
           AND (goal_id IS NULL OR goal_id = $4)
           AND (client_key = '' OR client_key = $5)
           AND ($6::uuid IS NULL OR id = $6)
         ORDER BY (project_id IS NOT NULL)::int + (goal_id IS NOT NULL)::int + (client_key <> '')::int DESC,
                  valid_until ASC
         LIMIT 10
         FOR UPDATE",
    )
    .bind(workspace_id)
    .bind(&capability)
    .bind(context.project_id)
    .bind(context.goal_id)
    .bind(&context.client_key)
    .bind(context.expected_grant_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(policy_db_error)?;

    for grant in grants {
        let grant_id = grant.get::<Uuid, _>("id");
        let cost_limit = grant.get::<Option<i64>, _>("max_cost_amount");
        if estimated_cost > 0
            && (cost_limit.is_none_or(|limit| limit < estimated_cost)
                || grant.get::<String, _>("currency") != tool.get::<String, _>("currency"))
        {
            continue;
        }
        let selected = if phase == "admission" {
            sqlx::query(
                "UPDATE tool_grants
                 SET uses_consumed = uses_consumed + 1, updated_at = now()
                 WHERE workspace_id = $1 AND id = $2 AND uses_consumed < uses_allowed
                 RETURNING revision",
            )
            .bind(workspace_id)
            .bind(grant_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(policy_db_error)?
            .map(|row| row.get::<i32, _>("revision"))
        } else {
            sqlx::query_scalar::<_, i32>(
                "SELECT revision FROM tool_grants
                 WHERE workspace_id = $1 AND id = $2 AND uses_consumed <= uses_allowed",
            )
            .bind(workspace_id)
            .bind(grant_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(policy_db_error)?
        };
        if let Some(revision) = selected {
            return Ok(PolicyEvaluation {
                allowed: true,
                deny_reason: String::new(),
                capability,
                policy_revision,
                grant_id: Some(grant_id),
                grant_revision: Some(revision),
                estimated_cost,
                operation_kind,
            });
        }
    }

    Ok(denied_evaluation(
        capability,
        policy_revision,
        "grant_missing_or_exhausted",
        estimated_cost,
        operation_kind,
    ))
}

struct AuditInput<'a> {
    context: &'a ExecutionContext,
    evaluation: &'a PolicyEvaluation,
    phase: &'static str,
    execution_id: Option<Uuid>,
    result: &'a str,
}

async fn insert_audit(
    tx: &mut Transaction<'_, Postgres>,
    workspace_id: Uuid,
    user_id: Uuid,
    audit: AuditInput<'_>,
) -> Result<Uuid, StatusCode> {
    let context = audit.context;
    let evaluation = audit.evaluation;
    let audit_id = Uuid::new_v4();
    let audit_context = serde_json::json!({
        "arguments": sanitize_json(&context.arguments, 0),
        "reservation_present": !context.reservation_key.is_empty(),
        "estimated_cost_amount": evaluation.estimated_cost,
        "operation_kind": evaluation.operation_kind,
    });
    sqlx::query(
        "INSERT INTO tool_policy_audit (
           workspace_id, id, tool_key, capability, grant_id, execution_id, project_id, goal_id,
           client_key, phase, decision, deny_reason, policy_revision, grant_revision, reason,
           result, context, created_by_user_id
         ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18)",
    )
    .bind(workspace_id)
    .bind(audit_id)
    .bind(&context.tool_key)
    .bind(&evaluation.capability)
    .bind(evaluation.grant_id)
    .bind(audit.execution_id)
    .bind(context.project_id)
    .bind(context.goal_id)
    .bind(&context.client_key)
    .bind(audit.phase)
    .bind(if evaluation.allowed {
        "allowed"
    } else {
        "denied"
    })
    .bind(&evaluation.deny_reason)
    .bind(evaluation.policy_revision)
    .bind(evaluation.grant_revision)
    .bind(redact_reason(&context.reason))
    .bind(audit.result)
    .bind(audit_context)
    .bind(user_id)
    .execute(&mut **tx)
    .await
    .map_err(policy_db_error)?;
    Ok(audit_id)
}

fn grant_json(row: &sqlx::postgres::PgRow) -> serde_json::Value {
    serde_json::json!({
        "id": row.get::<Uuid, _>("id"),
        "capability": row.get::<String, _>("capability"),
        "project_id": row.get::<Option<Uuid>, _>("project_id"),
        "goal_id": row.get::<Option<Uuid>, _>("goal_id"),
        "client_key": row.get::<String, _>("client_key"),
        "max_cost_amount": row.get::<Option<i64>, _>("max_cost_amount"),
        "currency": row.get::<String, _>("currency"),
        "uses_allowed": row.get::<i32, _>("uses_allowed"),
        "uses_consumed": row.get::<i32, _>("uses_consumed"),
        "valid_until": row.get::<Option<chrono::DateTime<chrono::Utc>>, _>("valid_until").map(|value| value.to_rfc3339()),
        "revoked": row.get::<Option<chrono::DateTime<chrono::Utc>>, _>("revoked_at").is_some(),
        "revision": row.get::<i32, _>("revision"),
    })
}

fn execution_json(row: &sqlx::postgres::PgRow) -> serde_json::Value {
    serde_json::json!({
        "id": row.get::<Uuid, _>("id"),
        "tool_key": row.get::<String, _>("tool_key"),
        "project_id": row.get::<Option<Uuid>, _>("project_id"),
        "goal_id": row.get::<Option<Uuid>, _>("goal_id"),
        "project_criterion_key": row.get::<Option<String>, _>("project_criterion_key"),
        "client_key": row.get::<String, _>("client_key"),
        "grant_id": row.get::<Option<Uuid>, _>("grant_id"),
        "status": row.get::<String, _>("status"),
        "terminal_reason": row.get::<String, _>("terminal_reason"),
        "result": row.get::<serde_json::Value, _>("result"),
        "cancel_requested": row
            .get::<Option<chrono::DateTime<chrono::Utc>>, _>("cancel_requested_at")
            .is_some(),
    })
}

pub async fn list_tools(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    let mut tx = match begin_policy_tx(&state, auth.workspace_id, auth.user_id).await {
        Ok(tx) => tx,
        Err(status) => return status.into_response(),
    };
    let rows = sqlx::query(
        "SELECT key, capability, destination, effect, operation_kind, estimated_cost_amount,
                currency, required_scope, pilot_allowed, enabled, registry_revision, description
         FROM tool_registry ORDER BY key",
    )
    .fetch_all(&mut *tx)
    .await;
    let Ok(rows) = rows else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let _ = tx.commit().await;
    Json(
        rows.iter()
            .map(|row| {
                serde_json::json!({
                    "key": row.get::<String, _>("key"),
                    "capability": row.get::<String, _>("capability"),
                    "destination": row.get::<String, _>("destination"),
                    "effect": row.get::<String, _>("effect"),
                    "operation_kind": row.get::<String, _>("operation_kind"),
                    "estimated_cost_amount": row.get::<i64, _>("estimated_cost_amount"),
                    "currency": row.get::<String, _>("currency"),
                    "required_scope": row.get::<serde_json::Value, _>("required_scope"),
                    "pilot_allowed": row.get::<bool, _>("pilot_allowed"),
                    "enabled": row.get::<bool, _>("enabled"),
                    "registry_revision": row.get::<i32, _>("registry_revision"),
                    "description": row.get::<String, _>("description"),
                })
            })
            .collect::<Vec<_>>(),
    )
    .into_response()
}

pub async fn create_grant(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<CreateGrantRequest>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let valid_until = chrono::DateTime::from_timestamp(request.valid_until_unix, 0);
    let currency = request.currency.unwrap_or_else(|| "USD".into());
    if !CAPABILITIES.contains(&request.capability.as_str())
        || request.uses_allowed <= 0
        || valid_until.is_none_or(|value| value <= chrono::Utc::now())
        || currency.len() != 3
        || !currency.chars().all(|char| char.is_ascii_uppercase())
        || request.max_cost_amount.is_some_and(|amount| amount < 0)
    {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_tool_grant",
            "capacidade, prazo futuro, moeda, custo e número de usos delimitados são obrigatórios",
        );
    }
    let mut tx = match begin_policy_tx(&state, auth.workspace_id, auth.user_id).await {
        Ok(tx) => tx,
        Err(status) => return status.into_response(),
    };
    if let Some(project_id) = request.project_id {
        let exists = sqlx::query(
            "SELECT 1 AS found FROM projects WHERE workspace_id = $1 AND id = $2 AND status = 'active'",
        )
        .bind(auth.workspace_id)
        .bind(project_id)
        .fetch_optional(&mut *tx)
        .await;
        if !matches!(exists, Ok(Some(_))) {
            return StatusCode::NOT_FOUND.into_response();
        }
    }
    if let Some(goal_id) = request.goal_id {
        let goal = sqlx::query(
            "SELECT project_id FROM goal_projects
             WHERE workspace_id = $1 AND goal_id = $2
             ORDER BY revision DESC LIMIT 1",
        )
        .bind(auth.workspace_id)
        .bind(goal_id)
        .fetch_optional(&mut *tx)
        .await;
        let Ok(Some(goal)) = goal else {
            return StatusCode::NOT_FOUND.into_response();
        };
        if goal.get::<Option<Uuid>, _>("project_id") != request.project_id
            && request.project_id.is_some()
        {
            return error(
                StatusCode::CONFLICT,
                "grant_scope_mismatch",
                "objetivo e projeto da concessão divergem",
            );
        }
    }
    let client_key = request.client_key.unwrap_or_default().trim().to_lowercase();
    let inserted = sqlx::query(
        "INSERT INTO tool_grants (
           workspace_id, id, capability, project_id, goal_id, client_key, max_cost_amount,
           currency, uses_allowed, valid_until, revision, created_by_user_id
         ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,1,$11)
         RETURNING *",
    )
    .bind(auth.workspace_id)
    .bind(Uuid::new_v4())
    .bind(&request.capability)
    .bind(request.project_id)
    .bind(request.goal_id)
    .bind(client_key)
    .bind(request.max_cost_amount)
    .bind(currency)
    .bind(request.uses_allowed)
    .bind(valid_until)
    .bind(auth.user_id)
    .fetch_one(&mut *tx)
    .await;
    let row = match inserted {
        Ok(row) => row,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let response = grant_json(&row);
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (StatusCode::CREATED, Json(response)).into_response()
}

pub async fn revoke_grant(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(grant_id): Path<Uuid>,
    Json(request): Json<serde_json::Value>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let reason = request
        .get("reason")
        .and_then(|value| value.as_str())
        .unwrap_or("revogada pelo dono")
        .chars()
        .take(300)
        .collect::<String>();
    let mut tx = match begin_policy_tx(&state, auth.workspace_id, auth.user_id).await {
        Ok(tx) => tx,
        Err(status) => return status.into_response(),
    };
    let updated = sqlx::query(
        "UPDATE tool_grants
         SET revoked_at = now(), revoke_reason = $3, revision = revision + 1, updated_at = now()
         WHERE workspace_id = $1 AND id = $2 AND revoked_at IS NULL
         RETURNING *",
    )
    .bind(auth.workspace_id)
    .bind(grant_id)
    .bind(reason)
    .fetch_optional(&mut *tx)
    .await;
    let row = match updated {
        Ok(Some(row)) => row,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let response = grant_json(&row);
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (StatusCode::OK, Json(response)).into_response()
}

fn canonical_json(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Object(map) => {
            let mut keys = map.keys().collect::<Vec<_>>();
            keys.sort();
            let body = keys
                .into_iter()
                .map(|key| {
                    format!(
                        "{}:{}",
                        serde_json::to_string(key).unwrap_or_default(),
                        canonical_json(&map[key])
                    )
                })
                .collect::<Vec<_>>()
                .join(",");
            format!("{{{body}}}")
        }
        serde_json::Value::Array(items) => format!(
            "[{}]",
            items
                .iter()
                .map(canonical_json)
                .collect::<Vec<_>>()
                .join(",")
        ),
        _ => serde_json::to_string(value).unwrap_or_default(),
    }
}

fn runtime_dependency_catalog() -> &'static [RuntimeDependencyCatalogEntry] {
    static CATALOG: OnceLock<Vec<RuntimeDependencyCatalogEntry>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        serde_json::from_str::<RuntimeDependencyCatalog>(include_str!(
            "../../../scripts/project-runtime-dependencies.json"
        ))
        .unwrap_or_else(|_| RuntimeDependencyCatalog {
            dependencies: Vec::new(),
        })
        .dependencies
    })
}

fn valid_project_path_component(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && name.len() <= 64
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

fn valid_project_package_path(path: &str) -> bool {
    !path.is_empty() && path.len() <= 128 && path.split('/').all(valid_project_path_component)
}

fn valid_project_entry(format: &str, entry_name: &str) -> bool {
    match format {
        "executable" => valid_project_path_component(entry_name),
        "tar_static" => valid_project_package_path(entry_name),
        "node22_script" => {
            valid_project_package_path(entry_name)
                && (entry_name.ends_with(".js") || entry_name.ends_with(".mjs"))
        }
        _ => false,
    }
}

fn valid_project_command_args(command_args: &[String]) -> bool {
    command_args.len() <= 16
        && command_args.iter().map(String::len).sum::<usize>() <= 1024
        && command_args
            .iter()
            .all(|arg| !arg.is_empty() && arg.len() <= 128 && !arg.contains('\0'))
}

fn validate_project_package(
    tool_key: &str,
    package: Option<&ProjectExecutionPackageRequest>,
) -> Result<Option<ValidatedProjectPackage>, Response> {
    if tool_key != "project.test_run" {
        if package.is_some() {
            return Err(error(
                StatusCode::BAD_REQUEST,
                "unexpected_execution_package",
                "pacote de execução só é aceito para project.test_run",
            ));
        }
        return Ok(None);
    }
    let Some(package) = package else {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "missing_execution_package",
            "project.test_run exige pacote digestado de código do cliente",
        ));
    };
    let format = package.format.trim().to_string();
    let entry_name = package.entry_name.trim().to_string();
    if !valid_project_entry(&format, &entry_name) {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_execution_package_entry",
            "formato ou nome de entrada fora do contrato confinado",
        ));
    }
    let legacy_command_args = package.command_args.clone().unwrap_or_default();
    if !valid_project_command_args(&legacy_command_args) {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_execution_command_args",
            "argumentos do comando excedem o contrato tipado",
        ));
    }
    let mut commands = Vec::new();
    if let Some(requested_commands) = &package.commands {
        if requested_commands.is_empty() || requested_commands.len() > 4 {
            return Err(error(
                StatusCode::BAD_REQUEST,
                "invalid_execution_pipeline",
                "pipeline deve ter entre 1 e 4 comandos",
            ));
        }
        for requested in requested_commands {
            let command_entry = requested.entry_name.trim().to_string();
            let command_args = requested.command_args.clone().unwrap_or_default();
            if !valid_project_entry(&format, &command_entry) {
                return Err(error(
                    StatusCode::BAD_REQUEST,
                    "invalid_execution_package_entry",
                    "entrada de comando fora do contrato confinado",
                ));
            }
            if !valid_project_command_args(&command_args) {
                return Err(error(
                    StatusCode::BAD_REQUEST,
                    "invalid_execution_command_args",
                    "argumentos do comando excedem o contrato tipado",
                ));
            }
            commands.push(ValidatedProjectCommand {
                entry_name: command_entry,
                command_args,
            });
        }
        let first = &commands[0];
        if first.entry_name != entry_name
            || (package.command_args.is_some() && first.command_args != legacy_command_args)
        {
            return Err(error(
                StatusCode::BAD_REQUEST,
                "invalid_execution_pipeline",
                "o primeiro comando precisa coincidir com os campos legados do pacote",
            ));
        }
    } else {
        commands.push(ValidatedProjectCommand {
            entry_name: entry_name.clone(),
            command_args: legacy_command_args.clone(),
        });
    }
    if format == "executable" && commands.len() != 1 {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_execution_pipeline",
            "executável único não forma pipeline",
        ));
    }
    if commands
        .iter()
        .flat_map(|command| command.command_args.iter())
        .map(String::len)
        .sum::<usize>()
        > 2048
    {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_execution_command_args",
            "argumentos agregados do pipeline excedem o contrato tipado",
        ));
    }
    let mut dependencies = Vec::new();
    if let Some(requested_dependencies) = &package.dependencies {
        if requested_dependencies.len() > 8 {
            return Err(error(
                StatusCode::BAD_REQUEST,
                "invalid_execution_dependencies",
                "manifesto de dependências excede o contrato do runtime",
            ));
        }
        if format != "node22_script" && !requested_dependencies.is_empty() {
            return Err(error(
                StatusCode::BAD_REQUEST,
                "invalid_execution_dependencies",
                "manifesto de runtime fixado é válido somente para node22_script",
            ));
        }
        let mut seen = std::collections::BTreeSet::new();
        for requested in requested_dependencies {
            let name = requested.name.trim();
            let version = requested.version.trim();
            let source = requested.source.trim();
            if !seen.insert(name.to_string()) {
                return Err(error(
                    StatusCode::BAD_REQUEST,
                    "invalid_execution_dependencies",
                    "dependência de runtime duplicada",
                ));
            }
            let Some(catalog_entry) = runtime_dependency_catalog().iter().find(|entry| {
                entry.name == name && entry.version == version && entry.source == source
            }) else {
                return Err(error(
                    StatusCode::BAD_REQUEST,
                    "invalid_execution_dependencies",
                    "dependência fora do catálogo fixado e autorizado do runtime",
                ));
            };
            dependencies.push(catalog_entry.clone());
        }
    }
    let first_command = commands[0].clone();
    let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(&package.content_base64)
    else {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_execution_package_base64",
            "pacote não é base64 válido",
        ));
    };
    if bytes.is_empty() || bytes.len() > 1024 * 1024 {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_execution_package_size",
            "pacote deve ter entre 1 byte e 1 MiB",
        ));
    }
    let digest = hex::encode(Sha256::digest(&bytes));
    Ok(Some(ValidatedProjectPackage {
        format,
        entry_name: first_command.entry_name,
        command_args: first_command.command_args,
        commands,
        commands_explicit: package.commands.is_some(),
        dependencies,
        dependencies_explicit: package.dependencies.is_some(),
        bytes,
        digest,
    }))
}

async fn validate_project_criterion_link(
    tx: &mut Transaction<'_, Postgres>,
    workspace_id: Uuid,
    context: &ExecutionContext,
) -> Result<(), Response> {
    if context.tool_key != "project.test_run" {
        return Ok(());
    }
    let Some(criterion_value) = context.arguments.get("criterion_key") else {
        return Ok(());
    };
    let Some(criterion_key) = criterion_value.as_str() else {
        return Err(error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_execution_criterion",
            "criterion_key precisa ser texto",
        ));
    };
    if criterion_key.trim().is_empty() || criterion_key.len() > 120 {
        return Err(error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_execution_criterion",
            "criterion_key fora do limite",
        ));
    }
    let Some(goal_id) = context.goal_id else {
        return Err(error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_execution_criterion",
            "criterion_key exige objetivo na execução",
        ));
    };
    let exists = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(
           SELECT 1 FROM criteria
           WHERE workspace_id = $1 AND goal_id = $2 AND criterion_key = $3
             AND revision = (
               SELECT max(revision) FROM criteria
               WHERE workspace_id = $1 AND goal_id = $2
             )
         )",
    )
    .bind(workspace_id)
    .bind(goal_id)
    .bind(criterion_key)
    .fetch_one(&mut **tx)
    .await
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE.into_response())?;
    if !exists {
        return Err(error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_execution_criterion",
            "criterion_key não existe na revisão vigente do objetivo",
        ));
    }
    Ok(())
}

fn project_source_manifest(
    format: &str,
    package_digest: &str,
    commands: &[ValidatedProjectCommand],
    dependencies: &[ValidatedProjectDependency],
) -> serde_json::Value {
    let runtime = if format == "node22_script" {
        serde_json::json!({
            "key": "node22-playwright",
            "node": "22.12.0",
            "playwright_core": "1.66.1",
            "chrome_headless_shell": "161.0.8219.4",
            "ffmpeg_revision": "1013",
            "dependency_source": "upstream_verified_sha256",
        })
    } else {
        serde_json::json!({
            "key": "static-project-payload",
            "dependency_source": "payload_digest_no_external_fetch",
        })
    };
    serde_json::json!({
        "schema": "fio-project-execution-source-v1",
        "package_origin": "workspace_api_inline_package",
        "package_digest": package_digest,
        "runtime": runtime,
        "pipeline": {
            "command_count": commands.len(),
            "stop_on_failure": true,
            "shared_workdir": "/work",
            "entries": commands.iter().map(|command| command.entry_name.clone()).collect::<Vec<_>>(),
        },
        "dependencies": dependencies.iter().map(|dependency| serde_json::json!({
            "name": dependency.name,
            "version": dependency.version,
            "source": dependency.source,
            "origin": dependency.origin,
            "sha256": dependency.sha256,
        })).collect::<Vec<_>>(),
        "dependency_manifest_schema": "fio-project-runtime-dependencies-v1",
        "authorization": "tool_policy_grant_and_cost_reservation",
        "network": "default_deny",
        "rootfs_digest_verified_at_execution": true,
    })
}

fn request_hash_inner(
    request: &ExecuteToolRequest,
    client_key: &str,
    arguments: &serde_json::Value,
    package: Option<&ValidatedProjectPackage>,
    include_commands: bool,
    include_dependencies: bool,
) -> Vec<u8> {
    let canonical = canonical_json(&serde_json::json!({
        "tool_key": request.tool_key,
        "project_id": request.project_id,
        "goal_id": request.goal_id,
        "client_key": client_key,
        "reservation_key": request.reservation_key,
        "reason": request.reason,
        "arguments": arguments,
        "package": package.map(|package| {
            let mut value = serde_json::json!({
                "format": package.format,
                "entry_name": package.entry_name,
                "command_args": package.command_args,
                "digest": package.digest,
            });
            if include_commands {
                value["commands"] = serde_json::json!(package
                    .commands
                    .iter()
                    .map(|command| serde_json::json!({
                        "entry_name": command.entry_name,
                        "command_args": command.command_args,
                    }))
                    .collect::<Vec<_>>());
            }
            if include_dependencies {
                value["dependencies"] = serde_json::json!(package
                    .dependencies
                    .iter()
                    .map(|dependency| serde_json::json!({
                        "name": dependency.name,
                        "version": dependency.version,
                        "source": dependency.source,
                        "origin": dependency.origin,
                        "sha256": dependency.sha256,
                    }))
                    .collect::<Vec<_>>());
            }
            value
        }),
        "delay_seconds": request.delay_seconds.unwrap_or(0).clamp(0, 300),
    }));
    Sha256::digest(canonical.as_bytes()).to_vec()
}

fn request_hash(
    request: &ExecuteToolRequest,
    client_key: &str,
    arguments: &serde_json::Value,
    package: Option<&ValidatedProjectPackage>,
) -> Vec<u8> {
    request_hash_inner(request, client_key, arguments, package, true, true)
}

fn compatible_request_hashes(
    request: &ExecuteToolRequest,
    client_key: &str,
    arguments: &serde_json::Value,
    package: &ValidatedProjectPackage,
) -> Vec<Vec<u8>> {
    if package.dependencies_explicit {
        return Vec::new();
    }
    let mut hashes = Vec::new();
    if !package.commands_explicit {
        hashes.push(request_hash_inner(
            request,
            client_key,
            arguments,
            Some(package),
            false,
            false,
        ));
    }
    hashes.push(request_hash_inner(
        request,
        client_key,
        arguments,
        Some(package),
        true,
        false,
    ));
    hashes
}

pub async fn execute_tool(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<ExecuteToolRequest>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if request.idempotency_key.trim().is_empty()
        || request.tool_key.trim().is_empty()
        || request.reason.trim().is_empty()
    {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_tool_execution",
            "chave idempotente, ferramenta registrada e motivo são obrigatórios",
        );
    }
    let client_key = request
        .client_key
        .clone()
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    let arguments = request
        .arguments
        .clone()
        .unwrap_or_else(|| serde_json::json!({}));
    let project_criterion_key = if request.tool_key == "project.test_run" {
        if let Some(value) = arguments.get("criterion_key") {
            let Some(text) = value.as_str() else {
                return error(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "invalid_execution_criterion",
                    "criterion_key precisa ser texto",
                );
            };
            if text.trim().is_empty() || text.len() > 120 {
                return error(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "invalid_execution_criterion",
                    "criterion_key fora do limite",
                );
            }
        }
        arguments
            .get("criterion_key")
            .and_then(|value| value.as_str())
            .map(str::to_string)
    } else {
        None
    };
    let project_package =
        match validate_project_package(&request.tool_key, request.package.as_ref()) {
            Ok(package) => package,
            Err(response) => return response,
        };
    let hash = request_hash(&request, &client_key, &arguments, project_package.as_ref());
    let compatible_hashes = project_package
        .as_ref()
        .map(|package| compatible_request_hashes(&request, &client_key, &arguments, package))
        .unwrap_or_default();
    let mut context = ExecutionContext {
        tool_key: request.tool_key.clone(),
        project_id: request.project_id,
        goal_id: request.goal_id,
        client_key,
        reservation_key: request
            .reservation_key
            .clone()
            .unwrap_or_default()
            .trim()
            .to_string(),
        execution_id: None,
        expected_grant_id: None,
        reason: request.reason.clone(),
        arguments,
    };
    let mut tx = match begin_policy_tx(&state, auth.workspace_id, auth.user_id).await {
        Ok(tx) => tx,
        Err(status) => return status.into_response(),
    };
    let execution_id = Uuid::new_v4();
    let inserted = sqlx::query(
        "INSERT INTO tool_executions (
           workspace_id, id, idempotency_key, tool_key, project_id, goal_id, client_key,
           reservation_key, reason, request_hash, arguments_summary, status, created_by_user_id,
           project_criterion_key
         ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,'admitting',$12,$13)
         ON CONFLICT (workspace_id, created_by_user_id, idempotency_key) DO NOTHING
         RETURNING *",
    )
    .bind(auth.workspace_id)
    .bind(execution_id)
    .bind(&request.idempotency_key)
    .bind(&context.tool_key)
    .bind(context.project_id)
    .bind(context.goal_id)
    .bind(&context.client_key)
    .bind(&context.reservation_key)
    .bind(redact_reason(&context.reason))
    .bind(&hash)
    .bind(sanitize_json(&context.arguments, 0))
    .bind(auth.user_id)
    .bind(&project_criterion_key)
    .fetch_optional(&mut *tx)
    .await;
    let execution = match inserted {
        Ok(Some(row)) => row,
        Ok(None) => {
            let existing = sqlx::query(
                "SELECT * FROM tool_executions
                 WHERE workspace_id = $1 AND created_by_user_id = $2 AND idempotency_key = $3",
            )
            .bind(auth.workspace_id)
            .bind(auth.user_id)
            .bind(&request.idempotency_key)
            .fetch_optional(&mut *tx)
            .await;
            let Ok(Some(existing)) = existing else {
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            };
            let existing_hash = existing.get::<Vec<u8>, _>("request_hash");
            if existing_hash != hash && !compatible_hashes.contains(&existing_hash) {
                return error(
                    StatusCode::CONFLICT,
                    "idempotency_payload_mismatch",
                    "a mesma chave idempotente foi usada com payload divergente",
                );
            }
            let status = existing.get::<String, _>("status");
            let response = execution_json(&existing);
            let _ = tx.commit().await;
            return if status == "denied" || status == "cancelled" {
                (StatusCode::FORBIDDEN, Json(response)).into_response()
            } else {
                (StatusCode::OK, Json(response)).into_response()
            };
        }
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let execution_id: Uuid = execution.get("id");
    context.execution_id = Some(execution_id);
    if let Some(package) = &project_package {
        let inserted_package = sqlx::query(
            "INSERT INTO project_execution_packages (
               workspace_id, execution_id, package_format, entry_name, command_args,
               commands, dependencies, package, package_digest, source_manifest
             ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)",
        )
        .bind(auth.workspace_id)
        .bind(execution_id)
        .bind(&package.format)
        .bind(&package.entry_name)
        .bind(serde_json::json!(package.command_args))
        .bind(serde_json::json!(
            package
                .commands
                .iter()
                .map(|command| serde_json::json!({
                    "entry_name": command.entry_name,
                    "command_args": command.command_args,
                }))
                .collect::<Vec<_>>()
        ))
        .bind(serde_json::json!(
            package
                .dependencies
                .iter()
                .map(|dependency| serde_json::json!({
                    "name": dependency.name,
                    "version": dependency.version,
                    "source": dependency.source,
                    "origin": dependency.origin,
                    "sha256": dependency.sha256,
                }))
                .collect::<Vec<_>>()
        ))
        .bind(&package.bytes)
        .bind(&package.digest)
        .bind(project_source_manifest(
            &package.format,
            &package.digest,
            &package.commands,
            &package.dependencies,
        ))
        .execute(&mut *tx)
        .await;
        if inserted_package.is_err() {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
    }
    if let Err(response) =
        validate_project_criterion_link(&mut tx, auth.workspace_id, &context).await
    {
        return response;
    }
    let evaluation = match evaluate_policy(&mut tx, auth.workspace_id, &context, "admission").await
    {
        Ok(evaluation) => evaluation,
        Err(status) => return status.into_response(),
    };
    if evaluation.allowed {
        let linked = sqlx::query(
            "UPDATE tool_executions SET status = 'queued', grant_id = $3 WHERE workspace_id = $1 AND id = $2",
        )
        .bind(auth.workspace_id)
        .bind(execution_id)
        .bind(evaluation.grant_id)
        .execute(&mut *tx)
        .await;
        if linked.is_err() {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
    }
    let result = if evaluation.allowed {
        "autorizado e enfileirado"
    } else {
        "negado antes de qualquer efeito"
    };
    if insert_audit(
        &mut tx,
        auth.workspace_id,
        auth.user_id,
        AuditInput {
            context: &context,
            evaluation: &evaluation,
            phase: "admission",
            execution_id: Some(execution_id),
            result,
        },
    )
    .await
    .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if evaluation.allowed {
        let job_id = Uuid::new_v4();
        let job_payload = serde_json::json!({"execution_id": execution_id});
        let job_kind = if context.tool_key == "project.test_run" {
            "project.test_run"
        } else {
            "tool_execution"
        };
        let job = sqlx::query(
            "INSERT INTO jobs (workspace_id, id, kind, dedupe_key, payload)
             VALUES ($1,$2,$5,$3,$4)",
        )
        .bind(auth.workspace_id)
        .bind(job_id)
        .bind(format!("tool-execution:{execution_id}"))
        .bind(job_payload)
        .bind(job_kind)
        .execute(&mut *tx)
        .await;
        if job.is_err() {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        let now_unix =
            chrono::Utc::now().timestamp() + request.delay_seconds.unwrap_or(0).clamp(0, 300);
        let queue = sqlx::query(
            "INSERT INTO job_queue_index (workspace_id, id, kind, state, priority, run_at_unix, max_attempts)
             VALUES ($1,$2,$4,'pending',100,$3,1)",
        )
        .bind(auth.workspace_id)
        .bind(job_id)
        .bind(now_unix)
        .bind(job_kind)
        .execute(&mut *tx)
        .await;
        if queue.is_err() {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
    } else {
        let updated = sqlx::query(
            "UPDATE tool_executions SET status = 'denied', terminal_reason = $3, updated_at = now()
             WHERE workspace_id = $1 AND id = $2",
        )
        .bind(auth.workspace_id)
        .bind(execution_id)
        .bind(&evaluation.deny_reason)
        .execute(&mut *tx)
        .await;
        if updated.is_err() {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
    }
    let final_row =
        sqlx::query("SELECT * FROM tool_executions WHERE workspace_id = $1 AND id = $2")
            .bind(auth.workspace_id)
            .bind(execution_id)
            .fetch_one(&mut *tx)
            .await;
    let Ok(final_row) = final_row else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let response = execution_json(&final_row);
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if evaluation.allowed {
        (StatusCode::CREATED, Json(response)).into_response()
    } else {
        (StatusCode::FORBIDDEN, Json(response)).into_response()
    }
}

pub async fn cancel_execution(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(execution_id): Path<Uuid>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut tx = match begin_policy_tx(&state, auth.workspace_id, auth.user_id).await {
        Ok(tx) => tx,
        Err(status) => return status.into_response(),
    };
    let execution =
        sqlx::query("SELECT * FROM tool_executions WHERE workspace_id = $1 AND id = $2 FOR UPDATE")
            .bind(auth.workspace_id)
            .bind(execution_id)
            .fetch_optional(&mut *tx)
            .await;
    let Ok(Some(execution)) = execution else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let status = execution.get::<String, _>("status");
    if status == "cancelled" {
        let response = execution_json(&execution);
        let _ = tx.commit().await;
        return (StatusCode::OK, Json(response)).into_response();
    }
    if status == "running" {
        let updated = sqlx::query(
            "UPDATE tool_executions
             SET cancel_requested_at = COALESCE(cancel_requested_at, now()),
                  updated_at = CASE WHEN cancel_requested_at IS NULL THEN now() ELSE updated_at END
             WHERE workspace_id = $1 AND id = $2 AND status = 'running'
             RETURNING *",
        )
        .bind(auth.workspace_id)
        .bind(execution_id)
        .fetch_optional(&mut *tx)
        .await;
        let Ok(Some(updated)) = updated else {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        };
        let response = execution_json(&updated);
        if tx.commit().await.is_err() {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        return (StatusCode::OK, Json(response)).into_response();
    }
    if status != "queued" {
        return error(
            StatusCode::CONFLICT,
            "execution_not_cancellable",
            "somente execuções pendentes ou em execução podem receber cancelamento",
        );
    }
    let job = sqlx::query(
        "SELECT queue.id, queue.state
         FROM jobs job
         JOIN job_queue_index queue ON queue.workspace_id = job.workspace_id AND queue.id = job.id
         WHERE job.workspace_id = $1 AND job.payload->>'execution_id' = $2
         FOR UPDATE OF queue",
    )
    .bind(auth.workspace_id)
    .bind(execution_id.to_string())
    .fetch_optional(&mut *tx)
    .await;
    let Ok(Some(job)) = job else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    if job.get::<String, _>("state") != "pending" {
        return error(
            StatusCode::CONFLICT,
            "execution_already_claimed",
            "a execução já foi reivindicada; o resultado passa a ser reconciliado sem fingir cancelamento",
        );
    }
    let job_id = job.get::<Uuid, _>("id");
    let cancelled_job = sqlx::query(
        "UPDATE job_queue_index
         SET state = 'cancelled', lease_owner = NULL, lease_expires_at_unix = NULL, updated_at = now()
         WHERE workspace_id = $1 AND id = $2 AND state = 'pending'",
    )
    .bind(auth.workspace_id)
    .bind(job_id)
    .execute(&mut *tx)
    .await;
    if cancelled_job.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let tool = sqlx::query("SELECT operation_kind, capability FROM tool_registry WHERE key = $1")
        .bind(execution.get::<String, _>("tool_key"))
        .fetch_optional(&mut *tx)
        .await;
    let Ok(Some(tool)) = tool else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let capability = tool.get::<String, _>("capability");
    let operation_kind = tool.get::<String, _>("operation_kind");
    let released = sqlx::query(
        "UPDATE cost_reservations
         SET state = 'released', updated_at = now()
         WHERE workspace_id = $1 AND operation_kind = $2 AND operation_key = $3 AND state = 'reserved'",
    )
    .bind(auth.workspace_id)
    .bind(operation_kind)
    .bind(execution.get::<String, _>("reservation_key"))
    .execute(&mut *tx)
    .await;
    if released.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let admission = sqlx::query(
        "SELECT policy_revision, grant_revision FROM tool_policy_audit
         WHERE workspace_id = $1 AND execution_id = $2 AND phase = 'admission' AND decision = 'allowed'
         ORDER BY created_at DESC LIMIT 1",
    )
    .bind(auth.workspace_id)
    .bind(execution_id)
    .fetch_optional(&mut *tx)
    .await;
    let Ok(admission) = admission else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let audit = sqlx::query(
        "INSERT INTO tool_policy_audit (
           workspace_id, id, tool_key, capability, grant_id, execution_id, project_id, goal_id,
           client_key, phase, decision, deny_reason, policy_revision, grant_revision,
           reason, result, context, created_by_user_id
         ) VALUES ($1,$2,$3,$14,$4,$5,$6,$7,$8,'execution','denied','cancelled_before_execution',
                   $9,$10,$11,'cancelado pelo espaço antes da microVM; reserva liberada sem custo',
                   $12,$13)",
    )
    .bind(auth.workspace_id)
    .bind(Uuid::new_v4())
    .bind(execution.get::<String, _>("tool_key"))
    .bind(execution.get::<Option<Uuid>, _>("grant_id"))
    .bind(execution_id)
    .bind(execution.get::<Option<Uuid>, _>("project_id"))
    .bind(execution.get::<Option<Uuid>, _>("goal_id"))
    .bind(execution.get::<String, _>("client_key"))
    .bind(
        admission
            .as_ref()
            .map(|row| row.get::<i32, _>("policy_revision"))
            .unwrap_or(1),
    )
    .bind(
        admission
            .as_ref()
            .and_then(|row| row.get::<Option<i32>, _>("grant_revision")),
    )
    .bind(execution.get::<String, _>("reason"))
    .bind(serde_json::json!({"cancelled_by_user": auth.user_id}))
    .bind(auth.user_id)
    .bind(&capability)
    .execute(&mut *tx)
    .await;
    if audit.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let updated = sqlx::query(
        "UPDATE tool_executions
         SET status = 'cancelled', terminal_reason = 'cancelled_before_execution',
             result = jsonb_build_object('schema','fio-tool-execution-cancelled-v1','outcome','cancelled_before_effect','charge_amount',0),
             updated_at = now()
         WHERE workspace_id = $1 AND id = $2 AND status = 'queued'
         RETURNING *",
    )
    .bind(auth.workspace_id)
    .bind(execution_id)
    .fetch_optional(&mut *tx)
    .await;
    let Ok(Some(updated)) = updated else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let transition = sqlx::query(
        "INSERT INTO work_transitions (workspace_id, id, job_id, from_state, to_state, reason)
         VALUES ($1,$2,$3,'pending','cancelled','execução cancelada antes da microVM')",
    )
    .bind(auth.workspace_id)
    .bind(Uuid::new_v4())
    .bind(job_id)
    .execute(&mut *tx)
    .await;
    if transition.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let response = execution_json(&updated);
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (StatusCode::OK, Json(response)).into_response()
}

pub async fn get_execution(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(execution_id): Path<Uuid>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    let mut tx = match begin_policy_tx(&state, auth.workspace_id, auth.user_id).await {
        Ok(tx) => tx,
        Err(status) => return status.into_response(),
    };
    let row = sqlx::query("SELECT * FROM tool_executions WHERE workspace_id = $1 AND id = $2")
        .bind(auth.workspace_id)
        .bind(execution_id)
        .fetch_optional(&mut *tx)
        .await;
    let row = match row {
        Ok(Some(row)) => row,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let response = execution_json(&row);
    let _ = tx.commit().await;
    Json(response).into_response()
}

fn audit_json(row: &sqlx::postgres::PgRow) -> serde_json::Value {
    serde_json::json!({
        "id": row.get::<Uuid, _>("id"),
        "tool_key": row.get::<String, _>("tool_key"),
        "capability": row.get::<String, _>("capability"),
        "grant_id": row.get::<Option<Uuid>, _>("grant_id"),
        "execution_id": row.get::<Option<Uuid>, _>("execution_id"),
        "phase": row.get::<String, _>("phase"),
        "decision": row.get::<String, _>("decision"),
        "deny_reason": row.get::<String, _>("deny_reason"),
        "policy_revision": row.get::<i32, _>("policy_revision"),
        "grant_revision": row.get::<Option<i32>, _>("grant_revision"),
        "reason": row.get::<String, _>("reason"),
        "result": row.get::<String, _>("result"),
        "context": row.get::<serde_json::Value, _>("context"),
        "created_at": row.get::<chrono::DateTime<chrono::Utc>, _>("created_at").to_rfc3339(),
    })
}

pub async fn list_policy_audit(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AuditQuery>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    let mut tx = match begin_policy_tx(&state, auth.workspace_id, auth.user_id).await {
        Ok(tx) => tx,
        Err(status) => return status.into_response(),
    };
    let rows = if let Some(execution_id) = query.execution_id {
        sqlx::query(
            "SELECT * FROM tool_policy_audit
             WHERE workspace_id = $1 AND execution_id = $2 ORDER BY created_at, id LIMIT 100",
        )
        .bind(auth.workspace_id)
        .bind(execution_id)
        .fetch_all(&mut *tx)
        .await
    } else {
        sqlx::query(
            "SELECT * FROM tool_policy_audit
             WHERE workspace_id = $1 ORDER BY created_at DESC, id DESC LIMIT 100",
        )
        .bind(auth.workspace_id)
        .fetch_all(&mut *tx)
        .await
    };
    let Ok(rows) = rows else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let _ = tx.commit().await;
    Json(rows.iter().map(audit_json).collect::<Vec<_>>()).into_response()
}

pub struct ToolExecutionJobHandler {
    state: AppState,
}

impl ToolExecutionJobHandler {
    pub fn new(state: AppState) -> Self {
        Self { state }
    }
}

impl fio_adapters::scheduler::JobHandler for ToolExecutionJobHandler {
    fn handle<'a>(
        &'a self,
        workspace_id: Uuid,
        _job_id: Uuid,
        payload: serde_json::Value,
    ) -> fio_adapters::scheduler::BoxedFuture<'a, fio_adapters::scheduler::JobOutcome> {
        Box::pin(async move {
            match self.revalidate_and_execute(workspace_id, payload).await {
                Ok(()) => fio_adapters::scheduler::JobOutcome::Complete { outbox: None },
                Err(error) => {
                    tracing::warn!(%error, "falha ao revalidar execução de ferramenta");
                    fio_adapters::scheduler::JobOutcome::RetryableFailure
                }
            }
        })
    }
}

impl ToolExecutionJobHandler {
    async fn revalidate_and_execute(
        &self,
        workspace_id: Uuid,
        payload: serde_json::Value,
    ) -> Result<(), sqlx::Error> {
        let Some(execution_id) = payload
            .get("execution_id")
            .and_then(|value| value.as_str())
            .and_then(|value| Uuid::parse_str(value).ok())
        else {
            return Err(sqlx::Error::RowNotFound);
        };
        let mut tx = self.state.db.pool().begin().await?;
        set_context(&mut tx, workspace_id, Uuid::nil()).await?;
        let execution = sqlx::query(
            "SELECT * FROM tool_executions WHERE workspace_id = $1 AND id = $2 FOR UPDATE",
        )
        .bind(workspace_id)
        .bind(execution_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(execution) = execution else {
            return Err(sqlx::Error::RowNotFound);
        };
        let user_id = execution.get::<Uuid, _>("created_by_user_id");
        set_context(&mut tx, workspace_id, user_id).await?;
        let context = ExecutionContext {
            tool_key: execution.get::<String, _>("tool_key"),
            project_id: execution.get::<Option<Uuid>, _>("project_id"),
            goal_id: execution.get::<Option<Uuid>, _>("goal_id"),
            client_key: execution.get::<String, _>("client_key"),
            reservation_key: execution.get::<String, _>("reservation_key"),
            execution_id: Some(execution_id),
            expected_grant_id: execution.get::<Option<Uuid>, _>("grant_id"),
            reason: execution.get::<String, _>("reason"),
            arguments: execution.get::<serde_json::Value, _>("arguments_summary"),
        };
        let evaluation = evaluate_policy(&mut tx, workspace_id, &context, "execution")
            .await
            .map_err(|_| sqlx::Error::RowNotFound)?;
        if !evaluation.allowed {
            sqlx::query(
                "UPDATE tool_executions
                 SET status = 'cancelled', terminal_reason = $3, updated_at = now()
                 WHERE workspace_id = $1 AND id = $2",
            )
            .bind(workspace_id)
            .bind(execution_id)
            .bind(&evaluation.deny_reason)
            .execute(&mut *tx)
            .await?;
            insert_audit(
                &mut tx,
                workspace_id,
                user_id,
                AuditInput {
                    context: &context,
                    evaluation: &evaluation,
                    phase: "execution",
                    execution_id: Some(execution_id),
                    result: "negado na reverificação; nenhum efeito executado",
                },
            )
            .await
            .map_err(|_| sqlx::Error::RowNotFound)?;
            tx.commit().await?;
            return Ok(());
        }

        if context.tool_key == "project.read" {
            let project = sqlx::query(
                "SELECT p.name, p.default_branch, p.head_sha, p.sync_state, i.external_id AS installation_external_id
                 FROM projects p
                 JOIN installations i ON i.workspace_id = p.workspace_id AND i.id = p.installation_id
                 WHERE p.workspace_id = $1 AND p.id = $2",
            )
            .bind(workspace_id)
            .bind(context.project_id.unwrap_or_default())
            .fetch_one(&mut *tx)
            .await?;
            let result = serde_json::json!({
                "project": {
                    "name": project.get::<String, _>("name"),
                    "default_branch": project.get::<Option<String>, _>("default_branch"),
                    "head_sha": project.get::<Option<String>, _>("head_sha"),
                    "sync_state": project.get::<String, _>("sync_state"),
                    "installation_external_id": project.get::<String, _>("installation_external_id"),
                }
            });
            sqlx::query(
                "UPDATE tool_executions SET status = 'completed', result = $3, updated_at = now()
                 WHERE workspace_id = $1 AND id = $2",
            )
            .bind(workspace_id)
            .bind(execution_id)
            .bind(&result)
            .execute(&mut *tx)
            .await?;
            insert_audit(
                &mut tx,
                workspace_id,
                user_id,
                AuditInput {
                    context: &context,
                    evaluation: &evaluation,
                    phase: "execution",
                    execution_id: Some(execution_id),
                    result: "leitura autorizada executada",
                },
            )
            .await
            .map_err(|_| sqlx::Error::RowNotFound)?;
        } else {
            sqlx::query(
                "UPDATE tool_executions
                 SET status = 'waiting_executor', terminal_reason = 'adapter_pending', updated_at = now()
                 WHERE workspace_id = $1 AND id = $2",
            )
            .bind(workspace_id)
            .bind(execution_id)
            .execute(&mut *tx)
            .await?;
            insert_audit(
                &mut tx,
                workspace_id,
                user_id,
                AuditInput {
                    context: &context,
                    evaluation: &evaluation,
                    phase: "execution",
                    execution_id: Some(execution_id),
                    result: "política válida; adaptador de efeito ainda não implementado",
                },
            )
            .await
            .map_err(|_| sqlx::Error::RowNotFound)?;
        }
        tx.commit().await?;
        Ok(())
    }
}
