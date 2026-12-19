use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use fio_adapters::plan_entitlements::{
    check_model_plan_access, execution_metering_from_contract, execution_metering_worst_case,
};
use fio_model::PriceBook;
use serde::Deserialize;
use sqlx::Row;
use uuid::Uuid;

use crate::AppState;
use crate::auth::{authenticate, valid_csrf};
use crate::costs::{
    begin_cost_tx, lock_current_period, totals_for_goal, totals_for_period, valid_currency,
};

const MAX_MODEL_INPUT_TOKENS: u64 = 8192;
const MAX_MODEL_OUTPUT_TOKENS: u64 = 8192;

#[derive(Clone)]
pub struct ModelControlConfig {
    pub provider: String,
    pub price_book: PriceBook,
    pub allowed_models: Vec<String>,
}

impl ModelControlConfig {
    pub fn from_env() -> Self {
        let provider = std::env::var("FIO_MODEL_PROVIDER")
            .unwrap_or_else(|_| "deterministic-test".to_string());
        let allowed_models = std::env::var("FIO_MODEL_ALLOWED_MODELS")
            .unwrap_or_else(|_| "modelo-teste-v1".to_string())
            .split(',')
            .map(str::trim)
            .filter(|model| !model.is_empty())
            .map(str::to_string)
            .collect::<Vec<_>>();
        Self {
            provider,
            allowed_models,
            price_book: PriceBook {
                version: std::env::var("FIO_MODEL_PRICE_VERSION")
                    .unwrap_or_else(|_| "precos-teste-2026-12-16".to_string()),
                currency: std::env::var("FIO_MODEL_PRICE_CURRENCY")
                    .unwrap_or_else(|_| "USD".to_string()),
                usage_unit: std::env::var("FIO_MODEL_USAGE_UNIT")
                    .unwrap_or_else(|_| "token".to_string()),
                input_micro_minor_per_million: std::env::var(
                    "FIO_MODEL_INPUT_MICRO_MINOR_PER_MILLION",
                )
                .ok()
                .and_then(|value| value.parse().ok())
                .unwrap_or(100_000_000),
                output_micro_minor_per_million: std::env::var(
                    "FIO_MODEL_OUTPUT_MICRO_MINOR_PER_MILLION",
                )
                .ok()
                .and_then(|value| value.parse().ok())
                .unwrap_or(300_000_000),
            },
        }
    }

    fn valid(&self) -> bool {
        matches!(
            self.provider.as_str(),
            "deterministic-test" | "openai-compatible"
        ) && valid_currency(&self.price_book.currency)
            && !self.price_book.version.trim().is_empty()
            && !self.price_book.usage_unit.trim().is_empty()
            && !self.allowed_models.is_empty()
    }

    fn worst_case_amount(&self) -> i64 {
        let scaled_micro_minor = MAX_MODEL_INPUT_TOKENS
            .saturating_mul(self.price_book.input_micro_minor_per_million)
            .saturating_add(
                MAX_MODEL_OUTPUT_TOKENS
                    .saturating_mul(self.price_book.output_micro_minor_per_million),
            );
        i64::try_from(scaled_micro_minor.saturating_add(999_999_999_999) / 1_000_000_000_000)
            .unwrap_or(i64::MAX)
            .max(1)
    }
}

#[derive(Deserialize)]
pub struct CreateModelInvocationRequest {
    idempotency_key: String,
    selected_model: String,
    retry_of: Option<Uuid>,
}

fn error(status: StatusCode, code: &str, message: &str) -> Response {
    (
        status,
        Json(serde_json::json!({"error": code, "message": message})),
    )
        .into_response()
}

fn invocation_json(row: &sqlx::postgres::PgRow) -> serde_json::Value {
    serde_json::json!({
        "id": row.get::<Uuid, _>("id"),
        "goal_id": row.get::<Uuid, _>("goal_id"),
        "job_id": row.get::<Uuid, _>("job_id"),
        "reservation_id": row.get::<Uuid, _>("reservation_id"),
        "operation_key": row.get::<String, _>("operation_key"),
        "selected_model": row.get::<String, _>("selected_model"),
        "provider": row.get::<String, _>("provider"),
        "price_version": row.get::<String, _>("price_version"),
        "status": row.get::<String, _>("status"),
        "goal_version": row.get::<Option<i32>, _>("goal_version"),
        "goal_revision": row.get::<Option<i32>, _>("goal_revision"),
        "input_digest": row.get::<Option<String>, _>("input_digest"),
        "output_digest": row.get::<Option<String>, _>("output_digest"),
        "latency_ms": row.get::<Option<i64>, _>("latency_ms"),
        "input_units": row.get::<Option<i64>, _>("input_units"),
        "output_units": row.get::<Option<i64>, _>("output_units"),
        "usage_unit": row.get::<Option<String>, _>("usage_unit"),
        "estimated_cost_amount": row.get::<Option<i64>, _>("estimated_cost_amount"),
        "currency": row.get::<String, _>("currency"),
        "microvm_id": row.get::<Option<Uuid>, _>("microvm_id"),
        "error_kind": row.get::<Option<String>, _>("error_kind"),
        "attempt": row.get::<i32, _>("attempt"),
        "retry_of": row.get::<Option<Uuid>, _>("retry_of"),
        "model_cost_amount": row.try_get::<Option<i64>, _>("model_cost_amount").ok().flatten(),
        "execution_ms": row.try_get::<Option<i64>, _>("execution_ms").ok().flatten(),
        "execution_credit_amount": row.try_get::<Option<i64>, _>("execution_credit_amount").ok().flatten(),
        "execution_conversion": row.try_get::<Option<serde_json::Value>, _>("execution_conversion").ok().flatten(),
        "proposal": row.get::<serde_json::Value, _>("proposal"),
        "plan": row.get::<serde_json::Value, _>("plan"),
        "created_at": row
            .get::<chrono::DateTime<chrono::Utc>, _>("created_at")
            .to_rfc3339(),
        "started_at": row
            .get::<Option<chrono::DateTime<chrono::Utc>>, _>("started_at")
            .map(|value| value.to_rfc3339()),
        "finished_at": row
            .get::<Option<chrono::DateTime<chrono::Utc>>, _>("finished_at")
            .map(|value| value.to_rfc3339()),
    })
}

pub async fn create_model_invocation(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(goal_id): Path<Uuid>,
    Json(request): Json<CreateModelInvocationRequest>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let idempotency_key = request.idempotency_key.trim();
    let selected_model = request.selected_model.trim();
    let safe_key = idempotency_key
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b':'));
    let safe_model = selected_model.bytes().all(|byte| {
        byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b':' | b'/')
    });
    if idempotency_key.is_empty()
        || idempotency_key.len() > 120
        || !safe_key
        || selected_model.is_empty()
        || selected_model.len() > 160
        || !safe_model
    {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_model_request",
            "chave idempotente curta e modelo explicitamente selecionado são obrigatórios",
        );
    }
    if !state.model_control.valid() {
        return error(
            StatusCode::SERVICE_UNAVAILABLE,
            "model_not_configured",
            "provedor ou preço versionado do modelo está inválido no controle",
        );
    }
    let operation_key = format!("model-inference:{idempotency_key}");
    let mut tx = match begin_cost_tx(&state, &auth).await {
        Ok(tx) => tx,
        Err(status) => return status.into_response(),
    };
    if sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1), hashtext($2))")
        .bind(auth.workspace_id.to_string())
        .bind(&operation_key)
        .execute(&mut *tx)
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let existing = sqlx::query(
        "SELECT * FROM model_invocations WHERE workspace_id = $1 AND operation_key = $2",
    )
    .bind(auth.workspace_id)
    .bind(&operation_key)
    .fetch_optional(&mut *tx)
    .await;
    match existing {
        Ok(Some(row)) => {
            if row.get::<String, _>("selected_model") != selected_model
                || row.get::<Option<Uuid>, _>("retry_of") != request.retry_of
            {
                return error(
                    StatusCode::CONFLICT,
                    "idempotency_conflict",
                    "a chave idempotente já foi usada com outro modelo ou tentativa",
                );
            }
            let response = invocation_json(&row);
            let _ = tx.commit().await;
            return (StatusCode::OK, Json(response)).into_response();
        }
        Ok(None) => {}
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }

    if !state
        .model_control
        .allowed_models
        .iter()
        .any(|model| model == selected_model)
    {
        return error(
            StatusCode::CONFLICT,
            "model_not_allowed",
            "o modelo selecionado não está na lista versionada/configurada do espaço de controle",
        );
    }

    let plan_access = match check_model_plan_access(&mut tx, auth.workspace_id, None).await {
        Ok(Ok(access)) => access,
        Ok(Err(reason)) => {
            return error(StatusCode::FORBIDDEN, "plan_not_entitled", &reason);
        }
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };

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

    let goal = sqlx::query(
        "SELECT g.state, g.version, g.budget_amount, trim(g.budget_currency) AS budget_currency,
                r.revision, r.title, r.request_text, r.expected_outcome
         FROM goals g
         JOIN LATERAL (
           SELECT revision, title, request_text, expected_outcome
           FROM goal_revisions r
           WHERE r.workspace_id = g.workspace_id AND r.goal_id = g.id
           ORDER BY revision DESC LIMIT 1
         ) r ON true
         WHERE g.workspace_id = $1 AND g.id = $2
         FOR UPDATE OF g",
    )
    .bind(auth.workspace_id)
    .bind(goal_id)
    .fetch_optional(&mut *tx)
    .await;
    let goal = match goal {
        Ok(Some(goal)) => goal,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let goal_state: String = goal.get("state");
    if ["paused", "cancelled", "succeeded", "failed"].contains(&goal_state.as_str()) {
        return error(
            StatusCode::CONFLICT,
            "goal_not_spendable",
            "o objetivo não admite nova inferência; consulta e cancelamento continuam disponíveis",
        );
    }
    if goal.get::<String, _>("request_text").trim().is_empty()
        || goal.get::<String, _>("expected_outcome").trim().is_empty()
    {
        return error(
            StatusCode::CONFLICT,
            "objective_incomplete",
            "pedido colado e resultado esperado são necessários antes da inferência",
        );
    }

    let mut retry_attempt: Option<i32> = None;
    if let Some(retry_of) = request.retry_of {
        let previous = sqlx::query(
            "SELECT status, attempt FROM model_invocations
             WHERE workspace_id = $1 AND id = $2 AND goal_id = $3",
        )
        .bind(auth.workspace_id)
        .bind(retry_of)
        .bind(goal_id)
        .fetch_optional(&mut *tx)
        .await;
        match previous {
            Ok(Some(row))
                if matches!(
                    row.get::<String, _>("status").as_str(),
                    "failed" | "uncertain" | "cancelled"
                ) =>
            {
                retry_attempt = Some(row.get::<i32, _>("attempt").saturating_add(1));
            }
            Ok(Some(_)) => {
                return error(
                    StatusCode::CONFLICT,
                    "retry_not_allowed",
                    "somente tentativa falha, incerta ou cancelada pode gerar nova tentativa autorizada",
                );
            }
            Ok(None) => return StatusCode::NOT_FOUND.into_response(),
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        }
    }

    if state.model_control.price_book.currency != workspace_currency
        || state.model_control.price_book.currency != goal.get::<String, _>("budget_currency")
    {
        return error(
            StatusCode::CONFLICT,
            "currency_mismatch",
            "a moeda do preço versionado diverge do período ou do objetivo",
        );
    }
    const AGENT_MAX_RUNTIME_MS: i64 = 30_000;
    let Some(execution_metering) =
        execution_metering_from_contract(&plan_access.contract, AGENT_MAX_RUNTIME_MS)
    else {
        return error(
            StatusCode::CONFLICT,
            "execution_conversion_invalid",
            "a conversão contratada de minutos de execução está ausente ou sem versão suportada",
        );
    };
    let Some(execution_worst_case) = execution_metering_worst_case(&execution_metering) else {
        return error(
            StatusCode::CONFLICT,
            "execution_conversion_invalid",
            "o teto de conversão de execução está inválido",
        );
    };
    let worst_case = state
        .model_control
        .worst_case_amount()
        .saturating_add(execution_worst_case);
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
    if workspace_used + workspace_reserved + worst_case > workspace_limit {
        return error(
            StatusCode::CONFLICT,
            "insufficient_workspace_limit",
            "saldo do período insuficiente para reservar a inferência",
        );
    }
    let (goal_used, goal_reserved) =
        match totals_for_goal(&mut tx, auth.workspace_id, goal_id).await {
            Ok(totals) => totals,
            Err(status) => return status.into_response(),
        };
    if goal_used + goal_reserved + worst_case > goal.get::<i64, _>("budget_amount") {
        return error(
            StatusCode::CONFLICT,
            "insufficient_goal_budget",
            "teto do objetivo insuficiente para a inferência no pior caso",
        );
    }

    let invocation_id = Uuid::new_v4();
    let job_id = Uuid::new_v4();
    let reservation_id = Uuid::new_v4();
    let now_unix = chrono::Utc::now().timestamp();
    let inserted_reservation = sqlx::query(
        "INSERT INTO cost_reservations (
           workspace_id, id, goal_id, period_start, provider_subscription_id, operation_kind, operation_key,
           worst_case_amount, currency, state, covered_externally, reason, created_by_user_id
         ) VALUES ($1,$2,$3,$4,$5,'model',$6,$7,$8,'reserved',false,$9,$10)
         RETURNING id",
    )
    .bind(auth.workspace_id)
    .bind(reservation_id)
    .bind(goal_id)
    .bind(period_start)
    .bind(&provider_subscription_id)
    .bind(&operation_key)
    .bind(worst_case)
    .bind(&state.model_control.price_book.currency)
    .bind(format!("inferência de modelo {selected_model}"))
    .bind(auth.user_id)
    .execute(&mut *tx)
    .await;
    if inserted_reservation.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let payload = serde_json::json!({
        "invocation_id": invocation_id,
        "goal_id": goal_id,
        "operation_key": operation_key,
        "expected_goal_version": goal.get::<i32, _>("version"),
        "expected_goal_revision": goal.get::<i32, _>("revision"),
        "selected_model": selected_model,
        "provider": state.model_control.provider,
        "price_book": {
            "version": state.model_control.price_book.version,
            "currency": state.model_control.price_book.currency,
            "usage_unit": state.model_control.price_book.usage_unit,
            "input_micro_minor_per_million": state.model_control.price_book.input_micro_minor_per_million,
            "output_micro_minor_per_million": state.model_control.price_book.output_micro_minor_per_million,
        },
        "execution_metering": execution_metering,
        "max_input_bytes": 8 * 1024,
        "max_output_bytes": 8 * 1024,
    });
    let inserted_job = sqlx::query(
        "INSERT INTO jobs (workspace_id, id, kind, dedupe_key, payload)
         VALUES ($1,$2,'agent.model_inference',$3,$4)",
    )
    .bind(auth.workspace_id)
    .bind(job_id)
    .bind(&operation_key)
    .bind(&payload)
    .execute(&mut *tx)
    .await;
    if inserted_job.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let inserted_index = sqlx::query(
        "INSERT INTO job_queue_index
         (workspace_id, id, kind, state, priority, run_at_unix, max_attempts)
         VALUES ($1,$2,'agent.model_inference','pending',80,$3,1)",
    )
    .bind(auth.workspace_id)
    .bind(job_id)
    .bind(now_unix)
    .execute(&mut *tx)
    .await;
    if inserted_index.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let attempt = retry_attempt.unwrap_or(1);
    let invocation = sqlx::query(
        "INSERT INTO model_invocations (
           workspace_id, id, goal_id, job_id, reservation_id, operation_key,
           selected_model, provider, price_version, status, currency, attempt, retry_of,
           goal_version, goal_revision, execution_conversion, created_by_user_id
         ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,'pending',$10,$11,$12,$13,$14,$15,$16)
         RETURNING *",
    )
    .bind(auth.workspace_id)
    .bind(invocation_id)
    .bind(goal_id)
    .bind(job_id)
    .bind(reservation_id)
    .bind(&operation_key)
    .bind(selected_model)
    .bind(&state.model_control.provider)
    .bind(&state.model_control.price_book.version)
    .bind(&state.model_control.price_book.currency)
    .bind(attempt)
    .bind(request.retry_of)
    .bind(goal.get::<i32, _>("version"))
    .bind(goal.get::<i32, _>("revision"))
    .bind(&execution_metering)
    .bind(auth.user_id)
    .fetch_optional(&mut *tx)
    .await;
    let invocation = match invocation {
        Ok(Some(row)) => row,
        _ => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let transition = sqlx::query(
        "INSERT INTO work_transitions (workspace_id, id, job_id, to_state, reason)
         VALUES ($1,$2,$3,'pending','inferência de modelo autorizada e persistida')",
    )
    .bind(auth.workspace_id)
    .bind(Uuid::new_v4())
    .bind(job_id)
    .execute(&mut *tx)
    .await;
    if transition.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let response = invocation_json(&invocation);
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (StatusCode::CREATED, Json(response)).into_response()
}

pub async fn list_model_invocations(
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
    if crate::auth::set_context(&mut tx, auth.workspace_id, auth.user_id)
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let rows = sqlx::query(
        "SELECT * FROM model_invocations
         WHERE workspace_id = $1 AND goal_id = $2
         ORDER BY created_at DESC, id DESC LIMIT 100",
    )
    .bind(auth.workspace_id)
    .bind(goal_id)
    .fetch_all(&mut *tx)
    .await;
    let rows = match rows {
        Ok(rows) => rows,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let _ = tx.commit().await;
    Json(rows.iter().map(invocation_json).collect::<Vec<_>>()).into_response()
}
