use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use sqlx::{Postgres, Row, Transaction};
use uuid::Uuid;

use crate::AppState;
use crate::auth::{AuthenticatedSession, authenticate, set_context, valid_csrf};

const SOURCE_TYPES: &[&str] = &[
    "conversation",
    "document",
    "github_event",
    "preference",
    "decision",
    "client_report",
    "review",
];
const CLASSIFICATIONS: &[&str] = &["workspace", "project", "client", "private"];
const SCOPES: &[&str] = &["workspace", "project", "client", "goal"];

#[derive(Deserialize)]
pub struct UpsertFactRequest {
    fact_key: String,
    content: String,
    source_type: String,
    source_ref: String,
    source_revision: String,
    classification: String,
    scope: String,
    client_key: Option<String>,
    goal_id: Option<Uuid>,
    valid_until_unix: Option<i64>,
    reusable_preference: Option<bool>,
    evidence: Option<serde_json::Value>,
}

#[derive(Deserialize)]
pub struct CorrectFactRequest {
    content: String,
    source_revision: Option<String>,
    reason: String,
}

#[derive(Deserialize)]
pub struct CreateDecisionRequest {
    goal_id: Option<Uuid>,
    client_key: Option<String>,
    approved_excerpt: String,
    decision: String,
    source_revision: String,
    valid_until_unix: Option<i64>,
}

#[derive(Deserialize)]
pub struct ContextQuery {
    client_key: Option<String>,
    goal_id: Option<Uuid>,
    query: Option<String>,
    limit_bytes: Option<usize>,
}

fn error(status: StatusCode, code: &str, message: &str) -> Response {
    (
        status,
        Json(serde_json::json!({"error": code, "message": message})),
    )
        .into_response()
}

async fn begin_memory_tx<'a>(
    state: &'a AppState,
    auth: &AuthenticatedSession,
) -> Result<Transaction<'a, Postgres>, StatusCode> {
    let mut tx = state
        .db
        .pool()
        .begin()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    set_context(&mut tx, auth.workspace_id, auth.user_id)
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    Ok(tx)
}

async fn project_exists(
    tx: &mut Transaction<'_, Postgres>,
    workspace_id: Uuid,
    project_id: Uuid,
) -> Result<bool, StatusCode> {
    sqlx::query("SELECT 1 AS found FROM projects WHERE workspace_id = $1 AND id = $2")
        .bind(workspace_id)
        .bind(project_id)
        .fetch_optional(&mut **tx)
        .await
        .map(|row| row.is_some())
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)
}

fn valid_until(valid_until_unix: Option<i64>) -> Option<chrono::DateTime<chrono::Utc>> {
    valid_until_unix.and_then(|value| chrono::DateTime::from_timestamp(value, 0))
}

fn fact_json(row: &sqlx::postgres::PgRow) -> serde_json::Value {
    serde_json::json!({
        "id": row.get::<Uuid, _>("id"),
        "project_id": row.get::<Option<Uuid>, _>("project_id"),
        "goal_id": row.get::<Option<Uuid>, _>("goal_id"),
        "client_key": row.get::<String, _>("client_key"),
        "fact_key": row.get::<String, _>("fact_key"),
        "content": row.get::<String, _>("content"),
        "source_type": row.get::<String, _>("source_type"),
        "source_ref": row.get::<String, _>("source_ref"),
        "source_revision": row.get::<String, _>("source_revision"),
        "classification": row.get::<String, _>("classification"),
        "scope": row.get::<String, _>("scope"),
        "revision": row.get::<i32, _>("revision"),
        "reusable_preference": row.get::<bool, _>("reusable_preference"),
        "valid_until": row.get::<Option<chrono::DateTime<chrono::Utc>>, _>("valid_until").map(|value| value.to_rfc3339()),
        "invalidated": row.get::<Option<chrono::DateTime<chrono::Utc>>, _>("invalidated_at").is_some(),
        "forgotten": row.get::<Option<chrono::DateTime<chrono::Utc>>, _>("forgotten_at").is_some(),
        "revoked": row.get::<Option<chrono::DateTime<chrono::Utc>>, _>("revoked_at").is_some(),
        "evidence": row.get::<serde_json::Value, _>("evidence"),
    })
}

struct SourceIdentity<'a> {
    project_id: Uuid,
    source_type: &'a str,
    source_ref: &'a str,
    source_revision: &'a str,
}

async fn invalidate_stale_source(
    tx: &mut Transaction<'_, Postgres>,
    workspace_id: Uuid,
    source: SourceIdentity<'_>,
    exclude_id: Uuid,
    actor_user_id: Uuid,
) -> Result<(), StatusCode> {
    let stale = sqlx::query(
        "SELECT id, revision FROM memory_facts
         WHERE workspace_id = $1 AND source_type = $2 AND source_ref = $3
           AND project_id = $4 AND source_revision <> $5 AND id <> $6 AND forgotten_at IS NULL",
    )
    .bind(workspace_id)
    .bind(source.source_type)
    .bind(source.source_ref)
    .bind(source.project_id)
    .bind(source.source_revision)
    .bind(exclude_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    for stale_row in stale {
        let stale_id: Uuid = stale_row.get("id");
        let stale_revision: i32 = stale_row.get("revision");
        sqlx::query(
            "UPDATE memory_facts SET invalidated_at = now(), updated_at = now()
             WHERE workspace_id = $1 AND id = $2",
        )
        .bind(workspace_id)
        .bind(stale_id)
        .execute(&mut **tx)
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        sqlx::query(
            "INSERT INTO memory_fact_history (workspace_id, id, fact_id, revision, action, reason, created_by_user_id)
             VALUES ($1,$2,$3,$4,'invalidate','origem substituída por revisão mais recente',$5)",
        )
        .bind(workspace_id)
        .bind(Uuid::new_v4())
        .bind(stale_id)
        .bind(stale_revision)
        .bind(actor_user_id)
        .execute(&mut **tx)
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    }
    Ok(())
}

fn validate_fact(request: &UpsertFactRequest) -> bool {
    SOURCE_TYPES.contains(&request.source_type.as_str())
        && CLASSIFICATIONS.contains(&request.classification.as_str())
        && SCOPES.contains(&request.scope.as_str())
        && !request.fact_key.trim().is_empty()
        && !request.content.trim().is_empty()
        && !request.source_ref.trim().is_empty()
        && !request.source_revision.trim().is_empty()
        && (request.scope != "client"
            || request
                .client_key
                .as_deref()
                .is_some_and(|key| !key.trim().is_empty()))
}

pub async fn upsert_fact(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
    Json(request): Json<UpsertFactRequest>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if !validate_fact(&request) {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_memory_fact",
            "fato, fonte, revisão, classificação e escopo válidos são obrigatórios",
        );
    }
    let mut tx = match begin_memory_tx(&state, &auth).await {
        Ok(tx) => tx,
        Err(status) => return status.into_response(),
    };
    match project_exists(&mut tx, auth.workspace_id, project_id).await {
        Ok(true) => {}
        Ok(false) => return StatusCode::NOT_FOUND.into_response(),
        Err(status) => return status.into_response(),
    }
    let client_key = request.client_key.unwrap_or_default().trim().to_lowercase();
    let project_scope_key = if request.scope == "workspace" {
        String::new()
    } else {
        project_id.to_string()
    };
    let reusable =
        request.reusable_preference.unwrap_or(false) || request.source_type == "preference";
    let valid_until = valid_until(request.valid_until_unix);
    let inserted = sqlx::query(
        "INSERT INTO memory_facts (
           workspace_id, id, project_id, project_scope_key, goal_id, client_key, fact_key, content,
           source_type, source_ref, source_revision, classification, scope, revision,
           reusable_preference, valid_until, evidence, created_by_user_id
         ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,1,$14,$15,$16,$17)
         ON CONFLICT (workspace_id, project_scope_key, client_key, fact_key) DO UPDATE SET
           content = EXCLUDED.content,
           project_id = EXCLUDED.project_id,
           goal_id = EXCLUDED.goal_id,
           source_type = EXCLUDED.source_type,
           source_ref = EXCLUDED.source_ref,
           source_revision = EXCLUDED.source_revision,
           classification = EXCLUDED.classification,
           scope = EXCLUDED.scope,
           revision = memory_facts.revision + 1,
           reusable_preference = EXCLUDED.reusable_preference,
           valid_until = EXCLUDED.valid_until,
           invalidated_at = NULL,
           forgotten_at = NULL,
           revoked_at = NULL,
           evidence = EXCLUDED.evidence,
           updated_at = now()
         RETURNING *",
    )
    .bind(auth.workspace_id)
    .bind(Uuid::new_v4())
    .bind(project_id)
    .bind(project_scope_key)
    .bind(request.goal_id)
    .bind(&client_key)
    .bind(&request.fact_key)
    .bind(&request.content)
    .bind(&request.source_type)
    .bind(&request.source_ref)
    .bind(&request.source_revision)
    .bind(&request.classification)
    .bind(&request.scope)
    .bind(reusable)
    .bind(valid_until)
    .bind(request.evidence.unwrap_or_else(|| serde_json::json!({})))
    .bind(auth.user_id)
    .fetch_one(&mut *tx)
    .await;
    let fact = match inserted {
        Ok(fact) => fact,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let fact_id: Uuid = fact.get("id");
    let history = sqlx::query(
        "INSERT INTO memory_fact_history (workspace_id, id, fact_id, revision, action, content_after, reason, created_by_user_id)
         VALUES ($1,$2,$3,$4,'create',$5,'',$6)",
    )
    .bind(auth.workspace_id)
    .bind(Uuid::new_v4())
    .bind(fact_id)
    .bind(fact.get::<i32, _>("revision"))
    .bind(&request.content)
    .bind(auth.user_id)
    .execute(&mut *tx)
    .await;
    if history.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if invalidate_stale_source(
        &mut tx,
        auth.workspace_id,
        SourceIdentity {
            project_id,
            source_type: &request.source_type,
            source_ref: &request.source_ref,
            source_revision: &request.source_revision,
        },
        fact_id,
        auth.user_id,
    )
    .await
    .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let response = fact_json(&fact);
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (StatusCode::CREATED, Json(response)).into_response()
}

pub async fn list_facts(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    let mut tx = match begin_memory_tx(&state, &auth).await {
        Ok(tx) => tx,
        Err(status) => return status.into_response(),
    };
    match project_exists(&mut tx, auth.workspace_id, project_id).await {
        Ok(true) => {}
        Ok(false) => return StatusCode::NOT_FOUND.into_response(),
        Err(status) => return status.into_response(),
    }
    let rows = sqlx::query(
        "SELECT * FROM memory_facts
         WHERE workspace_id = $1 AND project_id = $2
         ORDER BY updated_at DESC, id LIMIT 200",
    )
    .bind(auth.workspace_id)
    .bind(project_id)
    .fetch_all(&mut *tx)
    .await;
    let Ok(rows) = rows else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let _ = tx.commit().await;
    Json(rows.iter().map(fact_json).collect::<Vec<_>>()).into_response()
}

pub async fn correct_fact(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(fact_id): Path<Uuid>,
    Json(request): Json<CorrectFactRequest>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if request.content.trim().is_empty() || request.reason.trim().is_empty() {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_correction",
            "conteúdo corrigido e motivo são obrigatórios",
        );
    }
    let mut tx = match begin_memory_tx(&state, &auth).await {
        Ok(tx) => tx,
        Err(status) => return status.into_response(),
    };
    let current =
        sqlx::query("SELECT * FROM memory_facts WHERE workspace_id = $1 AND id = $2 FOR UPDATE")
            .bind(auth.workspace_id)
            .bind(fact_id)
            .fetch_optional(&mut *tx)
            .await;
    let current = match current {
        Ok(Some(row)) => row,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if current
        .get::<Option<chrono::DateTime<chrono::Utc>>, _>("forgotten_at")
        .is_some()
    {
        return error(
            StatusCode::CONFLICT,
            "fact_forgotten",
            "fato esquecido não pode ser corrigido",
        );
    }
    let next_revision = current.get::<i32, _>("revision") + 1;
    let old_source_revision = current.get::<String, _>("source_revision");
    let source_revision = request
        .source_revision
        .unwrap_or_else(|| old_source_revision.clone());
    let updated = sqlx::query(
        "UPDATE memory_facts
         SET content = $3, source_revision = $4, revision = $5, invalidated_at = NULL, updated_at = now()
         WHERE workspace_id = $1 AND id = $2
         RETURNING *",
    )
    .bind(auth.workspace_id)
    .bind(fact_id)
    .bind(&request.content)
    .bind(&source_revision)
    .bind(next_revision)
    .fetch_one(&mut *tx)
    .await;
    let updated = match updated {
        Ok(row) => row,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let history = sqlx::query(
        "INSERT INTO memory_fact_history (workspace_id, id, fact_id, revision, action, content_before, content_after, reason, created_by_user_id)
         VALUES ($1,$2,$3,$4,'correct',$5,$6,$7,$8)",
    )
    .bind(auth.workspace_id)
    .bind(Uuid::new_v4())
    .bind(fact_id)
    .bind(next_revision)
    .bind(current.get::<String, _>("content"))
    .bind(&request.content)
    .bind(&request.reason)
    .bind(auth.user_id)
    .execute(&mut *tx)
    .await;
    if history.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if source_revision != old_source_revision {
        if let Some(project_id) = current.get::<Option<Uuid>, _>("project_id") {
            if invalidate_stale_source(
                &mut tx,
                auth.workspace_id,
                SourceIdentity {
                    project_id,
                    source_type: &current.get::<String, _>("source_type"),
                    source_ref: &current.get::<String, _>("source_ref"),
                    source_revision: &source_revision,
                },
                fact_id,
                auth.user_id,
            )
            .await
            .is_err()
            {
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            }
        }
    }
    let response = fact_json(&updated);
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (StatusCode::OK, Json(response)).into_response()
}

async fn simple_fact_transition(
    state: AppState,
    headers: HeaderMap,
    fact_id: Uuid,
    action: &'static str,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut tx = match begin_memory_tx(&state, &auth).await {
        Ok(tx) => tx,
        Err(status) => return status.into_response(),
    };
    let current =
        sqlx::query("SELECT * FROM memory_facts WHERE workspace_id = $1 AND id = $2 FOR UPDATE")
            .bind(auth.workspace_id)
            .bind(fact_id)
            .fetch_optional(&mut *tx)
            .await;
    let current = match current {
        Ok(Some(row)) => row,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if action == "revoke" && !current.get::<bool, _>("reusable_preference") {
        return error(
            StatusCode::CONFLICT,
            "not_reusable_preference",
            "somente preferência reutilizável explícita pode ser revogada por esta rota",
        );
    }
    let (set_clause, history_after): (&str, String) = match action {
        "forget" => (
            "forgotten_at = now(), content = '', evidence = '{}'::jsonb",
            String::new(),
        ),
        "revoke" => ("revoked_at = now()", current.get::<String, _>("content")),
        _ => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    let sql = format!(
        "UPDATE memory_facts SET {set_clause}, updated_at = now()
         WHERE workspace_id = $1 AND id = $2 RETURNING *"
    );
    let updated = sqlx::query(&sql)
        .bind(auth.workspace_id)
        .bind(fact_id)
        .fetch_one(&mut *tx)
        .await;
    let updated = match updated {
        Ok(row) => row,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let revision = current.get::<i32, _>("revision");
    let history = sqlx::query(
        "INSERT INTO memory_fact_history (workspace_id, id, fact_id, revision, action, content_after, reason, created_by_user_id)
         VALUES ($1,$2,$3,$4,$5,$6,'',$7)",
    )
    .bind(auth.workspace_id)
    .bind(Uuid::new_v4())
    .bind(fact_id)
    .bind(revision)
    .bind(action)
    .bind(&history_after)
    .bind(auth.user_id)
    .execute(&mut *tx)
    .await;
    if history.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if action == "forget" {
        let _ = sqlx::query(
            "UPDATE memory_fact_history SET content_before = '', content_after = ''
             WHERE workspace_id = $1 AND fact_id = $2",
        )
        .bind(auth.workspace_id)
        .bind(fact_id)
        .execute(&mut *tx)
        .await;
    }
    let response = fact_json(&updated);
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (StatusCode::OK, Json(response)).into_response()
}

pub async fn forget_fact(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(fact_id): Path<Uuid>,
    Json(_request): Json<serde_json::Value>,
) -> Response {
    simple_fact_transition(state, headers, fact_id, "forget").await
}

pub async fn revoke_preference(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(fact_id): Path<Uuid>,
    Json(_request): Json<serde_json::Value>,
) -> Response {
    simple_fact_transition(state, headers, fact_id, "revoke").await
}

fn decision_json(row: &sqlx::postgres::PgRow) -> serde_json::Value {
    serde_json::json!({
        "id": row.get::<Uuid, _>("id"),
        "project_id": row.get::<Uuid, _>("project_id"),
        "goal_id": row.get::<Option<Uuid>, _>("goal_id"),
        "client_key": row.get::<String, _>("client_key"),
        "approved_excerpt": row.get::<String, _>("approved_excerpt"),
        "decision": row.get::<String, _>("decision"),
        "source_revision": row.get::<String, _>("source_revision"),
        "valid_from": row.get::<chrono::DateTime<chrono::Utc>, _>("valid_from").to_rfc3339(),
        "valid_until": row.get::<Option<chrono::DateTime<chrono::Utc>>, _>("valid_until").map(|value| value.to_rfc3339()),
        "revoked": row.get::<Option<chrono::DateTime<chrono::Utc>>, _>("revoked_at").is_some(),
    })
}

pub async fn create_decision(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
    Json(request): Json<CreateDecisionRequest>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if request.approved_excerpt.trim().is_empty()
        || request.decision.trim().is_empty()
        || request.source_revision.trim().is_empty()
    {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_memory_decision",
            "trecho aprovado e decisão são obrigatórios",
        );
    }
    let mut tx = match begin_memory_tx(&state, &auth).await {
        Ok(tx) => tx,
        Err(status) => return status.into_response(),
    };
    match project_exists(&mut tx, auth.workspace_id, project_id).await {
        Ok(true) => {}
        Ok(false) => return StatusCode::NOT_FOUND.into_response(),
        Err(status) => return status.into_response(),
    }
    let hash = Sha256::digest(request.approved_excerpt.as_bytes()).to_vec();
    let inserted = sqlx::query(
        "INSERT INTO memory_decisions (
           workspace_id, id, project_id, goal_id, client_key, approved_excerpt, excerpt_hash,
           decision, source_revision, valid_until, created_by_user_id
         ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)
         RETURNING *",
    )
    .bind(auth.workspace_id)
    .bind(Uuid::new_v4())
    .bind(project_id)
    .bind(request.goal_id)
    .bind(request.client_key.unwrap_or_default().trim().to_lowercase())
    .bind(&request.approved_excerpt)
    .bind(hash)
    .bind(&request.decision)
    .bind(&request.source_revision)
    .bind(valid_until(request.valid_until_unix))
    .bind(auth.user_id)
    .fetch_one(&mut *tx)
    .await;
    let row = match inserted {
        Ok(row) => row,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let response = decision_json(&row);
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (StatusCode::CREATED, Json(response)).into_response()
}

pub async fn revoke_decision(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(decision_id): Path<Uuid>,
    Json(_request): Json<serde_json::Value>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut tx = match begin_memory_tx(&state, &auth).await {
        Ok(tx) => tx,
        Err(status) => return status.into_response(),
    };
    let updated = sqlx::query(
        "UPDATE memory_decisions SET revoked_at = now()
         WHERE workspace_id = $1 AND id = $2 AND revoked_at IS NULL
         RETURNING *",
    )
    .bind(auth.workspace_id)
    .bind(decision_id)
    .fetch_optional(&mut *tx)
    .await;
    let row = match updated {
        Ok(Some(row)) => row,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let response = decision_json(&row);
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (StatusCode::OK, Json(response)).into_response()
}

fn matches_text(content: &str, query: Option<&str>) -> bool {
    let Some(query) = query.map(str::trim).filter(|query| !query.is_empty()) else {
        return true;
    };
    let content = content.to_lowercase();
    query
        .split_whitespace()
        .all(|term| content.contains(&term.to_lowercase()))
}

pub async fn memory_context(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
    Query(query): Query<ContextQuery>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    let mut tx = match begin_memory_tx(&state, &auth).await {
        Ok(tx) => tx,
        Err(status) => return status.into_response(),
    };
    match project_exists(&mut tx, auth.workspace_id, project_id).await {
        Ok(true) => {}
        Ok(false) => return StatusCode::NOT_FOUND.into_response(),
        Err(status) => return status.into_response(),
    }
    let client_key = query.client_key.unwrap_or_default().trim().to_lowercase();
    let limit_bytes = query.limit_bytes.unwrap_or(4096).clamp(256, 32768);
    let fact_rows = sqlx::query(
        "SELECT * FROM memory_facts
         WHERE workspace_id = $1
           AND (project_id = $2 OR (scope = 'workspace' AND reusable_preference))
           AND forgotten_at IS NULL
           AND invalidated_at IS NULL
           AND revoked_at IS NULL
           AND valid_from <= now()
           AND (valid_until IS NULL OR valid_until > now())
           AND (client_key = '' OR client_key = $3)
           AND ($4::uuid IS NULL OR goal_id IS NULL OR goal_id = $4)
         ORDER BY reusable_preference DESC, revision DESC, updated_at DESC
         LIMIT 200",
    )
    .bind(auth.workspace_id)
    .bind(project_id)
    .bind(&client_key)
    .bind(query.goal_id)
    .fetch_all(&mut *tx)
    .await;
    let decision_rows = sqlx::query(
        "SELECT * FROM memory_decisions
         WHERE workspace_id = $1
           AND project_id = $2
           AND revoked_at IS NULL
           AND valid_from <= now()
           AND (valid_until IS NULL OR valid_until > now())
           AND (client_key = '' OR client_key = $3)
           AND ($4::uuid IS NULL OR goal_id IS NULL OR goal_id = $4)
         ORDER BY valid_from DESC
         LIMIT 100",
    )
    .bind(auth.workspace_id)
    .bind(project_id)
    .bind(&client_key)
    .bind(query.goal_id)
    .fetch_all(&mut *tx)
    .await;
    let (Ok(fact_rows), Ok(decision_rows)) = (fact_rows, decision_rows) else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };

    let mut used_bytes = 0usize;
    let mut items = Vec::new();
    let mut included_sources = Vec::new();
    let mut omitted = 0usize;
    for row in decision_rows {
        let excerpt = row.get::<String, _>("approved_excerpt");
        let decision = row.get::<String, _>("decision");
        if !matches_text(&format!("{excerpt} {decision}"), query.query.as_deref()) {
            continue;
        }
        let size = excerpt.len() + decision.len();
        if used_bytes + size > limit_bytes {
            omitted += 1;
            continue;
        }
        used_bytes += size;
        included_sources.push(format!("decision:{}", row.get::<Uuid, _>("id")));
        items.push(serde_json::json!({
            "type": "decision",
            "id": row.get::<Uuid, _>("id"),
            "client_key": row.get::<String, _>("client_key"),
            "goal_id": row.get::<Option<Uuid>, _>("goal_id"),
            "approved_excerpt": excerpt,
            "decision": decision,
            "source_revision": row.get::<String, _>("source_revision"),
        }));
    }
    for row in fact_rows {
        let content = row.get::<String, _>("content");
        if !matches_text(&content, query.query.as_deref()) {
            continue;
        }
        let size = content.len();
        if used_bytes + size > limit_bytes {
            omitted += 1;
            continue;
        }
        used_bytes += size;
        included_sources.push(format!(
            "{}:{}@{}",
            row.get::<String, _>("source_type"),
            row.get::<String, _>("source_ref"),
            row.get::<String, _>("source_revision")
        ));
        items.push(serde_json::json!({
            "type": "fact",
            "id": row.get::<Uuid, _>("id"),
            "fact_key": row.get::<String, _>("fact_key"),
            "content": content,
            "client_key": row.get::<String, _>("client_key"),
            "goal_id": row.get::<Option<Uuid>, _>("goal_id"),
            "classification": row.get::<String, _>("classification"),
            "scope": row.get::<String, _>("scope"),
            "source_type": row.get::<String, _>("source_type"),
            "source_ref": row.get::<String, _>("source_ref"),
            "source_revision": row.get::<String, _>("source_revision"),
            "revision": row.get::<i32, _>("revision"),
            "reusable_preference": row.get::<bool, _>("reusable_preference"),
        }));
    }
    let response = serde_json::json!({
        "project_id": project_id,
        "client_key": client_key,
        "limit_bytes": limit_bytes,
        "used_bytes": used_bytes,
        "omitted_by_limit": omitted,
        "included_sources": included_sources,
        "items": items,
    });
    let _ = tx.commit().await;
    Json(response).into_response()
}
