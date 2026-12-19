use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use sqlx::Row;
use uuid::Uuid;

use crate::AppState;
use crate::auth::{authenticate, now_unix, set_context, valid_csrf};

pub const PREVIEW_WITHDRAWAL_VERSION: &str = "fio-preview-access-withdrawal-v1";
const PREVIEW_WITHDRAWAL_REASON: &str = "owner_requested_preview_access_withdrawal_test_mode";

fn preview_error(status: StatusCode, code: &str, message: &str) -> Response {
    (
        status,
        Json(serde_json::json!({
            "error": code,
            "message": message,
        })),
    )
        .into_response()
}

fn withdrawal_json(row: &sqlx::postgres::PgRow, replay: bool) -> serde_json::Value {
    serde_json::json!({
        "schema": PREVIEW_WITHDRAWAL_VERSION,
        "id": row.get::<Uuid, _>("id"),
        "replay": replay,
        "confirmation_version": row.get::<String, _>("confirmation_version"),
        "counts": {
            "unrevoked_before": row.get::<i32, _>("unrevoked_before"),
            "already_revoked": row.get::<i32, _>("already_revoked"),
            "revoked_now": row.get::<i32, _>("revoked_now"),
        },
        "created_at": row.get::<chrono::DateTime<chrono::Utc>, _>("created_at").to_rfc3339(),
        "access_effect": "revokes_unexpired_and_expired_preview_sessions_without_deleting_deliveries_or_evidence",
        "retention_note": "a retirada interrompe novos acessos autorizados pelo servidor; não promete recolher arquivos já recebidos",
    })
}

pub async fn preview_access_state_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
) -> Result<serde_json::Value, sqlx::Error> {
    let counts = sqlx::query(
        "SELECT count(*) FILTER (WHERE revoked_at_unix IS NULL)::integer AS unrevoked_sessions,
                count(*) FILTER (WHERE revoked_at_unix IS NULL AND expires_at_unix > $2)::integer AS access_active_sessions,
                count(*) FILTER (WHERE revoked_at_unix IS NULL AND expires_at_unix <= $2)::integer AS expired_unrevoked_sessions,
                count(*) FILTER (WHERE revoked_at_unix IS NOT NULL)::integer AS revoked_sessions
         FROM preview_sessions WHERE workspace_id=$1",
    )
    .bind(workspace_id)
    .bind(now_unix())
    .fetch_one(&mut **tx)
    .await?;
    let latest = sqlx::query(
        "SELECT id, unrevoked_before, already_revoked, revoked_now, created_at
         FROM preview_access_withdrawals
         WHERE workspace_id=$1 ORDER BY created_at DESC LIMIT 1",
    )
    .bind(workspace_id)
    .fetch_optional(&mut **tx)
    .await?;
    let unrevoked_sessions = counts.get::<i32, _>("unrevoked_sessions");
    let mut body = serde_json::json!({
        "schema": "fio-preview-access-state-v1",
        "unrevoked_sessions": unrevoked_sessions,
        "access_active_sessions": counts.get::<i32, _>("access_active_sessions"),
        "expired_unrevoked_sessions": counts.get::<i32, _>("expired_unrevoked_sessions"),
        "revoked_sessions": counts.get::<i32, _>("revoked_sessions"),
        "withdrawal_available": unrevoked_sessions > 0,
        "confirmation_version": PREVIEW_WITHDRAWAL_VERSION,
        "effect": "revoga sessões de prévia sem apagar entregas, evidências ou histórico",
        "retention_note": "a retirada interrompe novos acessos autorizados pelo servidor; arquivos já recebidos não são recolhidos retroativamente",
    });
    if let Some(latest) = latest {
        body.as_object_mut().expect("estado de prévia é objeto").insert(
            "latest_withdrawal".into(),
            serde_json::json!({
                "id": latest.get::<Uuid, _>("id"),
                "created_at": latest.get::<chrono::DateTime<chrono::Utc>, _>("created_at").to_rfc3339(),
                "unrevoked_before": latest.get::<i32, _>("unrevoked_before"),
                "already_revoked": latest.get::<i32, _>("already_revoked"),
                "revoked_now": latest.get::<i32, _>("revoked_now"),
            }),
        );
    }
    Ok(body)
}

async fn require_workspace_owner(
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

#[derive(Deserialize)]
pub struct WithdrawPreviewAccessRequest {
    idempotency_key: String,
    confirmed: bool,
}

pub async fn withdraw_preview_access(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<WithdrawPreviewAccessRequest>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if !request.confirmed {
        return preview_error(
            StatusCode::BAD_REQUEST,
            "invalid_preview_access_withdrawal",
            "a retirada de acesso às prévias exige confirmação explícita do dono",
        );
    }
    let key = request.idempotency_key.trim();
    let safe_key = key
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b':'));
    if key.is_empty() || key.len() > 120 || !safe_key {
        return preview_error(
            StatusCode::BAD_REQUEST,
            "invalid_idempotency_key",
            "chave idempotente curta e segura é obrigatória",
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
        require_workspace_owner(&mut tx, auth.workspace_id, auth.user_id).await,
        Ok(true)
    ) {
        return preview_error(
            StatusCode::FORBIDDEN,
            "billing_owner_required",
            "somente o dono do espaço pode retirar acesso às prévias",
        );
    }
    if sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1), hashtext('preview-access'))")
        .bind(auth.workspace_id.to_string())
        .execute(&mut *tx)
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let existing = sqlx::query(
        "SELECT * FROM preview_access_withdrawals WHERE workspace_id=$1 AND idempotency_key=$2",
    )
    .bind(auth.workspace_id)
    .bind(key)
    .fetch_optional(&mut *tx)
    .await;
    match existing {
        Ok(Some(row)) => {
            let body = withdrawal_json(&row, true);
            if tx.commit().await.is_err() {
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            }
            return (StatusCode::OK, Json(body)).into_response();
        }
        Ok(None) => {}
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }

    let now = now_unix();
    let targets = sqlx::query(
        "SELECT id, expires_at_unix <= $2 AS expired_before
         FROM preview_sessions
         WHERE workspace_id=$1 AND revoked_at_unix IS NULL
         ORDER BY id FOR UPDATE",
    )
    .bind(auth.workspace_id)
    .bind(now)
    .fetch_all(&mut *tx)
    .await;
    let targets = match targets {
        Ok(rows) => rows,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let target_ids = targets
        .iter()
        .map(|row| row.get::<Uuid, _>("id"))
        .collect::<Vec<_>>();
    let expired_flags = targets
        .iter()
        .map(|row| row.get::<bool, _>("expired_before"))
        .collect::<Vec<_>>();
    let already_revoked = sqlx::query_scalar::<_, i64>(
        "SELECT count(*) FROM preview_sessions WHERE workspace_id=$1 AND revoked_at_unix IS NOT NULL",
    )
    .bind(auth.workspace_id)
    .fetch_one(&mut *tx)
    .await;
    let already_revoked = match already_revoked {
        Ok(count) => count,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let updated_count = if target_ids.is_empty() {
        0
    } else {
        match sqlx::query(
            "UPDATE preview_sessions sessions
             SET revoked_at_unix=$3
             FROM (SELECT unnest($2::uuid[]) AS id) target
             WHERE sessions.workspace_id=$1 AND sessions.id=target.id AND sessions.revoked_at_unix IS NULL",
        )
        .bind(auth.workspace_id)
        .bind(&target_ids)
        .bind(now)
        .execute(&mut *tx)
        .await
        {
            Ok(result) => result.rows_affected(),
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        }
    };
    let withdrawal_id = Uuid::new_v4();
    let inserted = sqlx::query(
        "INSERT INTO preview_access_withdrawals (
           workspace_id,id,idempotency_key,requested_by_user_id,confirmation_version,reason,
           unrevoked_before,already_revoked,revoked_now
         ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9) RETURNING *",
    )
    .bind(auth.workspace_id)
    .bind(withdrawal_id)
    .bind(key)
    .bind(auth.user_id)
    .bind(PREVIEW_WITHDRAWAL_VERSION)
    .bind(PREVIEW_WITHDRAWAL_REASON)
    .bind(target_ids.len() as i32)
    .bind(already_revoked as i32)
    .bind(updated_count as i32)
    .fetch_one(&mut *tx)
    .await;
    let inserted = match inserted {
        Ok(row) => row,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    for (session_id, expired_before) in target_ids.iter().zip(expired_flags.iter()) {
        if sqlx::query(
            "INSERT INTO preview_access_withdrawal_sessions (
               workspace_id,withdrawal_id,preview_session_id,expired_before_withdrawal
             ) VALUES ($1,$2,$3,$4)",
        )
        .bind(auth.workspace_id)
        .bind(withdrawal_id)
        .bind(session_id)
        .bind(expired_before)
        .execute(&mut *tx)
        .await
        .is_err()
        {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
    }
    let body = withdrawal_json(&inserted, false);
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (StatusCode::CREATED, Json(body)).into_response()
}
