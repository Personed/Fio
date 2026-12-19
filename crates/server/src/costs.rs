use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use fio_adapters::plan_entitlements::check_plan_execution_state;
use serde::Deserialize;
use sqlx::{Postgres, Row, Transaction};
use uuid::Uuid;

use crate::AppState;
use chrono::Datelike;

use crate::auth::{AuthenticatedSession, authenticate, set_context, valid_csrf};

const OPERATION_KINDS: &[&str] = &[
    "transcription",
    "paid_review",
    "microvm",
    "media",
    "message",
    "model",
    "other",
];

#[derive(Deserialize)]
pub struct ReserveCostRequest {
    operation_kind: String,
    operation_key: String,
    worst_case_amount: i64,
    currency: String,
    covered_externally: Option<bool>,
    reason: Option<String>,
}

#[derive(Deserialize)]
pub struct SettleCostRequest {
    receipt_key: String,
    actual_amount: i64,
    currency: String,
    reason: Option<String>,
}

#[derive(Deserialize)]
pub struct ReasonRequest {
    reason: Option<String>,
}

fn error(status: StatusCode, code: &str, message: &str) -> Response {
    (
        status,
        Json(serde_json::json!({"error": code, "message": message})),
    )
        .into_response()
}

pub(crate) fn valid_currency(currency: &str) -> bool {
    currency.len() == 3 && currency.bytes().all(|byte| byte.is_ascii_uppercase())
}

pub(crate) async fn begin_cost_tx<'a>(
    state: &'a AppState,
    auth: &AuthenticatedSession,
) -> Result<Transaction<'a, Postgres>, StatusCode> {
    let mut tx: Transaction<'_, Postgres> = state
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

pub(crate) async fn lock_current_period(
    tx: &mut Transaction<'_, Postgres>,
    workspace_id: Uuid,
    _default_limit: i64,
) -> Result<(chrono::NaiveDate, i64, String, String), StatusCode> {
    let row = sqlx::query(
        "SELECT period_start, limit_amount, currency, provider_subscription_id
         FROM usage_periods
         WHERE workspace_id = $1
           AND period_start <= fio_commercial_date()
           AND period_end > fio_commercial_date()
           AND access_state <> 'cancelled'
           AND NOT fio_billing_closure_active(workspace_id, provider_subscription_id)
         ORDER BY period_start DESC
         LIMIT 1
         FOR UPDATE",
    )
    .bind(workspace_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
    .ok_or(StatusCode::FORBIDDEN)?;
    Ok((
        row.get("period_start"),
        row.get("limit_amount"),
        row.get("currency"),
        row.get("provider_subscription_id"),
    ))
}

pub(crate) async fn totals_for_period(
    tx: &mut Transaction<'_, Postgres>,
    workspace_id: Uuid,
    period_start: chrono::NaiveDate,
    provider_subscription_id: &str,
) -> Result<(i64, i64, i64), StatusCode> {
    let row = sqlx::query(
        "SELECT
           COALESCE(sum(CASE WHEN entry_kind = 'debit' THEN amount ELSE -amount END), 0)::bigint AS used,
           COALESCE((
             SELECT sum(worst_case_amount) FROM cost_reservations
             WHERE workspace_id = $1 AND period_start = $2 AND provider_subscription_id = $3
               AND state IN ('reserved', 'uncertain') AND NOT covered_externally
           ), 0)::bigint AS reserved,
           COALESCE((
             SELECT sum(worst_case_amount) FROM cost_reservations
             WHERE workspace_id = $1 AND period_start = $2 AND provider_subscription_id = $3
               AND state IN ('reserved', 'uncertain') AND covered_externally
           ), 0)::bigint AS external_reserved
         FROM usage_entries
         WHERE workspace_id = $1 AND period_start = $2 AND provider_subscription_id = $3",
    )
    .bind(workspace_id)
    .bind(period_start)
    .bind(provider_subscription_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    Ok((
        row.get("used"),
        row.get("reserved"),
        row.get("external_reserved"),
    ))
}

pub(crate) async fn totals_for_goal(
    tx: &mut Transaction<'_, Postgres>,
    workspace_id: Uuid,
    goal_id: Uuid,
) -> Result<(i64, i64), StatusCode> {
    let row = sqlx::query(
        "SELECT
           COALESCE((
             SELECT sum(CASE WHEN entry_kind = 'debit' THEN amount ELSE -amount END)
             FROM usage_entries WHERE workspace_id = $1 AND goal_id = $2
           ), 0)::bigint AS used,
           COALESCE((
             SELECT sum(worst_case_amount) FROM cost_reservations
             WHERE workspace_id = $1 AND goal_id = $2 AND state IN ('reserved', 'uncertain')
               AND NOT covered_externally
           ), 0)::bigint AS reserved",
    )
    .bind(workspace_id)
    .bind(goal_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    Ok((row.get("used"), row.get("reserved")))
}

fn reservation_json(row: &sqlx::postgres::PgRow) -> serde_json::Value {
    serde_json::json!({
        "id": row.get::<Uuid, _>("id"),
        "goal_id": row.get::<Uuid, _>("goal_id"),
        "operation_kind": row.get::<String, _>("operation_kind"),
        "operation_key": row.get::<String, _>("operation_key"),
        "worst_case_amount": row.get::<i64, _>("worst_case_amount"),
        "currency": row.get::<String, _>("currency"),
        "state": row.get::<String, _>("state"),
        "covered_externally": row.get::<bool, _>("covered_externally"),
        "reason": row.get::<String, _>("reason"),
    })
}

pub async fn reserve_cost(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(goal_id): Path<Uuid>,
    Json(request): Json<ReserveCostRequest>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if request.operation_kind == "model" {
        return error(
            StatusCode::CONFLICT,
            "system_managed_reservation",
            "reservas de modelo são criadas somente pelo fluxo autorizado de inferência",
        );
    }
    if !OPERATION_KINDS.contains(&request.operation_kind.as_str())
        || request.operation_key.trim().is_empty()
        || request.worst_case_amount <= 0
        || !valid_currency(&request.currency)
    {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_cost",
            "tipo, chave, valor calculável positivo e moeda ISO são obrigatórios",
        );
    }
    let mut tx = match begin_cost_tx(&state, &auth).await {
        Ok(tx) => tx,
        Err(status) => return status.into_response(),
    };
    match check_plan_execution_state(&mut tx, auth.workspace_id).await {
        Ok(Ok(_)) => {}
        Ok(Err(reason)) => {
            return error(StatusCode::FORBIDDEN, "plan_not_entitled", &reason);
        }
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
    let (period_start, workspace_limit, workspace_currency, provider_subscription_id) =
        match lock_current_period(
            &mut tx,
            auth.workspace_id,
            state.default_workspace_cost_limit,
        )
        .await
        {
            Ok(period) => period,
            Err(status) => return status.into_response(),
        };
    if request.currency != workspace_currency {
        return error(
            StatusCode::CONFLICT,
            "currency_mismatch",
            "a moeda da operação diverge do período do espaço",
        );
    }
    let goal = sqlx::query(
        "SELECT id, state, budget_amount, budget_currency FROM goals
         WHERE workspace_id = $1 AND id = $2 FOR UPDATE",
    )
    .bind(auth.workspace_id)
    .bind(goal_id)
    .fetch_optional(&mut *tx)
    .await;
    let Ok(Some(goal)) = goal else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let goal_state: String = goal.get("state");
    if ["paused", "cancelled", "succeeded", "failed"].contains(&goal_state.as_str()) {
        return error(
            StatusCode::CONFLICT,
            "goal_not_spendable",
            "o objetivo não admite nova despesa; consulta e cancelamento continuam disponíveis",
        );
    }
    if request.currency != goal.get::<String, _>("budget_currency").trim() {
        return error(
            StatusCode::CONFLICT,
            "currency_mismatch",
            "a moeda da operação diverge do objetivo",
        );
    }

    let existing = sqlx::query(
        "SELECT * FROM cost_reservations
         WHERE workspace_id = $1 AND operation_kind = $2 AND operation_key = $3",
    )
    .bind(auth.workspace_id)
    .bind(&request.operation_kind)
    .bind(&request.operation_key)
    .fetch_optional(&mut *tx)
    .await;
    let existing = match existing {
        Ok(existing) => existing,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if let Some(existing) = existing {
        let same = existing.get::<Uuid, _>("goal_id") == goal_id
            && existing.get::<i64, _>("worst_case_amount") == request.worst_case_amount
            && existing.get::<String, _>("currency") == request.currency
            && existing.get::<bool, _>("covered_externally")
                == request.covered_externally.unwrap_or(false);
        if !same {
            return error(
                StatusCode::CONFLICT,
                "operation_conflict",
                "a chave da operação já foi usada com outro custo ou destino",
            );
        }
        let response = reservation_json(&existing);
        let _ = tx.commit().await;
        return (StatusCode::OK, Json(response)).into_response();
    }

    let covered = request.covered_externally.unwrap_or(false);
    if !covered {
        let (workspace_used, workspace_reserved, _) = match totals_for_period(
            &mut tx,
            auth.workspace_id,
            period_start,
            &provider_subscription_id,
        )
        .await
        {
            Ok(totals) => totals,
            Err(status) => return status.into_response(),
        };
        if workspace_used + workspace_reserved + request.worst_case_amount > workspace_limit {
            return error(
                StatusCode::CONFLICT,
                "insufficient_workspace_limit",
                "saldo do período insuficiente; novas despesas ficam pausadas, sem impedir consulta ou cancelamento",
            );
        }
        let (goal_used, goal_reserved) =
            match totals_for_goal(&mut tx, auth.workspace_id, goal_id).await {
                Ok(totals) => totals,
                Err(status) => return status.into_response(),
            };
        let goal_budget: i64 = goal.get("budget_amount");
        if goal_used + goal_reserved + request.worst_case_amount > goal_budget {
            return error(
                StatusCode::CONFLICT,
                "insufficient_goal_budget",
                "teto do objetivo insuficiente para o pior caso autorizado",
            );
        }
    }

    let id = Uuid::new_v4();
    let inserted = sqlx::query(
        "INSERT INTO cost_reservations (
           workspace_id, id, goal_id, period_start, provider_subscription_id, operation_kind, operation_key,
           worst_case_amount, currency, state, covered_externally, reason, created_by_user_id
         ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,'reserved',$10,$11,$12)
         ON CONFLICT (workspace_id, operation_kind, operation_key) DO NOTHING
         RETURNING *",
    )
    .bind(auth.workspace_id)
    .bind(id)
    .bind(goal_id)
    .bind(period_start)
    .bind(&provider_subscription_id)
    .bind(&request.operation_kind)
    .bind(&request.operation_key)
    .bind(request.worst_case_amount)
    .bind(&request.currency)
    .bind(covered)
    .bind(request.reason.unwrap_or_default())
    .bind(auth.user_id)
    .fetch_optional(&mut *tx)
    .await;
    let row = match inserted {
        Ok(Some(row)) => row,
        Ok(None) => {
            let existing = sqlx::query(
                "SELECT * FROM cost_reservations
                 WHERE workspace_id = $1 AND operation_kind = $2 AND operation_key = $3",
            )
            .bind(auth.workspace_id)
            .bind(&request.operation_kind)
            .bind(&request.operation_key)
            .fetch_one(&mut *tx)
            .await;
            let Ok(existing) = existing else {
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            };
            let same = existing.get::<Uuid, _>("goal_id") == goal_id
                && existing.get::<i64, _>("worst_case_amount") == request.worst_case_amount
                && existing.get::<String, _>("currency") == request.currency
                && existing.get::<bool, _>("covered_externally") == covered;
            if !same {
                return error(
                    StatusCode::CONFLICT,
                    "operation_conflict",
                    "a chave da operação já foi usada com outro custo ou destino",
                );
            }
            let response = reservation_json(&existing);
            let _ = tx.commit().await;
            return (StatusCode::OK, Json(response)).into_response();
        }
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let response = reservation_json(&row);
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (StatusCode::CREATED, Json(response)).into_response()
}

async fn lock_period_at(
    tx: &mut Transaction<'_, Postgres>,
    workspace_id: Uuid,
    period_start: chrono::NaiveDate,
    provider_subscription_id: &str,
) -> Result<(), StatusCode> {
    let locked = sqlx::query(
        "SELECT 1 AS found FROM usage_periods
         WHERE workspace_id = $1 AND period_start = $2 AND provider_subscription_id = $3 FOR UPDATE",
    )
    .bind(workspace_id)
    .bind(period_start)
    .bind(provider_subscription_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    if locked.is_none() {
        return Err(StatusCode::NOT_FOUND);
    }
    Ok(())
}

fn entry_json(row: &sqlx::postgres::PgRow) -> serde_json::Value {
    serde_json::json!({
        "id": row.get::<Uuid, _>("id"),
        "reservation_id": row.get::<Uuid, _>("reservation_id"),
        "goal_id": row.get::<Uuid, _>("goal_id"),
        "receipt_key": row.get::<String, _>("receipt_key"),
        "entry_kind": row.get::<String, _>("entry_kind"),
        "amount": row.get::<i64, _>("amount"),
        "external_amount": row.get::<i64, _>("external_amount"),
        "currency": row.get::<String, _>("currency"),
        "reason": row.get::<String, _>("reason"),
    })
}

pub async fn settle_cost(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(reservation_id): Path<Uuid>,
    Json(request): Json<SettleCostRequest>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if request.receipt_key.trim().is_empty()
        || request.actual_amount <= 0
        || !valid_currency(&request.currency)
    {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_receipt",
            "recibo, valor positivo e moeda ISO são obrigatórios",
        );
    }
    let mut tx = match begin_cost_tx(&state, &auth).await {
        Ok(tx) => tx,
        Err(status) => return status.into_response(),
    };
    let receipt =
        sqlx::query("SELECT * FROM usage_entries WHERE workspace_id = $1 AND receipt_key = $2")
            .bind(auth.workspace_id)
            .bind(&request.receipt_key)
            .fetch_optional(&mut *tx)
            .await;
    let receipt = match receipt {
        Ok(receipt) => receipt,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if let Some(receipt_row) = receipt {
        let same = receipt_row.get::<Uuid, _>("reservation_id") == reservation_id
            && receipt_row.get::<i64, _>("amount") + receipt_row.get::<i64, _>("external_amount")
                == request.actual_amount
            && receipt_row.get::<String, _>("currency") == request.currency;
        if !same {
            return error(
                StatusCode::CONFLICT,
                "receipt_conflict",
                "o recibo já foi usado com outro valor ou reserva",
            );
        }
        let response = entry_json(&receipt_row);
        let _ = tx.commit().await;
        return (StatusCode::OK, Json(response)).into_response();
    }

    let initial = sqlx::query(
        "SELECT goal_id, period_start, provider_subscription_id FROM cost_reservations WHERE workspace_id = $1 AND id = $2",
    )
    .bind(auth.workspace_id)
    .bind(reservation_id)
    .fetch_optional(&mut *tx)
    .await;
    let Ok(Some(initial)) = initial else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let goal_id: Uuid = initial.get("goal_id");
    let period_start: chrono::NaiveDate = initial.get("period_start");
    if lock_period_at(
        &mut tx,
        auth.workspace_id,
        period_start,
        &initial.get::<String, _>("provider_subscription_id"),
    )
    .await
    .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let goal_locked =
        sqlx::query("SELECT 1 AS found FROM goals WHERE workspace_id = $1 AND id = $2 FOR UPDATE")
            .bind(auth.workspace_id)
            .bind(goal_id)
            .fetch_optional(&mut *tx)
            .await;
    if goal_locked.ok().flatten().is_none() {
        return StatusCode::NOT_FOUND.into_response();
    }
    let reservation = sqlx::query(
        "SELECT * FROM cost_reservations WHERE workspace_id = $1 AND id = $2 FOR UPDATE",
    )
    .bind(auth.workspace_id)
    .bind(reservation_id)
    .fetch_optional(&mut *tx)
    .await;
    let reservation = match reservation {
        Ok(Some(row)) => row,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let committed_receipt =
        sqlx::query("SELECT * FROM usage_entries WHERE workspace_id = $1 AND receipt_key = $2")
            .bind(auth.workspace_id)
            .bind(&request.receipt_key)
            .fetch_optional(&mut *tx)
            .await;
    let committed_receipt = match committed_receipt {
        Ok(receipt) => receipt,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if let Some(receipt_row) = committed_receipt {
        let same = receipt_row.get::<Uuid, _>("reservation_id") == reservation_id
            && receipt_row.get::<i64, _>("amount") + receipt_row.get::<i64, _>("external_amount")
                == request.actual_amount
            && receipt_row.get::<String, _>("currency") == request.currency;
        if !same {
            return error(
                StatusCode::CONFLICT,
                "receipt_conflict",
                "o recibo já foi usado com outro valor ou reserva",
            );
        }
        let response = entry_json(&receipt_row);
        let _ = tx.commit().await;
        return (StatusCode::OK, Json(response)).into_response();
    }

    if reservation.get::<String, _>("operation_kind") == "model" {
        return error(
            StatusCode::CONFLICT,
            "system_managed_reservation",
            "reservas de modelo são reconciliadas somente pelo orquestrador",
        );
    }
    let reservation_state: String = reservation.get("state");
    if !["reserved", "uncertain"].contains(&reservation_state.as_str()) {
        return error(
            StatusCode::CONFLICT,
            "reservation_closed",
            "a reserva já foi liquidada ou liberada",
        );
    }
    if request.currency != reservation.get::<String, _>("currency") {
        return error(
            StatusCode::CONFLICT,
            "currency_mismatch",
            "a moeda do recibo diverge da reserva",
        );
    }
    let worst_case: i64 = reservation.get("worst_case_amount");
    if request.actual_amount > worst_case {
        return error(
            StatusCode::CONFLICT,
            "cost_above_reservation",
            "o uso reportado excede o pior caso reservado e exige nova autorização",
        );
    }
    let covered: bool = reservation.get("covered_externally");
    let internal_amount = if covered { 0 } else { request.actual_amount };
    let external_amount = if covered { request.actual_amount } else { 0 };
    let inserted = sqlx::query(
        "INSERT INTO usage_entries (
           workspace_id, id, reservation_id, goal_id, period_start, provider_subscription_id, receipt_key,
           entry_kind, amount, external_amount, currency, reason
         ) VALUES ($1,$2,$3,$4,$5,$6,$7,'debit',$8,$9,$10,$11)
         ON CONFLICT (workspace_id, receipt_key) DO NOTHING
         RETURNING *",
    )
    .bind(auth.workspace_id)
    .bind(Uuid::new_v4())
    .bind(reservation_id)
    .bind(goal_id)
    .bind(period_start)
    .bind(reservation.get::<String, _>("provider_subscription_id"))
    .bind(&request.receipt_key)
    .bind(internal_amount)
    .bind(external_amount)
    .bind(&request.currency)
    .bind(request.reason.unwrap_or_default())
    .fetch_optional(&mut *tx)
    .await;
    let entry = match inserted {
        Ok(Some(entry)) => entry,
        Ok(None) => {
            let existing = sqlx::query(
                "SELECT * FROM usage_entries WHERE workspace_id = $1 AND receipt_key = $2",
            )
            .bind(auth.workspace_id)
            .bind(&request.receipt_key)
            .fetch_one(&mut *tx)
            .await;
            let Ok(existing) = existing else {
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            };
            let same = existing.get::<Uuid, _>("reservation_id") == reservation_id
                && existing.get::<i64, _>("amount") + existing.get::<i64, _>("external_amount")
                    == request.actual_amount
                && existing.get::<String, _>("currency") == request.currency;
            if !same {
                return error(
                    StatusCode::CONFLICT,
                    "receipt_conflict",
                    "o recibo já foi usado com outro valor ou reserva",
                );
            }
            let response = entry_json(&existing);
            let _ = tx.commit().await;
            return (StatusCode::OK, Json(response)).into_response();
        }
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let updated = sqlx::query(
        "UPDATE cost_reservations SET state = 'settled', updated_at = now()
         WHERE workspace_id = $1 AND id = $2 AND state IN ('reserved', 'uncertain')",
    )
    .bind(auth.workspace_id)
    .bind(reservation_id)
    .execute(&mut *tx)
    .await;
    if updated.map(|result| result.rows_affected()).unwrap_or(0) != 1 {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let response = entry_json(&entry);
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (StatusCode::CREATED, Json(response)).into_response()
}

async fn transition_reservation(
    state: AppState,
    headers: HeaderMap,
    reservation_id: Uuid,
    target: &'static str,
    reason: String,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut tx = match begin_cost_tx(&state, &auth).await {
        Ok(tx) => tx,
        Err(status) => return status.into_response(),
    };
    let row = sqlx::query(
        "SELECT * FROM cost_reservations WHERE workspace_id = $1 AND id = $2 FOR UPDATE",
    )
    .bind(auth.workspace_id)
    .bind(reservation_id)
    .fetch_optional(&mut *tx)
    .await;
    let row = match row {
        Ok(Some(row)) => row,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if row.get::<String, _>("operation_kind") == "model" {
        return error(
            StatusCode::CONFLICT,
            "system_managed_reservation",
            "reservas de modelo são reconciliadas somente pelo orquestrador",
        );
    }
    let current: String = row.get("state");
    if target == "released" && current == "uncertain" {
        return error(
            StatusCode::CONFLICT,
            "uncertain_cost",
            "resultado incerto não é liberado por timeout; reconcilie o recibo ou comprove ausência do efeito",
        );
    }
    if current != "reserved" && !(target == "uncertain" && current == "reserved") {
        return error(
            StatusCode::CONFLICT,
            "reservation_closed",
            "somente reserva ativa pode mudar para o estado solicitado",
        );
    }
    let updated = sqlx::query(
        "UPDATE cost_reservations
         SET state = $3,
             reason = CASE WHEN $4 = '' THEN reason ELSE reason || E'\n' || $4 END,
             updated_at = now()
         WHERE workspace_id = $1 AND id = $2 AND state = 'reserved'
         RETURNING *",
    )
    .bind(auth.workspace_id)
    .bind(reservation_id)
    .bind(target)
    .bind(reason)
    .fetch_optional(&mut *tx)
    .await;
    let updated = match updated {
        Ok(Some(row)) => row,
        _ => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let response = reservation_json(&updated);
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (StatusCode::OK, Json(response)).into_response()
}

pub async fn release_cost(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(reservation_id): Path<Uuid>,
    Json(request): Json<ReasonRequest>,
) -> Response {
    transition_reservation(
        state,
        headers,
        reservation_id,
        "released",
        request.reason.unwrap_or_default(),
    )
    .await
}

pub async fn mark_cost_uncertain(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(reservation_id): Path<Uuid>,
    Json(request): Json<ReasonRequest>,
) -> Response {
    transition_reservation(
        state,
        headers,
        reservation_id,
        "uncertain",
        request.reason.unwrap_or_default(),
    )
    .await
}

#[derive(Deserialize)]
pub struct CreditAdjustmentRequest {
    receipt_key: String,
    amount: i64,
    currency: String,
    reason: String,
}

pub async fn credit_adjustment(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(entry_id): Path<Uuid>,
    Json(request): Json<CreditAdjustmentRequest>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if request.receipt_key.trim().is_empty()
        || request.amount <= 0
        || !valid_currency(&request.currency)
        || request.reason.trim().is_empty()
    {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_adjustment",
            "recibo, valor positivo, moeda e motivo são obrigatórios",
        );
    }
    let mut tx = match begin_cost_tx(&state, &auth).await {
        Ok(tx) => tx,
        Err(status) => return status.into_response(),
    };
    let existing_receipt =
        sqlx::query("SELECT * FROM usage_entries WHERE workspace_id = $1 AND receipt_key = $2")
            .bind(auth.workspace_id)
            .bind(&request.receipt_key)
            .fetch_optional(&mut *tx)
            .await;
    let existing_receipt = match existing_receipt {
        Ok(row) => row,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if let Some(row) = existing_receipt {
        let same = row.get::<String, _>("entry_kind") == "credit_adjustment"
            && row.get::<i64, _>("amount") == request.amount
            && row.get::<String, _>("currency") == request.currency;
        if !same {
            return error(
                StatusCode::CONFLICT,
                "receipt_conflict",
                "o recibo do ajuste já foi usado com outro valor",
            );
        }
        let response = entry_json(&row);
        let _ = tx.commit().await;
        return (StatusCode::OK, Json(response)).into_response();
    }
    let original = sqlx::query("SELECT * FROM usage_entries WHERE workspace_id = $1 AND id = $2")
        .bind(auth.workspace_id)
        .bind(entry_id)
        .fetch_optional(&mut *tx)
        .await;
    let original = match original {
        Ok(Some(row)) => row,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if original.get::<String, _>("entry_kind") != "debit" {
        return error(
            StatusCode::CONFLICT,
            "invalid_adjustment_target",
            "somente um débito original recebe ajuste compensatório",
        );
    }
    if request.currency != original.get::<String, _>("currency") {
        return error(
            StatusCode::CONFLICT,
            "currency_mismatch",
            "a moeda do ajuste diverge do lançamento original",
        );
    }
    let period_start: chrono::NaiveDate = original.get("period_start");
    let goal_id: Uuid = original.get("goal_id");
    if lock_period_at(
        &mut tx,
        auth.workspace_id,
        period_start,
        &original.get::<String, _>("provider_subscription_id"),
    )
    .await
    .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let credited = sqlx::query(
        "SELECT COALESCE(sum(amount), 0)::bigint AS credited
         FROM usage_entries
         WHERE workspace_id = $1 AND entry_kind = 'credit_adjustment'
           AND reason LIKE 'ajuste de ' || $2::text || ':%'",
    )
    .bind(auth.workspace_id)
    .bind(entry_id)
    .fetch_one(&mut *tx)
    .await;
    let credited: i64 = credited.map(|row| row.get("credited")).unwrap_or(0);
    if credited + request.amount > original.get::<i64, _>("amount") {
        return error(
            StatusCode::CONFLICT,
            "adjustment_above_debit",
            "os ajustes não podem exceder o débito original",
        );
    }
    let reason = format!("ajuste de {entry_id}: {}", request.reason);
    let inserted = sqlx::query(
        "INSERT INTO usage_entries (
           workspace_id, id, reservation_id, goal_id, period_start, provider_subscription_id, receipt_key,
           entry_kind, amount, external_amount, currency, reason
         ) VALUES ($1,$2,$3,$4,$5,$6,$7,'credit_adjustment',$8,0,$9,$10)
         ON CONFLICT (workspace_id, receipt_key) DO NOTHING
         RETURNING *",
    )
    .bind(auth.workspace_id)
    .bind(Uuid::new_v4())
    .bind(original.get::<Uuid, _>("reservation_id"))
    .bind(goal_id)
    .bind(period_start)
    .bind(original.get::<String, _>("provider_subscription_id"))
    .bind(&request.receipt_key)
    .bind(request.amount)
    .bind(&request.currency)
    .bind(reason)
    .fetch_optional(&mut *tx)
    .await;
    let entry = match inserted {
        Ok(Some(entry)) => entry,
        Ok(None) => {
            let existing = sqlx::query(
                "SELECT * FROM usage_entries WHERE workspace_id = $1 AND receipt_key = $2",
            )
            .bind(auth.workspace_id)
            .bind(&request.receipt_key)
            .fetch_one(&mut *tx)
            .await;
            let Ok(existing) = existing else {
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            };
            let same = existing.get::<String, _>("entry_kind") == "credit_adjustment"
                && existing.get::<i64, _>("amount") == request.amount
                && existing.get::<String, _>("currency") == request.currency;
            if !same {
                return error(
                    StatusCode::CONFLICT,
                    "receipt_conflict",
                    "o recibo do ajuste já foi usado com outro valor",
                );
            }
            let response = entry_json(&existing);
            let _ = tx.commit().await;
            return (StatusCode::OK, Json(response)).into_response();
        }
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let response = entry_json(&entry);
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (StatusCode::CREATED, Json(response)).into_response()
}

pub async fn goal_costs(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(goal_id): Path<Uuid>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    let mut tx = match begin_cost_tx(&state, &auth).await {
        Ok(tx) => tx,
        Err(status) => return status.into_response(),
    };
    let goal = sqlx::query(
        "SELECT id, state, budget_amount, budget_currency FROM goals WHERE workspace_id = $1 AND id = $2",
    )
    .bind(auth.workspace_id)
    .bind(goal_id)
    .fetch_optional(&mut *tx)
    .await;
    let Ok(Some(goal)) = goal else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let commercial_today =
        match sqlx::query_scalar::<_, chrono::NaiveDate>("SELECT fio_commercial_date()")
            .fetch_one(&mut *tx)
            .await
        {
            Ok(value) => value,
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
    let period = sqlx::query(
        "SELECT period_start, limit_amount, currency, provider_subscription_id FROM usage_periods
         WHERE workspace_id = $1
           AND period_start <= fio_commercial_date()
           AND period_end > fio_commercial_date()
           AND access_state <> 'cancelled'
         ORDER BY period_start DESC, contracted_at DESC
         LIMIT 1",
    )
    .bind(auth.workspace_id)
    .fetch_optional(&mut *tx)
    .await;
    let period = match period {
        Ok(period) => period,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let (period_start, workspace_limit, currency, provider_subscription_id) = period
        .map(|row| {
            (
                row.get("period_start"),
                row.get("limit_amount"),
                row.get("currency"),
                row.get("provider_subscription_id"),
            )
        })
        .unwrap_or_else(|| {
            (
                commercial_today.with_day(1).unwrap(),
                state.default_workspace_cost_limit,
                "USD".to_string(),
                String::new(),
            )
        });
    let (workspace_used, workspace_reserved, external_reserved) = match totals_for_period(
        &mut tx,
        auth.workspace_id,
        period_start,
        &provider_subscription_id,
    )
    .await
    {
        Ok(totals) => totals,
        Err(status) => return status.into_response(),
    };
    let (goal_used, goal_reserved) =
        match totals_for_goal(&mut tx, auth.workspace_id, goal_id).await {
            Ok(totals) => totals,
            Err(status) => return status.into_response(),
        };
    let reservations = sqlx::query(
        "SELECT * FROM cost_reservations WHERE workspace_id = $1 AND goal_id = $2
         ORDER BY created_at, id LIMIT 200",
    )
    .bind(auth.workspace_id)
    .bind(goal_id)
    .fetch_all(&mut *tx)
    .await;
    let entries = sqlx::query(
        "SELECT * FROM usage_entries WHERE workspace_id = $1 AND goal_id = $2
         ORDER BY created_at, id LIMIT 200",
    )
    .bind(auth.workspace_id)
    .bind(goal_id)
    .fetch_all(&mut *tx)
    .await;
    let (Ok(reservations), Ok(entries)) = (reservations, entries) else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let response = serde_json::json!({
        "goal_id": goal_id,
        "goal_state": goal.get::<String, _>("state"),
        "currency": currency,
        "period": {
            "start": period_start.to_string(),
            "workspace_limit": workspace_limit,
            "workspace_used": workspace_used,
            "workspace_reserved": workspace_reserved,
            "workspace_available": workspace_limit - workspace_used - workspace_reserved,
            "external_reserved_not_debited": external_reserved,
        },
        "goal": {
            "budget": goal.get::<i64, _>("budget_amount"),
            "used": goal_used,
            "reserved": goal_reserved,
            "available": goal.get::<i64, _>("budget_amount") - goal_used - goal_reserved,
        },
        "reservations": reservations.iter().map(reservation_json).collect::<Vec<_>>(),
        "entries": entries.iter().map(entry_json).collect::<Vec<_>>(),
    });
    let _ = tx.commit().await;
    Json(response).into_response()
}
