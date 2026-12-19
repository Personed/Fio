use axum::Json;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use hmac::{Hmac, Mac};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use sqlx::Row;
use std::collections::HashMap;
use uuid::Uuid;

use crate::AppState;
use crate::auth::{authenticate, now_unix, set_context, sha256_hex, valid_csrf};
use crate::billing_reconciliation::schedule_billing_reconciliation_tx;
use crate::costs::totals_for_period;
use crate::preview_access::preview_access_state_tx;
use crate::retention::retention_policy_tx;

const REACTIVATION_CONSENT_VERSION: &str = "fio-reactivation-consent-v1";
const REACTIVATION_CONSENT_NOTICE: &str = "Reativar este espaço cria uma nova autorização comercial em modo teste. A assinatura anterior permanece cancelada ou encerrada e não é reaberta; dados preservados, histórico e retenção não são restaurados nem apagados retroativamente.";

fn rounded_major_decimal(numerator_minor: i64, divisor_minutes: i32) -> Option<String> {
    if numerator_minor < 0 || divisor_minutes <= 0 {
        return None;
    }
    let minutes = i64::from(divisor_minutes);
    let scaled = numerator_minor.checked_mul(100)?.checked_add(minutes / 2)?;
    let units = scaled.checked_div(minutes)?;
    Some(format!("{}.{:04}", units / 10_000, units % 10_000))
}

fn average_price_decimal(amount_minor: i64, execution_minutes: i32) -> Option<String> {
    rounded_major_decimal(amount_minor, execution_minutes)
}

fn example_price_decimal(
    amount_minor: i64,
    execution_minutes: i32,
    billable_minutes: i64,
) -> Option<String> {
    if billable_minutes <= 0 {
        return None;
    }
    let numerator = amount_minor.checked_mul(billable_minutes)?;
    rounded_major_decimal(numerator, execution_minutes)
}

fn usage_estimate_json(row: &sqlx::postgres::PgRow) -> serde_json::Value {
    let conversion = row.get::<serde_json::Value, _>("conversion");
    let credits_per_minute = conversion
        .get("credits_per_execution_minute")
        .and_then(serde_json::Value::as_i64);
    let rounding = conversion
        .get("rounding")
        .and_then(serde_json::Value::as_str);
    let execution_minutes = row.get::<i32, _>("execution_minutes");
    let price_amount = row
        .try_get::<Option<i64>, _>("price_amount_minor")
        .ok()
        .flatten();
    let price_currency = row
        .try_get::<Option<String>, _>("price_currency")
        .ok()
        .flatten();
    let example_billable_minutes: i64 = if rounding == Some("per_operation_ceiling") {
        2
    } else {
        0
    };
    let price_disclosure = match price_amount {
        Some(amount) if amount > 0 => "positive_test_price",
        Some(_) => "free_zero_test_price",
        None => "unavailable_fail_closed",
    };
    let positive_price = price_amount.filter(|amount| *amount > 0);
    let average_price = positive_price.and_then(|amount| {
        average_price_decimal(amount, execution_minutes).map(|amount_decimal| {
            serde_json::json!({
                "amount_decimal": amount_decimal,
                "currency": price_currency.clone().unwrap_or_else(|| row.get::<String, _>("currency")),
                "basis": "included_subscription_bundle_average",
                "not_overage_price": true,
                "rounding": "nearest_0.0001_major_unit",
            })
        })
    });
    let example_price = positive_price.and_then(|amount| {
        example_price_decimal(amount, execution_minutes, example_billable_minutes).map(
            |amount_decimal| {
                serde_json::json!({
                    "amount_decimal": amount_decimal,
                    "currency": price_currency.unwrap_or_else(|| row.get::<String, _>("currency")),
                    "basis": "included_usage_example_average",
                    "not_overage_price": true,
                    "rounding": "nearest_0.0001_major_unit",
                })
            },
        )
    });
    serde_json::json!({
        "schema": "fio-plan-usage-estimate-v1",
        "estimation_kind": "included_usage_estimate_not_metered_overage",
        "price_disclosure": price_disclosure,
        "execution_minutes_included": execution_minutes,
        "credits_per_execution_minute": credits_per_minute,
        "rounding": rounding,
        "example": {
            "continuous_seconds": 61,
            "billable_minutes": example_billable_minutes,
            "credits": credits_per_minute.map(|credits| credits * example_billable_minutes),
        },
        "included_minute_average_price": average_price,
        "example_usage_price_estimate": example_price,
        "additional_usage": "blocked_not_billed_in_test_pilot",
        "external_costs": {
            "policy": conversion.get("external_costs").cloned().unwrap_or(serde_json::Value::Null),
            "test_provider_amount_minor": 0,
            "currency": row.get::<String, _>("currency"),
            "coverage": "test_provider_zero_only_real_tool_costs_pending",
            "payer_visibility": "separate_payer_and_origin_required",
            "double_debit": "forbidden",
        },
    })
}

fn commercial_roles_json(
    billing_customer_created_by_workspace_owner: Option<bool>,
) -> serde_json::Value {
    serde_json::json!({
        "schema": "fio-commercial-roles-v1",
        "workspace_subscription_payer": {
            "role": "workspace_owner_subscription_payer",
            "pays_for": "workspace_subscription",
            "billing_customer_created_by_workspace_owner": billing_customer_created_by_workspace_owner,
            "distinct_from_delivery_preview_recipient": true,
        },
        "delivery_preview_recipient": {
            "role": "external_client_delivery_recipient",
            "workspace_member": false,
            "subscription_required": false,
            "credential": "independent_preview_session",
            "workspace_auth_session_shared": false,
        },
    })
}

fn catalog_json(row: &sqlx::postgres::PgRow) -> serde_json::Value {
    serde_json::json!({
        "plan_key": row.get::<String, _>("plan_key"),
        "version": row.get::<i32, _>("version"),
        "display_name": row.get::<String, _>("display_name"),
        "lifecycle_status": row.get::<String, _>("lifecycle_status"),
        "currency": row.get::<String, _>("currency"),
        "periodicity": row.get::<String, _>("periodicity"),
        "provider_price_id": row.get::<String, _>("provider_price_id"),
        "price": {
            "amount_minor": row.try_get::<Option<i64>, _>("price_amount_minor").ok().flatten(),
            "currency": row.try_get::<Option<String>, _>("price_currency").ok().flatten(),
            "test_hypothesis": true,
        },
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
        "usage_estimate": usage_estimate_json(row),
    })
}

fn period_json(
    row: &sqlx::postgres::PgRow,
    used: i64,
    reserved: i64,
    external_reserved: i64,
    commercial_today: chrono::NaiveDate,
) -> serde_json::Value {
    let limit = row.get::<i64, _>("limit_amount");
    let period_start = row.get::<chrono::NaiveDate, _>("period_start");
    let period_end = row.get::<chrono::NaiveDate, _>("period_end");
    let temporal_state = if period_start > commercial_today {
        "scheduled"
    } else if period_end <= commercial_today {
        "expired"
    } else {
        "current"
    };
    serde_json::json!({
        "period_start": period_start.to_string(),
        "period_end": period_end.to_string(),
        "temporal_state": temporal_state,
        "plan_key": row.get::<String, _>("plan_key"),
        "catalog_version": row.get::<i32, _>("catalog_version"),
        "provider_subscription_id": row.get::<String, _>("provider_subscription_id"),
        "access_state": row.get::<String, _>("access_state"),
        "closure_effective_date": row.try_get::<Option<chrono::NaiveDate>, _>("period_closure_effective_date").ok().flatten().map(|value| value.to_string()),
        "scheduled": period_start > commercial_today,
        "period_kind": if row.get::<bool, _>("renewal_period") { "renewal" } else { "initial" },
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

#[derive(Debug, Deserialize)]
pub struct CreateCheckoutSessionRequest {
    pub idempotency_key: String,
    pub plan_key: String,
}

#[derive(Debug, Deserialize)]
pub struct CreateReactivationConsentRequest {
    #[serde(default)]
    pub confirmed: bool,
}

#[derive(Debug, Deserialize)]
pub struct CreatePlanChangeRequest {
    pub idempotency_key: String,
    pub plan_key: String,
}

#[derive(Debug, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct BillingTestEvent {
    pub schema: String,
    pub event_id: String,
    pub event_type: String,
    pub environment: String,
    #[serde(default)]
    pub provider_session_id: Option<String>,
    #[serde(default)]
    pub provider_subscription_id: Option<String>,
    #[serde(default)]
    pub amount_minor: Option<i64>,
    pub currency: String,
    #[serde(default)]
    pub period_start: Option<chrono::NaiveDate>,
    #[serde(default)]
    pub effective_date: Option<chrono::NaiveDate>,
    #[serde(default)]
    pub provider_refund_id: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug)]
enum BillingEventRecordError {
    Error,
    Conflict,
}

async fn record_billing_event(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    payload: &BillingTestEvent,
    payload_digest: &str,
) -> Result<(Uuid, bool), BillingEventRecordError> {
    let inserted = sqlx::query(
        "INSERT INTO billing_webhook_events
         (workspace_id,id,provider,provider_event_id,event_type,environment,payload_digest,payload)
         VALUES ($1,$2,'test-local',$3,$4,$5,$6,$7)
         ON CONFLICT (provider, provider_event_id) DO NOTHING
         RETURNING id",
    )
    .bind(workspace_id)
    .bind(Uuid::new_v4())
    .bind(&payload.event_id)
    .bind(&payload.event_type)
    .bind(&payload.environment)
    .bind(payload_digest)
    .bind(serde_json::to_value(payload).unwrap_or_else(|_| serde_json::json!({})))
    .fetch_optional(&mut **tx)
    .await
    .map_err(|_| BillingEventRecordError::Error)?;
    if let Some(row) = inserted {
        return Ok((row.get::<Uuid, _>("id"), false));
    }
    let existing = sqlx::query(
        "SELECT id, payload_digest FROM billing_webhook_events
         WHERE workspace_id=$1 AND provider='test-local' AND provider_event_id=$2",
    )
    .bind(workspace_id)
    .bind(&payload.event_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|_| BillingEventRecordError::Error)?;
    let Some(existing) = existing else {
        return Err(BillingEventRecordError::Error);
    };
    if existing.get::<String, _>("payload_digest") != payload_digest {
        return Err(BillingEventRecordError::Conflict);
    }
    Ok((existing.get::<Uuid, _>("id"), true))
}

async fn fail_billing_event(
    mut tx: sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    event_id: Uuid,
    error: &str,
) {
    let _ = sqlx::query(
        "UPDATE billing_webhook_events SET processing_error=$3
         WHERE workspace_id=$1 AND id=$2",
    )
    .bind(workspace_id)
    .bind(event_id)
    .bind(error)
    .execute(&mut *tx)
    .await;
    let _ = tx.commit().await;
}

async fn mark_billing_event_processed(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    event_id: Uuid,
) -> Result<(), ()> {
    sqlx::query(
        "UPDATE billing_webhook_events SET processed_at=now()
         WHERE workspace_id=$1 AND id=$2",
    )
    .bind(workspace_id)
    .bind(event_id)
    .execute(&mut **tx)
    .await
    .map_err(|_| ())?;
    Ok(())
}

async fn paid_amount_for_period(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    checkout_session_id: Uuid,
    provider_subscription_id: &str,
    period_start: chrono::NaiveDate,
) -> Result<Option<i64>, sqlx::Error> {
    let renewal_paid_amount = sqlx::query_scalar::<_, i64>(
        "SELECT (payload->>'amount_minor')::bigint AS amount_minor
         FROM billing_webhook_events
         WHERE workspace_id=$1 AND provider='test-local' AND event_type='subscription.renewed'
           AND processed_at IS NOT NULL
           AND payload->>'provider_subscription_id'=$2
           AND payload->>'period_start'=$3::text
         ORDER BY created_at LIMIT 1",
    )
    .bind(workspace_id)
    .bind(provider_subscription_id)
    .bind(period_start.to_string())
    .fetch_optional(&mut **tx)
    .await?;
    if renewal_paid_amount.is_some() {
        return Ok(renewal_paid_amount);
    }
    let first_period_start = sqlx::query_scalar::<_, Option<chrono::NaiveDate>>(
        "SELECT min(period_start) FROM usage_periods
         WHERE workspace_id=$1 AND provider_subscription_id=$2",
    )
    .bind(workspace_id)
    .bind(provider_subscription_id)
    .fetch_one(&mut **tx)
    .await?;
    if first_period_start != Some(period_start) {
        return Ok(None);
    }
    sqlx::query_scalar::<_, i64>(
        "SELECT cs.amount_minor FROM checkout_sessions cs
         WHERE cs.workspace_id=$1 AND cs.id=$2
           AND EXISTS(
             SELECT 1 FROM billing_webhook_events ev
             WHERE ev.workspace_id=cs.workspace_id AND ev.provider='test-local'
               AND ev.event_type='checkout.completed' AND ev.processed_at IS NOT NULL
               AND ev.payload->>'provider_session_id'=cs.provider_session_id
           )",
    )
    .bind(workspace_id)
    .bind(checkout_session_id)
    .fetch_optional(&mut **tx)
    .await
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
    if sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1), hashtext('commercial-period'))")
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
    let open_checkout = match sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(
           SELECT 1 FROM checkout_sessions
           WHERE workspace_id = $1 AND status IN ('created','returned') AND expires_at > now()
        )",
    )
    .bind(auth.workspace_id)
    .fetch_one(&mut *tx)
    .await
    {
        Ok(value) => value,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if open_checkout {
        let _ = tx.rollback().await;
        return invitation_error(
            StatusCode::CONFLICT,
            "checkout_in_progress",
            "há checkout em processamento; ativação de avaliação indisponível",
        );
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
    let inserted = sqlx::query(
        "INSERT INTO usage_periods
         (workspace_id, period_start, period_end, limit_amount, currency, plan_key, catalog_version, provider_subscription_id)
         VALUES ($1, fio_commercial_date(), fio_commercial_date() + $2, $3, $4, $5, $6, $7)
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
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    invitation_response(&inserted, false)
}

fn billing_customer_json(
    row: &sqlx::postgres::PgRow,
    replay: bool,
    created_by_workspace_owner: Option<bool>,
) -> serde_json::Value {
    serde_json::json!({
        "schema": "fio-billing-customer-v1",
        "id": row.get::<Uuid, _>("id"),
        "provider": row.get::<String, _>("provider"),
        "provider_customer_id": row.get::<String, _>("provider_customer_id"),
        "status": row.get::<String, _>("status"),
        "payer_role": if created_by_workspace_owner == Some(false) {
            "workspace_owner_mismatch_fail_closed"
        } else {
            "workspace_owner_subscription_payer"
        },
        "payment_scope": "workspace_subscription_not_delivery_recipient",
        "created_by_workspace_owner": created_by_workspace_owner,
        "created_at": row.get::<chrono::DateTime<chrono::Utc>, _>("created_at").to_rfc3339(),
        "idempotent_replay": replay,
    })
}

fn checkout_session_json(row: &sqlx::postgres::PgRow, replay: bool) -> serde_json::Value {
    let trial_conversion = row
        .get::<Option<chrono::NaiveDate>, _>("conversion_trial_period_end")
        .map(|period_end| {
            serde_json::json!({
                "schema": "fio-trial-conversion-v1",
                "trial_period_end": period_end,
                "paid_period_start_rule": "trial_end_or_confirmation_after_trial_expiry",
            })
        });
    serde_json::json!({
        "schema": "fio-checkout-session-v1",
        "id": row.get::<Uuid, _>("id"),
        "provider": row.get::<String, _>("provider"),
        "provider_session_id": row.get::<String, _>("provider_session_id"),
        "plan_key": row.get::<String, _>("plan_key"),
        "catalog_version": row.get::<i32, _>("catalog_version"),
        "amount_minor": row.get::<i64, _>("amount_minor"),
        "currency": row.get::<String, _>("currency"),
        "status": row.get::<String, _>("status"),
        "trial_conversion": trial_conversion,
        "expires_at": row.get::<chrono::DateTime<chrono::Utc>, _>("expires_at").to_rfc3339(),
        "created_at": row.get::<chrono::DateTime<chrono::Utc>, _>("created_at").to_rfc3339(),
        "idempotent_replay": replay,
    })
}

fn reactivation_consent_json(row: &sqlx::postgres::PgRow, replay: bool) -> serde_json::Value {
    serde_json::json!({
        "schema": "fio-billing-reactivation-consent-v1",
        "id": row.get::<Uuid, _>("id"),
        "prior_billing_subscription_id": row.get::<Uuid, _>("prior_billing_subscription_id"),
        "consent_version": row.get::<String, _>("consent_version"),
        "notice": row.get::<String, _>("notice"),
        "consent_source": row.get::<String, _>("consent_source"),
        "expires_at": row.get::<chrono::DateTime<chrono::Utc>, _>("expires_at").to_rfc3339(),
        "created_at": row.get::<chrono::DateTime<chrono::Utc>, _>("created_at").to_rfc3339(),
        "consumed_at": row.try_get::<Option<chrono::DateTime<chrono::Utc>>, _>("consumed_at").ok().flatten().map(|value| value.to_rfc3339()),
        "consumed_checkout_session_id": row.try_get::<Option<Uuid>, _>("consumed_checkout_session_id").ok().flatten(),
        "idempotent_replay": replay,
    })
}

fn reactivation_required_for_subscription(
    status: &str,
    cancel_effective_date: Option<chrono::NaiveDate>,
    closure_effective_date: Option<chrono::NaiveDate>,
    commercial_today: chrono::NaiveDate,
) -> bool {
    (status == "closed"
        && closure_effective_date.is_none_or(|effective_date| effective_date <= commercial_today))
        || (status == "cancelled"
            && cancel_effective_date
                .is_none_or(|effective_date| effective_date <= commercial_today))
}

async fn billing_closure_effective_date(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    billing_subscription_id: Uuid,
) -> Result<Option<chrono::NaiveDate>, sqlx::Error> {
    sqlx::query_scalar::<_, chrono::NaiveDate>(
        "SELECT effective_date FROM billing_subscription_closures
         WHERE workspace_id=$1 AND billing_subscription_id=$2",
    )
    .bind(workspace_id)
    .bind(billing_subscription_id)
    .fetch_optional(&mut **tx)
    .await
}

pub async fn create_billing_reactivation_consent(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<CreateReactivationConsentRequest>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if !request.confirmed {
        return invitation_error(
            StatusCode::BAD_REQUEST,
            "invalid_reactivation_consent",
            "a reativação exige confirmação explícita do dono",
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
        require_billing_owner(&mut tx, auth.workspace_id, auth.user_id).await,
        Ok(true)
    ) {
        return invitation_error(
            StatusCode::FORBIDDEN,
            "billing_owner_required",
            "somente o dono do espaço pode revalidar consentimento de reativação",
        );
    }
    if sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1), hashtext('commercial-period'))")
        .bind(auth.workspace_id.to_string())
        .execute(&mut *tx)
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let living_subscription = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(
           SELECT 1 FROM billing_subscriptions
           WHERE workspace_id=$1 AND status IN ('active','past_due')
        )",
    )
    .bind(auth.workspace_id)
    .fetch_one(&mut *tx)
    .await;
    match living_subscription {
        Ok(true) => {
            return invitation_error(
                StatusCode::CONFLICT,
                "billing_reactivation_not_required",
                "já há assinatura vigente; não há reativação pendente",
            );
        }
        Ok(false) => {}
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
    let subscription = sqlx::query(
        "SELECT * FROM billing_subscriptions
         WHERE workspace_id=$1 AND status IN ('cancelled','closed')
         ORDER BY created_at DESC LIMIT 1 FOR UPDATE",
    )
    .bind(auth.workspace_id)
    .fetch_optional(&mut *tx)
    .await;
    let subscription = match subscription {
        Ok(row) => row,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let Some(subscription) = subscription else {
        return invitation_error(
            StatusCode::CONFLICT,
            "billing_reactivation_not_required",
            "não há assinatura anterior cancelada ou encerrada exigindo reativação",
        );
    };
    let commercial_today =
        match sqlx::query_scalar::<_, chrono::NaiveDate>("SELECT fio_commercial_date()")
            .fetch_one(&mut *tx)
            .await
        {
            Ok(today) => today,
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
    let subscription_status = subscription.get::<String, _>("status");
    let cancel_effective_date =
        subscription.get::<Option<chrono::NaiveDate>, _>("cancel_effective_date");
    let subscription_id = subscription.get::<Uuid, _>("id");
    let closure_effective_date =
        match billing_closure_effective_date(&mut tx, auth.workspace_id, subscription_id).await {
            Ok(value) => value,
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
    if subscription_status == "cancelled"
        && cancel_effective_date.is_some_and(|effective_date| effective_date > commercial_today)
    {
        return invitation_error(
            StatusCode::CONFLICT,
            "billing_reactivation_reversal_available",
            "o cancelamento ainda pode ser revertido; use a reversão antes de criar nova autorização",
        );
    }
    if !reactivation_required_for_subscription(
        &subscription_status,
        cancel_effective_date,
        closure_effective_date,
        commercial_today,
    ) {
        return invitation_error(
            StatusCode::CONFLICT,
            "billing_reactivation_not_required",
            "esta assinatura não exige consentimento de reativação agora",
        );
    }
    let existing = sqlx::query(
        "SELECT * FROM billing_reactivation_consents
         WHERE workspace_id=$1 AND prior_billing_subscription_id=$2 AND consented_by_user_id=$3
           AND consumed_at IS NULL AND expires_at > now()
         ORDER BY created_at DESC LIMIT 1",
    )
    .bind(auth.workspace_id)
    .bind(subscription_id)
    .bind(auth.user_id)
    .fetch_optional(&mut *tx)
    .await;
    let existing = match existing {
        Ok(row) => row,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if let Some(existing) = existing {
        let body = reactivation_consent_json(&existing, true);
        if tx.commit().await.is_err() {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        return (StatusCode::OK, Json(body)).into_response();
    }
    let inserted = sqlx::query(
        "INSERT INTO billing_reactivation_consents
         (workspace_id,id,prior_billing_subscription_id,consented_by_user_id,consent_version,notice,consent_source,expires_at)
         VALUES ($1,$2,$3,$4,$5,$6,'account_owner_confirmation',now()+interval '30 minutes')
         RETURNING *",
    )
    .bind(auth.workspace_id)
    .bind(Uuid::new_v4())
    .bind(subscription_id)
    .bind(auth.user_id)
    .bind(REACTIVATION_CONSENT_VERSION)
    .bind(REACTIVATION_CONSENT_NOTICE)
    .fetch_optional(&mut *tx)
    .await;
    let inserted = match inserted {
        Ok(Some(row)) => row,
        _ => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let body = reactivation_consent_json(&inserted, false);
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (StatusCode::CREATED, Json(body)).into_response()
}

async fn require_billing_owner(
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

pub async fn create_checkout_session(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<CreateCheckoutSessionRequest>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let key = request.idempotency_key.trim();
    let plan_key = request.plan_key.trim();
    if key.is_empty() || key.len() > 120 || !matches!(plan_key, "solo" | "pro") {
        return invitation_error(
            StatusCode::BAD_REQUEST,
            "invalid_checkout",
            "plano ou idempotência inválidos",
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
        require_billing_owner(&mut tx, auth.workspace_id, auth.user_id).await,
        Ok(true)
    ) {
        return invitation_error(
            StatusCode::FORBIDDEN,
            "billing_owner_required",
            "somente o dono do espaço pode criar checkout",
        );
    }
    if sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1), hashtext('commercial-period'))")
        .bind(auth.workspace_id.to_string())
        .execute(&mut *tx)
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let existing =
        sqlx::query("SELECT * FROM checkout_sessions WHERE workspace_id=$1 AND idempotency_key=$2")
            .bind(auth.workspace_id)
            .bind(key)
            .fetch_optional(&mut *tx)
            .await;
    let existing = match existing {
        Ok(row) => row,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if let Some(existing) = existing {
        if existing.get::<String, _>("plan_key") != plan_key {
            return invitation_error(
                StatusCode::CONFLICT,
                "checkout_idempotency_conflict",
                "chave de checkout usada com outro plano",
            );
        }
        let body = checkout_session_json(&existing, true);
        if tx.commit().await.is_err() {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        return (StatusCode::OK, Json(body)).into_response();
    }
    let expired = sqlx::query(
        "UPDATE checkout_sessions SET status='expired', updated_at=now()
         WHERE workspace_id=$1 AND status IN ('created','returned') AND expires_at <= now()",
    )
    .bind(auth.workspace_id)
    .execute(&mut *tx)
    .await;
    if expired.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let existing_billing_subscription = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(
           SELECT 1 FROM billing_subscriptions
           WHERE workspace_id=$1 AND status IN ('active','past_due')
        )",
    )
    .bind(auth.workspace_id)
    .fetch_one(&mut *tx)
    .await;
    match existing_billing_subscription {
        Ok(true) => {
            return invitation_error(
                StatusCode::CONFLICT,
                "checkout_existing_subscription",
                "já há assinatura vigente; use a mudança programada de plano em vez de novo checkout",
            );
        }
        Ok(false) => {}
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
    let occupied_period = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(
           SELECT 1 FROM usage_periods
           WHERE workspace_id=$1
             AND access_state IN ('trialing','active','read_only','suspended')
             AND NOT (plan_key = 'trial' AND access_state = 'trialing')
             AND NOT fio_billing_closure_active(workspace_id, provider_subscription_id)
             AND period_start <= fio_commercial_date() AND period_end > fio_commercial_date()
        )",
    )
    .bind(auth.workspace_id)
    .fetch_one(&mut *tx)
    .await;
    match occupied_period {
        Ok(true) => {
            return invitation_error(
                StatusCode::CONFLICT,
                "checkout_existing_subscription",
                "já há período pago ou legado vigente; nova contratação não é conversão de avaliação",
            );
        }
        Ok(false) => {}
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
    let prior_reactivation_subscription = sqlx::query(
        "SELECT * FROM billing_subscriptions
         WHERE workspace_id=$1 AND status IN ('cancelled','closed')
         ORDER BY created_at DESC LIMIT 1",
    )
    .bind(auth.workspace_id)
    .fetch_optional(&mut *tx)
    .await;
    let prior_reactivation_subscription = match prior_reactivation_subscription {
        Ok(row) => row,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let mut reactivation_consent_id = None;
    if let Some(prior_subscription) = prior_reactivation_subscription {
        let commercial_today =
            match sqlx::query_scalar::<_, chrono::NaiveDate>("SELECT fio_commercial_date()")
                .fetch_one(&mut *tx)
                .await
            {
                Ok(today) => today,
                Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
            };
        let prior_status = prior_subscription.get::<String, _>("status");
        let prior_cancel_effective =
            prior_subscription.get::<Option<chrono::NaiveDate>, _>("cancel_effective_date");
        let prior_closure_effective = match billing_closure_effective_date(
            &mut tx,
            auth.workspace_id,
            prior_subscription.get::<Uuid, _>("id"),
        )
        .await
        {
            Ok(value) => value,
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
        if reactivation_required_for_subscription(
            &prior_status,
            prior_cancel_effective,
            prior_closure_effective,
            commercial_today,
        ) {
            let consent_id = sqlx::query_scalar::<_, Option<Uuid>>(
                "SELECT id FROM billing_reactivation_consents
                 WHERE workspace_id=$1 AND prior_billing_subscription_id=$2 AND consented_by_user_id=$3
                   AND consumed_at IS NULL AND expires_at > now()
                 ORDER BY created_at DESC LIMIT 1",
            )
            .bind(auth.workspace_id)
            .bind(prior_subscription.get::<Uuid, _>("id"))
            .bind(auth.user_id)
            .fetch_optional(&mut *tx)
            .await;
            let consent_id = match consent_id {
                Ok(value) => value.flatten(),
                Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
            };
            let Some(consent_id) = consent_id else {
                return invitation_error(
                    StatusCode::CONFLICT,
                    "billing_reactivation_consent_required",
                    "revalidar consentimento de reativação antes de criar novo checkout",
                );
            };
            reactivation_consent_id = Some(consent_id);
        }
    }
    let current_trial = sqlx::query(
        "SELECT provider_subscription_id, period_end FROM usage_periods
         WHERE workspace_id=$1 AND plan_key='trial' AND access_state='trialing'
           AND period_start <= fio_commercial_date() AND period_end > fio_commercial_date()
         ORDER BY period_start DESC LIMIT 1",
    )
    .bind(auth.workspace_id)
    .fetch_optional(&mut *tx)
    .await;
    let current_trial = match current_trial {
        Ok(row) => row,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let conversion_trial_provider_subscription_id = current_trial
        .as_ref()
        .map(|row| row.get::<String, _>("provider_subscription_id"));
    let conversion_trial_period_end = current_trial
        .as_ref()
        .map(|row| row.get::<chrono::NaiveDate, _>("period_end"));
    let busy = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM checkout_sessions WHERE workspace_id=$1 AND status IN ('created','returned'))",
    ).bind(auth.workspace_id).fetch_one(&mut *tx).await;
    let busy = match busy {
        Ok(busy) => busy,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if busy {
        return invitation_error(
            StatusCode::CONFLICT,
            "checkout_in_progress",
            "já existe checkout em processamento neste espaço",
        );
    }
    let customer = sqlx::query("SELECT * FROM billing_customers WHERE workspace_id=$1 AND provider='test-local' AND status='active'")
        .bind(auth.workspace_id).fetch_optional(&mut *tx).await;
    let Ok(Some(customer)) = customer else {
        return invitation_error(
            StatusCode::CONFLICT,
            "billing_customer_required",
            "associe o cliente de cobrança antes do checkout",
        );
    };
    let workspace_owner_id =
        match sqlx::query_scalar::<_, Uuid>("SELECT owner_user_id FROM workspaces WHERE id=$1")
            .bind(auth.workspace_id)
            .fetch_optional(&mut *tx)
            .await
        {
            Ok(Some(owner_user_id)) => owner_user_id,
            _ => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
    if customer.get::<Uuid, _>("created_by_user_id") != workspace_owner_id {
        return invitation_error(
            StatusCode::CONFLICT,
            "billing_payer_not_workspace_owner",
            "o cliente de cobrança não pertence ao dono pagador deste espaço",
        );
    }
    let catalog = sqlx::query(
        "SELECT catalog.version, catalog.currency, price.amount_minor, price.currency AS price_currency
         FROM plan_catalog_versions catalog
         JOIN billing_test_prices price ON price.provider_price_id = catalog.provider_price_id AND price.active
         WHERE catalog.plan_key=$1 AND catalog.lifecycle_status='active'
         ORDER BY catalog.version DESC LIMIT 1",
    ).bind(plan_key).fetch_optional(&mut *tx).await;
    let catalog = match catalog {
        Ok(row) => row,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let Some(catalog) = catalog else {
        return invitation_error(
            StatusCode::CONFLICT,
            "checkout_price_unavailable",
            "preço de teste indisponível para o plano",
        );
    };
    if catalog.get::<String, _>("currency") != catalog.get::<String, _>("price_currency") {
        return invitation_error(
            StatusCode::CONFLICT,
            "currency_mismatch",
            "moeda do preço diverge do catálogo",
        );
    }
    let mut suffix = [0_u8; 12];
    rand::Rng::fill(&mut rand::rng(), &mut suffix[..]);
    let provider_session_id = format!("cs_test_{}", hex::encode(suffix));
    let inserted = sqlx::query(
        "INSERT INTO checkout_sessions (workspace_id,id,billing_customer_id,idempotency_key,provider,provider_session_id,plan_key,catalog_version,amount_minor,currency,status,created_by_user_id,conversion_trial_provider_subscription_id,conversion_trial_period_end)
         VALUES ($1,$2,$3,$4,'test-local',$5,$6,$7,$8,$9,'created',$10,$11,$12) RETURNING *",
    )
    .bind(auth.workspace_id).bind(Uuid::new_v4()).bind(customer.get::<Uuid,_>("id")).bind(key)
    .bind(&provider_session_id).bind(plan_key).bind(catalog.get::<i32,_>("version"))
    .bind(catalog.get::<i64,_>("amount_minor")).bind(catalog.get::<String,_>("currency")).bind(auth.user_id)
    .bind(conversion_trial_provider_subscription_id.as_deref())
    .bind(conversion_trial_period_end)
    .fetch_optional(&mut *tx).await;
    let Ok(Some(inserted)) = inserted else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    if let Some(consent_id) = reactivation_consent_id {
        let consumed = sqlx::query(
            "UPDATE billing_reactivation_consents
             SET consumed_at=now(), consumed_checkout_session_id=$3
             WHERE workspace_id=$1 AND id=$2 AND consumed_at IS NULL AND expires_at > now()",
        )
        .bind(auth.workspace_id)
        .bind(consent_id)
        .bind(inserted.get::<Uuid, _>("id"))
        .execute(&mut *tx)
        .await;
        match consumed {
            Ok(result) if result.rows_affected() == 1 => {}
            _ => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        }
    }
    let indexed = sqlx::query(
        "INSERT INTO checkout_provider_index (provider, provider_session_id, workspace_id, checkout_session_id)
         VALUES ('test-local',$1,$2,$3)",
    )
    .bind(&provider_session_id)
    .bind(auth.workspace_id)
    .bind(inserted.get::<Uuid, _>("id"))
    .execute(&mut *tx)
    .await;
    if indexed.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let reconciliation_run_at = inserted
        .get::<chrono::DateTime<chrono::Utc>, _>("expires_at")
        .timestamp()
        + 30;
    if schedule_billing_reconciliation_tx(
        &mut tx,
        auth.workspace_id,
        inserted.get::<Uuid, _>("id"),
        reconciliation_run_at,
        "primeira conciliação após expiração do checkout",
    )
    .await
    .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let body = checkout_session_json(&inserted, false);
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (StatusCode::CREATED, Json(body)).into_response()
}

pub async fn return_checkout_session(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Path(checkout_id): axum::extract::Path<Uuid>,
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
    if !matches!(
        require_billing_owner(&mut tx, auth.workspace_id, auth.user_id).await,
        Ok(true)
    ) {
        return invitation_error(
            StatusCode::FORBIDDEN,
            "billing_owner_required",
            "somente o dono do espaço pode processar retorno",
        );
    }
    let expired = sqlx::query(
        "UPDATE checkout_sessions SET status='expired', updated_at=now()
         WHERE workspace_id=$1 AND id=$2 AND status IN ('created','returned') AND expires_at <= now()",
    )
    .bind(auth.workspace_id)
    .bind(checkout_id)
    .execute(&mut *tx)
    .await;
    if expired.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let row =
        sqlx::query("SELECT * FROM checkout_sessions WHERE workspace_id=$1 AND id=$2 FOR UPDATE")
            .bind(auth.workspace_id)
            .bind(checkout_id)
            .fetch_optional(&mut *tx)
            .await;
    let row = match row {
        Ok(row) => row,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let Some(row) = row else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let status = row.get::<String, _>("status");
    if status == "returned" {
        let body = checkout_session_json(&row, true);
        if tx.commit().await.is_err() {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        return (StatusCode::OK, Json(body)).into_response();
    }
    if status != "created" {
        return invitation_error(
            StatusCode::CONFLICT,
            "checkout_not_returnable",
            "checkout não está aguardando retorno",
        );
    }
    let updated=sqlx::query("UPDATE checkout_sessions SET status='returned', updated_at=now() WHERE workspace_id=$1 AND id=$2 RETURNING *")
        .bind(auth.workspace_id).bind(checkout_id).fetch_one(&mut *tx).await;
    let Ok(updated) = updated else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let body = checkout_session_json(&updated, false);
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (StatusCode::OK, Json(body)).into_response()
}

fn valid_billing_test_signature(secret: &str, headers: &HeaderMap, body: &[u8]) -> bool {
    let Some(signature) = headers
        .get("x-fio-test-signature")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("sha256="))
        .and_then(|value| hex::decode(value).ok())
    else {
        return false;
    };
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(secret.as_bytes()) else {
        return false;
    };
    mac.update(body);
    mac.verify_slice(&signature).is_ok()
}

pub async fn billing_test_webhook(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: String,
) -> Response {
    if body.len() > 64 * 1024 {
        return StatusCode::PAYLOAD_TOO_LARGE.into_response();
    }
    let Ok(secret) = std::env::var("FIO_BILLING_TEST_WEBHOOK_SECRET") else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    if !valid_billing_test_signature(&secret, &headers, body.as_bytes()) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let payload: BillingTestEvent = match serde_json::from_str(&body) {
        Ok(payload) => payload,
        Err(_) => return StatusCode::BAD_REQUEST.into_response(),
    };
    if payload.event_id.trim().is_empty()
        || payload.event_id.len() > 120
        || payload.environment.trim().is_empty()
        || payload.environment.len() > 40
        || !matches!(
            payload.event_type.as_str(),
            "checkout.completed"
                | "subscription.renewed"
                | "subscription.payment_failed"
                | "subscription.refunded"
                | "subscription.closed"
        )
    {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let payload_digest = hex::encode(Sha256::digest(body.as_bytes()));

    let (workspace_id, route_id) = if payload.event_type == "checkout.completed" {
        let Some(provider_session_id) = payload.provider_session_id.as_deref() else {
            return StatusCode::BAD_REQUEST.into_response();
        };
        if payload.schema != "fio-test-checkout-completed-v2"
            || provider_session_id.trim().is_empty()
            || payload.amount_minor.is_none_or(|amount| amount <= 0)
            || payload.provider_subscription_id.is_some()
            || payload.period_start.is_some()
            || payload.effective_date.is_some()
            || payload.provider_refund_id.is_some()
            || payload.reason.is_some()
        {
            return StatusCode::BAD_REQUEST.into_response();
        }
        let route = sqlx::query(
            "SELECT workspace_id, checkout_session_id AS route_id FROM checkout_provider_index
             WHERE provider='test-local' AND provider_session_id=$1",
        )
        .bind(provider_session_id)
        .fetch_optional(state.db.pool())
        .await;
        match route {
            Ok(Some(row)) => (
                row.get::<Uuid, _>("workspace_id"),
                row.get::<Uuid, _>("route_id"),
            ),
            Ok(None) => return StatusCode::ACCEPTED.into_response(),
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        }
    } else {
        let Some(provider_subscription_id) = payload.provider_subscription_id.as_deref() else {
            return StatusCode::BAD_REQUEST.into_response();
        };
        let expected_schema = match payload.event_type.as_str() {
            "subscription.renewed" => "fio-test-subscription-renewed-v2",
            "subscription.payment_failed" => "fio-test-subscription-payment-failed-v2",
            "subscription.refunded" => "fio-test-subscription-refunded-v2",
            "subscription.closed" => "fio-test-subscription-closed-v2",
            _ => return StatusCode::BAD_REQUEST.into_response(),
        };
        let closure_shape_invalid = payload.event_type == "subscription.closed"
            && (payload.period_start.is_some() || payload.effective_date.is_none());
        let period_shape_invalid = payload.event_type != "subscription.closed"
            && (payload.period_start.is_none() || payload.effective_date.is_some());
        if payload.schema != expected_schema
            || provider_subscription_id.trim().is_empty()
            || period_shape_invalid
            || closure_shape_invalid
        {
            return StatusCode::BAD_REQUEST.into_response();
        }
        if payload.provider_session_id.is_some()
            || (payload.event_type != "subscription.refunded"
                && payload.provider_refund_id.is_some())
            || (!matches!(
                payload.event_type.as_str(),
                "subscription.refunded" | "subscription.closed"
            ) && payload.reason.is_some())
        {
            return StatusCode::BAD_REQUEST.into_response();
        }
        if matches!(
            payload.event_type.as_str(),
            "subscription.renewed" | "subscription.payment_failed"
        ) && payload.amount_minor.is_none_or(|amount| amount <= 0)
        {
            return StatusCode::BAD_REQUEST.into_response();
        }
        if payload.event_type == "subscription.refunded"
            && (payload
                .provider_refund_id
                .as_deref()
                .is_none_or(|value| value.trim().is_empty() || value.len() > 120)
                || payload
                    .reason
                    .as_deref()
                    .is_none_or(|value| value.trim().is_empty() || value.len() > 240)
                || payload.amount_minor.is_none_or(|amount| amount <= 0))
        {
            return StatusCode::BAD_REQUEST.into_response();
        }
        if payload.event_type == "subscription.closed"
            && (payload.amount_minor.is_some()
                || payload
                    .reason
                    .as_deref()
                    .is_none_or(|value| value.trim().is_empty() || value.len() > 240))
        {
            return StatusCode::BAD_REQUEST.into_response();
        }
        let route = sqlx::query(
            "SELECT workspace_id, billing_subscription_id AS route_id
             FROM billing_subscription_provider_index
             WHERE provider='test-local' AND provider_subscription_id=$1",
        )
        .bind(provider_subscription_id)
        .fetch_optional(state.db.pool())
        .await;
        match route {
            Ok(Some(row)) => (
                row.get::<Uuid, _>("workspace_id"),
                row.get::<Uuid, _>("route_id"),
            ),
            Ok(None) => return StatusCode::ACCEPTED.into_response(),
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        }
    };

    let mut tx = match state.db.pool().begin().await {
        Ok(tx) => tx,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace_id.to_string())
        .execute(&mut *tx)
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1), hashtext('commercial-period'))")
        .bind(workspace_id.to_string())
        .execute(&mut *tx)
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let (event_row_id, event_replay) =
        match record_billing_event(&mut tx, workspace_id, &payload, &payload_digest).await {
            Ok(record) => record,
            Err(BillingEventRecordError::Conflict) => {
                return invitation_error(
                    StatusCode::CONFLICT,
                    "webhook_event_payload_conflict",
                    "evento de cobrança repetido com conteúdo diferente",
                );
            }
            Err(BillingEventRecordError::Error) => {
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            }
        };

    if payload.environment != "test" {
        fail_billing_event(
            tx,
            workspace_id,
            event_row_id,
            "billing_environment_mismatch",
        )
        .await;
        return invitation_error(
            StatusCode::CONFLICT,
            "billing_environment_mismatch",
            "evento de cobrança pertence a outro ambiente",
        );
    }

    if payload.event_type == "checkout.completed" {
        let checkout_id = route_id;
        let checkout = sqlx::query(
            "SELECT * FROM checkout_sessions WHERE workspace_id=$1 AND id=$2 FOR UPDATE",
        )
        .bind(workspace_id)
        .bind(checkout_id)
        .fetch_optional(&mut *tx)
        .await;
        let checkout = match checkout {
            Ok(row) => row,
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
        let Some(checkout) = checkout else {
            return StatusCode::NOT_FOUND.into_response();
        };
        if payload.amount_minor != Some(checkout.get::<i64, _>("amount_minor"))
            || payload.currency != checkout.get::<String, _>("currency")
        {
            fail_billing_event(tx, workspace_id, event_row_id, "checkout_amount_mismatch").await;
            return invitation_error(
                StatusCode::CONFLICT,
                "checkout_amount_mismatch",
                "valor ou moeda confirmada diverge da intenção persistida",
            );
        }
        let existing_subscription = sqlx::query(
            "SELECT provider_subscription_id FROM billing_subscriptions
             WHERE workspace_id=$1 AND created_checkout_session_id=$2 FOR UPDATE",
        )
        .bind(workspace_id)
        .bind(checkout_id)
        .fetch_optional(&mut *tx)
        .await;
        let existing_subscription = match existing_subscription {
            Ok(row) => row,
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
        let conversion_trial_provider_subscription_id =
            checkout.get::<Option<String>, _>("conversion_trial_provider_subscription_id");
        let conversion_trial_period_end =
            checkout.get::<Option<chrono::NaiveDate>, _>("conversion_trial_period_end");
        let mut subscription_replay = existing_subscription.is_some();
        let mut checkout_paid_period_start = None;
        let provider_subscription_id = if let Some(subscription) = existing_subscription {
            subscription.get::<String, _>("provider_subscription_id")
        } else {
            let status = checkout.get::<String, _>("status");
            if !matches!(status.as_str(), "created" | "returned") {
                fail_billing_event(tx, workspace_id, event_row_id, "checkout_not_completable")
                    .await;
                return invitation_error(
                    StatusCode::CONFLICT,
                    "checkout_not_completable",
                    "checkout expirado/cancelado não pode conceder acesso",
                );
            }
            let other_active_subscription = sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(
                   SELECT 1 FROM billing_subscriptions
                   WHERE workspace_id=$1 AND status IN ('active','past_due')
                )",
            )
            .bind(workspace_id)
            .fetch_one(&mut *tx)
            .await;
            match other_active_subscription {
                Ok(true) => {
                    fail_billing_event(
                        tx,
                        workspace_id,
                        event_row_id,
                        "subscription_already_active",
                    )
                    .await;
                    return invitation_error(
                        StatusCode::CONFLICT,
                        "subscription_already_active",
                        "já existe assinatura ativa; o checkout não pode criar outra franquia",
                    );
                }
                Ok(false) => {}
                Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
            }
            let occupying_period = sqlx::query(
                "SELECT plan_key, provider_subscription_id, access_state, period_end
                 FROM usage_periods
                 WHERE workspace_id=$1 AND access_state IN ('trialing','active','read_only','suspended')
                   AND NOT fio_billing_closure_active(workspace_id, provider_subscription_id)
                   AND period_start <= fio_commercial_date() AND period_end > fio_commercial_date()
                 ORDER BY period_start DESC LIMIT 1 FOR UPDATE",
            )
            .bind(workspace_id)
            .fetch_optional(&mut *tx)
            .await;
            let occupying_period = match occupying_period {
                Ok(row) => row,
                Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
            };
            let today = sqlx::query_scalar::<_, chrono::NaiveDate>("SELECT fio_commercial_date()")
                .fetch_one(&mut *tx)
                .await;
            let today = match today {
                Ok(today) => today,
                Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
            };
            let mut paid_period_start = today;
            if conversion_trial_provider_subscription_id.is_some() {
                if let Some(period) = occupying_period.as_ref() {
                    let matching_trial = period.get::<String, _>("plan_key") == "trial"
                        && period.get::<String, _>("access_state") == "trialing"
                        && period.get::<String, _>("provider_subscription_id")
                            == conversion_trial_provider_subscription_id
                                .as_deref()
                                .unwrap_or_default()
                        && Some(period.get::<chrono::NaiveDate, _>("period_end"))
                            == conversion_trial_period_end;
                    if !matching_trial {
                        fail_billing_event(
                            tx,
                            workspace_id,
                            event_row_id,
                            "trial_conversion_source_changed",
                        )
                        .await;
                        return invitation_error(
                            StatusCode::CONFLICT,
                            "trial_conversion_source_changed",
                            "o período vigente diverge da avaliação copiada na intenção de conversão",
                        );
                    }
                    let trial_end = period.get::<chrono::NaiveDate, _>("period_end");
                    if trial_end > paid_period_start {
                        paid_period_start = trial_end;
                    }
                }
            } else if occupying_period.is_some() {
                fail_billing_event(
                    tx,
                    workspace_id,
                    event_row_id,
                    "subscription_already_active",
                )
                .await;
                return invitation_error(
                    StatusCode::CONFLICT,
                    "subscription_already_active",
                    "já há período vigente; nova contratação não pode sobrepor franquias",
                );
            }
            checkout_paid_period_start = Some(paid_period_start);
            let catalog = sqlx::query(
                "SELECT included_units, currency, periodicity FROM plan_catalog_versions
                 WHERE plan_key=$1 AND version=$2",
            )
            .bind(checkout.get::<String, _>("plan_key"))
            .bind(checkout.get::<i32, _>("catalog_version"))
            .fetch_optional(&mut *tx)
            .await;
            let catalog = match catalog {
                Ok(row) => row,
                Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
            };
            let Some(catalog) = catalog else {
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            };
            let provider_subscription_id = format!("sub_test_{}", Uuid::new_v4().simple());
            let subscription_id = Uuid::new_v4();
            let subscription_insert = sqlx::query(
                "INSERT INTO billing_subscriptions
                 (workspace_id,id,billing_customer_id,provider,provider_subscription_id,plan_key,catalog_version,amount_minor,currency,periodicity,status,created_checkout_session_id)
                 VALUES ($1,$2,$3,'test-local',$4,$5,$6,$7,$8,$9,'active',$10)",
            )
            .bind(workspace_id)
            .bind(subscription_id)
            .bind(checkout.get::<Uuid, _>("billing_customer_id"))
            .bind(&provider_subscription_id)
            .bind(checkout.get::<String, _>("plan_key"))
            .bind(checkout.get::<i32, _>("catalog_version"))
            .bind(checkout.get::<i64, _>("amount_minor"))
            .bind(checkout.get::<String, _>("currency"))
            .bind(catalog.get::<String, _>("periodicity"))
            .bind(checkout_id)
            .execute(&mut *tx)
            .await;
            if subscription_insert.is_err() {
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            }
            let index_insert = sqlx::query(
                "INSERT INTO billing_subscription_provider_index
                 (provider,provider_subscription_id,workspace_id,billing_subscription_id)
                 VALUES ('test-local',$1,$2,$3)",
            )
            .bind(&provider_subscription_id)
            .bind(workspace_id)
            .bind(subscription_id)
            .execute(&mut *tx)
            .await;
            if index_insert.is_err() {
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            }
            let period_insert = sqlx::query(
                "INSERT INTO usage_periods
                 (workspace_id, period_start, period_end, limit_amount, currency, plan_key, catalog_version, provider_subscription_id, access_state)
                 VALUES ($1, $8::date,
                   ($8::date + CASE WHEN $7 = 'monthly' THEN INTERVAL '1 month' ELSE INTERVAL '30 days' END)::date,
                   $2,$3,$4,$5,$6,'active')",
            )
            .bind(workspace_id)
            .bind(catalog.get::<i64, _>("included_units"))
            .bind(catalog.get::<String, _>("currency"))
            .bind(checkout.get::<String, _>("plan_key"))
            .bind(checkout.get::<i32, _>("catalog_version"))
            .bind(&provider_subscription_id)
            .bind(catalog.get::<String, _>("periodicity"))
            .bind(paid_period_start)
            .execute(&mut *tx)
            .await;
            if period_insert.is_err() {
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            }
            provider_subscription_id
        };
        if checkout.get::<String, _>("status") != "completed" {
            let updated = sqlx::query(
                "UPDATE checkout_sessions SET status='completed', updated_at=now()
                 WHERE workspace_id=$1 AND id=$2",
            )
            .bind(workspace_id)
            .bind(checkout_id)
            .execute(&mut *tx)
            .await;
            if updated.is_err() {
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            }
        } else {
            subscription_replay = true;
        }
        let paid_period_start_response = if checkout_paid_period_start.is_some() {
            checkout_paid_period_start
        } else {
            match sqlx::query_scalar::<_, Option<chrono::NaiveDate>>(
                "SELECT min(period_start) FROM usage_periods
                 WHERE workspace_id=$1 AND provider_subscription_id=$2",
            )
            .bind(workspace_id)
            .bind(&provider_subscription_id)
            .fetch_one(&mut *tx)
            .await
            {
                Ok(value) => value,
                Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
            }
        };
        if mark_billing_event_processed(&mut tx, workspace_id, event_row_id)
            .await
            .is_err()
            || tx.commit().await.is_err()
        {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        return (
            StatusCode::OK,
            Json(serde_json::json!({
                "schema": "fio-billing-webhook-result-v1",
                "checkout_id": checkout_id,
                "checkout_status": "completed",
                "provider_subscription_id": provider_subscription_id,
                "event_replay": event_replay,
                "subscription_replay": subscription_replay,
                "trial_conversion": conversion_trial_provider_subscription_id.is_some(),
                "trial_period_end": conversion_trial_period_end,
                "paid_period_start": paid_period_start_response,
            })),
        )
            .into_response();
    }

    let subscription_id = route_id;
    let provider_subscription_id = payload
        .provider_subscription_id
        .as_deref()
        .unwrap_or_default();
    let renewal_period_start = payload.period_start.or(payload.effective_date).unwrap();
    let subscription = sqlx::query(
        "SELECT * FROM billing_subscriptions WHERE workspace_id=$1 AND id=$2 FOR UPDATE",
    )
    .bind(workspace_id)
    .bind(subscription_id)
    .fetch_optional(&mut *tx)
    .await;
    let subscription = match subscription {
        Ok(row) => row,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let Some(subscription) = subscription else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let scheduled_plan_change = match scheduled_plan_change_for_period(
        &mut tx,
        workspace_id,
        subscription_id,
        renewal_period_start,
    )
    .await
    {
        Ok(change) => change,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if scheduled_plan_change.is_some() {
        for lock in ["integration-plan", "project-plan"] {
            if sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1), hashtext($2))")
                .bind(workspace_id.to_string())
                .bind(lock)
                .execute(&mut *tx)
                .await
                .is_err()
            {
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            }
        }
    }
    let expected_amount_minor = scheduled_plan_change
        .as_ref()
        .map(|change| change.get::<i64, _>("to_amount_minor"))
        .unwrap_or_else(|| subscription.get::<i64, _>("amount_minor"));
    let expected_currency = scheduled_plan_change
        .as_ref()
        .map(|change| change.get::<String, _>("currency"))
        .unwrap_or_else(|| subscription.get::<String, _>("currency"));
    if payload.event_type == "subscription.refunded" {
        let refund_period_start = renewal_period_start;
        let provider_refund_id = payload.provider_refund_id.as_deref().unwrap_or_default();
        let refund_reason = payload.reason.as_deref().unwrap_or_default();
        let refund_amount_minor = payload.amount_minor.unwrap_or_default();
        let existing_refund = sqlx::query(
            "SELECT billing_subscription_id, amount_minor, currency, period_start, reason
             FROM billing_payment_adjustments
             WHERE provider='test-local' AND provider_refund_id=$1",
        )
        .bind(provider_refund_id)
        .fetch_optional(&mut *tx)
        .await;
        let existing_refund = match existing_refund {
            Ok(row) => row,
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
        if let Some(existing) = existing_refund {
            let same_effect = existing.get::<Uuid, _>("billing_subscription_id") == subscription_id
                && existing.get::<i64, _>("amount_minor") == refund_amount_minor
                && existing.get::<String, _>("currency") == payload.currency
                && existing.get::<chrono::NaiveDate, _>("period_start") == refund_period_start
                && existing.get::<String, _>("reason") == refund_reason;
            if !same_effect {
                fail_billing_event(
                    tx,
                    workspace_id,
                    event_row_id,
                    "refund_effect_payload_mismatch",
                )
                .await;
                return invitation_error(
                    StatusCode::CONFLICT,
                    "refund_effect_payload_mismatch",
                    "o identificador do estorno já possui efeito comercial divergente",
                );
            }
            if mark_billing_event_processed(&mut tx, workspace_id, event_row_id)
                .await
                .is_err()
                || tx.commit().await.is_err()
            {
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            }
            return (
                StatusCode::OK,
                Json(serde_json::json!({
                    "schema": "fio-billing-refund-result-v1",
                    "subscription_id": subscription_id,
                    "subscription_status": subscription.get::<String, _>("status"),
                    "provider_subscription_id": provider_subscription_id,
                    "provider_refund_id": provider_refund_id,
                    "period_start": refund_period_start,
                    "amount_minor": refund_amount_minor,
                    "currency": payload.currency,
                    "event_replay": event_replay,
                    "refund_replay": true,
                    "adjustment_created": false,
                    "commercial_effect": "existing_refund_without_retroactive_credit",
                })),
            )
                .into_response();
        }
        let paid_period = sqlx::query(
            "SELECT currency FROM usage_periods
             WHERE workspace_id=$1 AND provider_subscription_id=$2 AND period_start=$3",
        )
        .bind(workspace_id)
        .bind(provider_subscription_id)
        .bind(refund_period_start)
        .fetch_optional(&mut *tx)
        .await;
        let paid_period = match paid_period {
            Ok(row) => row,
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
        let Some(paid_period) = paid_period else {
            fail_billing_event(tx, workspace_id, event_row_id, "refund_period_unknown").await;
            return invitation_error(
                StatusCode::CONFLICT,
                "refund_period_unknown",
                "estorno não corresponde a um período confirmado da assinatura",
            );
        };
        let paid_amount_minor = match paid_amount_for_period(
            &mut tx,
            workspace_id,
            subscription.get::<Uuid, _>("created_checkout_session_id"),
            provider_subscription_id,
            refund_period_start,
        )
        .await
        {
            Ok(amount) => amount,
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
        let Some(paid_amount_minor) = paid_amount_minor else {
            fail_billing_event(
                tx,
                workspace_id,
                event_row_id,
                "refund_payment_evidence_missing",
            )
            .await;
            return invitation_error(
                StatusCode::CONFLICT,
                "refund_payment_evidence_missing",
                "não há evento processado que comprove o valor pago do período",
            );
        };
        if payload.currency != paid_period.get::<String, _>("currency") {
            fail_billing_event(tx, workspace_id, event_row_id, "refund_currency_mismatch").await;
            return invitation_error(
                StatusCode::CONFLICT,
                "refund_currency_mismatch",
                "moeda do estorno diverge do período confirmado",
            );
        }
        if refund_amount_minor > paid_amount_minor {
            fail_billing_event(
                tx,
                workspace_id,
                event_row_id,
                "refund_amount_exceeds_paid_period",
            )
            .await;
            return invitation_error(
                StatusCode::CONFLICT,
                "refund_amount_exceeds_paid_period",
                "estorno excede o valor comprovadamente pago no período; nenhum saldo retroativo foi criado",
            );
        }
        let refunded_total = sqlx::query_scalar::<_, i64>(
            "SELECT COALESCE(sum(amount_minor),0)::bigint
             FROM billing_payment_adjustments
             WHERE workspace_id=$1 AND billing_subscription_id=$2 AND period_start=$3",
        )
        .bind(workspace_id)
        .bind(subscription_id)
        .bind(refund_period_start)
        .fetch_one(&mut *tx)
        .await;
        let refunded_total = match refunded_total {
            Ok(total) => total,
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
        if refunded_total + refund_amount_minor > paid_amount_minor {
            fail_billing_event(
                tx,
                workspace_id,
                event_row_id,
                "refund_amount_exceeds_paid_period",
            )
            .await;
            return invitation_error(
                StatusCode::CONFLICT,
                "refund_amount_exceeds_paid_period",
                "estornos acumulados excedem a cobrança do período; nenhum saldo retroativo foi criado",
            );
        }
        let adjustment_insert = sqlx::query(
            "INSERT INTO billing_payment_adjustments
             (workspace_id,id,billing_subscription_id,webhook_event_id,provider,provider_refund_id,adjustment_kind,amount_minor,currency,period_start,reason)
             VALUES ($1,$2,$3,$4,'test-local',$5,'refund',$6,$7,$8,$9)",
        )
        .bind(workspace_id)
        .bind(Uuid::new_v4())
        .bind(subscription_id)
        .bind(event_row_id)
        .bind(provider_refund_id)
        .bind(refund_amount_minor)
        .bind(payload.currency.as_str())
        .bind(refund_period_start)
        .bind(refund_reason)
        .execute(&mut *tx)
        .await;
        if adjustment_insert.is_err() {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        if mark_billing_event_processed(&mut tx, workspace_id, event_row_id)
            .await
            .is_err()
            || tx.commit().await.is_err()
        {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        return (
            StatusCode::OK,
            Json(serde_json::json!({
                "schema": "fio-billing-refund-result-v1",
                "subscription_id": subscription_id,
                "subscription_status": subscription.get::<String, _>("status"),
                "provider_subscription_id": provider_subscription_id,
                "provider_refund_id": provider_refund_id,
                "period_start": refund_period_start,
                "amount_minor": refund_amount_minor,
                "currency": payload.currency,
                "event_replay": event_replay,
                "refund_replay": false,
                "adjustment_created": true,
                "commercial_effect": "adjustment_recorded_without_retroactive_credit",
            })),
        )
            .into_response();
    }

    if payload.event_type == "subscription.closed" {
        let closure_effective_date = renewal_period_start;
        let closure_reason = payload.reason.as_deref().unwrap_or_default();
        let existing_closure = sqlx::query(
            "SELECT effective_date, reason
             FROM billing_subscription_closures
             WHERE workspace_id=$1 AND billing_subscription_id=$2",
        )
        .bind(workspace_id)
        .bind(subscription_id)
        .fetch_optional(&mut *tx)
        .await;
        let existing_closure = match existing_closure {
            Ok(row) => row,
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
        if let Some(existing) = existing_closure {
            let same_effect = existing.get::<chrono::NaiveDate, _>("effective_date")
                == closure_effective_date
                && existing.get::<String, _>("reason") == closure_reason;
            if !same_effect {
                fail_billing_event(
                    tx,
                    workspace_id,
                    event_row_id,
                    "closure_effect_payload_mismatch",
                )
                .await;
                return invitation_error(
                    StatusCode::CONFLICT,
                    "closure_effect_payload_mismatch",
                    "a assinatura já possui encerramento terminal com vigência ou motivo divergente",
                );
            }
            if mark_billing_event_processed(&mut tx, workspace_id, event_row_id)
                .await
                .is_err()
                || tx.commit().await.is_err()
            {
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            }
            return (
                StatusCode::OK,
                Json(serde_json::json!({
                    "schema": "fio-billing-closure-result-v1",
                    "subscription_id": subscription_id,
                    "subscription_status": "closed",
                    "provider_subscription_id": provider_subscription_id,
                    "effective_date": closure_effective_date,
                    "event_replay": event_replay,
                    "closure_replay": true,
                    "state_changed": false,
                    "commercial_effect": "terminal_state_without_period_or_credit_mutation",
                })),
            )
                .into_response();
        }
        let period_bounds = sqlx::query(
            "SELECT min(period_start) AS first_period_start, max(period_end) AS latest_period_end
             FROM usage_periods
             WHERE workspace_id=$1 AND provider_subscription_id=$2",
        )
        .bind(workspace_id)
        .bind(provider_subscription_id)
        .fetch_one(&mut *tx)
        .await;
        let period_bounds = match period_bounds {
            Ok(row) => row,
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
        let first_period_start =
            period_bounds.get::<Option<chrono::NaiveDate>, _>("first_period_start");
        let latest_period_end =
            period_bounds.get::<Option<chrono::NaiveDate>, _>("latest_period_end");
        let closure_within_vigency = first_period_start.is_some_and(|start| {
            latest_period_end
                .is_some_and(|end| closure_effective_date >= start && closure_effective_date <= end)
        });
        if !closure_within_vigency {
            fail_billing_event(tx, workspace_id, event_row_id, "closure_period_unknown").await;
            return invitation_error(
                StatusCode::CONFLICT,
                "closure_period_unknown",
                "encerramento não corresponde à vigência de períodos confirmados da assinatura",
            );
        }
        let updated = sqlx::query(
            "UPDATE billing_subscriptions SET status='closed', updated_at=now()
             WHERE workspace_id=$1 AND id=$2 AND status <> 'closed'",
        )
        .bind(workspace_id)
        .bind(subscription_id)
        .execute(&mut *tx)
        .await;
        match updated {
            Ok(result) if result.rows_affected() == 1 => {}
            Ok(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        }
        let closure_insert = sqlx::query(
            "INSERT INTO billing_subscription_closures
             (workspace_id,id,billing_subscription_id,webhook_event_id,provider,provider_subscription_id,effective_date,reason)
             VALUES ($1,$2,$3,$4,'test-local',$5,$6,$7)",
        )
        .bind(workspace_id)
        .bind(Uuid::new_v4())
        .bind(subscription_id)
        .bind(event_row_id)
        .bind(provider_subscription_id)
        .bind(closure_effective_date)
        .bind(closure_reason)
        .execute(&mut *tx)
        .await;
        if closure_insert.is_err() {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        if mark_billing_event_processed(&mut tx, workspace_id, event_row_id)
            .await
            .is_err()
            || tx.commit().await.is_err()
        {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        return (
            StatusCode::OK,
            Json(serde_json::json!({
                "schema": "fio-billing-closure-result-v1",
                "subscription_id": subscription_id,
                "subscription_status": "closed",
                "provider_subscription_id": provider_subscription_id,
                "effective_date": closure_effective_date,
                "event_replay": event_replay,
                "closure_replay": false,
                "state_changed": true,
                "commercial_effect": "terminal_state_without_period_or_credit_mutation",
            })),
        )
            .into_response();
    }

    if payload.event_type == "subscription.payment_failed" {
        let subscription_status = subscription.get::<String, _>("status");
        if event_replay {
            let prior_result = sqlx::query(
                "SELECT processed_at, processing_error FROM billing_webhook_events
                 WHERE workspace_id=$1 AND id=$2",
            )
            .bind(workspace_id)
            .bind(event_row_id)
            .fetch_optional(&mut *tx)
            .await;
            let prior_result = match prior_result {
                Ok(row) => row,
                Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
            };
            let Some(prior_result) = prior_result else {
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            };
            if prior_result
                .get::<Option<chrono::DateTime<chrono::Utc>>, _>("processed_at")
                .is_some()
            {
                if tx.commit().await.is_err() {
                    return StatusCode::SERVICE_UNAVAILABLE.into_response();
                }
                return (
                    StatusCode::OK,
                    Json(serde_json::json!({
                        "schema": "fio-billing-payment-failure-result-v1",
                        "subscription_id": subscription_id,
                        "subscription_status": subscription_status,
                        "provider_subscription_id": provider_subscription_id,
                        "failure_period_start": renewal_period_start,
                        "event_replay": true,
                        "payment_failure_replay": true,
                        "state_changed": false,
                    })),
                )
                    .into_response();
            }
            if let Some(error) = prior_result.get::<Option<String>, _>("processing_error") {
                let _ = tx.commit().await;
                return invitation_error(
                    StatusCode::CONFLICT,
                    &error,
                    "falha de pagamento repetida permanece sem efeito comercial",
                );
            }
        }
        if matches!(subscription_status.as_str(), "cancelled" | "closed") {
            fail_billing_event(
                tx,
                workspace_id,
                event_row_id,
                "subscription_not_recoverable",
            )
            .await;
            return invitation_error(
                StatusCode::CONFLICT,
                "subscription_not_recoverable",
                "assinatura cancelada ou encerrada não pode registrar falha de pagamento",
            );
        }
        if payload.amount_minor != Some(expected_amount_minor)
            || payload.currency != expected_currency
        {
            fail_billing_event(tx, workspace_id, event_row_id, "payment_amount_mismatch").await;
            return invitation_error(
                StatusCode::CONFLICT,
                "payment_amount_mismatch",
                "valor ou moeda da falha diverge da assinatura persistida",
            );
        }
        let existing_paid_period = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(
               SELECT 1 FROM usage_periods
               WHERE workspace_id=$1 AND provider_subscription_id=$2 AND period_start=$3
            )",
        )
        .bind(workspace_id)
        .bind(provider_subscription_id)
        .bind(renewal_period_start)
        .fetch_one(&mut *tx)
        .await;
        match existing_paid_period {
            Ok(true) => {
                fail_billing_event(tx, workspace_id, event_row_id, "payment_already_confirmed")
                    .await;
                return invitation_error(
                    StatusCode::CONFLICT,
                    "payment_already_confirmed",
                    "já existe período confirmado para a cobrança informada como falha",
                );
            }
            Ok(false) => {}
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        }
        let latest = sqlx::query(
            "SELECT period_end FROM usage_periods
             WHERE workspace_id=$1 AND provider_subscription_id=$2
             ORDER BY period_end DESC LIMIT 1 FOR UPDATE",
        )
        .bind(workspace_id)
        .bind(provider_subscription_id)
        .fetch_optional(&mut *tx)
        .await;
        let latest = match latest {
            Ok(row) => row,
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
        let Some(latest) = latest else {
            fail_billing_event(
                tx,
                workspace_id,
                event_row_id,
                "subscription_period_missing",
            )
            .await;
            return invitation_error(
                StatusCode::CONFLICT,
                "subscription_period_missing",
                "assinatura não possui período inicial para reconciliar falha",
            );
        };
        if latest.get::<chrono::NaiveDate, _>("period_end") != renewal_period_start {
            fail_billing_event(
                tx,
                workspace_id,
                event_row_id,
                "payment_failure_period_mismatch",
            )
            .await;
            return invitation_error(
                StatusCode::CONFLICT,
                "payment_failure_period_mismatch",
                "falha de pagamento não corresponde ao próximo período da assinatura",
            );
        }
        let payment_failure_replay = subscription_status == "past_due";
        if !payment_failure_replay {
            let updated = sqlx::query(
                "UPDATE billing_subscriptions SET status='past_due', updated_at=now()
                 WHERE workspace_id=$1 AND id=$2 AND status='active'",
            )
            .bind(workspace_id)
            .bind(subscription_id)
            .execute(&mut *tx)
            .await;
            match updated {
                Ok(result) if result.rows_affected() == 1 => {}
                Ok(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
                Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
            }
        }
        if mark_billing_event_processed(&mut tx, workspace_id, event_row_id)
            .await
            .is_err()
            || tx.commit().await.is_err()
        {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        return (
            StatusCode::OK,
            Json(serde_json::json!({
                "schema": "fio-billing-payment-failure-result-v1",
                "subscription_id": subscription_id,
                "subscription_status": "past_due",
                "provider_subscription_id": provider_subscription_id,
                "failure_period_start": renewal_period_start,
                "event_replay": event_replay,
                "payment_failure_replay": payment_failure_replay,
                "state_changed": !payment_failure_replay,
            })),
        )
            .into_response();
    }
    let subscription_status = subscription.get::<String, _>("status");
    let existing_renewal = sqlx::query(
        "SELECT period_end, currency FROM usage_periods
         WHERE workspace_id=$1 AND provider_subscription_id=$2 AND period_start=$3",
    )
    .bind(workspace_id)
    .bind(provider_subscription_id)
    .bind(renewal_period_start)
    .fetch_optional(&mut *tx)
    .await;
    let existing_renewal = match existing_renewal {
        Ok(row) => row,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if let Some(existing) = existing_renewal.as_ref() {
        let paid_amount_minor = match paid_amount_for_period(
            &mut tx,
            workspace_id,
            subscription.get::<Uuid, _>("created_checkout_session_id"),
            provider_subscription_id,
            renewal_period_start,
        )
        .await
        {
            Ok(amount) => amount,
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
        let Some(paid_amount_minor) = paid_amount_minor else {
            fail_billing_event(
                tx,
                workspace_id,
                event_row_id,
                "renewal_payment_evidence_missing",
            )
            .await;
            return invitation_error(
                StatusCode::CONFLICT,
                "renewal_payment_evidence_missing",
                "não há evento processado que comprove a cobrança já existente do período",
            );
        };
        if payload.amount_minor != Some(paid_amount_minor)
            || payload.currency != existing.get::<String, _>("currency")
        {
            fail_billing_event(tx, workspace_id, event_row_id, "renewal_amount_mismatch").await;
            return invitation_error(
                StatusCode::CONFLICT,
                "renewal_amount_mismatch",
                "valor ou moeda diverge da cobrança já confirmada para o período",
            );
        }
        if mark_billing_event_processed(&mut tx, workspace_id, event_row_id)
            .await
            .is_err()
            || tx.commit().await.is_err()
        {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        return (
            StatusCode::OK,
            Json(serde_json::json!({
                "schema": "fio-billing-renewal-result-v1",
                "subscription_id": subscription_id,
                "subscription_status": subscription_status,
                "provider_subscription_id": provider_subscription_id,
                "period_start": renewal_period_start,
                "period_end": existing.get::<chrono::NaiveDate, _>("period_end"),
                "event_replay": event_replay,
                "subscription_replay": true,
                "plan_change_applied": false,
            })),
        )
            .into_response();
    }
    if !matches!(subscription_status.as_str(), "active" | "past_due") {
        fail_billing_event(tx, workspace_id, event_row_id, "subscription_not_active").await;
        return invitation_error(
            StatusCode::CONFLICT,
            "subscription_not_active",
            "assinatura não está ativa para renovação",
        );
    }
    if payload.amount_minor != Some(expected_amount_minor) || payload.currency != expected_currency
    {
        fail_billing_event(tx, workspace_id, event_row_id, "renewal_amount_mismatch").await;
        return invitation_error(
            StatusCode::CONFLICT,
            "renewal_amount_mismatch",
            "valor ou moeda da renovação diverge da assinatura persistida",
        );
    }
    let subscription_replay = false;
    let period_end = {
        let latest = sqlx::query(
            "SELECT period_end FROM usage_periods
             WHERE workspace_id=$1 AND provider_subscription_id=$2
             ORDER BY period_end DESC LIMIT 1 FOR UPDATE",
        )
        .bind(workspace_id)
        .bind(provider_subscription_id)
        .fetch_optional(&mut *tx)
        .await;
        let latest = match latest {
            Ok(row) => row,
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
        let Some(latest) = latest else {
            fail_billing_event(
                tx,
                workspace_id,
                event_row_id,
                "subscription_period_missing",
            )
            .await;
            return invitation_error(
                StatusCode::CONFLICT,
                "subscription_period_missing",
                "assinatura não possui período inicial para renovar",
            );
        };
        if latest.get::<chrono::NaiveDate, _>("period_end") != renewal_period_start {
            fail_billing_event(tx, workspace_id, event_row_id, "renewal_period_mismatch").await;
            return invitation_error(
                StatusCode::CONFLICT,
                "renewal_period_mismatch",
                "renovação não é contígua ao período atual da assinatura",
            );
        }
        let period_plan_key = scheduled_plan_change
            .as_ref()
            .map(|change| change.get::<String, _>("to_plan_key"))
            .unwrap_or_else(|| subscription.get::<String, _>("plan_key"));
        let period_catalog_version = scheduled_plan_change
            .as_ref()
            .map(|change| change.get::<i32, _>("to_catalog_version"))
            .unwrap_or_else(|| subscription.get::<i32, _>("catalog_version"));
        let period_periodicity = scheduled_plan_change
            .as_ref()
            .map(|change| change.get::<String, _>("periodicity"))
            .unwrap_or_else(|| subscription.get::<String, _>("periodicity"));
        if let Some(change) = scheduled_plan_change.as_ref() {
            let target_catalog = sqlx::query(
                "SELECT active_projects, integration_units FROM plan_catalog_versions
                 WHERE plan_key=$1 AND version=$2",
            )
            .bind(change.get::<String, _>("to_plan_key"))
            .bind(change.get::<i32, _>("to_catalog_version"))
            .fetch_optional(&mut *tx)
            .await;
            let target_catalog = match target_catalog {
                Ok(Some(row)) => row,
                _ => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
            };
            let included_projects = sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM projects WHERE workspace_id=$1 AND status='active' AND plan_state='included'",
            )
            .bind(workspace_id)
            .fetch_one(&mut *tx)
            .await;
            let included_integrations = sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM installations WHERE workspace_id=$1 AND status='active' AND plan_state='included'",
            )
            .bind(workspace_id)
            .fetch_one(&mut *tx)
            .await;
            let (Ok(included_projects), Ok(included_integrations)) =
                (included_projects, included_integrations)
            else {
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            };
            if included_projects > i64::from(target_catalog.get::<i32, _>("active_projects"))
                || included_integrations
                    > i64::from(target_catalog.get::<i32, _>("integration_units"))
            {
                fail_billing_event(
                    tx,
                    workspace_id,
                    event_row_id,
                    "plan_change_selection_required",
                )
                .await;
                return invitation_error(
                    StatusCode::CONFLICT,
                    "plan_change_selection_required",
                    "o downgrade exige seleção explícita de projetos/integrações antes da renovação",
                );
            }
        }
        let catalog = sqlx::query(
            "SELECT included_units, currency FROM plan_catalog_versions
             WHERE plan_key=$1 AND version=$2",
        )
        .bind(&period_plan_key)
        .bind(period_catalog_version)
        .fetch_optional(&mut *tx)
        .await;
        let catalog = match catalog {
            Ok(row) => row,
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
        let Some(catalog) = catalog else {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        };
        if let Some(change) = scheduled_plan_change.as_ref() {
            let applied = sqlx::query(
                "UPDATE billing_subscription_plan_changes
                 SET status='applied', applied_at=now(), updated_at=now()
                 WHERE workspace_id=$1 AND id=$2 AND status='scheduled'",
            )
            .bind(workspace_id)
            .bind(change.get::<Uuid, _>("id"))
            .execute(&mut *tx)
            .await;
            match applied {
                Ok(result) if result.rows_affected() == 1 => {}
                Ok(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
                Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
            }
            let updated_subscription = sqlx::query(
                "UPDATE billing_subscriptions
                 SET plan_key=$3, catalog_version=$4, amount_minor=$5, currency=$6,
                     periodicity=$7, updated_at=now()
                 WHERE workspace_id=$1 AND id=$2",
            )
            .bind(workspace_id)
            .bind(subscription_id)
            .bind(change.get::<String, _>("to_plan_key"))
            .bind(change.get::<i32, _>("to_catalog_version"))
            .bind(change.get::<i64, _>("to_amount_minor"))
            .bind(change.get::<String, _>("currency"))
            .bind(change.get::<String, _>("periodicity"))
            .execute(&mut *tx)
            .await;
            match updated_subscription {
                Ok(result) if result.rows_affected() == 1 => {}
                Ok(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
                Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
            }
        }
        let inserted = sqlx::query(
            "INSERT INTO usage_periods
             (workspace_id, period_start, period_end, limit_amount, currency, plan_key, catalog_version, provider_subscription_id, access_state)
             VALUES ($1,$2::date,
               ($2::date + CASE WHEN $7 = 'monthly' THEN INTERVAL '1 month' ELSE INTERVAL '30 days' END)::date,
               $3,$4,$5,$6,$8,'active')
             RETURNING period_end",
        )
        .bind(workspace_id)
        .bind(renewal_period_start)
        .bind(catalog.get::<i64, _>("included_units"))
        .bind(catalog.get::<String, _>("currency"))
        .bind(&period_plan_key)
        .bind(period_catalog_version)
        .bind(&period_periodicity)
        .bind(provider_subscription_id)
        .fetch_one(&mut *tx)
        .await;
        let inserted = match inserted {
            Ok(row) => row,
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
        inserted.get::<chrono::NaiveDate, _>("period_end")
    };
    if subscription_status == "past_due" && !subscription_replay {
        let recovered = sqlx::query(
            "UPDATE billing_subscriptions SET status='active', updated_at=now()
             WHERE workspace_id=$1 AND id=$2 AND status='past_due'",
        )
        .bind(workspace_id)
        .bind(subscription_id)
        .execute(&mut *tx)
        .await;
        match recovered {
            Ok(result) if result.rows_affected() == 1 => {}
            Ok(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        }
    }
    if mark_billing_event_processed(&mut tx, workspace_id, event_row_id)
        .await
        .is_err()
        || tx.commit().await.is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "schema": "fio-billing-renewal-result-v1",
            "subscription_id": subscription_id,
            "subscription_status": if subscription_status == "past_due" && !subscription_replay { "active" } else { subscription_status.as_str() },
            "provider_subscription_id": provider_subscription_id,
            "period_start": renewal_period_start,
            "period_end": period_end,
            "event_replay": event_replay,
            "subscription_replay": subscription_replay,
            "plan_change_applied": scheduled_plan_change.is_some() && !subscription_replay,
        })),
    )
        .into_response()
}

fn billing_subscription_json(row: &sqlx::postgres::PgRow, replay: bool) -> serde_json::Value {
    serde_json::json!({
        "schema": "fio-billing-subscription-v1",
        "id": row.get::<Uuid, _>("id"),
        "provider": row.get::<String, _>("provider"),
        "provider_subscription_id": row.get::<String, _>("provider_subscription_id"),
        "plan_key": row.get::<String, _>("plan_key"),
        "catalog_version": row.get::<i32, _>("catalog_version"),
        "amount_minor": row.get::<i64, _>("amount_minor"),
        "currency": row.get::<String, _>("currency"),
        "periodicity": row.get::<String, _>("periodicity"),
        "status": row.get::<String, _>("status"),
        "cancel_requested_at": row.try_get::<Option<chrono::DateTime<chrono::Utc>>, _>("cancel_requested_at").ok().flatten().map(|value| value.to_rfc3339()),
        "cancellation_reason": row.try_get::<Option<String>, _>("cancellation_reason").ok().flatten(),
        "cancel_effective_date": row.try_get::<Option<chrono::NaiveDate>, _>("cancel_effective_date").ok().flatten().map(|value| value.to_string()),
        "cancellation_reversal_available": row.try_get::<Option<bool>, _>("cancellation_reversal_available").ok().flatten().unwrap_or(false),
        "created_at": row.get::<chrono::DateTime<chrono::Utc>, _>("created_at").to_rfc3339(),
        "idempotent_replay": replay,
    })
}

enum CancelSubscriptionError {
    NotFound,
    PeriodMissing,
    Closed,
    Database,
}

fn billing_plan_change_json(row: &sqlx::postgres::PgRow, replay: bool) -> serde_json::Value {
    serde_json::json!({
        "schema": "fio-billing-plan-change-v1",
        "id": row.get::<Uuid, _>("id"),
        "billing_subscription_id": row.get::<Uuid, _>("billing_subscription_id"),
        "from_plan_key": row.get::<String, _>("from_plan_key"),
        "from_catalog_version": row.get::<i32, _>("from_catalog_version"),
        "to_plan_key": row.get::<String, _>("to_plan_key"),
        "to_catalog_version": row.get::<i32, _>("to_catalog_version"),
        "from_amount_minor": row.get::<i64, _>("from_amount_minor"),
        "to_amount_minor": row.get::<i64, _>("to_amount_minor"),
        "currency": row.get::<String, _>("currency"),
        "periodicity": row.get::<String, _>("periodicity"),
        "effective_period_start": row.get::<chrono::NaiveDate, _>("effective_period_start"),
        "status": row.get::<String, _>("status"),
        "created_at": row.get::<chrono::DateTime<chrono::Utc>, _>("created_at"),
        "cancelled_at": row.get::<Option<chrono::DateTime<chrono::Utc>>, _>("cancelled_at"),
        "applied_at": row.get::<Option<chrono::DateTime<chrono::Utc>>, _>("applied_at"),
        "idempotent_replay": replay,
    })
}

async fn scheduled_plan_change_for_period(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    subscription_id: Uuid,
    period_start: chrono::NaiveDate,
) -> Result<Option<sqlx::postgres::PgRow>, sqlx::Error> {
    sqlx::query(
        "SELECT * FROM billing_subscription_plan_changes
         WHERE workspace_id=$1 AND billing_subscription_id=$2
           AND effective_period_start=$3 AND status='scheduled'
         ORDER BY created_at DESC LIMIT 1 FOR UPDATE",
    )
    .bind(workspace_id)
    .bind(subscription_id)
    .bind(period_start)
    .fetch_optional(&mut **tx)
    .await
}

async fn create_plan_change_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    user_id: Uuid,
    idempotency_key: &str,
    plan_key: &str,
) -> Result<(sqlx::postgres::PgRow, bool), Response> {
    let existing_key = sqlx::query(
        "SELECT * FROM billing_subscription_plan_changes WHERE workspace_id=$1 AND idempotency_key=$2",
    )
    .bind(workspace_id)
    .bind(idempotency_key)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE.into_response())?;
    if let Some(existing) = existing_key {
        if existing.get::<String, _>("to_plan_key") != plan_key {
            return Err(invitation_error(
                StatusCode::CONFLICT,
                "idempotency_conflict",
                "a chave idempotente já foi usada para outra mudança de plano",
            ));
        }
        return Ok((existing, true));
    }
    let subscription = sqlx::query(
        "SELECT * FROM billing_subscriptions WHERE workspace_id=$1 ORDER BY created_at DESC LIMIT 1 FOR UPDATE",
    )
    .bind(workspace_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE.into_response())?;
    let Some(subscription) = subscription else {
        return Err(invitation_error(
            StatusCode::CONFLICT,
            "billing_subscription_required",
            "não há assinatura de teste para alterar",
        ));
    };
    if subscription.get::<String, _>("status") != "active" {
        return Err(invitation_error(
            StatusCode::CONFLICT,
            "plan_change_requires_active_subscription",
            "somente assinatura ativa pode agendar mudança de plano",
        ));
    }
    let scheduled = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(
           SELECT 1 FROM billing_subscription_plan_changes
           WHERE workspace_id=$1 AND billing_subscription_id=$2 AND status='scheduled'
        )",
    )
    .bind(workspace_id)
    .bind(subscription.get::<Uuid, _>("id"))
    .fetch_one(&mut **tx)
    .await
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE.into_response())?;
    if scheduled {
        return Err(invitation_error(
            StatusCode::CONFLICT,
            "plan_change_already_scheduled",
            "já existe uma mudança de plano agendada; cancele-a antes de criar outra",
        ));
    }
    if !matches!(plan_key, "solo" | "pro") {
        return Err(invitation_error(
            StatusCode::BAD_REQUEST,
            "plan_not_recurring",
            "mudança comercial em modo teste aceita somente Solo ou Pro",
        ));
    }
    if plan_key == subscription.get::<String, _>("plan_key") {
        return Err(invitation_error(
            StatusCode::CONFLICT,
            "plan_change_same_plan",
            "a mudança precisa usar plano diverso do plano atual",
        ));
    }
    let catalog = sqlx::query(
        "SELECT catalog.version, catalog.currency, catalog.periodicity, catalog.active_projects,
                catalog.integration_units, price.amount_minor, price.currency AS price_currency
         FROM plan_catalog_versions catalog
         JOIN billing_test_prices price ON price.provider_price_id = catalog.provider_price_id AND price.active
         WHERE catalog.plan_key=$1 AND catalog.lifecycle_status='active'
         ORDER BY catalog.version DESC LIMIT 1",
    )
    .bind(plan_key)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE.into_response())?;
    let Some(catalog) = catalog else {
        return Err(invitation_error(
            StatusCode::CONFLICT,
            "checkout_price_unavailable",
            "preço de teste indisponível para o plano de destino",
        ));
    };
    if catalog.get::<String, _>("currency") != catalog.get::<String, _>("price_currency")
        || catalog.get::<String, _>("currency") != subscription.get::<String, _>("currency")
    {
        return Err(invitation_error(
            StatusCode::CONFLICT,
            "currency_mismatch",
            "moeda do plano de destino diverge da assinatura",
        ));
    }
    let effective = sqlx::query_scalar::<_, Option<chrono::NaiveDate>>(
        "SELECT max(period_end) FROM usage_periods
         WHERE workspace_id=$1 AND provider_subscription_id=$2",
    )
    .bind(workspace_id)
    .bind(subscription.get::<String, _>("provider_subscription_id"))
    .fetch_one(&mut **tx)
    .await
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE.into_response())?;
    let Some(effective_date) = effective else {
        return Err(invitation_error(
            StatusCode::CONFLICT,
            "subscription_period_missing",
            "assinatura sem período confirmado não pode agendar mudança",
        ));
    };
    let included_projects = sqlx::query_scalar::<_, i64>(
        "SELECT count(*) FROM projects WHERE workspace_id=$1 AND status='active' AND plan_state='included'",
    )
    .bind(workspace_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE.into_response())?;
    let included_integrations = sqlx::query_scalar::<_, i64>(
        "SELECT count(*) FROM installations WHERE workspace_id=$1 AND status='active' AND plan_state='included'",
    )
    .bind(workspace_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE.into_response())?;
    if included_projects > i64::from(catalog.get::<i32, _>("active_projects"))
        || included_integrations > i64::from(catalog.get::<i32, _>("integration_units"))
    {
        return Err((
            StatusCode::CONFLICT,
            Json(serde_json::json!({
                "error": "plan_change_requires_selection",
                "message": "reduza explicitamente projetos/integrações incluídos antes de agendar o downgrade",
                "included_projects": included_projects,
                "target_active_projects": catalog.get::<i32, _>("active_projects"),
                "included_integrations": included_integrations,
                "target_integration_units": catalog.get::<i32, _>("integration_units"),
            })),
        )
            .into_response());
    }
    let inserted = sqlx::query(
        "INSERT INTO billing_subscription_plan_changes (
           workspace_id,id,billing_subscription_id,billing_customer_id,provider,provider_subscription_id,
           idempotency_key,from_plan_key,from_catalog_version,to_plan_key,to_catalog_version,
           from_amount_minor,to_amount_minor,currency,periodicity,effective_period_start,status,requested_by_user_id
         ) VALUES ($1,$2,$3,$4,'test-local',$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,'scheduled',$16)
         RETURNING *",
    )
    .bind(workspace_id)
    .bind(Uuid::new_v4())
    .bind(subscription.get::<Uuid, _>("id"))
    .bind(subscription.get::<Uuid, _>("billing_customer_id"))
    .bind(subscription.get::<String, _>("provider_subscription_id"))
    .bind(idempotency_key)
    .bind(subscription.get::<String, _>("plan_key"))
    .bind(subscription.get::<i32, _>("catalog_version"))
    .bind(plan_key)
    .bind(catalog.get::<i32, _>("version"))
    .bind(subscription.get::<i64, _>("amount_minor"))
    .bind(catalog.get::<i64, _>("amount_minor"))
    .bind(catalog.get::<String, _>("currency"))
    .bind(catalog.get::<String, _>("periodicity"))
    .bind(effective_date)
    .bind(user_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE.into_response())?;
    let Some(inserted) = inserted else {
        return Err(StatusCode::SERVICE_UNAVAILABLE.into_response());
    };
    Ok((inserted, false))
}

pub async fn create_billing_plan_change(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<CreatePlanChangeRequest>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let key = request.idempotency_key.trim();
    let plan_key = request.plan_key.trim().to_ascii_lowercase();
    let safe_key = key
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b':'));
    if key.is_empty() || key.len() > 120 || !safe_key {
        return invitation_error(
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
        require_billing_owner(&mut tx, auth.workspace_id, auth.user_id).await,
        Ok(true)
    ) {
        return invitation_error(
            StatusCode::FORBIDDEN,
            "billing_owner_required",
            "somente o dono do espaço pode agendar mudança de plano",
        );
    }
    for lock in ["commercial-period", "integration-plan", "project-plan"] {
        if sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1), hashtext($2))")
            .bind(auth.workspace_id.to_string())
            .bind(lock)
            .execute(&mut *tx)
            .await
            .is_err()
        {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
    }
    let result =
        create_plan_change_tx(&mut tx, auth.workspace_id, auth.user_id, key, &plan_key).await;
    let (change, replay) = match result {
        Ok(result) => result,
        Err(response) => return response,
    };
    let body = billing_plan_change_json(&change, replay);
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

pub async fn cancel_billing_plan_change(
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
    if !matches!(
        require_billing_owner(&mut tx, auth.workspace_id, auth.user_id).await,
        Ok(true)
    ) {
        return invitation_error(
            StatusCode::FORBIDDEN,
            "billing_owner_required",
            "somente o dono do espaço pode cancelar mudança de plano",
        );
    }
    if sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1), hashtext('commercial-period'))")
        .bind(auth.workspace_id.to_string())
        .execute(&mut *tx)
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let updated = sqlx::query(
        "UPDATE billing_subscription_plan_changes
         SET status='cancelled', cancelled_at=now(), cancelled_by_user_id=$2,
             cancel_reason='user_requested_test_mode', updated_at=now()
         WHERE workspace_id=$1 AND status='scheduled'
           AND billing_subscription_id=(SELECT id FROM billing_subscriptions WHERE workspace_id=$1 ORDER BY created_at DESC LIMIT 1)
         RETURNING *",
    )
    .bind(auth.workspace_id)
    .bind(auth.user_id)
    .fetch_optional(&mut *tx)
    .await;
    let updated = match updated {
        Ok(row) => row,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if let Some(change) = updated {
        let body = billing_plan_change_json(&change, false);
        if tx.commit().await.is_err() {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        return (StatusCode::OK, Json(body)).into_response();
    }
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "schema": "fio-billing-plan-change-cancel-v1",
            "status": "none_scheduled",
            "idempotent_replay": true,
        })),
    )
        .into_response()
}

async fn cancel_subscription_row(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    requested_by_user_id: Uuid,
    reason: &str,
    billing_customer_id: Option<Uuid>,
) -> Result<(sqlx::postgres::PgRow, bool), CancelSubscriptionError> {
    let subscription = sqlx::query(
        "SELECT *, (cancel_effective_date > fio_commercial_date()) AS cancellation_reversal_available
         FROM billing_subscriptions
         WHERE workspace_id=$1 AND ($2::uuid IS NULL OR billing_customer_id=$2)
         ORDER BY created_at DESC LIMIT 1 FOR UPDATE",
    )
    .bind(workspace_id)
    .bind(billing_customer_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|_| CancelSubscriptionError::Database)?;
    let Some(subscription) = subscription else {
        return Err(CancelSubscriptionError::NotFound);
    };
    let subscription_status = subscription.get::<String, _>("status");
    if subscription_status == "closed" {
        return Err(CancelSubscriptionError::Closed);
    }
    if subscription_status == "cancelled" {
        return Ok((subscription, true));
    }
    let effective = sqlx::query_scalar::<_, Option<chrono::NaiveDate>>(
        "SELECT max(period_end) FROM usage_periods
         WHERE workspace_id=$1 AND provider_subscription_id=$2",
    )
    .bind(workspace_id)
    .bind(subscription.get::<String, _>("provider_subscription_id"))
    .fetch_one(&mut **tx)
    .await
    .map_err(|_| CancelSubscriptionError::Database)?;
    let Some(effective_date) = effective else {
        return Err(CancelSubscriptionError::PeriodMissing);
    };
    let cancellation_event_id = Uuid::new_v4();
    let requested_at = sqlx::query_scalar::<_, chrono::DateTime<chrono::Utc>>(
        "INSERT INTO billing_subscription_cancellation_events
         (workspace_id,id,billing_subscription_id,requested_at,requested_by_user_id,reason,effective_date,status_before_cancellation)
         VALUES ($1,$2,$3,now(),$4,$5,$6,$7)
         RETURNING requested_at",
    )
    .bind(workspace_id)
    .bind(cancellation_event_id)
    .bind(subscription.get::<Uuid, _>("id"))
    .bind(requested_by_user_id)
    .bind(reason)
    .bind(effective_date)
    .bind(&subscription_status)
    .fetch_one(&mut **tx)
    .await
    .map_err(|_| CancelSubscriptionError::Database)?;
    let updated = sqlx::query(
        "UPDATE billing_subscriptions
         SET status='cancelled', cancel_requested_at=$3, cancel_requested_by_user_id=$4,
             cancellation_reason=$5, cancel_effective_date=$6, updated_at=now()
         WHERE workspace_id=$1 AND id=$2
         RETURNING *, (cancel_effective_date > fio_commercial_date()) AS cancellation_reversal_available",
    )
    .bind(workspace_id)
    .bind(subscription.get::<Uuid, _>("id"))
    .bind(requested_at)
    .bind(requested_by_user_id)
    .bind(reason)
    .bind(effective_date)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|_| CancelSubscriptionError::Database)?;
    let Some(updated) = updated else {
        return Err(CancelSubscriptionError::Database);
    };
    if sqlx::query(
        "UPDATE billing_subscription_plan_changes
         SET status='cancelled', cancelled_at=now(), cancelled_by_user_id=$3,
             cancel_reason='subscription_cancelled_test_mode', updated_at=now()
         WHERE workspace_id=$1 AND billing_subscription_id=$2 AND status='scheduled'",
    )
    .bind(workspace_id)
    .bind(updated.get::<Uuid, _>("id"))
    .bind(requested_by_user_id)
    .execute(&mut **tx)
    .await
    .is_err()
    {
        return Err(CancelSubscriptionError::Database);
    }
    Ok((updated, false))
}

fn cancel_subscription_error(error: CancelSubscriptionError) -> Response {
    match error {
        CancelSubscriptionError::NotFound => StatusCode::NOT_FOUND.into_response(),
        CancelSubscriptionError::PeriodMissing => invitation_error(
            StatusCode::CONFLICT,
            "subscription_period_missing",
            "assinatura sem período confirmado não pode ser cancelada",
        ),
        CancelSubscriptionError::Closed => invitation_error(
            StatusCode::CONFLICT,
            "subscription_closed",
            "assinatura encerrada não admite novo cancelamento",
        ),
        CancelSubscriptionError::Database => StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
}

enum ReverseCancellationError {
    NotFound,
    Closed,
    NotCancelled,
    Expired,
    CancellationEventMissing,
    Database,
}

async fn reverse_cancellation_row(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    reversed_by_user_id: Uuid,
    reason: &str,
    billing_customer_id: Option<Uuid>,
) -> Result<(sqlx::postgres::PgRow, bool, chrono::NaiveDate), ReverseCancellationError> {
    let subscription = sqlx::query(
        "SELECT *, (cancel_effective_date > fio_commercial_date()) AS cancellation_reversal_available
         FROM billing_subscriptions
         WHERE workspace_id=$1 AND ($2::uuid IS NULL OR billing_customer_id=$2)
         ORDER BY created_at DESC LIMIT 1 FOR UPDATE",
    )
    .bind(workspace_id)
    .bind(billing_customer_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|_| ReverseCancellationError::Database)?;
    let Some(subscription) = subscription else {
        return Err(ReverseCancellationError::NotFound);
    };
    let subscription_status = subscription.get::<String, _>("status");
    if subscription_status == "closed" {
        return Err(ReverseCancellationError::Closed);
    }
    if subscription_status != "cancelled" {
        let existing_reversal = sqlx::query_scalar::<_, Option<chrono::NaiveDate>>(
            "SELECT event.effective_date
             FROM billing_subscription_cancellation_reversals reversal
             JOIN billing_subscription_cancellation_events event
               ON event.workspace_id=reversal.workspace_id
              AND event.id=reversal.cancellation_event_id
             WHERE reversal.workspace_id=$1 AND reversal.billing_subscription_id=$2
             ORDER BY reversal.reversed_at DESC LIMIT 1",
        )
        .bind(workspace_id)
        .bind(subscription.get::<Uuid, _>("id"))
        .fetch_optional(&mut **tx)
        .await
        .map_err(|_| ReverseCancellationError::Database)?;
        if let Some(effective_date) = existing_reversal.flatten() {
            return Ok((subscription, true, effective_date));
        }
        return Err(ReverseCancellationError::NotCancelled);
    }
    let effective_date = subscription
        .get::<Option<chrono::NaiveDate>, _>("cancel_effective_date")
        .ok_or(ReverseCancellationError::Database)?;
    let commercial_today =
        sqlx::query_scalar::<_, chrono::NaiveDate>("SELECT fio_commercial_date()")
            .fetch_one(&mut **tx)
            .await
            .map_err(|_| ReverseCancellationError::Database)?;
    if effective_date <= commercial_today {
        return Err(ReverseCancellationError::Expired);
    }
    let cancellation_event = sqlx::query(
        "SELECT id, status_before_cancellation FROM billing_subscription_cancellation_events
         WHERE workspace_id=$1 AND billing_subscription_id=$2
           AND requested_at=$3 AND requested_by_user_id=$4 AND reason=$5 AND effective_date=$6
         ORDER BY requested_at DESC LIMIT 1",
    )
    .bind(workspace_id)
    .bind(subscription.get::<Uuid, _>("id"))
    .bind(subscription.get::<chrono::DateTime<chrono::Utc>, _>("cancel_requested_at"))
    .bind(subscription.get::<Uuid, _>("cancel_requested_by_user_id"))
    .bind(subscription.get::<String, _>("cancellation_reason"))
    .bind(effective_date)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|_| ReverseCancellationError::Database)?
    .ok_or(ReverseCancellationError::CancellationEventMissing)?;
    let cancellation_event_id = cancellation_event.get::<Uuid, _>("id");
    let status_before_cancellation =
        cancellation_event.get::<String, _>("status_before_cancellation");
    let reversal_inserted = sqlx::query(
        "INSERT INTO billing_subscription_cancellation_reversals
         (workspace_id,id,billing_subscription_id,cancellation_event_id,reversed_by_user_id,reason,confirmation_source)
         VALUES ($1,$2,$3,$4,$5,$6,'test_local_control_plane')
         ON CONFLICT (workspace_id, cancellation_event_id) DO NOTHING
         RETURNING id",
    )
    .bind(workspace_id)
    .bind(Uuid::new_v4())
    .bind(subscription.get::<Uuid, _>("id"))
    .bind(cancellation_event_id)
    .bind(reversed_by_user_id)
    .bind(reason)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|_| ReverseCancellationError::Database)?;
    if reversal_inserted.is_none() {
        return Ok((subscription, true, effective_date));
    }
    let updated = sqlx::query(
        "UPDATE billing_subscriptions
         SET status=$3, cancel_requested_at=NULL, cancel_requested_by_user_id=NULL,
             cancellation_reason=NULL, cancel_effective_date=NULL, updated_at=now()
         WHERE workspace_id=$1 AND id=$2
         RETURNING *, (cancel_effective_date > fio_commercial_date()) AS cancellation_reversal_available",
    )
    .bind(workspace_id)
    .bind(subscription.get::<Uuid, _>("id"))
    .bind(&status_before_cancellation)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|_| ReverseCancellationError::Database)?;
    let Some(updated) = updated else {
        return Err(ReverseCancellationError::Database);
    };
    Ok((updated, false, effective_date))
}

fn reverse_cancellation_error(error: ReverseCancellationError) -> Response {
    match error {
        ReverseCancellationError::NotFound => StatusCode::NOT_FOUND.into_response(),
        ReverseCancellationError::Closed => invitation_error(
            StatusCode::CONFLICT,
            "subscription_closed",
            "assinatura encerrada não admite reversão de cancelamento",
        ),
        ReverseCancellationError::NotCancelled => invitation_error(
            StatusCode::CONFLICT,
            "subscription_not_cancelled",
            "não há cancelamento vigente para reverter",
        ),
        ReverseCancellationError::Expired => invitation_error(
            StatusCode::CONFLICT,
            "cancellation_reversal_expired",
            "o cancelamento só pode ser revertido antes da data efetiva",
        ),
        ReverseCancellationError::CancellationEventMissing => invitation_error(
            StatusCode::CONFLICT,
            "cancellation_event_missing",
            "este cancelamento anterior não possui estado auditado suficiente para reversão",
        ),
        ReverseCancellationError::Database => StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
}

fn cancellation_reversal_json(
    subscription: &sqlx::postgres::PgRow,
    replay: bool,
    effective_date: chrono::NaiveDate,
) -> serde_json::Value {
    serde_json::json!({
        "schema": "fio-billing-cancellation-reversal-v1",
        "subscription": billing_subscription_json(subscription, replay),
        "subscription_status": subscription.get::<String, _>("status"),
        "reversed_cancel_effective_date": effective_date,
        "confirmation_source": "test_local_control_plane",
        "idempotent_replay": replay,
    })
}

pub async fn cancel_billing_subscription(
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
            "somente o dono do espaço pode cancelar a assinatura",
        );
    }
    if sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1), hashtext('commercial-period'))")
        .bind(auth.workspace_id.to_string())
        .execute(&mut *tx)
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let result = cancel_subscription_row(
        &mut tx,
        auth.workspace_id,
        auth.user_id,
        "user_requested_test_mode",
        None,
    )
    .await;
    let (subscription, replay) = match result {
        Ok(result) => result,
        Err(error) => return cancel_subscription_error(error),
    };
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (
        StatusCode::OK,
        Json(billing_subscription_json(&subscription, replay)),
    )
        .into_response()
}

pub async fn reverse_billing_subscription_cancellation(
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
            "somente o dono do espaço pode reverter cancelamento",
        );
    }
    if sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1), hashtext('commercial-period'))")
        .bind(auth.workspace_id.to_string())
        .execute(&mut *tx)
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let result = reverse_cancellation_row(
        &mut tx,
        auth.workspace_id,
        auth.user_id,
        "user_reversal_requested_test_mode",
        None,
    )
    .await;
    let (subscription, replay, effective_date) = match result {
        Ok(result) => result,
        Err(error) => return reverse_cancellation_error(error),
    };
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (
        StatusCode::OK,
        Json(cancellation_reversal_json(
            &subscription,
            replay,
            effective_date,
        )),
    )
        .into_response()
}

fn billing_adjustment_json(row: &sqlx::postgres::PgRow) -> serde_json::Value {
    serde_json::json!({
        "schema": "fio-billing-payment-adjustment-v1",
        "adjustment_kind": row.get::<String, _>("adjustment_kind"),
        "amount_minor": row.get::<i64, _>("amount_minor"),
        "currency": row.get::<String, _>("currency"),
        "period_start": row.get::<chrono::NaiveDate, _>("period_start"),
        "reason": row.get::<String, _>("reason"),
        "created_at": row.get::<chrono::DateTime<chrono::Utc>, _>("created_at").to_rfc3339(),
    })
}

fn billing_portal_periods_json(
    rows: &[sqlx::postgres::PgRow],
    commercial_today: chrono::NaiveDate,
) -> Vec<serde_json::Value> {
    rows.iter()
        .enumerate()
        .map(|(index, row)| {
            let period_start = row.get::<chrono::NaiveDate, _>("period_start");
            let period_end = row.get::<chrono::NaiveDate, _>("period_end");
            let temporal_state = if period_start > commercial_today {
                "scheduled"
            } else if period_end <= commercial_today {
                "expired"
            } else {
                "current"
            };
            serde_json::json!({
                "period_start": period_start,
                "period_end": period_end,
                "temporal_state": temporal_state,
                "access_state": row.get::<String, _>("access_state"),
                "scheduled": period_start > commercial_today,
                "period_kind": if index == 0 { "initial" } else { "renewal" },
            })
        })
        .collect()
}

fn cancellation_event_json(row: &sqlx::postgres::PgRow) -> serde_json::Value {
    serde_json::json!({
        "schema": "fio-billing-cancellation-event-v1",
        "requested_at": row.get::<chrono::DateTime<chrono::Utc>, _>("requested_at").to_rfc3339(),
        "reason": row.get::<String, _>("reason"),
        "effective_date": row.get::<chrono::NaiveDate, _>("effective_date"),
        "status_before_cancellation": row.get::<String, _>("status_before_cancellation"),
        "reversal": row.try_get::<Option<chrono::DateTime<chrono::Utc>>, _>("reversed_at").ok().flatten().map(|reversed_at| serde_json::json!({
            "reversed_at": reversed_at.to_rfc3339(),
            "reason": row.get::<String, _>("reversal_reason"),
            "confirmation_source": row.get::<String, _>("confirmation_source"),
        })),
    })
}

fn billing_portal_json(
    session: &sqlx::postgres::PgRow,
    subscription: Option<&sqlx::postgres::PgRow>,
    periods: &[sqlx::postgres::PgRow],
    closure: Option<&sqlx::postgres::PgRow>,
    adjustments: &[sqlx::postgres::PgRow],
    latest_cancellation: Option<&sqlx::postgres::PgRow>,
    commercial_today: chrono::NaiveDate,
) -> serde_json::Value {
    serde_json::json!({
        "schema": "fio-test-billing-portal-v1",
        "provider": session.get::<String, _>("provider"),
        "provider_portal_session_id": session.get::<String, _>("provider_portal_session_id"),
        "expires_at": session.get::<chrono::DateTime<chrono::Utc>, _>("expires_at"),
        "subscription": subscription.map(|row| serde_json::json!({
            "plan_key": row.get::<String, _>("plan_key"),
            "status": row.get::<String, _>("status"),
            "amount_minor": row.get::<i64, _>("amount_minor"),
            "currency": row.get::<String, _>("currency"),
            "periodicity": row.get::<String, _>("periodicity"),
            "cancel_effective_date": row.get::<Option<chrono::NaiveDate>, _>("cancel_effective_date"),
            "cancellation_reversal_available": row.try_get::<Option<bool>, _>("cancellation_reversal_available").ok().flatten().unwrap_or(false),
            "closure_effective_date": closure.map(|closure_row| closure_row.get::<chrono::NaiveDate, _>("effective_date")),
            "closure_reason": closure.map(|closure_row| closure_row.get::<String, _>("reason")),
        })),
        "payment_adjustments": adjustments.iter().map(billing_adjustment_json).collect::<Vec<_>>(),
        "latest_cancellation": latest_cancellation.map(cancellation_event_json),
        "periods": billing_portal_periods_json(periods, commercial_today),
    })
}

async fn billing_portal_route(state: &AppState, token: &str) -> Result<(Uuid, Uuid), StatusCode> {
    if token.len() != 67 || !token.starts_with("pt_") {
        return Err(StatusCode::NOT_FOUND);
    }
    let token_digest = hex::encode(Sha256::digest(token.as_bytes()));
    let route = sqlx::query(
        "SELECT workspace_id, billing_portal_session_id, expires_at
         FROM billing_portal_token_index
         WHERE provider='test-local' AND token_digest=$1",
    )
    .bind(token_digest)
    .fetch_optional(state.db.pool())
    .await;
    match route {
        Ok(Some(row)) => {
            if row.get::<chrono::DateTime<chrono::Utc>, _>("expires_at") <= chrono::Utc::now() {
                return Err(StatusCode::GONE);
            }
            Ok((
                row.get::<Uuid, _>("workspace_id"),
                row.get::<Uuid, _>("billing_portal_session_id"),
            ))
        }
        Ok(None) => Err(StatusCode::NOT_FOUND),
        Err(_) => Err(StatusCode::SERVICE_UNAVAILABLE),
    }
}

async fn billing_portal_snapshot(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    portal_session_id: Uuid,
) -> Option<serde_json::Value> {
    let session =
        sqlx::query("SELECT * FROM billing_portal_sessions WHERE workspace_id=$1 AND id=$2")
            .bind(workspace_id)
            .bind(portal_session_id)
            .fetch_optional(&mut **tx)
            .await
            .ok()??;
    let billing_customer_id = session.get::<Uuid, _>("billing_customer_id");
    let subscription = sqlx::query(
        "SELECT *, (cancel_effective_date > fio_commercial_date()) AS cancellation_reversal_available
         FROM billing_subscriptions
         WHERE workspace_id=$1 AND billing_customer_id=$2
         ORDER BY created_at DESC LIMIT 1",
    )
    .bind(workspace_id)
    .bind(billing_customer_id)
    .fetch_optional(&mut **tx)
    .await
    .ok()?;
    let periods = if let Some(subscription) = subscription.as_ref() {
        sqlx::query(
            "SELECT period_start, period_end, access_state FROM usage_periods
             WHERE workspace_id=$1 AND provider_subscription_id=$2
             ORDER BY period_start",
        )
        .bind(workspace_id)
        .bind(subscription.get::<String, _>("provider_subscription_id"))
        .fetch_all(&mut **tx)
        .await
        .ok()?
    } else {
        Vec::new()
    };
    let closure = if let Some(subscription) = subscription.as_ref() {
        sqlx::query(
            "SELECT effective_date, reason FROM billing_subscription_closures
             WHERE workspace_id=$1 AND billing_subscription_id=$2",
        )
        .bind(workspace_id)
        .bind(subscription.get::<Uuid, _>("id"))
        .fetch_optional(&mut **tx)
        .await
        .ok()?
    } else {
        None
    };
    let adjustments = if let Some(subscription) = subscription.as_ref() {
        sqlx::query(
            "SELECT adjustment_kind, amount_minor, currency, period_start, reason, created_at
             FROM billing_payment_adjustments
             WHERE workspace_id=$1 AND billing_subscription_id=$2
             ORDER BY created_at DESC LIMIT 12",
        )
        .bind(workspace_id)
        .bind(subscription.get::<Uuid, _>("id"))
        .fetch_all(&mut **tx)
        .await
        .ok()?
    } else {
        Vec::new()
    };
    let latest_cancellation = if let Some(subscription) = subscription.as_ref() {
        sqlx::query(
            "SELECT event.requested_at, event.reason, event.effective_date, event.status_before_cancellation,
                    reversal.reversed_at, reversal.reason AS reversal_reason, reversal.confirmation_source
             FROM billing_subscription_cancellation_events event
             LEFT JOIN billing_subscription_cancellation_reversals reversal
               ON reversal.workspace_id=event.workspace_id
              AND reversal.cancellation_event_id=event.id
             WHERE event.workspace_id=$1 AND event.billing_subscription_id=$2
             ORDER BY event.requested_at DESC LIMIT 1",
        )
        .bind(workspace_id)
        .bind(subscription.get::<Uuid, _>("id"))
        .fetch_optional(&mut **tx)
        .await
        .ok()?
    } else {
        None
    };
    let commercial_today =
        sqlx::query_scalar::<_, chrono::NaiveDate>("SELECT fio_commercial_date()")
            .fetch_one(&mut **tx)
            .await
            .ok()?;
    Some(billing_portal_json(
        &session,
        subscription.as_ref(),
        &periods,
        closure.as_ref(),
        &adjustments,
        latest_cancellation.as_ref(),
        commercial_today,
    ))
}

fn billing_portal_unavailable_response() -> Response {
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "schema": "fio-test-billing-portal-v1",
            "session_state": "expired",
            "subscription": null,
            "periods": [],
        })),
    )
        .into_response()
}

pub async fn read_billing_test_portal(
    State(state): State<AppState>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let Some(token) = params.get("token") else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let (workspace_id, portal_session_id) = match billing_portal_route(&state, token).await {
        Ok(route) => route,
        Err(StatusCode::GONE) => return billing_portal_unavailable_response(),
        Err(status) => return status.into_response(),
    };
    let mut tx = match state.db.pool().begin().await {
        Ok(tx) => tx,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if set_context(&mut tx, workspace_id, Uuid::nil())
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let revoked = sqlx::query_scalar::<_, bool>(
        "SELECT revoked_at IS NOT NULL FROM billing_portal_sessions WHERE workspace_id=$1 AND id=$2",
    )
    .bind(workspace_id)
    .bind(portal_session_id)
    .fetch_optional(&mut *tx)
    .await;
    match revoked {
        Ok(Some(true)) => return billing_portal_unavailable_response(),
        Ok(Some(false)) => {}
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
    let Some(body) = billing_portal_snapshot(&mut tx, workspace_id, portal_session_id).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (StatusCode::OK, Json(body)).into_response()
}

#[derive(Debug, Deserialize)]
pub struct BillingPortalCancelRequest {
    pub token: String,
}

pub async fn cancel_billing_test_portal(
    State(state): State<AppState>,
    Json(payload): Json<BillingPortalCancelRequest>,
) -> Response {
    let (workspace_id, portal_session_id) = match billing_portal_route(&state, &payload.token).await
    {
        Ok(route) => route,
        Err(status) => return status.into_response(),
    };
    let mut tx = match state.db.pool().begin().await {
        Ok(tx) => tx,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if set_context(&mut tx, workspace_id, Uuid::nil())
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1), hashtext('commercial-period'))")
        .bind(workspace_id.to_string())
        .execute(&mut *tx)
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let session = sqlx::query(
        "SELECT billing_customer_id, revoked_at, created_by_user_id FROM billing_portal_sessions WHERE workspace_id=$1 AND id=$2 FOR UPDATE",
    )
    .bind(workspace_id)
    .bind(portal_session_id)
    .fetch_optional(&mut *tx)
    .await;
    let session = match session {
        Ok(row) => row,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let Some(session) = session else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if session
        .get::<Option<chrono::DateTime<chrono::Utc>>, _>("revoked_at")
        .is_some()
    {
        return StatusCode::GONE.into_response();
    }
    let result = cancel_subscription_row(
        &mut tx,
        workspace_id,
        session.get::<Uuid, _>("created_by_user_id"),
        "portal_user_requested_test_mode",
        Some(session.get::<Uuid, _>("billing_customer_id")),
    )
    .await;
    let (subscription, replay) = match result {
        Ok(result) => result,
        Err(error) => return cancel_subscription_error(error),
    };
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (
        StatusCode::OK,
        Json(billing_subscription_json(&subscription, replay)),
    )
        .into_response()
}

pub async fn reverse_billing_test_portal_cancellation(
    State(state): State<AppState>,
    Json(payload): Json<BillingPortalCancelRequest>,
) -> Response {
    let (workspace_id, portal_session_id) = match billing_portal_route(&state, &payload.token).await
    {
        Ok(route) => route,
        Err(status) => return status.into_response(),
    };
    let mut tx = match state.db.pool().begin().await {
        Ok(tx) => tx,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if set_context(&mut tx, workspace_id, Uuid::nil())
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1), hashtext('commercial-period'))")
        .bind(workspace_id.to_string())
        .execute(&mut *tx)
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let session = sqlx::query(
        "SELECT billing_customer_id, revoked_at, created_by_user_id FROM billing_portal_sessions WHERE workspace_id=$1 AND id=$2 FOR UPDATE",
    )
    .bind(workspace_id)
    .bind(portal_session_id)
    .fetch_optional(&mut *tx)
    .await;
    let session = match session {
        Ok(row) => row,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let Some(session) = session else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if session
        .get::<Option<chrono::DateTime<chrono::Utc>>, _>("revoked_at")
        .is_some()
    {
        return StatusCode::GONE.into_response();
    }
    let result = reverse_cancellation_row(
        &mut tx,
        workspace_id,
        session.get::<Uuid, _>("created_by_user_id"),
        "portal_user_reversal_requested_test_mode",
        Some(session.get::<Uuid, _>("billing_customer_id")),
    )
    .await;
    let (subscription, replay, effective_date) = match result {
        Ok(result) => result,
        Err(error) => return reverse_cancellation_error(error),
    };
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (
        StatusCode::OK,
        Json(cancellation_reversal_json(
            &subscription,
            replay,
            effective_date,
        )),
    )
        .into_response()
}

pub async fn revoke_billing_portal_sessions(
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
            "somente o dono do espaço pode revogar portais de cobrança",
        );
    }
    let revoked = sqlx::query(
        "UPDATE billing_portal_sessions SET revoked_at=now()
         WHERE workspace_id=$1 AND provider='test-local' AND revoked_at IS NULL AND expires_at > now()",
    )
    .bind(auth.workspace_id)
    .execute(&mut *tx)
    .await;
    let revoked_count = match revoked {
        Ok(result) => result.rows_affected(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "schema": "fio-billing-portal-revoke-v1",
            "revoked_count": revoked_count,
        })),
    )
        .into_response()
}

pub async fn create_billing_portal_session(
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
            "somente o dono do espaço pode abrir portal de cobrança",
        );
    }
    let customer = sqlx::query(
        "SELECT * FROM billing_customers WHERE workspace_id=$1 AND provider='test-local'",
    )
    .bind(auth.workspace_id)
    .fetch_optional(&mut *tx)
    .await;
    let customer = match customer {
        Ok(row) => row,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let Some(customer) = customer else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if customer.get::<Uuid, _>("created_by_user_id") != auth.user_id {
        return invitation_error(
            StatusCode::CONFLICT,
            "billing_payer_not_workspace_owner",
            "o cliente de cobrança não pertence ao dono pagador deste espaço",
        );
    }
    let portal_id = Uuid::new_v4();
    let provider_portal_session_id = format!("bps_test_{}", Uuid::new_v4().simple());
    let token = format!("pt_{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let token_digest = hex::encode(Sha256::digest(token.as_bytes()));
    let inserted = sqlx::query(
        "INSERT INTO billing_portal_sessions
         (workspace_id,id,billing_customer_id,provider,provider_portal_session_id,expires_at,created_by_user_id)
         VALUES ($1,$2,$3,'test-local',$4,now() + interval '20 minutes',$5)
         RETURNING *",
    )
    .bind(auth.workspace_id)
    .bind(portal_id)
    .bind(customer.get::<Uuid, _>("id"))
    .bind(&provider_portal_session_id)
    .bind(auth.user_id)
    .fetch_optional(&mut *tx)
    .await;
    let session = match inserted {
        Ok(Some(row)) => row,
        Ok(None) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let indexed = sqlx::query(
        "INSERT INTO billing_portal_token_index
         (provider,token_digest,workspace_id,billing_portal_session_id,expires_at)
         VALUES ('test-local',$1,$2,$3,$4)",
    )
    .bind(&token_digest)
    .bind(auth.workspace_id)
    .bind(portal_id)
    .bind(session.get::<chrono::DateTime<chrono::Utc>, _>("expires_at"))
    .execute(&mut *tx)
    .await;
    if indexed.is_err() || tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (
        StatusCode::CREATED,
        Json(serde_json::json!({
            "schema": "fio-billing-portal-session-create-v1",
            "provider": "test-local",
            "provider_portal_session_id": provider_portal_session_id,
            "expires_at": session.get::<chrono::DateTime<chrono::Utc>, _>("expires_at"),
            "portal_path": format!("/?portal_token={token}"),
        })),
    )
        .into_response()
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
        let body = billing_customer_json(
            &existing,
            true,
            Some(existing.get::<Uuid, _>("created_by_user_id") == auth.user_id),
        );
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
    let body = billing_customer_json(
        &row,
        replay,
        Some(row.get::<Uuid, _>("created_by_user_id") == auth.user_id),
    );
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
        "SELECT up.*, (up.period_start > min(up.period_start) OVER (PARTITION BY up.provider_subscription_id)) AS renewal_period,
                fio_billing_closure_active(up.workspace_id, up.provider_subscription_id) AS closure_effective,
                period_closure.effective_date AS period_closure_effective_date
         FROM usage_periods up
         LEFT JOIN billing_subscriptions period_subscription
           ON period_subscription.workspace_id = up.workspace_id
          AND period_subscription.provider_subscription_id = up.provider_subscription_id
         LEFT JOIN billing_subscription_closures period_closure
           ON period_closure.workspace_id = period_subscription.workspace_id
          AND period_closure.billing_subscription_id = period_subscription.id
         WHERE up.workspace_id = $1 ORDER BY up.period_start DESC LIMIT 24",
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
    let today = match sqlx::query_scalar::<_, chrono::NaiveDate>("SELECT fio_commercial_date()")
        .fetch_one(&mut *tx)
        .await
    {
        Ok(today) => today,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    for row in rows {
        let period_start = row.get::<chrono::NaiveDate, _>("period_start");
        let (used, reserved, external_reserved) = match totals_for_period(
            &mut tx,
            auth.workspace_id,
            period_start,
            &row.get::<String, _>("provider_subscription_id"),
        )
        .await
        {
            Ok(totals) => totals,
            Err(status) => return status.into_response(),
        };
        let item = period_json(&row, used, reserved, external_reserved, today);
        let period_end = row.get::<chrono::NaiveDate, _>("period_end");
        if current.is_none()
            && period_start <= today
            && period_end > today
            && row.get::<String, _>("access_state") != "cancelled"
            && !row.get::<bool, _>("closure_effective")
        {
            current = Some(item.clone());
        }
        history.push(item);
    }
    let catalog_rows = match sqlx::query(
        "SELECT catalog.*, price.amount_minor AS price_amount_minor, price.currency AS price_currency
         FROM plan_catalog_versions catalog
         LEFT JOIN billing_test_prices price ON price.provider_price_id = catalog.provider_price_id AND price.active
         WHERE catalog.lifecycle_status <> 'draft' ORDER BY catalog.plan_key, catalog.version DESC",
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
    let workspace_owner_id =
        match sqlx::query_scalar::<_, Uuid>("SELECT owner_user_id FROM workspaces WHERE id = $1")
            .bind(auth.workspace_id)
            .fetch_optional(&mut *tx)
            .await
        {
            Ok(Some(owner_user_id)) => owner_user_id,
            _ => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
    let billing_customer_created_by_workspace_owner = billing_customer
        .as_ref()
        .map(|row| row.get::<Uuid, _>("created_by_user_id") == workspace_owner_id);
    let expired = sqlx::query(
        "UPDATE checkout_sessions SET status='expired', updated_at=now()
         WHERE workspace_id=$1 AND status IN ('created','returned') AND expires_at <= now()",
    )
    .bind(auth.workspace_id)
    .execute(&mut *tx)
    .await;
    if expired.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let latest_checkout = match sqlx::query(
        "SELECT * FROM checkout_sessions WHERE workspace_id = $1 ORDER BY created_at DESC LIMIT 1",
    )
    .bind(auth.workspace_id)
    .fetch_optional(&mut *tx)
    .await
    {
        Ok(row) => row,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let billing_subscription = match sqlx::query(
        "SELECT *, (cancel_effective_date > fio_commercial_date()) AS cancellation_reversal_available
         FROM billing_subscriptions WHERE workspace_id = $1 ORDER BY created_at DESC LIMIT 1",
    )
    .bind(auth.workspace_id)
    .fetch_optional(&mut *tx)
    .await
    {
        Ok(row) => row,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let billing_closure = if let Some(subscription) = billing_subscription.as_ref() {
        match sqlx::query(
            "SELECT effective_date, reason FROM billing_subscription_closures
             WHERE workspace_id=$1 AND billing_subscription_id=$2",
        )
        .bind(auth.workspace_id)
        .bind(subscription.get::<Uuid, _>("id"))
        .fetch_optional(&mut *tx)
        .await
        {
            Ok(row) => row,
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        }
    } else {
        None
    };
    let billing_adjustments = if let Some(subscription) = billing_subscription.as_ref() {
        match sqlx::query(
            "SELECT adjustment_kind, amount_minor, currency, period_start, reason, created_at
             FROM billing_payment_adjustments
             WHERE workspace_id=$1 AND billing_subscription_id=$2
             ORDER BY created_at DESC LIMIT 12",
        )
        .bind(auth.workspace_id)
        .bind(subscription.get::<Uuid, _>("id"))
        .fetch_all(&mut *tx)
        .await
        {
            Ok(rows) => rows,
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        }
    } else {
        Vec::new()
    };
    let latest_cancellation = if let Some(subscription) = billing_subscription.as_ref() {
        match sqlx::query(
            "SELECT event.requested_at, event.reason, event.effective_date, event.status_before_cancellation,
                    reversal.reversed_at, reversal.reason AS reversal_reason, reversal.confirmation_source
             FROM billing_subscription_cancellation_events event
             LEFT JOIN billing_subscription_cancellation_reversals reversal
               ON reversal.workspace_id=event.workspace_id
              AND reversal.cancellation_event_id=event.id
             WHERE event.workspace_id=$1 AND event.billing_subscription_id=$2
             ORDER BY event.requested_at DESC LIMIT 1",
        )
        .bind(auth.workspace_id)
        .bind(subscription.get::<Uuid, _>("id"))
        .fetch_optional(&mut *tx)
        .await
        {
            Ok(row) => row,
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        }
    } else {
        None
    };
    let mut reactivation_required = false;
    let mut reactivation_reason = serde_json::Value::Null;
    let mut active_reactivation_consent = None;
    if let Some(subscription) = billing_subscription.as_ref() {
        let commercial_today =
            match sqlx::query_scalar::<_, chrono::NaiveDate>("SELECT fio_commercial_date()")
                .fetch_one(&mut *tx)
                .await
            {
                Ok(today) => today,
                Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
            };
        let subscription_status = subscription.get::<String, _>("status");
        let closure_effective_date = match billing_closure_effective_date(
            &mut tx,
            auth.workspace_id,
            subscription.get::<Uuid, _>("id"),
        )
        .await
        {
            Ok(value) => value,
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
        reactivation_required = reactivation_required_for_subscription(
            &subscription_status,
            subscription.get::<Option<chrono::NaiveDate>, _>("cancel_effective_date"),
            closure_effective_date,
            commercial_today,
        );
        if reactivation_required {
            reactivation_reason = serde_json::json!(if subscription_status == "closed" {
                "closed_subscription"
            } else {
                "cancelled_subscription_after_effective_date"
            });
            active_reactivation_consent = match sqlx::query(
                "SELECT * FROM billing_reactivation_consents
                 WHERE workspace_id=$1 AND prior_billing_subscription_id=$2 AND consented_by_user_id=$3
                   AND consumed_at IS NULL AND expires_at > now()
                 ORDER BY created_at DESC LIMIT 1",
            )
            .bind(auth.workspace_id)
            .bind(subscription.get::<Uuid, _>("id"))
            .bind(auth.user_id)
            .fetch_optional(&mut *tx)
            .await
            {
                Ok(row) => row,
                Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
            };
        }
    }
    let latest_plan_change = match sqlx::query(
        "SELECT * FROM billing_subscription_plan_changes
         WHERE workspace_id = $1
         ORDER BY CASE status WHEN 'scheduled' THEN 0 WHEN 'applied' THEN 1 ELSE 2 END, created_at DESC
         LIMIT 1",
    )
    .bind(auth.workspace_id)
    .fetch_optional(&mut *tx)
    .await
    {
        Ok(row) => row,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let preview_access = match preview_access_state_tx(&mut tx, auth.workspace_id).await {
        Ok(state) => state,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let retention_policy = match retention_policy_tx(&mut tx, auth.workspace_id).await {
        Ok(policy) => policy,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let catalog = catalog_rows.iter().map(catalog_json).collect::<Vec<_>>();
    let mut billing_subscription_body = billing_subscription
        .as_ref()
        .map(|row| billing_subscription_json(row, false));
    if let (Some(body), Some(closure)) =
        (billing_subscription_body.as_mut(), billing_closure.as_ref())
    {
        if let Some(object) = body.as_object_mut() {
            object.insert(
                "closure_effective_date".into(),
                serde_json::json!(closure.get::<chrono::NaiveDate, _>("effective_date")),
            );
            object.insert(
                "closure_reason".into(),
                serde_json::json!(closure.get::<String, _>("reason")),
            );
        }
    }
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "schema": "fio-account-plan-v1",
            "current": current,
            "history": history,
            "catalog": catalog,
            "billing_customer": billing_customer.as_ref().map(|row| billing_customer_json(row, false, billing_customer_created_by_workspace_owner)),
            "commercial_roles": commercial_roles_json(billing_customer_created_by_workspace_owner),
            "billing_subscription": billing_subscription_body,
            "payment_adjustments": billing_adjustments.iter().map(billing_adjustment_json).collect::<Vec<_>>(),
            "latest_plan_change": latest_plan_change.as_ref().map(|row| billing_plan_change_json(row, false)),
            "latest_cancellation": latest_cancellation.as_ref().map(cancellation_event_json),
            "reactivation": {
                "schema": "fio-reactivation-consent-state-v1",
                "required": reactivation_required,
                "reason": reactivation_reason,
                "consent_version": REACTIVATION_CONSENT_VERSION,
                "notice": REACTIVATION_CONSENT_NOTICE,
                "active_consent": active_reactivation_consent.as_ref().map(|row| reactivation_consent_json(row, false)),
            },
            "latest_checkout": latest_checkout.as_ref().map(|row| checkout_session_json(row, false)),
            "preview_access": preview_access,
            "retention_policy": retention_policy,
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
