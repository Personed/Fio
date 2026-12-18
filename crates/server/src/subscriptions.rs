use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use sqlx::Row;
use uuid::Uuid;

use crate::AppState;
use crate::auth::{authenticate, now_unix, set_context, sha256_hex, valid_csrf};
use crate::costs::totals_for_period;

fn catalog_json(row: &sqlx::postgres::PgRow) -> serde_json::Value {
    serde_json::json!({
        "plan_key": row.get::<String, _>("plan_key"),
        "version": row.get::<i32, _>("version"),
        "display_name": row.get::<String, _>("display_name"),
        "lifecycle_status": row.get::<String, _>("lifecycle_status"),
        "currency": row.get::<String, _>("currency"),
        "periodicity": row.get::<String, _>("periodicity"),
        "provider_price_id": row.get::<String, _>("provider_price_id"),
        "limits": {
            "active_projects": row.get::<i32, _>("active_projects"),
            "concurrent_operations": row.get::<i32, _>("concurrent_operations"),
            "included_units": row.get::<i64, _>("included_units"),
            "execution_minutes": row.get::<i32, _>("execution_minutes"),
            "media_retention_days": row.get::<i32, _>("media_retention_days"),
            "message_units": row.get::<i32, _>("message_units"),
            "integration_units": row.get::<i32, _>("integration_units"),
        },
        "included_tools": row.get::<serde_json::Value, _>("included_tools"),
        "conversion": row.get::<serde_json::Value, _>("conversion"),
    })
}

fn period_json(
    row: &sqlx::postgres::PgRow,
    used: i64,
    reserved: i64,
    external_reserved: i64,
) -> serde_json::Value {
    let limit = row.get::<i64, _>("limit_amount");
    serde_json::json!({
        "period_start": row.get::<chrono::NaiveDate, _>("period_start").to_string(),
        "period_end": row.get::<chrono::NaiveDate, _>("period_end").to_string(),
        "plan_key": row.get::<String, _>("plan_key"),
        "catalog_version": row.get::<i32, _>("catalog_version"),
        "provider_subscription_id": row.get::<String, _>("provider_subscription_id"),
        "access_state": row.get::<String, _>("access_state"),
        "limit_amount": limit,
        "currency": row.get::<String, _>("currency"),
        "contract": row.get::<serde_json::Value, _>("contract"),
        "contract_digest": row.get::<String, _>("contract_digest"),
        "contracted_at": row.get::<chrono::DateTime<chrono::Utc>, _>("contracted_at").to_rfc3339(),
        "usage": {
            "used": used,
            "reserved": reserved,
            "external_reserved_not_debited": external_reserved,
            "available": (limit - used - reserved).max(0),
        },
    })
}

#[derive(Debug, Deserialize)]
pub struct AcceptTrialInvitationRequest {
    pub token: String,
}

fn invitation_error(status: StatusCode, code: &str, message: &str) -> Response {
    (
        status,
        Json(serde_json::json!({"error": code, "message": message})),
    )
        .into_response()
}

fn valid_invite_token(token: &str) -> bool {
    token.len() == 64 && token.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn invitation_response(row: &sqlx::postgres::PgRow, replay: bool) -> Response {
    let start = row.get::<chrono::NaiveDate, _>("period_start");
    let end = row.get::<chrono::NaiveDate, _>("period_end");
    Json(serde_json::json!({
        "schema": "fio-trial-invitation-acceptance-v1",
        "plan_key": row.get::<String, _>("plan_key"),
        "catalog_version": row.get::<i32, _>("catalog_version"),
        "period_start": start.to_string(),
        "period_end": end.to_string(),
        "period_days": (end - start).num_days(),
        "access_state": row.get::<String, _>("access_state"),
        "idempotent_replay": replay,
    }))
    .into_response()
}

pub async fn accept_trial_invitation(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<AcceptTrialInvitationRequest>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let token = request.token.trim();
    if !valid_invite_token(token) {
        return invitation_error(
            StatusCode::BAD_REQUEST,
            "invalid_invite_token",
            "convite deve ser um token hexadecimal de 64 caracteres",
        );
    }
    let token_hash = sha256_hex(token);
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
    if sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1), hashtext('plan-activation'))")
        .bind(auth.workspace_id.to_string())
        .execute(&mut *tx)
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let invite = match sqlx::query(
        "SELECT id, plan_key, catalog_version, period_days, expires_at_unix,
                consumed_workspace_id, consumed_at_unix
         FROM plan_activation_invites
         WHERE token_hash = $1",
    )
    .bind(&token_hash)
    .fetch_optional(&mut *tx)
    .await
    {
        Ok(row) => row,
        Err(error) => {
            tracing::warn!(?error, "falha ao consultar convite de avaliação");
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
    };
    let Some(invite) = invite else {
        let _ = tx.rollback().await;
        return invitation_error(
            StatusCode::FORBIDDEN,
            "invalid_invite",
            "convite inexistente, inválido ou já indisponível",
        );
    };
    let invite_id = invite.get::<Uuid, _>("id");
    let provider_subscription_id = format!("trial-invite:{invite_id}");
    if let Some(consumed_workspace) = invite.get::<Option<Uuid>, _>("consumed_workspace_id") {
        if consumed_workspace != auth.workspace_id {
            let _ = tx.rollback().await;
            return invitation_error(
                StatusCode::CONFLICT,
                "invite_already_used",
                "convite já foi consumido por outro espaço",
            );
        }
        let existing = match sqlx::query(
            "SELECT * FROM usage_periods
             WHERE workspace_id = $1 AND provider_subscription_id = $2",
        )
        .bind(auth.workspace_id)
        .bind(&provider_subscription_id)
        .fetch_optional(&mut *tx)
        .await
        {
            Ok(row) => row,
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
        let Some(existing) = existing else {
            let _ = tx.rollback().await;
            return StatusCode::CONFLICT.into_response();
        };
        if tx.commit().await.is_err() {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        return invitation_response(&existing, true);
    }
    if invite.get::<i64, _>("expires_at_unix") <= now_unix() {
        let _ = tx.rollback().await;
        return invitation_error(StatusCode::FORBIDDEN, "invite_expired", "convite expirado");
    }
    let has_period = match sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM usage_periods WHERE workspace_id = $1)",
    )
    .bind(auth.workspace_id)
    .fetch_one(&mut *tx)
    .await
    {
        Ok(value) => value,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if has_period {
        let _ = tx.rollback().await;
        return invitation_error(
            StatusCode::CONFLICT,
            "plan_activation_unavailable",
            "o espaço já possui período comercial ou de avaliação",
        );
    }
    let catalog = match sqlx::query(
        "SELECT included_units, currency, lifecycle_status
         FROM plan_catalog_versions
         WHERE plan_key = $1 AND version = $2",
    )
    .bind(invite.get::<String, _>("plan_key"))
    .bind(invite.get::<i32, _>("catalog_version"))
    .fetch_optional(&mut *tx)
    .await
    {
        Ok(row) => row,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let Some(catalog) = catalog else {
        let _ = tx.rollback().await;
        return StatusCode::CONFLICT.into_response();
    };
    if catalog.get::<String, _>("lifecycle_status") != "active" {
        let _ = tx.rollback().await;
        return invitation_error(
            StatusCode::CONFLICT,
            "invite_catalog_retired",
            "versão do convite não está mais ativa; peça nova emissão controlada",
        );
    }
    let inserted = sqlx::query(
        "INSERT INTO usage_periods
         (workspace_id, period_start, period_end, limit_amount, currency, plan_key, catalog_version, provider_subscription_id)
         VALUES ($1, CURRENT_DATE, CURRENT_DATE + $2, $3, $4, $5, $6, $7)
         RETURNING *",
    )
    .bind(auth.workspace_id)
    .bind(invite.get::<i32, _>("period_days"))
    .bind(catalog.get::<i64, _>("included_units"))
    .bind(catalog.get::<String, _>("currency"))
    .bind(invite.get::<String, _>("plan_key"))
    .bind(invite.get::<i32, _>("catalog_version"))
    .bind(&provider_subscription_id)
    .fetch_one(&mut *tx)
    .await;
    let Ok(inserted) = inserted else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let consumed = match sqlx::query(
        "UPDATE plan_activation_invites
         SET consumed_workspace_id = $2, consumed_by_user_id = $3, consumed_at_unix = $4
         WHERE id = $1 AND consumed_workspace_id IS NULL",
    )
    .bind(invite_id)
    .bind(auth.workspace_id)
    .bind(auth.user_id)
    .bind(now_unix())
    .execute(&mut *tx)
    .await
    {
        Ok(result) => result,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if consumed.rows_affected() != 1 {
        let _ = tx.rollback().await;
        return invitation_error(
            StatusCode::CONFLICT,
            "invite_already_used",
            "convite já foi consumido por outro espaço",
        );
    }
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    invitation_response(&inserted, false)
}

fn billing_customer_json(row: &sqlx::postgres::PgRow, replay: bool) -> serde_json::Value {
    serde_json::json!({
        "schema": "fio-billing-customer-v1",
        "id": row.get::<Uuid, _>("id"),
        "provider": row.get::<String, _>("provider"),
        "provider_customer_id": row.get::<String, _>("provider_customer_id"),
        "status": row.get::<String, _>("status"),
        "created_at": row.get::<chrono::DateTime<chrono::Utc>, _>("created_at").to_rfc3339(),
        "idempotent_replay": replay,
    })
}

pub async fn ensure_billing_customer(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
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
    let owner = match sqlx::query_scalar::<_, bool>(
        "SELECT owner_user_id = $2 FROM workspaces WHERE id = $1",
    )
    .bind(auth.workspace_id)
    .bind(auth.user_id)
    .fetch_optional(&mut *tx)
    .await
    {
        Ok(Some(owner)) => owner,
        _ => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if !owner {
        return invitation_error(
            StatusCode::FORBIDDEN,
            "billing_owner_required",
            "somente o dono do espaço pode associar cobrança",
        );
    }
    let existing = sqlx::query(
        "SELECT * FROM billing_customers WHERE workspace_id = $1 AND provider = 'test-local'",
    )
    .bind(auth.workspace_id)
    .fetch_optional(&mut *tx)
    .await;
    let existing = match existing {
        Ok(existing) => existing,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if let Some(existing) = existing {
        let body = billing_customer_json(&existing, true);
        if tx.commit().await.is_err() {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        return (StatusCode::OK, Json(body)).into_response();
    }
    let mut suffix = [0_u8; 12];
    rand::Rng::fill(&mut rand::rng(), &mut suffix[..]);
    let provider_customer_id = format!("cus_test_{}", hex::encode(suffix));
    let inserted = sqlx::query(
        "INSERT INTO billing_customers (workspace_id, id, provider, provider_customer_id, created_by_user_id)
         VALUES ($1,$2,'test-local',$3,$4)
         ON CONFLICT (workspace_id, provider) DO NOTHING
         RETURNING *",
    )
    .bind(auth.workspace_id)
    .bind(Uuid::new_v4())
    .bind(&provider_customer_id)
    .bind(auth.user_id)
    .fetch_optional(&mut *tx)
    .await;
    let row = match inserted {
        Ok(Some(row)) => Some((row, false)),
        Ok(None) => match sqlx::query(
            "SELECT * FROM billing_customers WHERE workspace_id = $1 AND provider = 'test-local'",
        )
        .bind(auth.workspace_id)
        .fetch_optional(&mut *tx)
        .await
        {
            Ok(Some(row)) => Some((row, true)),
            _ => None,
        },
        Err(_) => None,
    };
    let Some((row, replay)) = row else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let body = billing_customer_json(&row, replay);
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (
        if replay {
            StatusCode::OK
        } else {
            StatusCode::CREATED
        },
        Json(body),
    )
        .into_response()
}

pub async fn account_plan(State(state): State<AppState>, headers: HeaderMap) -> Response {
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
    let rows = match sqlx::query(
        "SELECT * FROM usage_periods WHERE workspace_id = $1 ORDER BY period_start DESC LIMIT 24",
    )
    .bind(auth.workspace_id)
    .fetch_all(&mut *tx)
    .await
    {
        Ok(rows) => rows,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let mut history = Vec::new();
    let mut current = None;
    let today = chrono::Utc::now().date_naive();
    for row in rows {
        let period_start = row.get::<chrono::NaiveDate, _>("period_start");
        let (used, reserved, external_reserved) =
            match totals_for_period(&mut tx, auth.workspace_id, period_start).await {
                Ok(totals) => totals,
                Err(status) => return status.into_response(),
            };
        let item = period_json(&row, used, reserved, external_reserved);
        let period_end = row.get::<chrono::NaiveDate, _>("period_end");
        if current.is_none() && period_start <= today && period_end > today {
            current = Some(item.clone());
        }
        history.push(item);
    }
    let catalog_rows = match sqlx::query(
        "SELECT * FROM plan_catalog_versions WHERE lifecycle_status <> 'draft' ORDER BY plan_key, version DESC",
    )
    .fetch_all(&mut *tx)
    .await
    {
        Ok(rows) => rows,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let billing_customer = match sqlx::query(
        "SELECT * FROM billing_customers WHERE workspace_id = $1 AND provider = 'test-local'",
    )
    .bind(auth.workspace_id)
    .fetch_optional(&mut *tx)
    .await
    {
        Ok(row) => row,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let catalog = catalog_rows.iter().map(catalog_json).collect::<Vec<_>>();
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "schema": "fio-account-plan-v1",
            "current": current,
            "history": history,
            "catalog": catalog,
            "billing_customer": billing_customer.as_ref().map(|row| billing_customer_json(row, false)),
            "support": {
                "read_access_after_cancel": true,
                "export_included": true,
                "history_rows_included": 24,
                "channel": "in_app_test_mode",
            },
            "export": {
                "generated_by": "server",
                "contract_copies_immutable": true,
                "client_plan_parameters_accepted": false,
            },
        })),
    )
        .into_response()
}
