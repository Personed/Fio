use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use flate2::read::GzDecoder;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use sqlx::{Postgres, Row, Transaction};
use std::io::Read;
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
pub struct ProjectExecutionPackageSourceRequest {
    kind: String,
    revision: String,
}

#[derive(Deserialize)]
pub struct ProjectExecutionPackageRequest {
    format: String,
    entry_name: String,
    command_args: Option<Vec<String>>,
    commands: Option<Vec<ProjectExecutionCommandRequest>>,
    dependencies: Option<Vec<ProjectExecutionDependencyRequest>>,
    content_base64: Option<String>,
    source: Option<ProjectExecutionPackageSourceRequest>,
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
    repository_revision: Option<String>,
}

impl ValidatedProjectPackage {
    fn uses_repository_source(&self) -> bool {
        self.repository_revision.is_some()
    }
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
    let has_inline_content = package.content_base64.is_some();
    let has_repository_source = package.source.is_some();
    if has_inline_content == has_repository_source {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_execution_package_source",
            "pacote exige exatamente uma fonte: conteúdo embutido ou arquivo de repositório GitHub",
        ));
    }
    let mut bytes = Vec::new();
    let mut digest = String::new();
    let mut repository_revision = None;
    if let Some(content_base64) = &package.content_base64 {
        let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(content_base64) else {
            return Err(error(
                StatusCode::BAD_REQUEST,
                "invalid_execution_package_base64",
                "pacote não é base64 válido",
            ));
        };
        if decoded.is_empty() || decoded.len() > 1024 * 1024 {
            return Err(error(
                StatusCode::BAD_REQUEST,
                "invalid_execution_package_size",
                "pacote deve ter entre 1 byte e 1 MiB",
            ));
        }
        digest = hex::encode(Sha256::digest(&decoded));
        bytes = decoded;
    } else {
        let source = package
            .source
            .as_ref()
            .expect("fonte de repositório validada como presente");
        let kind = source.kind.trim();
        if kind != "github_repository_archive" {
            return Err(error(
                StatusCode::BAD_REQUEST,
                "invalid_execution_package_source",
                "fonte de pacote deve ser github_repository_archive",
            ));
        }
        let revision = source.revision.trim();
        if revision.len() != 40
            || !revision
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Err(error(
                StatusCode::BAD_REQUEST,
                "invalid_execution_repository_revision",
                "a importação exige revisão Git completa em hexadecimal minúsculo",
            ));
        }
        if format == "executable" {
            return Err(error(
                StatusCode::BAD_REQUEST,
                "invalid_execution_package_source",
                "fonte de repositório exige formato tar_static ou node22_script nesta fatia",
            ));
        }
        repository_revision = Some(revision.to_string());
    }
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
        repository_revision,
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
            if let Some(revision) = &package.repository_revision {
                value["source"] = serde_json::json!({
                    "kind": "github_repository_archive",
                    "revision": revision,
                });
            }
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

fn project_commands_json(commands: &[ValidatedProjectCommand]) -> serde_json::Value {
    serde_json::json!(
        commands
            .iter()
            .map(|command| serde_json::json!({
                "entry_name": command.entry_name,
                "command_args": command.command_args,
            }))
            .collect::<Vec<_>>()
    )
}

fn project_dependencies_json(dependencies: &[ValidatedProjectDependency]) -> serde_json::Value {
    serde_json::json!(
        dependencies
            .iter()
            .map(|dependency| serde_json::json!({
                "name": dependency.name,
                "version": dependency.version,
                "source": dependency.source,
                "origin": dependency.origin,
                "sha256": dependency.sha256,
            }))
            .collect::<Vec<_>>()
    )
}

fn valid_installation_external_id(external_id: &str) -> bool {
    !external_id.is_empty()
        && external_id.len() <= 128
        && external_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

async fn resolve_project_repository_source(
    tx: &mut Transaction<'_, Postgres>,
    workspace_id: Uuid,
    project_id: Option<Uuid>,
) -> Result<(String, String), Response> {
    let Some(project_id) = project_id else {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_execution_repository_source",
            "fonte de repositório exige projeto explícito na execução",
        ));
    };
    let row = sqlx::query(
        "SELECT project.name AS repository_full_name, installation.external_id AS installation_external_id
         FROM projects project
         JOIN installations installation
           ON installation.workspace_id = project.workspace_id
          AND installation.id = project.installation_id
         WHERE project.workspace_id = $1 AND project.id = $2",
    )
    .bind(workspace_id)
    .bind(project_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE.into_response())?;
    let Some(row) = row else {
        return Err(error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_execution_repository_source",
            "projeto da execução não está vinculado a um repositório do espaço",
        ));
    };
    let repository_full_name = row.get::<String, _>("repository_full_name");
    let installation_external_id = row.get::<String, _>("installation_external_id");
    if !valid_installation_external_id(&installation_external_id)
        || !valid_repository_full_name(&repository_full_name)
    {
        return Err(error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_execution_repository_source",
            "instalação ou repositório vinculado está fora do formato autorizado",
        ));
    }
    Ok((installation_external_id, repository_full_name))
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
        if package.uses_repository_source() {
            let repository_resolution =
                resolve_project_repository_source(&mut tx, auth.workspace_id, context.project_id)
                    .await;
            let (installation_external_id, repository_full_name) = match repository_resolution {
                Ok(resolution) => resolution,
                Err(response) => return response,
            };
            let inserted_source = sqlx::query(
                "INSERT INTO project_execution_package_sources (
                   workspace_id, execution_id, package_format, entry_name, command_args,
                   commands, dependencies, source_kind, installation_external_id,
                   repository_full_name, revision
                 ) VALUES ($1,$2,$3,$4,$5,$6,$7,'github_repository_archive',$8,$9,$10)",
            )
            .bind(auth.workspace_id)
            .bind(execution_id)
            .bind(&package.format)
            .bind(&package.entry_name)
            .bind(serde_json::json!(package.command_args))
            .bind(project_commands_json(&package.commands))
            .bind(project_dependencies_json(&package.dependencies))
            .bind(installation_external_id)
            .bind(repository_full_name)
            .bind(
                package
                    .repository_revision
                    .as_deref()
                    .expect("fonte de repositório validada"),
            )
            .execute(&mut *tx)
            .await;
            if inserted_source.is_err() {
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            }
        } else {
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
            .bind(project_commands_json(&package.commands))
            .bind(project_dependencies_json(&package.dependencies))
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
    let requires_repository_prepare = project_package
        .as_ref()
        .is_some_and(ValidatedProjectPackage::uses_repository_source);
    if evaluation.allowed {
        let next_status = if requires_repository_prepare {
            "admitting"
        } else {
            "queued"
        };
        let linked = sqlx::query(
            "UPDATE tool_executions SET status = $4, grant_id = $3 WHERE workspace_id = $1 AND id = $2",
        )
        .bind(auth.workspace_id)
        .bind(execution_id)
        .bind(evaluation.grant_id)
        .bind(next_status)
        .execute(&mut *tx)
        .await;
        if linked.is_err() {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
    }
    let result = if evaluation.allowed {
        if requires_repository_prepare {
            "autorizado para preparação"
        } else {
            "autorizado e enfileirado"
        }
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
            if requires_repository_prepare {
                "project_package_prepare"
            } else {
                "project.test_run"
            }
        } else {
            "tool_execution"
        };
        let job_max_attempts = if job_kind == "project_package_prepare" {
            3
        } else {
            1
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
             VALUES ($1,$2,$4,'pending',100,$3,$5)",
        )
        .bind(auth.workspace_id)
        .bind(job_id)
        .bind(now_unix)
        .bind(job_kind)
        .bind(job_max_attempts)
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
    if status != "queued" && status != "admitting" {
        return error(
            StatusCode::CONFLICT,
            "execution_not_cancellable",
            "somente execuções pendentes, em preparação ou em execução podem receber cancelamento",
        );
    }
    let preparation_cancellation = status == "admitting";
    let expected_job_kind = if preparation_cancellation {
        "project_package_prepare"
    } else if execution.get::<String, _>("tool_key") == "project.test_run" {
        "project.test_run"
    } else {
        "tool_execution"
    };
    let job = sqlx::query(
        "SELECT queue.id, queue.state
         FROM jobs job
         JOIN job_queue_index queue ON queue.workspace_id = job.workspace_id AND queue.id = job.id
         WHERE job.workspace_id = $1 AND job.payload->>'execution_id' = $2 AND job.kind = $3
         ORDER BY queue.created_at DESC
         LIMIT 1
         FOR UPDATE OF queue",
    )
    .bind(auth.workspace_id)
    .bind(execution_id.to_string())
    .bind(expected_job_kind)
    .fetch_optional(&mut *tx)
    .await;
    let Ok(Some(job)) = job else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let job_state = job.get::<String, _>("state");
    if job_state != "pending" && !preparation_cancellation {
        return error(
            StatusCode::CONFLICT,
            "execution_already_claimed",
            "a execução já foi reivindicada; o resultado passa a ser reconciliado sem fingir cancelamento",
        );
    }
    let job_id = job.get::<Uuid, _>("id");
    let cancelled_job = if preparation_cancellation {
        sqlx::query(
            "UPDATE job_queue_index
             SET state = 'cancelled', lease_owner = NULL, lease_expires_at_unix = NULL, updated_at = now()
             WHERE workspace_id = $1 AND id = $2 AND state IN ('pending', 'running')",
        )
        .bind(auth.workspace_id)
        .bind(job_id)
        .execute(&mut *tx)
        .await
    } else {
        sqlx::query(
            "UPDATE job_queue_index
             SET state = 'cancelled', lease_owner = NULL, lease_expires_at_unix = NULL, updated_at = now()
             WHERE workspace_id = $1 AND id = $2 AND state = 'pending'",
        )
        .bind(auth.workspace_id)
        .bind(job_id)
        .execute(&mut *tx)
        .await
    };
    let Ok(cancelled_job) = cancelled_job else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    if cancelled_job.rows_affected() != 1
        && (!preparation_cancellation || matches!(job_state.as_str(), "pending" | "running"))
    {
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
         WHERE workspace_id = $1 AND id = $2 AND status = $3
         RETURNING *",
    )
    .bind(auth.workspace_id)
    .bind(execution_id)
    .bind(&status)
    .fetch_optional(&mut *tx)
    .await;
    let Ok(Some(updated)) = updated else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    if cancelled_job.rows_affected() == 1 {
        let transition = sqlx::query(
            "INSERT INTO work_transitions (workspace_id, id, job_id, from_state, to_state, reason)
             VALUES ($1,$2,$3,$4,'cancelled','execução cancelada antes da microVM')",
        )
        .bind(auth.workspace_id)
        .bind(Uuid::new_v4())
        .bind(job_id)
        .bind(&job_state)
        .execute(&mut *tx)
        .await;
        if transition.is_err() {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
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

const REPOSITORY_ARCHIVE_MAX_BYTES: usize = 1024 * 1024;
const REPOSITORY_ARCHIVE_MAX_ENTRIES: usize = 64;

#[derive(Clone)]
struct ProjectPackagePrepareStart {
    execution_id: Uuid,
    project_id: Option<Uuid>,
    goal_id: Option<Uuid>,
    client_key: String,
    reservation_key: String,
    grant_id: Option<Uuid>,
    reason: String,
    created_by_user_id: Uuid,
    package_format: String,
    entry_name: String,
    command_args: serde_json::Value,
    commands: serde_json::Value,
    dependencies: serde_json::Value,
    installation_external_id: String,
    repository_full_name: String,
    revision: String,
}

enum RepositoryPrepareError {
    Terminal(&'static str),
    Retryable(&'static str),
}

struct RepositoryArchiveEntry {
    is_directory: bool,
    executable: bool,
    bytes: Vec<u8>,
}

fn valid_repository_name_part(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

fn valid_repository_full_name(value: &str) -> bool {
    let parts = value.split('/').collect::<Vec<_>>();
    parts.len() == 2 && parts.iter().all(|part| valid_repository_name_part(part))
}

fn valid_archive_component(value: &str) -> bool {
    !value.is_empty()
        && value != "."
        && value != ".."
        && value.len() <= 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

fn valid_archive_package_path(value: &str) -> bool {
    !value.is_empty() && value.len() <= 128 && value.split('/').all(valid_archive_component)
}

fn strip_repository_archive_root(
    raw_path: &str,
    is_directory: bool,
    root: &mut Option<String>,
) -> Result<Option<String>, &'static str> {
    let mut path = raw_path.trim_start_matches("./").to_string();
    if is_directory {
        while path.ends_with('/') {
            path.pop();
        }
    }
    if path.is_empty() || path.starts_with('/') || path.contains("\\") {
        return Err("repository_archive_invalid");
    }
    let components = path.split('/').collect::<Vec<_>>();
    if components.iter().any(|component| component.is_empty()) {
        return Err("repository_archive_invalid");
    }
    let first = components[0];
    if first == "." || first == ".." {
        return Err("repository_archive_invalid");
    }
    match root {
        Some(existing) if existing != first => return Err("repository_archive_invalid"),
        Some(_) => {}
        None => *root = Some(first.to_string()),
    }
    if components.len() == 1 {
        return Ok(None);
    }
    let stripped = components[1..].join("/");
    if !valid_archive_package_path(&stripped) {
        return Err("repository_archive_invalid");
    }
    Ok(Some(stripped))
}

fn reject_archive_conflicts(
    entries: &std::collections::BTreeMap<String, RepositoryArchiveEntry>,
    path: &str,
    is_directory: bool,
) -> Result<(), &'static str> {
    if let Some(existing) = entries.get(path) {
        if existing.is_directory != is_directory {
            return Err("repository_archive_invalid");
        }
        return Err("repository_archive_invalid");
    }
    let components = path.split('/').collect::<Vec<_>>();
    for index in 1..components.len() {
        let parent = components[..index].join("/");
        if entries
            .get(&parent)
            .is_some_and(|entry| !entry.is_directory)
        {
            return Err("repository_archive_invalid");
        }
    }
    let prefix = format!("{path}/");
    if entries.keys().any(|existing| existing.starts_with(&prefix)) && !is_directory {
        return Err("repository_archive_invalid");
    }
    Ok(())
}

fn write_archive_octal(field: &mut [u8], value: u64) {
    let width = field.len().saturating_sub(1);
    let text = format!("{:0width$o}", value, width = width);
    let bytes = text.as_bytes();
    let copy_len = bytes.len().min(field.len());
    field[..copy_len].copy_from_slice(&bytes[..copy_len]);
}

fn archive_path_fields(path: &str) -> Result<(String, String), &'static str> {
    if path.len() <= 100 {
        return Ok((path.to_string(), String::new()));
    }
    let mut selected = None;
    for (index, byte) in path.bytes().enumerate() {
        if byte == b'/' {
            let prefix = &path[..index];
            let name = &path[index + 1..];
            if prefix.len() <= 155 && name.len() <= 100 {
                selected = Some((name.to_string(), prefix.to_string()));
            }
        }
    }
    selected.ok_or("repository_archive_invalid")
}

fn normalized_archive_header(
    path: &str,
    size: u64,
    mode: u64,
    typeflag: u8,
) -> Result<[u8; 512], &'static str> {
    let (name, prefix) = archive_path_fields(path)?;
    let mut header = [0_u8; 512];
    header[..name.len()].copy_from_slice(name.as_bytes());
    write_archive_octal(&mut header[100..108], mode);
    write_archive_octal(&mut header[108..116], 65534);
    write_archive_octal(&mut header[116..124], 65534);
    write_archive_octal(&mut header[124..136], size);
    write_archive_octal(&mut header[136..148], 0);
    header[148..156].fill(b' ');
    header[156] = typeflag;
    header[257..263].copy_from_slice(b"ustar\0");
    header[263..265].copy_from_slice(b"00");
    if !prefix.is_empty() {
        header[345..345 + prefix.len()].copy_from_slice(prefix.as_bytes());
    }
    let checksum = header
        .iter()
        .enumerate()
        .map(|(index, byte)| {
            if (148..156).contains(&index) {
                u32::from(b' ')
            } else {
                u32::from(*byte)
            }
        })
        .sum::<u32>();
    let checksum_text = format!("{checksum:06o}\0 ");
    header[148..156].copy_from_slice(checksum_text.as_bytes());
    Ok(header)
}

fn normalize_repository_archive(archive_gzip: &[u8]) -> Result<Vec<u8>, &'static str> {
    let decoder = GzDecoder::new(archive_gzip);
    let mut archive = tar::Archive::new(decoder);
    let mut entries = std::collections::BTreeMap::<String, RepositoryArchiveEntry>::new();
    let mut root = None;
    let mut total_bytes = 0_usize;
    let raw_entries = archive
        .entries()
        .map_err(|_| "repository_archive_invalid")?;
    for raw_entry in raw_entries {
        let mut entry = raw_entry.map_err(|_| "repository_archive_invalid")?;
        let entry_type = entry.header().entry_type();
        if entry_type.is_pax_global_extensions()
            || entry_type.is_pax_local_extensions()
            || entry_type.is_gnu_longname()
            || entry_type.is_gnu_longlink()
        {
            continue;
        }
        let is_directory = entry_type.is_dir();
        if !(is_directory || entry_type.is_file()) {
            return Err("repository_archive_invalid");
        }
        let path = entry
            .path()
            .map_err(|_| "repository_archive_invalid")?
            .to_str()
            .ok_or("repository_archive_invalid")?
            .to_string();
        let Some(path) = strip_repository_archive_root(&path, is_directory, &mut root)? else {
            continue;
        };
        if path == "node_modules" || path.starts_with("node_modules/") {
            return Err("repository_archive_invalid");
        }
        reject_archive_conflicts(&entries, &path, is_directory)?;
        let size = entry
            .header()
            .size()
            .map_err(|_| "repository_archive_invalid")?;
        if is_directory && size != 0 {
            return Err("repository_archive_invalid");
        }
        if size > REPOSITORY_ARCHIVE_MAX_BYTES as u64
            || total_bytes.saturating_add(usize::try_from(size).unwrap_or(usize::MAX))
                > REPOSITORY_ARCHIVE_MAX_BYTES
        {
            return Err("repository_archive_too_large");
        }
        let mut bytes = Vec::new();
        if !is_directory {
            entry
                .read_to_end(&mut bytes)
                .map_err(|_| "repository_archive_invalid")?;
            if bytes.len() as u64 != size {
                return Err("repository_archive_invalid");
            }
            total_bytes = total_bytes.saturating_add(bytes.len());
        }
        let mode = entry
            .header()
            .mode()
            .map_err(|_| "repository_archive_invalid")?;
        if entries.len() >= REPOSITORY_ARCHIVE_MAX_ENTRIES {
            return Err("repository_archive_too_large");
        }
        entries.insert(
            path,
            RepositoryArchiveEntry {
                is_directory,
                executable: mode & 0o111 != 0,
                bytes,
            },
        );
    }
    if root.is_none() || entries.is_empty() {
        return Err("repository_archive_invalid");
    }
    let mut output = Vec::new();
    for (path, entry) in &entries {
        let mode = if entry.is_directory || entry.executable {
            0o555
        } else {
            0o444
        };
        let header = normalized_archive_header(
            path,
            entry.bytes.len() as u64,
            mode,
            if entry.is_directory { b'5' } else { b'0' },
        )?;
        output.extend_from_slice(&header);
        if !entry.is_directory {
            output.extend_from_slice(&entry.bytes);
            let padding = (512 - (entry.bytes.len() % 512)) % 512;
            output.extend_from_slice(&vec![0_u8; padding]);
        }
    }
    output.extend_from_slice(&[0_u8; 1024]);
    if output.len() > REPOSITORY_ARCHIVE_MAX_BYTES {
        return Err("repository_archive_too_large");
    }
    Ok(output)
}

fn repository_archive_http_error(status: reqwest::StatusCode) -> Option<RepositoryPrepareError> {
    if status == reqwest::StatusCode::UNAUTHORIZED
        || status == reqwest::StatusCode::FORBIDDEN
        || status == reqwest::StatusCode::NOT_FOUND
        || status == reqwest::StatusCode::GONE
    {
        return Some(RepositoryPrepareError::Terminal(
            "repository_archive_unavailable",
        ));
    }
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS || status.is_server_error() {
        return Some(RepositoryPrepareError::Retryable(
            "repository_archive_unavailable",
        ));
    }
    if !status.is_success() {
        return Some(RepositoryPrepareError::Terminal(
            "repository_archive_unavailable",
        ));
    }
    None
}

fn validated_repository_archive_redirect(
    config: &crate::integrations::GithubIntegrationConfig,
    location: &str,
) -> Result<reqwest::Url, RepositoryPrepareError> {
    let url = reqwest::Url::parse(location)
        .map_err(|_| RepositoryPrepareError::Terminal("repository_archive_invalid"))?;
    let Some(host) = url.host_str() else {
        return Err(RepositoryPrepareError::Terminal(
            "repository_archive_invalid",
        ));
    };
    let loopback = host == "127.0.0.1" || host == "::1" || host.eq_ignore_ascii_case("localhost");
    let scheme_valid = if config.test_mode {
        url.scheme() == "https" || (url.scheme() == "http" && loopback)
    } else {
        url.scheme() == "https"
    };
    let host_valid = if config.test_mode {
        loopback
    } else {
        host.eq_ignore_ascii_case("codeload.github.com")
    };
    if !scheme_valid || !host_valid || !url.username().is_empty() || url.password().is_some() {
        return Err(RepositoryPrepareError::Terminal(
            "repository_archive_invalid",
        ));
    }
    Ok(url)
}

async fn download_repository_archive(
    config: &crate::integrations::GithubIntegrationConfig,
    start: &ProjectPackagePrepareStart,
) -> Result<Vec<u8>, RepositoryPrepareError> {
    if !valid_repository_full_name(&start.repository_full_name) {
        return Err(RepositoryPrepareError::Terminal(
            "repository_archive_invalid",
        ));
    }
    let token = match crate::integrations::create_repository_archive_access_token(
        config,
        &start.installation_external_id,
    )
    .await
    {
        Ok(token) => token,
        Err(crate::integrations::ProviderError::Revoked) => {
            return Err(RepositoryPrepareError::Terminal(
                "repository_installation_revoked",
            ));
        }
        Err(_) => {
            return Err(RepositoryPrepareError::Retryable(
                "repository_archive_unavailable",
            ));
        }
    };
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|_| RepositoryPrepareError::Retryable("repository_archive_unavailable"))?;
    let api_response = client
        .get(format!(
            "{}/repos/{}/tarball/{}",
            config.api_base, start.repository_full_name, start.revision
        ))
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .header(reqwest::header::USER_AGENT, "fio-repository-import")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .bearer_auth(token)
        .send()
        .await
        .map_err(|_| RepositoryPrepareError::Retryable("repository_archive_unavailable"))?;
    let api_status = api_response.status();
    let response = if matches!(
        api_status,
        reqwest::StatusCode::FOUND
            | reqwest::StatusCode::SEE_OTHER
            | reqwest::StatusCode::TEMPORARY_REDIRECT
            | reqwest::StatusCode::PERMANENT_REDIRECT
    ) {
        let location = api_response
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|value| value.to_str().ok())
            .ok_or(RepositoryPrepareError::Terminal(
                "repository_archive_invalid",
            ))?;
        let download_url = validated_repository_archive_redirect(config, location)?;
        let download_response = client
            .get(download_url)
            .header(reqwest::header::ACCEPT, "application/vnd.github+json")
            .header(reqwest::header::USER_AGENT, "fio-repository-import")
            .header("X-GitHub-Api-Version", "2022-11-28")
            .send()
            .await
            .map_err(|_| RepositoryPrepareError::Retryable("repository_archive_unavailable"))?;
        if let Some(error) = repository_archive_http_error(download_response.status()) {
            return Err(error);
        }
        download_response
    } else {
        if let Some(error) = repository_archive_http_error(api_status) {
            return Err(error);
        }
        api_response
    };
    if response
        .content_length()
        .is_some_and(|length| length > REPOSITORY_ARCHIVE_MAX_BYTES as u64)
    {
        return Err(RepositoryPrepareError::Terminal(
            "repository_archive_too_large",
        ));
    }
    let mut response = response;
    let mut bytes = Vec::new();
    loop {
        let chunk = response
            .chunk()
            .await
            .map_err(|_| RepositoryPrepareError::Retryable("repository_archive_unavailable"))?;
        let Some(chunk) = chunk else {
            break;
        };
        if bytes.len().saturating_add(chunk.len()) > REPOSITORY_ARCHIVE_MAX_BYTES {
            return Err(RepositoryPrepareError::Terminal(
                "repository_archive_too_large",
            ));
        }
        bytes.extend_from_slice(&chunk);
    }
    if bytes.is_empty() {
        return Err(RepositoryPrepareError::Terminal(
            "repository_archive_invalid",
        ));
    }
    Ok(bytes)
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

fn repository_prepare_context(start: &ProjectPackagePrepareStart) -> ExecutionContext {
    ExecutionContext {
        tool_key: "project.test_run".into(),
        project_id: start.project_id,
        goal_id: start.goal_id,
        client_key: start.client_key.clone(),
        reservation_key: start.reservation_key.clone(),
        execution_id: Some(start.execution_id),
        expected_grant_id: start.grant_id,
        reason: start.reason.clone(),
        arguments: serde_json::json!({}),
    }
}

async fn load_project_package_prepare_start(
    state: &AppState,
    workspace_id: Uuid,
    job_id: Uuid,
    execution_id: Uuid,
) -> Result<Option<(ProjectPackagePrepareStart, i32, i32)>, sqlx::Error> {
    let mut tx = state.db.pool().begin().await?;
    set_context(&mut tx, workspace_id, Uuid::nil()).await?;
    let row = sqlx::query(
        "SELECT execution.status, execution.tool_key, execution.project_id, execution.goal_id,
                execution.client_key, execution.reservation_key, execution.grant_id,
                execution.reason, execution.created_by_user_id,
                source.package_format, source.entry_name, source.command_args, source.commands,
                source.dependencies, source.installation_external_id, source.repository_full_name,
                source.revision
         FROM tool_executions execution
         JOIN project_execution_package_sources source
           ON source.workspace_id = execution.workspace_id
          AND source.execution_id = execution.id
         WHERE execution.workspace_id = $1 AND execution.id = $2",
    )
    .bind(workspace_id)
    .bind(execution_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(row) = row else {
        tx.commit().await?;
        return Ok(None);
    };
    if row.get::<String, _>("status") != "admitting"
        || row.get::<String, _>("tool_key") != "project.test_run"
    {
        tx.commit().await?;
        return Ok(None);
    }
    let queue = sqlx::query(
        "SELECT attempts, max_attempts FROM job_queue_index WHERE workspace_id = $1 AND id = $2",
    )
    .bind(workspace_id)
    .bind(job_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(queue) = queue else {
        tx.commit().await?;
        return Ok(None);
    };
    let start = ProjectPackagePrepareStart {
        execution_id,
        project_id: row.get("project_id"),
        goal_id: row.get("goal_id"),
        client_key: row.get("client_key"),
        reservation_key: row.get("reservation_key"),
        grant_id: row.get("grant_id"),
        reason: row.get("reason"),
        created_by_user_id: row.get("created_by_user_id"),
        package_format: row.get("package_format"),
        entry_name: row.get("entry_name"),
        command_args: row.get("command_args"),
        commands: row.get("commands"),
        dependencies: row.get("dependencies"),
        installation_external_id: row.get("installation_external_id"),
        repository_full_name: row.get("repository_full_name"),
        revision: row.get("revision"),
    };
    let attempts = queue.get::<i32, _>("attempts");
    let max_attempts = queue.get::<i32, _>("max_attempts");
    tx.commit().await?;
    Ok(Some((start, attempts, max_attempts)))
}

async fn prepare_failure_evaluation(
    tx: &mut Transaction<'_, Postgres>,
    workspace_id: Uuid,
    start: &ProjectPackagePrepareStart,
    terminal_reason: &'static str,
) -> Result<PolicyEvaluation, sqlx::Error> {
    let admission = sqlx::query(
        "SELECT policy_revision, grant_revision FROM tool_policy_audit
         WHERE workspace_id = $1 AND execution_id = $2 AND phase = 'admission' AND decision = 'allowed'
         ORDER BY created_at DESC LIMIT 1",
    )
    .bind(workspace_id)
    .bind(start.execution_id)
    .fetch_optional(&mut **tx)
    .await?;
    let policy_revision = admission
        .as_ref()
        .map(|row| row.get::<i32, _>("policy_revision"))
        .unwrap_or(0);
    let grant_revision = admission
        .as_ref()
        .and_then(|row| row.get::<Option<i32>, _>("grant_revision"));
    let mut evaluation = denied_evaluation(
        "test".into(),
        policy_revision,
        terminal_reason,
        1,
        "microvm".into(),
    );
    evaluation.grant_id = start.grant_id;
    evaluation.grant_revision = grant_revision;
    Ok(evaluation)
}

async fn fail_repository_prepare_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    workspace_id: Uuid,
    start: &ProjectPackagePrepareStart,
    evaluation: &PolicyEvaluation,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE cost_reservations
         SET state = 'released', updated_at = now()
         WHERE workspace_id = $1 AND operation_kind = 'microvm' AND operation_key = $2 AND state = 'reserved'",
    )
    .bind(workspace_id)
    .bind(&start.reservation_key)
    .execute(&mut **tx)
    .await?;
    let result = serde_json::json!({
        "schema": "fio-project-package-prepare-failed-v1",
        "outcome": "failed_before_effect",
        "prepare_error": evaluation.deny_reason,
        "charge_amount": 0,
    });
    let updated = sqlx::query(
        "UPDATE tool_executions
         SET status = 'failed', terminal_reason = $3, result = $4, updated_at = now()
         WHERE workspace_id = $1 AND id = $2 AND status = 'admitting'",
    )
    .bind(workspace_id)
    .bind(start.execution_id)
    .bind(&evaluation.deny_reason)
    .bind(result)
    .execute(&mut **tx)
    .await?
    .rows_affected();
    if updated != 1 {
        return Err(sqlx::Error::RowNotFound);
    }
    let context = repository_prepare_context(start);
    insert_audit(
        tx,
        workspace_id,
        start.created_by_user_id,
        AuditInput {
            context: &context,
            evaluation,
            phase: "preparation",
            execution_id: Some(start.execution_id),
            result: "preparação do pacote falhou antes da microVM; reserva liberada sem custo",
        },
    )
    .await
    .map_err(|_| sqlx::Error::RowNotFound)?;
    Ok(())
}

async fn mark_repository_prepare_failed(
    state: &AppState,
    workspace_id: Uuid,
    start: &ProjectPackagePrepareStart,
    terminal_reason: &'static str,
) -> Result<bool, sqlx::Error> {
    let mut tx = state.db.pool().begin().await?;
    set_context(&mut tx, workspace_id, start.created_by_user_id).await?;
    let status = sqlx::query_scalar::<_, String>(
        "SELECT status FROM tool_executions WHERE workspace_id = $1 AND id = $2 FOR UPDATE",
    )
    .bind(workspace_id)
    .bind(start.execution_id)
    .fetch_optional(&mut *tx)
    .await?;
    if status.as_deref() != Some("admitting") {
        tx.commit().await?;
        return Ok(false);
    }
    let evaluation =
        prepare_failure_evaluation(&mut tx, workspace_id, start, terminal_reason).await?;
    fail_repository_prepare_in_tx(&mut tx, workspace_id, start, &evaluation).await?;
    tx.commit().await?;
    Ok(true)
}

fn repository_package_source_manifest(
    start: &ProjectPackagePrepareStart,
    package_digest: &str,
) -> serde_json::Value {
    let entries = start
        .commands
        .as_array()
        .map(|commands| {
            commands
                .iter()
                .filter_map(|command| {
                    command
                        .get("entry_name")
                        .and_then(|entry| entry.as_str())
                        .map(str::to_string)
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let runtime = if start.package_format == "node22_script" {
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
        "package_origin": "github_repository_archive",
        "package_digest": package_digest,
        "repository": {
            "full_name": start.repository_full_name,
            "revision": start.revision,
            "archive_normalization": "github_root_stripped_deterministic_ustar_v1",
        },
        "runtime": runtime,
        "pipeline": {
            "command_count": entries.len(),
            "stop_on_failure": true,
            "shared_workdir": "/work",
            "entries": entries,
        },
        "dependencies": start.dependencies,
        "dependency_manifest_schema": "fio-project-runtime-dependencies-v1",
        "authorization": "tool_policy_grant_and_cost_reservation",
        "network": "default_deny",
        "rootfs_digest_verified_at_execution": true,
    })
}

async fn finalize_repository_package(
    state: &AppState,
    workspace_id: Uuid,
    start: &ProjectPackagePrepareStart,
    package_bytes: &[u8],
) -> Result<bool, sqlx::Error> {
    let mut tx = state.db.pool().begin().await?;
    set_context(&mut tx, workspace_id, start.created_by_user_id).await?;
    let execution = sqlx::query(
        "SELECT status, grant_id FROM tool_executions WHERE workspace_id = $1 AND id = $2 FOR UPDATE",
    )
    .bind(workspace_id)
    .bind(start.execution_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(execution) = execution else {
        tx.commit().await?;
        return Ok(false);
    };
    if execution.get::<String, _>("status") != "admitting" {
        tx.commit().await?;
        return Ok(false);
    }

    let admission = sqlx::query(
        "SELECT policy_revision, grant_revision FROM tool_policy_audit
         WHERE workspace_id = $1 AND execution_id = $2 AND phase = 'admission' AND decision = 'allowed'
         ORDER BY created_at DESC LIMIT 1",
    )
    .bind(workspace_id)
    .bind(start.execution_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(admission) = admission else {
        let evaluation = prepare_failure_evaluation(
            &mut tx,
            workspace_id,
            start,
            "repository_prepare_policy_changed",
        )
        .await?;
        fail_repository_prepare_in_tx(&mut tx, workspace_id, start, &evaluation).await?;
        tx.commit().await?;
        return Ok(true);
    };
    let target_matches = if let Some(project_id) = start.project_id {
        sqlx::query(
            "SELECT project.name AS repository_full_name, installation.external_id AS installation_external_id
             FROM projects project
             JOIN installations installation
               ON installation.workspace_id = project.workspace_id
              AND installation.id = project.installation_id
             WHERE project.workspace_id = $1 AND project.id = $2
             FOR UPDATE",
        )
        .bind(workspace_id)
        .bind(project_id)
        .fetch_optional(&mut *tx)
        .await?
        .is_some_and(|row| {
            row.get::<String, _>("repository_full_name") == start.repository_full_name
                && row.get::<String, _>("installation_external_id")
                    == start.installation_external_id
        })
    } else {
        false
    };
    if !target_matches {
        let evaluation = prepare_failure_evaluation(
            &mut tx,
            workspace_id,
            start,
            "repository_prepare_policy_changed",
        )
        .await?;
        fail_repository_prepare_in_tx(&mut tx, workspace_id, start, &evaluation).await?;
        tx.commit().await?;
        return Ok(true);
    }
    let context = repository_prepare_context(start);
    let evaluation = evaluate_policy(&mut tx, workspace_id, &context, "execution")
        .await
        .map_err(|_| sqlx::Error::RowNotFound)?;
    let revision_changed = evaluation.policy_revision != admission.get::<i32, _>("policy_revision")
        || evaluation.grant_revision != admission.get::<Option<i32>, _>("grant_revision");
    if !evaluation.allowed || revision_changed {
        let failure_evaluation = if evaluation.allowed {
            let mut failure = denied_evaluation(
                evaluation.capability.clone(),
                evaluation.policy_revision,
                "repository_prepare_policy_changed",
                evaluation.estimated_cost,
                evaluation.operation_kind.clone(),
            );
            failure.grant_id = evaluation.grant_id;
            failure.grant_revision = evaluation.grant_revision;
            failure
        } else {
            evaluation
        };
        fail_repository_prepare_in_tx(&mut tx, workspace_id, start, &failure_evaluation).await?;
        tx.commit().await?;
        return Ok(true);
    }

    let package_digest = hex::encode(Sha256::digest(package_bytes));
    sqlx::query(
        "INSERT INTO project_execution_packages (
           workspace_id, execution_id, package_format, entry_name, command_args,
           commands, dependencies, package, package_digest, source_manifest
         ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)",
    )
    .bind(workspace_id)
    .bind(start.execution_id)
    .bind(&start.package_format)
    .bind(&start.entry_name)
    .bind(&start.command_args)
    .bind(&start.commands)
    .bind(&start.dependencies)
    .bind(package_bytes)
    .bind(&package_digest)
    .bind(repository_package_source_manifest(start, &package_digest))
    .execute(&mut *tx)
    .await?;
    let updated = sqlx::query(
        "UPDATE tool_executions SET status = 'queued', updated_at = now()
         WHERE workspace_id = $1 AND id = $2 AND status = 'admitting'",
    )
    .bind(workspace_id)
    .bind(start.execution_id)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if updated != 1 {
        return Err(sqlx::Error::RowNotFound);
    }
    insert_audit(
        &mut tx,
        workspace_id,
        start.created_by_user_id,
        AuditInput {
            context: &context,
            evaluation: &evaluation,
            phase: "preparation",
            execution_id: Some(start.execution_id),
            result: "arquivo de repositório normalizado e execução enfileirada",
        },
    )
    .await
    .map_err(|_| sqlx::Error::RowNotFound)?;
    let job_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO jobs (workspace_id, id, kind, dedupe_key, payload)
         VALUES ($1,$2,'project.test_run',$3,$4)",
    )
    .bind(workspace_id)
    .bind(job_id)
    .bind(format!("tool-execution:{}", start.execution_id))
    .bind(serde_json::json!({"execution_id": start.execution_id}))
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO job_queue_index (workspace_id, id, kind, state, priority, run_at_unix, max_attempts)
         VALUES ($1,$2,'project.test_run','pending',100,$3,1)",
    )
    .bind(workspace_id)
    .bind(job_id)
    .bind(chrono::Utc::now().timestamp())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(true)
}

pub async fn reconcile_dead_project_package_prepares(
    state: &AppState,
) -> Result<usize, sqlx::Error> {
    let dead_jobs = sqlx::query(
        "SELECT workspace_id, id FROM job_queue_index
         WHERE kind = 'project_package_prepare' AND state = 'dead'
         ORDER BY updated_at
         LIMIT 20",
    )
    .fetch_all(state.db.pool())
    .await?;
    let mut reconciled = 0_usize;
    for dead_job in dead_jobs {
        let workspace_id = dead_job.get::<Uuid, _>("workspace_id");
        let job_id = dead_job.get::<Uuid, _>("id");
        let mut tx = state.db.pool().begin().await?;
        set_context(&mut tx, workspace_id, Uuid::nil()).await?;
        let payload = sqlx::query_scalar::<_, serde_json::Value>(
            "SELECT payload FROM jobs WHERE workspace_id = $1 AND id = $2",
        )
        .bind(workspace_id)
        .bind(job_id)
        .fetch_optional(&mut *tx)
        .await?;
        tx.commit().await?;
        let Some(execution_id) = payload
            .and_then(|payload| payload.get("execution_id").cloned())
            .and_then(|value| value.as_str().map(str::to_string))
            .and_then(|value| Uuid::parse_str(&value).ok())
        else {
            continue;
        };
        let Some((start, _, _)) =
            load_project_package_prepare_start(state, workspace_id, job_id, execution_id).await?
        else {
            continue;
        };
        if mark_repository_prepare_failed(
            state,
            workspace_id,
            &start,
            "repository_prepare_worker_exhausted",
        )
        .await?
        {
            reconciled += 1;
        }
    }
    Ok(reconciled)
}

pub struct ProjectPackagePrepareJobHandler {
    state: AppState,
}

impl ProjectPackagePrepareJobHandler {
    pub fn new(state: AppState) -> Self {
        Self { state }
    }

    async fn prepare(
        &self,
        workspace_id: Uuid,
        job_id: Uuid,
        payload: serde_json::Value,
    ) -> Result<bool, sqlx::Error> {
        let Some(execution_id) = payload
            .get("execution_id")
            .and_then(|value| value.as_str())
            .and_then(|value| Uuid::parse_str(value).ok())
        else {
            return Ok(true);
        };
        let Some((start, attempts, max_attempts)) =
            load_project_package_prepare_start(&self.state, workspace_id, job_id, execution_id)
                .await?
        else {
            return Ok(true);
        };
        let archive = match download_repository_archive(&self.state.integrations, &start).await {
            Ok(archive) => archive,
            Err(RepositoryPrepareError::Terminal(reason)) => {
                mark_repository_prepare_failed(&self.state, workspace_id, &start, reason).await?;
                return Ok(true);
            }
            Err(RepositoryPrepareError::Retryable(reason)) => {
                if attempts < max_attempts {
                    return Ok(false);
                }
                mark_repository_prepare_failed(&self.state, workspace_id, &start, reason).await?;
                return Ok(true);
            }
        };
        let normalized = match normalize_repository_archive(&archive) {
            Ok(normalized) => normalized,
            Err(reason) => {
                mark_repository_prepare_failed(&self.state, workspace_id, &start, reason).await?;
                return Ok(true);
            }
        };
        finalize_repository_package(&self.state, workspace_id, &start, &normalized).await?;
        Ok(true)
    }
}

impl fio_adapters::scheduler::JobHandler for ProjectPackagePrepareJobHandler {
    fn handle<'a>(
        &'a self,
        workspace_id: Uuid,
        job_id: Uuid,
        payload: serde_json::Value,
    ) -> fio_adapters::scheduler::BoxedFuture<'a, fio_adapters::scheduler::JobOutcome> {
        Box::pin(async move {
            match self.prepare(workspace_id, job_id, payload).await {
                Ok(true) => fio_adapters::scheduler::JobOutcome::Complete { outbox: None },
                Ok(false) => fio_adapters::scheduler::JobOutcome::RetryableFailure,
                Err(error) => {
                    tracing::warn!(%error, "falha ao preparar pacote de repositório");
                    fio_adapters::scheduler::JobOutcome::RetryableFailure
                }
            }
        })
    }
}
