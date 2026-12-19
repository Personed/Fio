use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use sqlx::Row;
use uuid::Uuid;

use crate::AppState;
use crate::auth::{authenticate, set_context, valid_csrf};

pub const COMMERCIAL_TEST_CLOCK_SCHEMA: &str = "fio-commercial-test-clock-v1";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdvanceCommercialTestClockRequest {
    pub idempotency_key: String,
    pub commercial_date: chrono::NaiveDate,
    pub reason: String,
    #[serde(default)]
    pub confirmed: bool,
}

fn error(status: StatusCode, code: &str, message: &str) -> Response {
    (
        status,
        Json(serde_json::json!({"error": code, "message": message})),
    )
        .into_response()
}

fn clock_event_json(
    event_id: Uuid,
    previous: chrono::NaiveDate,
    current: chrono::NaiveDate,
    replay: bool,
) -> serde_json::Value {
    serde_json::json!({
        "schema": COMMERCIAL_TEST_CLOCK_SCHEMA,
        "event_id": event_id,
        "previous_effective_date": previous,
        "effective_date": current,
        "clock_frozen": true,
        "date_basis": "commercial_workspace_date_not_wall_clock",
        "forward_only": true,
        "idempotent_replay": replay,
    })
}

async fn workspace_owner(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    user_id: Uuid,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar::<_, bool>("SELECT owner_user_id = $2 FROM workspaces WHERE id = $1")
        .bind(workspace_id)
        .bind(user_id)
        .fetch_optional(&mut **tx)
        .await
        .map(|value| value.unwrap_or(false))
}

pub async fn commercial_test_clock(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if !state.auth.test_mode {
        return StatusCode::NOT_FOUND.into_response();
    }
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
    let effective = match sqlx::query_scalar::<_, chrono::NaiveDate>("SELECT fio_commercial_date()")
        .fetch_one(&mut *tx)
        .await
    {
        Ok(value) => value,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let override_row = match sqlx::query(
        "SELECT commercial_date, reason, updated_at FROM commercial_test_clock_overrides WHERE workspace_id=$1",
    )
    .bind(auth.workspace_id)
    .fetch_optional(&mut *tx)
    .await
    {
        Ok(row) => row,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let events_count = match sqlx::query_scalar::<_, i64>(
        "SELECT count(*) FROM commercial_test_clock_events WHERE workspace_id=$1",
    )
    .bind(auth.workspace_id)
    .fetch_one(&mut *tx)
    .await
    {
        Ok(value) => value,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    Json(serde_json::json!({
        "schema": COMMERCIAL_TEST_CLOCK_SCHEMA,
        "effective_date": effective,
        "date_basis": "commercial_workspace_date_not_wall_clock",
        "forward_only": true,
        "events_count": events_count,
        "override": override_row.map(|row| serde_json::json!({
            "commercial_date": row.get::<chrono::NaiveDate, _>("commercial_date"),
            "reason": row.get::<String, _>("reason"),
            "updated_at": row.get::<chrono::DateTime<chrono::Utc>, _>("updated_at"),
        })),
    }))
    .into_response()
}

pub async fn advance_commercial_test_clock(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<AdvanceCommercialTestClockRequest>,
) -> Response {
    if !state.auth.test_mode {
        return StatusCode::NOT_FOUND.into_response();
    }
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let key = request.idempotency_key.trim();
    let reason = request.reason.trim();
    if key.is_empty()
        || key.len() > 120
        || reason.is_empty()
        || reason.len() > 240
        || !request.confirmed
    {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_commercial_test_clock",
            "confirme data, motivo e idempotência do relógio comercial de teste",
        );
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
    if !matches!(
        workspace_owner(&mut tx, auth.workspace_id, auth.user_id).await,
        Ok(true)
    ) {
        return error(
            StatusCode::FORBIDDEN,
            "billing_owner_required",
            "somente o dono do espaço pode controlar o relógio comercial de teste",
        );
    }
    if sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1), hashtext('commercial-test-clock'))")
        .bind(auth.workspace_id.to_string())
        .execute(&mut *tx)
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let existing = match sqlx::query(
        "SELECT id, previous_commercial_date, commercial_date, reason FROM commercial_test_clock_events
         WHERE workspace_id=$1 AND idempotency_key=$2",
    )
    .bind(auth.workspace_id)
    .bind(key)
    .fetch_optional(&mut *tx)
    .await
    {
        Ok(row) => row,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if let Some(existing) = existing {
        if existing.get::<chrono::NaiveDate, _>("commercial_date") != request.commercial_date
            || existing.get::<String, _>("reason") != reason
        {
            return error(
                StatusCode::CONFLICT,
                "commercial_test_clock_idempotency_conflict",
                "chave do relógio comercial já usada com outra data ou motivo",
            );
        }
        let body = clock_event_json(
            existing.get::<Uuid, _>("id"),
            existing.get::<chrono::NaiveDate, _>("previous_commercial_date"),
            existing.get::<chrono::NaiveDate, _>("commercial_date"),
            true,
        );
        if tx.commit().await.is_err() {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        return (StatusCode::OK, Json(body)).into_response();
    }
    let previous = match sqlx::query_scalar::<_, chrono::NaiveDate>("SELECT fio_commercial_date()")
        .fetch_one(&mut *tx)
        .await
    {
        Ok(value) => value,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if request.commercial_date < previous {
        return error(
            StatusCode::CONFLICT,
            "commercial_test_clock_regression",
            "o relógio comercial de teste não retrocede; crie um novo espaço ou avance a data",
        );
    }
    let event_id = Uuid::new_v4();
    let inserted = sqlx::query(
        "INSERT INTO commercial_test_clock_events
         (workspace_id,id,idempotency_key,previous_commercial_date,commercial_date,reason,updated_by_user_id)
         VALUES ($1,$2,$3,$4,$5,$6,$7)",
    )
    .bind(auth.workspace_id)
    .bind(event_id)
    .bind(key)
    .bind(previous)
    .bind(request.commercial_date)
    .bind(reason)
    .bind(auth.user_id)
    .execute(&mut *tx)
    .await;
    if inserted.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let upsert = sqlx::query(
        "INSERT INTO commercial_test_clock_overrides
         (workspace_id,commercial_date,reason,updated_by_user_id)
         VALUES ($1,$2,$3,$4)
         ON CONFLICT (workspace_id) DO UPDATE
         SET commercial_date=excluded.commercial_date,
             reason=excluded.reason,
             updated_by_user_id=excluded.updated_by_user_id,
             updated_at=now()",
    )
    .bind(auth.workspace_id)
    .bind(request.commercial_date)
    .bind(reason)
    .bind(auth.user_id)
    .execute(&mut *tx)
    .await;
    if upsert.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let body = clock_event_json(event_id, previous, request.commercial_date, false);
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (StatusCode::CREATED, Json(body)).into_response()
}
