use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use sqlx::Row;
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

use crate::AppState;
use crate::auth::{authenticate, now_unix, set_context};

const SCHEDULE_INTERVAL_SECONDS: i64 = 6 * 60 * 60;
const STALE_UNPROCESSED_SECONDS: i64 = 60;
const MAX_FINDINGS: usize = 50;

fn finding(
    findings: &mut Vec<serde_json::Value>,
    attention_count: &mut i32,
    severity: &str,
    kind: &str,
    entity: &str,
    reference: serde_json::Value,
    message: &str,
) {
    if severity != "info" {
        *attention_count += 1;
    }
    if findings.len() >= MAX_FINDINGS {
        return;
    }
    findings.push(serde_json::json!({
        "schema": "fio-billing-reconciliation-finding-v1",
        "kind": kind,
        "severity": severity,
        "entity": entity,
        "reference": reference,
        "message": message,
        "action": "review_without_commercial_effect"
    }));
}

pub(crate) async fn schedule_billing_reconciliation_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    recurrence_key: Uuid,
    run_at_unix: i64,
    reason: &str,
) -> Result<Uuid, sqlx::Error> {
    let dedupe_key = format!("billing-reconciliation:{recurrence_key}:{run_at_unix}");
    sqlx::query(
        "INSERT INTO jobs (workspace_id, id, kind, dedupe_key, payload)
         VALUES ($1,$2,'billing_reconciliation',$3,$4)
         ON CONFLICT (workspace_id, kind, dedupe_key) DO NOTHING",
    )
    .bind(workspace_id)
    .bind(Uuid::new_v4())
    .bind(&dedupe_key)
    .bind(serde_json::json!({
        "schema": "fio-billing-reconciliation-job-v1",
        "reason": reason
    }))
    .execute(&mut **tx)
    .await?;
    let job_id = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM jobs WHERE workspace_id=$1 AND kind='billing_reconciliation' AND dedupe_key=$2",
    )
    .bind(workspace_id)
    .bind(&dedupe_key)
    .fetch_one(&mut **tx)
    .await?;
    sqlx::query(
        "INSERT INTO job_queue_index (workspace_id, id, kind, state, priority, run_at_unix, max_attempts)
         VALUES ($1,$2,'billing_reconciliation','pending',60,$3,3)
         ON CONFLICT (workspace_id, id) DO NOTHING",
    )
    .bind(workspace_id)
    .bind(job_id)
    .bind(run_at_unix)
    .execute(&mut **tx)
    .await?;
    sqlx::query(
        "INSERT INTO work_transitions (workspace_id, id, job_id, to_state, reason)
         VALUES ($1,$2,$3,'pending',$4)
         ON CONFLICT DO NOTHING",
    )
    .bind(workspace_id)
    .bind(Uuid::new_v4())
    .bind(job_id)
    .bind(reason)
    .execute(&mut **tx)
    .await?;
    Ok(job_id)
}

async fn schedule_next_run(
    state: &AppState,
    workspace_id: Uuid,
    job_id: Uuid,
) -> Result<(), sqlx::Error> {
    let mut tx = state.db.pool().begin().await?;
    set_context(&mut tx, workspace_id, Uuid::nil()).await?;
    schedule_billing_reconciliation_tx(
        &mut tx,
        workspace_id,
        job_id,
        now_unix() + SCHEDULE_INTERVAL_SECONDS,
        "conciliação comercial recorrente",
    )
    .await?;
    tx.commit().await
}

#[derive(Clone)]
pub struct BillingReconciliationJobHandler {
    state: AppState,
}

impl BillingReconciliationJobHandler {
    pub fn new(state: AppState) -> Self {
        Self { state }
    }
}

impl fio_adapters::scheduler::JobHandler for BillingReconciliationJobHandler {
    fn handle<'a>(
        &'a self,
        workspace_id: Uuid,
        job_id: Uuid,
        _payload: serde_json::Value,
    ) -> fio_adapters::scheduler::BoxedFuture<'a, fio_adapters::scheduler::JobOutcome> {
        Box::pin(async move {
            match process_billing_reconciliation_job(&self.state, workspace_id, job_id).await {
                Ok(()) => fio_adapters::scheduler::JobOutcome::Complete { outbox: None },
                Err(error) => {
                    tracing::warn!(%error, "falha ao conciliar cobrança de teste");
                    fio_adapters::scheduler::JobOutcome::RetryableFailure
                }
            }
        })
    }
}

async fn process_billing_reconciliation_job(
    state: &AppState,
    workspace_id: Uuid,
    job_id: Uuid,
) -> Result<(), sqlx::Error> {
    schedule_next_run(state, workspace_id, job_id).await?;

    let mut tx = state.db.pool().begin().await?;
    set_context(&mut tx, workspace_id, Uuid::nil()).await?;

    let events = sqlx::query(
        "SELECT provider_event_id, event_type, payload, processed_at, processing_error, created_at
         FROM billing_webhook_events WHERE workspace_id=$1 ORDER BY created_at",
    )
    .bind(workspace_id)
    .fetch_all(&mut *tx)
    .await?;
    let checkout_links = sqlx::query(
        "SELECT provider_session_id, checkout_session_id
         FROM checkout_provider_index WHERE workspace_id=$1",
    )
    .bind(workspace_id)
    .fetch_all(&mut *tx)
    .await?;
    let checkouts = sqlx::query("SELECT id, status FROM checkout_sessions WHERE workspace_id=$1")
        .bind(workspace_id)
        .fetch_all(&mut *tx)
        .await?;
    let subscriptions = sqlx::query(
        "SELECT id, provider_subscription_id, status, created_checkout_session_id
         FROM billing_subscriptions WHERE workspace_id=$1",
    )
    .bind(workspace_id)
    .fetch_all(&mut *tx)
    .await?;
    let periods = sqlx::query(
        "SELECT provider_subscription_id, period_start, period_end
         FROM usage_periods WHERE workspace_id=$1 AND provider_subscription_id <> 'local-test-none'",
    )
    .bind(workspace_id)
    .fetch_all(&mut *tx)
    .await?;

    let checkout_by_session: HashMap<String, Uuid> = checkout_links
        .iter()
        .map(|row| {
            (
                row.get::<String, _>("provider_session_id"),
                row.get::<Uuid, _>("checkout_session_id"),
            )
        })
        .collect();
    let checkout_status: HashMap<Uuid, String> = checkouts
        .iter()
        .map(|row| (row.get::<Uuid, _>("id"), row.get::<String, _>("status")))
        .collect();
    let subscription_by_provider: HashMap<String, (Uuid, String, Uuid)> = subscriptions
        .iter()
        .map(|row| {
            (
                row.get::<String, _>("provider_subscription_id"),
                (
                    row.get::<Uuid, _>("id"),
                    row.get::<String, _>("status"),
                    row.get::<Uuid, _>("created_checkout_session_id"),
                ),
            )
        })
        .collect();
    let subscription_by_checkout: HashMap<Uuid, (String, String)> = subscriptions
        .iter()
        .map(|row| {
            (
                row.get::<Uuid, _>("created_checkout_session_id"),
                (
                    row.get::<String, _>("provider_subscription_id"),
                    row.get::<String, _>("status"),
                ),
            )
        })
        .collect();
    let mut periods_by_subscription: HashMap<String, Vec<(chrono::NaiveDate, chrono::NaiveDate)>> =
        HashMap::new();
    for row in &periods {
        periods_by_subscription
            .entry(row.get::<String, _>("provider_subscription_id"))
            .or_default()
            .push((
                row.get::<chrono::NaiveDate, _>("period_start"),
                row.get::<chrono::NaiveDate, _>("period_end"),
            ));
    }
    let initial_periods: HashMap<String, chrono::NaiveDate> = periods_by_subscription
        .iter()
        .filter_map(|(subscription, values)| {
            values
                .iter()
                .map(|(start, _)| *start)
                .min()
                .map(|start| (subscription.clone(), start))
        })
        .collect();

    let mut findings = Vec::new();
    let mut attention_count = 0_i32;
    let now = chrono::Utc::now();
    let today = sqlx::query_scalar::<_, chrono::NaiveDate>("SELECT fio_commercial_date()")
        .fetch_one(&mut *tx)
        .await?;
    let processed_checkout_sessions: HashSet<Uuid> = events
        .iter()
        .filter(|row| {
            row.get::<String, _>("event_type") == "checkout.completed"
                && row
                    .get::<Option<chrono::DateTime<chrono::Utc>>, _>("processed_at")
                    .is_some()
        })
        .filter_map(|row| {
            row.get::<serde_json::Value, _>("payload")
                .get("provider_session_id")
                .and_then(serde_json::Value::as_str)
                .and_then(|provider_session| checkout_by_session.get(provider_session))
                .copied()
        })
        .collect();

    for row in &events {
        let provider_event_id = row.get::<String, _>("provider_event_id");
        let event_type = row.get::<String, _>("event_type");
        let processed_at = row.get::<Option<chrono::DateTime<chrono::Utc>>, _>("processed_at");
        let processing_error = row.get::<Option<String>, _>("processing_error");
        let created_at = row.get::<chrono::DateTime<chrono::Utc>, _>("created_at");
        let payload = row.get::<serde_json::Value, _>("payload");
        let reference = serde_json::json!({
            "provider_event_id": provider_event_id,
            "event_type": event_type
        });
        if processed_at.is_some() && processing_error.is_some() {
            finding(
                &mut findings,
                &mut attention_count,
                "critical",
                "processed_event_has_error",
                "billing_webhook_event",
                reference.clone(),
                "evento comercial processado também carrega erro de processamento",
            );
        }
        if processed_at.is_none()
            && processing_error.is_none()
            && now.signed_duration_since(created_at).num_seconds() > STALE_UNPROCESSED_SECONDS
        {
            finding(
                &mut findings,
                &mut attention_count,
                "review",
                "event_unprocessed_without_error",
                "billing_webhook_event",
                reference.clone(),
                "evento autenticado ficou sem processamento e sem erro auditado; revisar sem conceder efeito",
            );
        }
        if processed_at.is_some() && event_type == "checkout.completed" {
            let provider_session_id = payload
                .get("provider_session_id")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default();
            let checkout_id = checkout_by_session.get(provider_session_id).copied();
            let Some(checkout_id) = checkout_id else {
                finding(
                    &mut findings,
                    &mut attention_count,
                    "critical",
                    "processed_checkout_without_binding",
                    "billing_webhook_event",
                    reference.clone(),
                    "checkout processado não preserva vínculo com a sessão local",
                );
                continue;
            };
            if checkout_status.get(&checkout_id).map(String::as_str) != Some("completed") {
                finding(
                    &mut findings,
                    &mut attention_count,
                    "critical",
                    "processed_checkout_without_completion",
                    "checkout_session",
                    serde_json::json!({"checkout_session_id": checkout_id}),
                    "evento processado não corresponde a checkout concluído",
                );
            }
            let Some((provider_subscription_id, _status)) =
                subscription_by_checkout.get(&checkout_id)
            else {
                finding(
                    &mut findings,
                    &mut attention_count,
                    "critical",
                    "processed_checkout_without_subscription",
                    "checkout_session",
                    serde_json::json!({"checkout_session_id": checkout_id}),
                    "checkout processado não criou assinatura vinculada",
                );
                continue;
            };
            if !periods_by_subscription.contains_key(provider_subscription_id) {
                finding(
                    &mut findings,
                    &mut attention_count,
                    "critical",
                    "processed_checkout_without_period",
                    "billing_subscription",
                    serde_json::json!({"provider_subscription_id": provider_subscription_id}),
                    "checkout processado não criou período comercial elegível",
                );
            }
        }
        if processed_at.is_some() && event_type == "subscription.renewed" {
            let provider_subscription_id = payload
                .get("provider_subscription_id")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default();
            let period_start = payload
                .get("period_start")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default();
            let Some((_subscription_id, _status, _checkout)) =
                subscription_by_provider.get(provider_subscription_id)
            else {
                finding(
                    &mut findings,
                    &mut attention_count,
                    "critical",
                    "processed_renewal_without_subscription_binding",
                    "billing_webhook_event",
                    reference.clone(),
                    "renovação processada não preserva vínculo com assinatura local",
                );
                continue;
            };
            let has_period = periods_by_subscription
                .get(provider_subscription_id)
                .is_some_and(|values| {
                    values
                        .iter()
                        .any(|(start, _)| start.to_string() == period_start)
                });
            if !has_period {
                finding(
                    &mut findings,
                    &mut attention_count,
                    "critical",
                    "processed_renewal_without_period",
                    "billing_webhook_event",
                    serde_json::json!({
                        "provider_event_id": provider_event_id,
                        "provider_subscription_id": provider_subscription_id,
                        "period_start": period_start
                    }),
                    "renovação processada não criou o período comercial correspondente",
                );
            }
        }
        if event_type == "subscription.payment_failed"
            && matches!(
                processing_error.as_deref(),
                Some("billing_payment_failure_period_mismatch") | Some("payment_already_confirmed")
            )
        {
            let provider_subscription_id = payload
                .get("provider_subscription_id")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default();
            let period_start = payload
                .get("period_start")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default();
            let superseded = events.iter().any(|candidate| {
                candidate.get::<String, _>("event_type") == "subscription.renewed"
                    && candidate
                        .get::<Option<chrono::DateTime<chrono::Utc>>, _>("processed_at")
                        .is_some()
                    && candidate
                        .get::<serde_json::Value, _>("payload")
                        .get("provider_subscription_id")
                        .and_then(serde_json::Value::as_str)
                        == Some(provider_subscription_id)
                    && candidate
                        .get::<serde_json::Value, _>("payload")
                        .get("period_start")
                        .and_then(serde_json::Value::as_str)
                        == Some(period_start)
            });
            if superseded {
                finding(
                    &mut findings,
                    &mut attention_count,
                    "info",
                    "payment_failure_superseded_by_newer_renewal",
                    "billing_webhook_event",
                    reference.clone(),
                    "falha antiga/invertida ficou isolada sem efeito porque a renovação correspondente já foi processada",
                );
            }
        }
    }

    for row in &periods {
        let provider_subscription_id = row.get::<String, _>("provider_subscription_id");
        let period_start = row.get::<chrono::NaiveDate, _>("period_start");
        let reference = serde_json::json!({
            "provider_subscription_id": provider_subscription_id,
            "period_start": period_start.to_string()
        });
        let Some((_subscription_id, _status, created_checkout_session_id)) =
            subscription_by_provider.get(&provider_subscription_id)
        else {
            finding(
                &mut findings,
                &mut attention_count,
                "critical",
                "commercial_period_without_subscription_binding",
                "usage_period",
                reference,
                "período comercial não preserva vínculo com assinatura local",
            );
            continue;
        };
        let is_initial = initial_periods
            .get(&provider_subscription_id)
            .is_some_and(|initial| *initial == period_start);
        let checkout_effect =
            is_initial && processed_checkout_sessions.contains(created_checkout_session_id);
        let renewal_effect = events.iter().any(|event| {
            event.get::<String, _>("event_type") == "subscription.renewed"
                && event
                    .get::<Option<chrono::DateTime<chrono::Utc>>, _>("processed_at")
                    .is_some()
                && event
                    .get::<serde_json::Value, _>("payload")
                    .get("provider_subscription_id")
                    .and_then(serde_json::Value::as_str)
                    == Some(provider_subscription_id.as_str())
                && event
                    .get::<serde_json::Value, _>("payload")
                    .get("period_start")
                    .and_then(serde_json::Value::as_str)
                    .is_some_and(|candidate_start| candidate_start == period_start.to_string())
        });
        if !checkout_effect && !renewal_effect {
            finding(
                &mut findings,
                &mut attention_count,
                "critical",
                "commercial_period_without_processed_event",
                "usage_period",
                reference,
                "período comercial não possui evento processado correspondente; revisar sem conceder saldo extra",
            );
        }
    }

    for (provider_subscription_id, values) in &periods_by_subscription {
        let Some((_subscription_id, status, _checkout)) =
            subscription_by_provider.get(provider_subscription_id)
        else {
            continue;
        };
        if status != "active" {
            continue;
        }
        if let Some(period_end) = values.iter().map(|(_, end)| *end).max() {
            if period_end < today {
                finding(
                    &mut findings,
                    &mut attention_count,
                    "review",
                    "active_subscription_period_expired_without_renewal_event",
                    "billing_subscription",
                    serde_json::json!({
                        "provider_subscription_id": provider_subscription_id,
                        "latest_period_end": period_end.to_string()
                    }),
                    "assinatura ativa passou do fim do período sem renovação/falha reconciliada",
                );
            }
        }
    }

    let status = if attention_count == 0 {
        "consistent"
    } else {
        "attention_required"
    };
    sqlx::query(
        "INSERT INTO billing_reconciliation_runs
         (workspace_id,id,job_id,trigger_kind,status,attention_count,findings)
         VALUES ($1,$2,$3,'scheduled',$4,$5,$6)
         ON CONFLICT DO NOTHING",
    )
    .bind(workspace_id)
    .bind(Uuid::new_v4())
    .bind(job_id)
    .bind(status)
    .bind(attention_count)
    .bind(serde_json::Value::Array(findings))
    .execute(&mut *tx)
    .await?;
    tx.commit().await
}

pub async fn billing_reconciliation(State(state): State<AppState>, headers: HeaderMap) -> Response {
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
    let owner =
        sqlx::query_scalar::<_, bool>("SELECT owner_user_id = $2 FROM workspaces WHERE id = $1")
            .bind(auth.workspace_id)
            .bind(auth.user_id)
            .fetch_optional(&mut *tx)
            .await;
    if !matches!(owner, Ok(Some(true))) {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({
                "error": "billing_owner_required",
                "message": "somente o dono do espaço pode consultar a conciliação comercial"
            })),
        )
            .into_response();
    }
    let latest = sqlx::query(
        "SELECT id, trigger_kind, status, attention_count, findings, checked_at
         FROM billing_reconciliation_runs
         WHERE workspace_id=$1 ORDER BY checked_at DESC LIMIT 1",
    )
    .bind(auth.workspace_id)
    .fetch_optional(&mut *tx)
    .await;
    let latest = match latest {
        Ok(row) => row,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let next_run_at = sqlx::query_scalar::<_, Option<i64>>(
        "SELECT min(queue.run_at_unix)
         FROM job_queue_index queue
         JOIN jobs ON jobs.workspace_id=queue.workspace_id AND jobs.id=queue.id
         WHERE queue.workspace_id=$1 AND queue.kind='billing_reconciliation' AND queue.state='pending'",
    )
    .bind(auth.workspace_id)
    .fetch_one(&mut *tx)
    .await;
    let Ok(next_run_at) = next_run_at else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let body = if let Some(row) = latest {
        let status = row.get::<String, _>("status");
        serde_json::json!({
            "schema": "fio-billing-reconciliation-v1",
            "provider_scope": "test-local",
            "status": status,
            "correction_policy": "detect_and_isolate_for_review_without_commercial_effect",
            "latest_run": {
                "id": row.get::<Uuid, _>("id"),
                "trigger_kind": row.get::<String, _>("trigger_kind"),
                "status": row.get::<String, _>("status"),
                "attention_count": row.get::<i32, _>("attention_count"),
                "findings": row.get::<serde_json::Value, _>("findings"),
                "checked_at": row.get::<chrono::DateTime<chrono::Utc>, _>("checked_at").to_rfc3339()
            },
            "next_run_at_unix": next_run_at
        })
    } else {
        serde_json::json!({
            "schema": "fio-billing-reconciliation-v1",
            "provider_scope": "test-local",
            "status": "not_run_yet",
            "correction_policy": "detect_and_isolate_for_review_without_commercial_effect",
            "latest_run": null,
            "next_run_at_unix": next_run_at
        })
    };
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    Json(body).into_response()
}
