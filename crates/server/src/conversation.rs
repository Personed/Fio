use axum::Json;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use sqlx::Row;
use uuid::Uuid;

use crate::AppState;
use crate::auth::{authenticate, set_context, valid_csrf};

#[derive(Deserialize)]
pub struct MessageQuery {
    since_unix: Option<i64>,
    since_seq: Option<i64>,
}

#[derive(Deserialize)]
pub struct CreateMessageRequest {
    idempotency_key: String,
    body: String,
}

pub async fn list_messages(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<MessageQuery>,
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
        "SELECT id, seq, body, extract(epoch from created_at)::bigint AS created_at_unix
         FROM conversation_messages
         WHERE workspace_id = $1
           AND seq > $2
         ORDER BY seq
         LIMIT 200",
    )
    .bind(auth.workspace_id)
    .bind(
        query
            .since_seq
            .unwrap_or_else(|| query.since_unix.unwrap_or(0)),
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
                    "seq": row.get::<i64, _>("seq"),
                    "role": "user",
                    "body": row.get::<String, _>("body"),
                    "created_at_unix": row.get::<i64, _>("created_at_unix"),
                })
            })
            .collect::<Vec<_>>(),
    )
    .into_response()
}

pub async fn create_message(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<CreateMessageRequest>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if request.idempotency_key.trim().is_empty() || request.body.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            "mensagem e chave idempotente são obrigatórias",
        )
            .into_response();
    }
    let id = Uuid::new_v4();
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
    let inserted = sqlx::query(
        "INSERT INTO conversation_messages (workspace_id, id, user_id, idempotency_key, body)
         VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (workspace_id, user_id, idempotency_key) DO NOTHING
         RETURNING id, seq, extract(epoch from created_at)::bigint AS created_at_unix",
    )
    .bind(auth.workspace_id)
    .bind(id)
    .bind(auth.user_id)
    .bind(&request.idempotency_key)
    .bind(&request.body)
    .fetch_optional(&mut *tx)
    .await;
    let Ok(row) = inserted else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let persisted = match row {
        Some(row) => Some((
            row.get::<Uuid, _>("id"),
            row.get::<i64, _>("seq"),
            row.get::<i64, _>("created_at_unix"),
        )),
        None => {
            let existing = sqlx::query(
                "SELECT id, seq, extract(epoch from created_at)::bigint AS created_at_unix
                 FROM conversation_messages
                 WHERE workspace_id = $1 AND user_id = $2 AND idempotency_key = $3",
            )
            .bind(auth.workspace_id)
            .bind(auth.user_id)
            .bind(&request.idempotency_key)
            .fetch_optional(&mut *tx)
            .await;
            match existing {
                Ok(Some(row)) => Some((
                    row.get::<Uuid, _>("id"),
                    row.get::<i64, _>("seq"),
                    row.get::<i64, _>("created_at_unix"),
                )),
                _ => None,
            }
        }
    };
    let Some((message_id, seq, created_at_unix)) = persisted else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (
        StatusCode::CREATED,
        Json(serde_json::json!({
            "id": message_id,
            "seq": seq,
            "role": "user",
            "body": request.body,
            "created_at_unix": created_at_unix,
        })),
    )
        .into_response()
}
