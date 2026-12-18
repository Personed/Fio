use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use sqlx::Row;
use uuid::Uuid;

use crate::AppState;
use crate::auth::{authenticate, sha256_hex, valid_csrf};
use crate::costs::begin_cost_tx;

fn error(status: StatusCode, code: &str, message: &str) -> Response {
    (
        status,
        Json(serde_json::json!({"error": code, "message": message})),
    )
        .into_response()
}

fn clean_text(value: &str, max: usize) -> String {
    value
        .chars()
        .filter(|ch| !ch.is_control() || *ch == '\n')
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max)
        .collect()
}

#[derive(Debug)]
struct TargetSnapshot {
    goal_version: i32,
    goal_revision: i32,
    budget_amount: i64,
    budget_currency: String,
    plan_status: String,
    plan_revision: i32,
    tool_revisions: serde_json::Value,
    step_status: String,
    step_attempts: i32,
    step_action: String,
    step_tool: Option<String>,
    step_target_present: bool,
    step_target_digest: Option<String>,
    step_expected_revision: Option<String>,
    wait_condition_present: bool,
    wait_condition_digest: Option<String>,
    last_error: String,
    projects: Vec<serde_json::Value>,
    registry: Vec<serde_json::Value>,
    grants: Vec<serde_json::Value>,
}

fn snapshot_digest(snapshot: &TargetSnapshot) -> String {
    let canonical = serde_json::json!({
        "goal_version": snapshot.goal_version,
        "goal_revision": snapshot.goal_revision,
        "budget_amount": snapshot.budget_amount,
        "budget_currency": snapshot.budget_currency,
        "plan_status": snapshot.plan_status,
        "plan_revision": snapshot.plan_revision,
        "tool_revisions": snapshot.tool_revisions,
        "step_status": snapshot.step_status,
        "step_attempts": snapshot.step_attempts,
        "step_action": snapshot.step_action,
        "step_tool": snapshot.step_tool,
        "step_target_present": snapshot.step_target_present,
        "step_target_digest": snapshot.step_target_digest,
        "step_expected_revision": snapshot.step_expected_revision,
        "wait_condition_present": snapshot.wait_condition_present,
        "wait_condition_digest": snapshot.wait_condition_digest,
        "last_error": snapshot.last_error,
        "projects": snapshot.projects,
        "registry": snapshot.registry,
        "grants": snapshot.grants,
    });
    hex::encode(sha256_hex(&canonical.to_string()))
}

async fn load_step_snapshot(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    step_id: Uuid,
) -> Result<Option<TargetSnapshot>, sqlx::Error> {
    let row = sqlx::query(
        "SELECT
           s.status AS step_status, s.attempts AS step_attempts, s.action AS step_action, s.tool AS step_tool,
           s.target IS NOT NULL AND length(trim(s.target)) > 0 AS step_target_present,
           s.target AS step_target,
           s.expected_revision AS step_expected_revision,
           s.wait_condition IS NOT NULL AND length(trim(s.wait_condition)) > 0 AS wait_condition_present,
           s.wait_condition AS wait_condition,
           s.last_error,
           p.status AS plan_status, p.revision AS plan_revision, p.tool_revisions,
           p.goal_revision,
           g.version AS goal_version, g.budget_amount, g.budget_currency
         FROM goal_plan_steps s
         JOIN goal_plans p ON p.workspace_id = s.workspace_id AND p.id = s.plan_id
         JOIN goals g ON g.workspace_id = p.workspace_id AND g.id = p.goal_id
         WHERE s.workspace_id = $1 AND s.id = $2
         FOR UPDATE",
    )
    .bind(workspace_id)
    .bind(step_id)
    .fetch_optional(&mut **tx)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let goal_id: Uuid = sqlx::query_scalar(
        "SELECT goal_id FROM goal_plan_steps s
         JOIN goal_plans p ON p.workspace_id = s.workspace_id AND p.id = s.plan_id
         WHERE s.workspace_id = $1 AND s.id = $2",
    )
    .bind(workspace_id)
    .bind(step_id)
    .fetch_one(&mut **tx)
    .await?;
    let goal_revision = row.get::<i32, _>("goal_revision");
    let project_rows = sqlx::query(
        "SELECT p.id, p.name, COALESCE(p.head_sha, '') AS head_sha, p.status
         FROM goal_projects gp
         JOIN projects p ON p.workspace_id = gp.workspace_id AND p.id = gp.project_id
         WHERE gp.workspace_id = $1 AND gp.goal_id = $2 AND gp.revision = $3
         ORDER BY p.id
         FOR UPDATE",
    )
    .bind(workspace_id)
    .bind(goal_id)
    .bind(goal_revision)
    .fetch_all(&mut **tx)
    .await?;
    let projects = project_rows
        .iter()
        .map(|project| {
            serde_json::json!({
                "project_id": project.get::<Uuid, _>("id"),
                "name": project.get::<String, _>("name"),
                "head_sha": project.get::<String, _>("head_sha"),
                "status": project.get::<String, _>("status"),
            })
        })
        .collect::<Vec<_>>();
    let mut tool_keys = row
        .get::<serde_json::Value, _>("tool_revisions")
        .as_object()
        .map(|object| object.keys().cloned().collect::<Vec<_>>())
        .unwrap_or_default();
    tool_keys.sort();
    let mut registry = Vec::new();
    for key in tool_keys {
        let registry_row = sqlx::query(
            "SELECT capability, enabled, pilot_allowed, registry_revision FROM tool_registry WHERE key = $1 FOR UPDATE",
        )
        .bind(&key)
        .fetch_optional(&mut **tx)
        .await?;
        registry.push(serde_json::json!({
            "key": key,
            "capability": registry_row.as_ref().map(|row| row.get::<String, _>("capability")).unwrap_or_default(),
            "enabled": registry_row.as_ref().map(|row| row.get::<bool, _>("enabled")).unwrap_or(false),
            "pilot_allowed": registry_row.as_ref().map(|row| row.get::<bool, _>("pilot_allowed")).unwrap_or(false),
            "registry_revision": registry_row.as_ref().map(|row| row.get::<i32, _>("registry_revision")).unwrap_or_default(),
            "present": registry_row.is_some(),
        }));
    }
    let step_tool = row.get::<Option<String>, _>("step_tool");
    let step_capability = step_tool.as_deref().and_then(|step_tool| {
        registry.iter().find_map(|tool| {
            if tool.get("key").and_then(|value| value.as_str()) == Some(step_tool) {
                tool.get("capability")
                    .and_then(|value| value.as_str())
                    .map(str::to_string)
            } else {
                None
            }
        })
    });
    let mut grants = Vec::new();
    if let Some(capability) = step_capability {
        let project_ids = project_rows
            .iter()
            .map(|project| project.get::<Uuid, _>("id"))
            .collect::<Vec<_>>();
        let grant_rows = sqlx::query(
            "SELECT id, revision, uses_consumed, uses_allowed, max_cost_amount, currency,
                    valid_from, valid_until,
                    revoked_at IS NULL AS not_revoked,
                    valid_from <= now() AS validity_started,
                    (valid_until IS NULL OR valid_until > now()) AS validity_open
             FROM tool_grants
             WHERE workspace_id = $1
               AND capability = $2
               AND client_key = ''
               AND (project_id IS NULL OR project_id = ANY($3))
               AND (goal_id IS NULL OR goal_id = $4)
             ORDER BY id
             FOR UPDATE",
        )
        .bind(workspace_id)
        .bind(&capability)
        .bind(&project_ids)
        .bind(goal_id)
        .fetch_all(&mut **tx)
        .await?;
        grants = grant_rows
            .iter()
            .map(|grant| {
                serde_json::json!({
                    "id": grant.get::<Uuid, _>("id"),
                    "revision": grant.get::<i32, _>("revision"),
                    "uses_consumed": grant.get::<i32, _>("uses_consumed"),
                    "uses_allowed": grant.get::<i32, _>("uses_allowed"),
                    "max_cost_amount": grant.get::<Option<i64>, _>("max_cost_amount"),
                    "currency": grant.get::<String, _>("currency"),
                    "valid_from": grant.get::<chrono::DateTime<chrono::Utc>, _>("valid_from").to_rfc3339(),
                    "valid_until": grant.get::<Option<chrono::DateTime<chrono::Utc>>, _>("valid_until").map(|value| value.to_rfc3339()),
                    "not_revoked": grant.get::<bool, _>("not_revoked"),
                    "validity_started": grant.get::<bool, _>("validity_started"),
                    "validity_open": grant.get::<bool, _>("validity_open"),
                })
            })
            .collect();
    }
    let step_target_digest = row
        .get::<Option<String>, _>("step_target")
        .filter(|value| !value.trim().is_empty())
        .map(|value| hex::encode(sha256_hex(&value)));
    let wait_condition_digest = row
        .get::<Option<String>, _>("wait_condition")
        .filter(|value| !value.trim().is_empty())
        .map(|value| hex::encode(sha256_hex(&value)));
    Ok(Some(TargetSnapshot {
        goal_version: row.get("goal_version"),
        goal_revision,
        budget_amount: row.get("budget_amount"),
        budget_currency: row.get("budget_currency"),
        plan_status: row.get("plan_status"),
        plan_revision: row.get("plan_revision"),
        tool_revisions: row.get("tool_revisions"),
        step_status: row.get("step_status"),
        step_attempts: row.get("step_attempts"),
        step_action: row.get("step_action"),
        step_tool: row.get("step_tool"),
        step_target_present: row.get("step_target_present"),
        step_target_digest,
        step_expected_revision: row.get("step_expected_revision"),
        wait_condition_present: row.get("wait_condition_present"),
        wait_condition_digest,
        last_error: row.get("last_error"),
        projects,
        registry,
        grants,
    }))
}

fn alternatives_json() -> serde_json::Value {
    serde_json::json!([
        {
            "key": "hold_for_scope_change",
            "label": "Manter pausa para revisar escopo",
            "summary": "Não cria trabalho novo; o responsável pode editar objetivo/plano ou cancelar depois.",
            "cost_delta_amount": 0,
            "currency": "USD",
            "effect": "hold_paused",
            "consequence": "O passo permanece bloqueado e o plano pausado."
        },
        {
            "key": "retry_once",
            "label": "Repetir este passo uma vez",
            "summary": "Retoma exatamente o passo bloqueado na mesma revisão autorizada.",
            "cost_delta_amount": 0,
            "currency": "USD",
            "effect": "retry_step",
            "consequence": "Cria um único trabalho durável para o passo; nova falha pausa novamente."
        },
        {
            "key": "cancel_plan",
            "label": "Cancelar este plano",
            "summary": "Encerra o plano pausado e cancela trabalhos pendentes antes de qualquer novo efeito.",
            "cost_delta_amount": 0,
            "currency": "USD",
            "effect": "cancel_plan",
            "consequence": "O histórico permanece, mas a retomada do plano deixa de ser permitida."
        }
    ])
}

pub(crate) async fn insert_decision_event(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    decision_id: Uuid,
    event_type: &str,
    actor_user_id: Option<Uuid>,
    payload: serde_json::Value,
) -> Result<(), sqlx::Error> {
    let event_payload = payload.clone();
    sqlx::query(
        "INSERT INTO human_decision_events (workspace_id, id, decision_id, event_type, actor_user_id, payload)
         VALUES ($1,$2,$3,$4,$5,$6)",
    )
    .bind(workspace_id)
    .bind(Uuid::new_v4())
    .bind(decision_id)
    .bind(event_type)
    .bind(actor_user_id)
    .bind(payload)
    .execute(&mut **tx)
    .await?;
    if event_type == "created" {
        crate::agent_routines::enqueue_agent_event_routines_tx(
            tx,
            workspace_id,
            "decision_requested",
            &decision_id.to_string(),
            serde_json::json!({
                "decision_id": decision_id,
                "event_type": event_type,
                "payload": event_payload,
            }),
        )
        .await?;
    }
    Ok(())
}

async fn materialize_plan_decisions(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
) -> Result<(), sqlx::Error> {
    let rows = sqlx::query(
        "SELECT s.id AS step_id, s.seq, s.step_key, s.action, s.tool, s.last_error,
                p.id AS plan_id, p.revision AS plan_revision, p.goal_id,
                g.title AS goal_title
         FROM goal_plan_steps s
         JOIN goal_plans p ON p.workspace_id = s.workspace_id AND p.id = s.plan_id
         JOIN goals g ON g.workspace_id = p.workspace_id AND g.id = p.goal_id
         WHERE s.workspace_id = $1
           AND s.status = 'blocked'
           AND p.status = 'paused'
         ORDER BY s.updated_at DESC
         LIMIT 20",
    )
    .bind(workspace_id)
    .fetch_all(&mut **tx)
    .await?;
    for row in rows {
        let step_id = row.get::<Uuid, _>("step_id");
        let Some(snapshot) = load_step_snapshot(tx, workspace_id, step_id).await? else {
            continue;
        };
        let digest = snapshot_digest(&snapshot);
        let decision_key = format!("plan-step-blocked:{step_id}:{}", &digest[..12]);
        let decision_id = Uuid::new_v4();
        let reason = clean_text(&row.get::<String, _>("last_error"), 220);
        let evidence = serde_json::json!({
            "source": "goal_plan_step_blocked",
            "goal_id": row.get::<Uuid, _>("goal_id"),
            "plan_id": row.get::<Uuid, _>("plan_id"),
            "step_id": step_id,
            "step_seq": row.get::<i32, _>("seq"),
            "step_action": row.get::<String, _>("action"),
            "tool": row.get::<Option<String>, _>("tool"),
            "error": reason,
            "projects": snapshot.projects,
        });
        let inserted = sqlx::query(
            "INSERT INTO human_decisions (
               workspace_id, id, decision_key, kind, status, title, question, alternatives,
               recommendation_key, affected_projects, evidence, cost_delta_amount, currency,
               refusal_effect, target_type, target_id, target_version, target_revision,
               target_digest, goal_id, plan_id, plan_step_id, valid_until, version
             ) VALUES (
               $1,$2,$3,'scope','pending',$4,$5,$6,
               'hold_for_scope_change',$7,$8,0,'USD',
               $9,'goal_plan_step',$10,$11,$12,
               $13,$14,$15,$16,now() + interval '24 hours',1
             ) ON CONFLICT (workspace_id, decision_key) DO NOTHING
             RETURNING id",
        )
        .bind(workspace_id)
        .bind(decision_id)
        .bind(&decision_key)
        .bind(format!(
            "Passo bloqueado em {}",
            clean_text(&row.get::<String, _>("goal_title"), 90)
        ))
        .bind(format!(
            "O passo {} ({}) foi bloqueado: {}. Escolha se o plano deve continuar pausado, repetir esse passo uma vez ou ser cancelado.",
            row.get::<String, _>("step_key"),
            row.get::<String, _>("action"),
            reason
        ))
        .bind(alternatives_json())
        .bind(serde_json::json!(snapshot.projects))
        .bind(evidence)
        .bind("Recusar ou ignorar a decisão mantém o plano pausado, sem novo trabalho, custo de modelo ou efeito no projeto.")
        .bind(step_id)
        .bind(snapshot.goal_version)
        .bind(snapshot.plan_revision)
        .bind(digest)
        .bind(row.get::<Uuid, _>("goal_id"))
        .bind(row.get::<Uuid, _>("plan_id"))
        .bind(step_id)
        .fetch_optional(&mut **tx)
        .await?;
        if let Some(inserted) = inserted {
            insert_decision_event(
                tx,
                workspace_id,
                inserted.get("id"),
                "created",
                None,
                serde_json::json!({"source": "blocked_plan_step", "step_id": step_id}),
            )
            .await?;
        }
        let current_decision_id: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM human_decisions WHERE workspace_id = $1 AND decision_key = $2",
        )
        .bind(workspace_id)
        .bind(&decision_key)
        .fetch_optional(&mut **tx)
        .await?;
        if let Some(current_decision_id) = current_decision_id {
            let superseded = sqlx::query(
                "UPDATE human_decisions
                 SET status = 'superseded', version = version + 1, updated_at = now()
                 WHERE workspace_id = $1 AND plan_step_id = $2 AND id <> $3
                   AND status IN ('pending', 'deferred')
                 RETURNING id, version",
            )
            .bind(workspace_id)
            .bind(step_id)
            .bind(current_decision_id)
            .fetch_all(&mut **tx)
            .await?;
            for old_decision in superseded {
                insert_decision_event(
                    tx,
                    workspace_id,
                    old_decision.get("id"),
                    "superseded",
                    None,
                    serde_json::json!({
                        "reason": "target_digest_changed",
                        "superseded_by": current_decision_id,
                        "version": old_decision.get::<i32, _>("version"),
                    }),
                )
                .await?;
            }
        }
    }
    Ok(())
}

fn decision_json(row: &sqlx::postgres::PgRow) -> serde_json::Value {
    serde_json::json!({
        "id": row.get::<Uuid, _>("id"),
        "decision_key": row.get::<String, _>("decision_key"),
        "kind": row.get::<String, _>("kind"),
        "status": row.get::<String, _>("status"),
        "title": row.get::<String, _>("title"),
        "question": row.get::<String, _>("question"),
        "alternatives": row.get::<serde_json::Value, _>("alternatives"),
        "recommendation_key": row.get::<String, _>("recommendation_key"),
        "affected_projects": row.get::<serde_json::Value, _>("affected_projects"),
        "evidence": row.get::<serde_json::Value, _>("evidence"),
        "cost_delta_amount": row.get::<i64, _>("cost_delta_amount"),
        "currency": row.get::<String, _>("currency"),
        "refusal_effect": row.get::<String, _>("refusal_effect"),
        "target": {
            "type": row.get::<String, _>("target_type"),
            "id": row.get::<Uuid, _>("target_id"),
            "version": row.get::<i32, _>("target_version"),
            "revision": row.get::<i32, _>("target_revision"),
            "digest": row.get::<String, _>("target_digest"),
        },
        "goal_id": row.get::<Option<Uuid>, _>("goal_id"),
        "plan_id": row.get::<Option<Uuid>, _>("plan_id"),
        "plan_step_id": row.get::<Option<Uuid>, _>("plan_step_id"),
        "valid_from": row.get::<chrono::DateTime<chrono::Utc>, _>("valid_from").to_rfc3339(),
        "valid_until": row.get::<chrono::DateTime<chrono::Utc>, _>("valid_until").to_rfc3339(),
        "deferred_until": row.get::<Option<chrono::DateTime<chrono::Utc>>, _>("deferred_until").map(|value| value.to_rfc3339()),
        "created_by_user_id": row.get::<Option<Uuid>, _>("created_by_user_id"),
        "response": {
            "action": row.get::<String, _>("response_action"),
            "alternative_key": row.get::<String, _>("response_alternative_key"),
            "reason": row.get::<String, _>("response_reason"),
            "version": row.get::<Option<i32>, _>("response_version"),
            "digest": row.get::<String, _>("response_digest"),
            "responded_by_user_id": row.get::<Option<Uuid>, _>("responded_by_user_id"),
            "responded_at": row.get::<Option<chrono::DateTime<chrono::Utc>>, _>("responded_at").map(|value| value.to_rfc3339()),
        },
        "applied_at": row.get::<Option<chrono::DateTime<chrono::Utc>>, _>("applied_at").map(|value| value.to_rfc3339()),
        "application_result": row.get::<serde_json::Value, _>("application_result"),
        "saved_rule_id": row.get::<Option<Uuid>, _>("saved_rule_id"),
        "version": row.get::<i32, _>("version"),
        "created_at": row.get::<chrono::DateTime<chrono::Utc>, _>("created_at").to_rfc3339(),
        "updated_at": row.get::<chrono::DateTime<chrono::Utc>, _>("updated_at").to_rfc3339(),
    })
}

pub async fn list_decision_requests(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    let mut tx = match begin_cost_tx(&state, &auth).await {
        Ok(tx) => tx,
        Err(status) => return status.into_response(),
    };
    if materialize_plan_decisions(&mut tx, auth.workspace_id)
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let expired = sqlx::query(
        "SELECT id, target_type, target_id FROM human_decisions
         WHERE workspace_id = $1 AND status = 'pending' AND valid_until <= now()
         FOR UPDATE",
    )
    .bind(auth.workspace_id)
    .fetch_all(&mut *tx)
    .await;
    let Ok(expired) = expired else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    for row in expired {
        let decision_id = row.get::<Uuid, _>("id");
        if row.get::<String, _>("target_type") == "message_send"
            && crate::send_decisions::close_send_request(
                &mut tx,
                auth.workspace_id,
                row.get::<Uuid, _>("target_id"),
                "superseded",
            )
            .await
            .is_err()
        {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        let updated = sqlx::query(
            "UPDATE human_decisions
             SET status = 'expired', version = version + 1, updated_at = now()
             WHERE workspace_id = $1 AND id = $2 AND status = 'pending'",
        )
        .bind(auth.workspace_id)
        .bind(decision_id)
        .execute(&mut *tx)
        .await;
        if updated.is_err()
            || insert_decision_event(
                &mut tx,
                auth.workspace_id,
                decision_id,
                "expired",
                None,
                serde_json::json!({"reason": "validity_elapsed"}),
            )
            .await
            .is_err()
        {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
    }
    let reopened = sqlx::query(
        "UPDATE human_decisions
         SET status = 'pending', deferred_until = NULL, version = version + 1, updated_at = now()
         WHERE workspace_id = $1 AND status = 'deferred' AND deferred_until <= now()
         RETURNING id, version",
    )
    .bind(auth.workspace_id)
    .fetch_all(&mut *tx)
    .await;
    let Ok(reopened) = reopened else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    for row in reopened {
        if insert_decision_event(
            &mut tx,
            auth.workspace_id,
            row.get("id"),
            "reopened",
            None,
            serde_json::json!({"version": row.get::<i32, _>("version")}),
        )
        .await
        .is_err()
        {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
    }
    let rows = sqlx::query(
        "SELECT * FROM human_decisions
         WHERE workspace_id = $1
         ORDER BY CASE status WHEN 'pending' THEN 0 WHEN 'deferred' THEN 1 ELSE 2 END, created_at DESC
         LIMIT 50",
    )
    .bind(auth.workspace_id)
    .fetch_all(&mut *tx)
    .await;
    let Ok(rows) = rows else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let decisions = rows.iter().map(decision_json).collect::<Vec<_>>();
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    Json(serde_json::json!({"decisions": decisions})).into_response()
}

pub async fn get_decision_request(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(decision_id): Path<Uuid>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    let mut tx = match begin_cost_tx(&state, &auth).await {
        Ok(tx) => tx,
        Err(status) => return status.into_response(),
    };
    let row = sqlx::query("SELECT * FROM human_decisions WHERE workspace_id = $1 AND id = $2")
        .bind(auth.workspace_id)
        .bind(decision_id)
        .fetch_optional(&mut *tx)
        .await;
    let row = match row {
        Ok(Some(row)) => row,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let events = sqlx::query(
        "SELECT event_type, actor_user_id, payload, created_at FROM human_decision_events
         WHERE workspace_id = $1 AND decision_id = $2 ORDER BY created_at, id",
    )
    .bind(auth.workspace_id)
    .bind(decision_id)
    .fetch_all(&mut *tx)
    .await;
    let Ok(events) = events else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let events = events
        .iter()
        .map(|event| {
            serde_json::json!({
                "event_type": event.get::<String, _>("event_type"),
                "actor_user_id": event.get::<Option<Uuid>, _>("actor_user_id"),
                "payload": event.get::<serde_json::Value, _>("payload"),
                "created_at": event.get::<chrono::DateTime<chrono::Utc>, _>("created_at").to_rfc3339(),
            })
        })
        .collect::<Vec<_>>();
    let decision = decision_json(&row);
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    Json(serde_json::json!({"decision": decision, "events": events})).into_response()
}

#[derive(Deserialize)]
pub struct RespondDecisionRequest {
    expected_version: i32,
    action: String,
    #[serde(default)]
    alternative_key: String,
    #[serde(default)]
    reason: String,
    #[serde(default)]
    defer_minutes: Option<i64>,
    #[serde(default)]
    recipient_id: Option<Uuid>,
    #[serde(default)]
    destination: Option<String>,
}

fn response_digest(
    decision_id: Uuid,
    auth_user_id: Uuid,
    version: i32,
    action: &str,
    alternative_key: &str,
    target_digest: &str,
    valid_until: &chrono::DateTime<chrono::Utc>,
) -> String {
    let canonical = serde_json::json!({
        "decision_id": decision_id,
        "responded_by_user_id": auth_user_id,
        "expected_version": version,
        "action": action,
        "alternative_key": alternative_key,
        "target_digest": target_digest,
        "valid_until": valid_until.to_rfc3339(),
    });
    hex::encode(sha256_hex(&canonical.to_string()))
}

async fn cancel_pending_plan_jobs(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    plan_id: Uuid,
    reason: &str,
) -> Result<(), String> {
    let cancelled_jobs = sqlx::query(
        "UPDATE job_queue_index queue
         SET state = 'cancelled', lease_owner = NULL, lease_expires_at_unix = NULL, updated_at = now()
         FROM jobs job
         WHERE queue.workspace_id = job.workspace_id AND queue.id = job.id
           AND job.workspace_id = $1 AND job.kind = 'agent.plan_step'
           AND job.payload->>'plan_id' = $2 AND queue.state = 'pending'
         RETURNING queue.id",
    )
    .bind(workspace_id)
    .bind(plan_id.to_string())
    .fetch_all(&mut **tx)
    .await
    .map_err(|error| error.to_string())?;
    for job in cancelled_jobs {
        sqlx::query(
            "INSERT INTO work_transitions (workspace_id, id, job_id, from_state, to_state, reason)
             VALUES ($1,$2,$3,'pending','cancelled',$4)",
        )
        .bind(workspace_id)
        .bind(Uuid::new_v4())
        .bind(job.get::<Uuid, _>("id"))
        .bind(reason)
        .execute(&mut **tx)
        .await
        .map_err(|error| error.to_string())?;
    }
    Ok(())
}

async fn apply_alternative(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    decision_id: Uuid,
    goal_id: Uuid,
    plan_id: Uuid,
    step_id: Uuid,
    effect: &str,
) -> Result<serde_json::Value, String> {
    match effect {
        "hold_paused" => Ok(serde_json::json!({
            "kind": "hold_paused",
            "plan_status": "paused",
            "step_status": "blocked",
        })),
        "cancel_plan" => {
            sqlx::query(
                "UPDATE goal_plans
                 SET status = 'cancelled', cancelled_at = now(), interruption = $3, updated_at = now()
                 WHERE workspace_id = $1 AND id = $2 AND status = 'paused'",
            )
            .bind(workspace_id)
            .bind(plan_id)
            .bind(serde_json::json!({
                "kind": "cancelled",
                "reason": format!("decisão humana {decision_id}"),
            }))
            .execute(&mut **tx)
            .await
            .map_err(|error| error.to_string())?;
            cancel_pending_plan_jobs(
                tx,
                workspace_id,
                plan_id,
                "plano cancelado por decisão humana antes do próximo efeito",
            )
            .await?;
            Ok(serde_json::json!({
                "kind": "cancel_plan",
                "plan_status": "cancelled",
            }))
        }
        "retry_step" => {
            let step = sqlx::query(
                "SELECT seq, step_key, action FROM goal_plan_steps
                 WHERE workspace_id = $1 AND id = $2 AND plan_id = $3 AND status = 'blocked'
                 FOR UPDATE",
            )
            .bind(workspace_id)
            .bind(step_id)
            .bind(plan_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "passo bloqueado não encontrado para retomada".to_string())?;
            let plan = sqlx::query(
                "SELECT revision, goal_version FROM goal_plans
                 WHERE workspace_id = $1 AND id = $2 AND status = 'paused'
                 FOR UPDATE",
            )
            .bind(workspace_id)
            .bind(plan_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "plano pausado não encontrado para retomada".to_string())?;
            sqlx::query(
                "UPDATE goal_plan_steps
                 SET status = 'pending', last_error = '', finished_at = NULL, updated_at = now()
                 WHERE workspace_id = $1 AND id = $2 AND status = 'blocked'",
            )
            .bind(workspace_id)
            .bind(step_id)
            .execute(&mut **tx)
            .await
            .map_err(|error| error.to_string())?;
            let revision = plan.get::<i32, _>("revision");
            let cursor = serde_json::json!({
                "seq": step.get::<i32, _>("seq"),
                "step_id": step_id,
                "step_key": step.get::<String, _>("step_key"),
                "cycle": step.get::<String, _>("action"),
                "revision": revision,
            });
            sqlx::query(
                "UPDATE goal_plans
                 SET status = 'active', cursor = $3, updated_at = now()
                 WHERE workspace_id = $1 AND id = $2 AND status = 'paused'",
            )
            .bind(workspace_id)
            .bind(plan_id)
            .bind(&cursor)
            .execute(&mut **tx)
            .await
            .map_err(|error| error.to_string())?;
            let job_id = Uuid::new_v4();
            let operation_key = format!(
                "plan-step:{plan_id}:r{revision}:step{step_id}:decision-retry:{decision_id}"
            );
            let payload = serde_json::json!({
                "plan_id": plan_id,
                "goal_id": goal_id,
                "expected_goal_version": plan.get::<i32, _>("goal_version"),
                "expected_plan_revision": revision,
                "step_id": step_id,
                "step_seq": step.get::<i32, _>("seq"),
            });
            sqlx::query(
                "INSERT INTO jobs (workspace_id, id, kind, dedupe_key, payload)
                 VALUES ($1,$2,'agent.plan_step',$3,$4)",
            )
            .bind(workspace_id)
            .bind(job_id)
            .bind(&operation_key)
            .bind(&payload)
            .execute(&mut **tx)
            .await
            .map_err(|error| error.to_string())?;
            sqlx::query(
                "INSERT INTO job_queue_index
                 (workspace_id, id, kind, state, priority, run_at_unix, max_attempts)
                 VALUES ($1,$2,'agent.plan_step','pending',75,$3,1)",
            )
            .bind(workspace_id)
            .bind(job_id)
            .bind(chrono::Utc::now().timestamp())
            .execute(&mut **tx)
            .await
            .map_err(|error| error.to_string())?;
            sqlx::query(
                "INSERT INTO work_transitions (workspace_id, id, job_id, to_state, reason)
                 VALUES ($1,$2,$3,'pending','retomada aprovada em decisão humana')",
            )
            .bind(workspace_id)
            .bind(Uuid::new_v4())
            .bind(job_id)
            .execute(&mut **tx)
            .await
            .map_err(|error| error.to_string())?;
            Ok(serde_json::json!({
                "kind": "retry_step",
                "plan_status": "active",
                "step_status": "pending",
                "job_id": job_id,
            }))
        }
        _ => Err("efeito de alternativa desconhecido".into()),
    }
}

#[derive(Deserialize)]
pub struct SaveDecisionRuleRequest {
    expected_version: i32,
    project_id: Uuid,
    approved_excerpt: String,
    rule_text: String,
    #[serde(default)]
    valid_hours: Option<i64>,
}

fn rule_json(row: &sqlx::postgres::PgRow) -> serde_json::Value {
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

fn saved_rule_digest(
    decision_id: Uuid,
    project_id: Uuid,
    approved_excerpt: &str,
    rule_text: &str,
    valid_hours: i64,
) -> String {
    let canonical = serde_json::json!({
        "decision_id": decision_id,
        "project_id": project_id,
        "approved_excerpt": approved_excerpt,
        "rule_text": rule_text,
        "valid_hours": valid_hours,
    });
    hex::encode(sha256_hex(&canonical.to_string()))
}

async fn load_saved_rule(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    rule_id: Uuid,
) -> Result<Option<sqlx::postgres::PgRow>, sqlx::Error> {
    sqlx::query("SELECT * FROM memory_decisions WHERE workspace_id = $1 AND id = $2")
        .bind(workspace_id)
        .bind(rule_id)
        .fetch_optional(&mut **tx)
        .await
}

pub async fn save_decision_rule(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(decision_id): Path<Uuid>,
    Json(request): Json<SaveDecisionRuleRequest>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let approved_excerpt = clean_text(&request.approved_excerpt, 400);
    let rule_text = clean_text(&request.rule_text, 300);
    if approved_excerpt.is_empty() || rule_text.is_empty() {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_decision_rule",
            "trecho aprovado e regra delimitada são obrigatórios",
        );
    }
    let valid_hours = request.valid_hours.unwrap_or(24);
    if !(1..=168).contains(&valid_hours) {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_decision_rule_validity",
            "a regra delimitada precisa expirar entre 1 hora e 7 dias",
        );
    }
    let mut tx = match begin_cost_tx(&state, &auth).await {
        Ok(tx) => tx,
        Err(status) => return status.into_response(),
    };
    let row =
        sqlx::query("SELECT * FROM human_decisions WHERE workspace_id = $1 AND id = $2 FOR UPDATE")
            .bind(auth.workspace_id)
            .bind(decision_id)
            .fetch_optional(&mut *tx)
            .await;
    let row = match row {
        Ok(Some(row)) => row,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if !matches!(
        row.get::<String, _>("status").as_str(),
        "applied" | "refused"
    ) {
        return error(
            StatusCode::CONFLICT,
            "decision_rule_not_terminal",
            "somente uma decisão aplicada ou recusada pode originar uma regra delimitada",
        );
    }
    let digest = saved_rule_digest(
        decision_id,
        request.project_id,
        &approved_excerpt,
        &rule_text,
        valid_hours,
    );
    if let Some(existing_rule_id) = row.get::<Option<Uuid>, _>("saved_rule_id") {
        if row.get::<String, _>("saved_rule_digest") == digest {
            let existing = match load_saved_rule(&mut tx, auth.workspace_id, existing_rule_id).await
            {
                Ok(Some(existing)) => existing,
                Ok(None) => return StatusCode::NOT_FOUND.into_response(),
                Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
            };
            let rule = rule_json(&existing);
            if tx.commit().await.is_err() {
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            }
            return (StatusCode::OK, Json(serde_json::json!({"rule": rule}))).into_response();
        }
        return error(
            StatusCode::CONFLICT,
            "decision_rule_already_saved",
            "esta decisão já possui uma regra delimitada diferente",
        );
    }
    if row.get::<i32, _>("version") != request.expected_version {
        return error(
            StatusCode::CONFLICT,
            "decision_version_conflict",
            "a decisão mudou; recarregue antes de salvar a regra",
        );
    }
    let project_allowed = row
        .get::<serde_json::Value, _>("affected_projects")
        .as_array()
        .is_some_and(|projects| {
            projects.iter().any(|project| {
                project.get("project_id").and_then(|value| value.as_str())
                    == Some(request.project_id.to_string().as_str())
            })
        });
    if !project_allowed {
        return error(
            StatusCode::BAD_REQUEST,
            "decision_rule_project_out_of_scope",
            "a regra precisa ficar limitada a um projeto afetado pela decisão",
        );
    }
    let goal_id = row.get::<Option<Uuid>, _>("goal_id");
    let response_version = row
        .get::<Option<i32>, _>("response_version")
        .unwrap_or_default();
    let target_digest = row.get::<String, _>("target_digest");
    let source_revision = format!(
        "human_decision:{decision_id}:response_version:{response_version}:target:{}",
        &target_digest[..12]
    );
    let rule_id = Uuid::new_v4();
    let valid_until = chrono::Utc::now() + chrono::Duration::hours(valid_hours);
    let inserted = sqlx::query(
        "INSERT INTO memory_decisions (
           workspace_id, id, project_id, goal_id, client_key, approved_excerpt, excerpt_hash,
           decision, source_revision, valid_until, created_by_user_id
         ) VALUES ($1,$2,$3,$4,'',$5,$6,$7,$8,$9,$10)
         RETURNING *",
    )
    .bind(auth.workspace_id)
    .bind(rule_id)
    .bind(request.project_id)
    .bind(goal_id)
    .bind(&approved_excerpt)
    .bind(sha256_hex(&approved_excerpt))
    .bind(&rule_text)
    .bind(&source_revision)
    .bind(valid_until)
    .bind(auth.user_id)
    .fetch_one(&mut *tx)
    .await;
    let inserted = match inserted {
        Ok(inserted) => inserted,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let updated = sqlx::query(
        "UPDATE human_decisions
         SET saved_rule_id = $3, saved_rule_digest = $4, version = version + 1, updated_at = now()
         WHERE workspace_id = $1 AND id = $2 AND saved_rule_id IS NULL",
    )
    .bind(auth.workspace_id)
    .bind(decision_id)
    .bind(rule_id)
    .bind(&digest)
    .execute(&mut *tx)
    .await;
    let updated = match updated {
        Ok(updated) => updated,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if updated.rows_affected() != 1 {
        return error(
            StatusCode::CONFLICT,
            "decision_rule_already_saved",
            "outra regra foi salva primeiro para esta decisão",
        );
    }
    if insert_decision_event(
        &mut tx,
        auth.workspace_id,
        decision_id,
        "rule_saved",
        Some(auth.user_id),
        serde_json::json!({
            "rule_id": rule_id,
            "project_id": request.project_id,
            "goal_id": goal_id,
            "valid_hours": valid_hours,
            "expected_version": request.expected_version,
        }),
    )
    .await
    .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let rule = rule_json(&inserted);
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (StatusCode::CREATED, Json(serde_json::json!({"rule": rule}))).into_response()
}

pub async fn respond_decision_request(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(decision_id): Path<Uuid>,
    Json(request): Json<RespondDecisionRequest>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let action = request.action.trim();
    if !matches!(action, "approve" | "refuse" | "defer") {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_decision_action",
            "ação precisa ser approve, refuse ou defer",
        );
    }
    let reason = clean_text(&request.reason, 300);
    let mut tx = match begin_cost_tx(&state, &auth).await {
        Ok(tx) => tx,
        Err(status) => return status.into_response(),
    };
    let row =
        sqlx::query("SELECT * FROM human_decisions WHERE workspace_id = $1 AND id = $2 FOR UPDATE")
            .bind(auth.workspace_id)
            .bind(decision_id)
            .fetch_optional(&mut *tx)
            .await;
    let row = match row {
        Ok(Some(row)) => row,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if row.get::<String, _>("status") != "pending" {
        return error(
            StatusCode::CONFLICT,
            "decision_not_pending",
            "a decisão já foi respondida, aplicada, expirada ou substituída",
        );
    }
    if row.get::<i32, _>("version") != request.expected_version {
        return error(
            StatusCode::CONFLICT,
            "decision_version_conflict",
            "a decisão mudou; recarregue antes de responder",
        );
    }
    let valid_until = row.get::<chrono::DateTime<chrono::Utc>, _>("valid_until");
    if valid_until <= chrono::Utc::now() {
        if row.get::<String, _>("target_type") == "message_send"
            && crate::send_decisions::close_send_request(
                &mut tx,
                auth.workspace_id,
                row.get::<Uuid, _>("target_id"),
                "superseded",
            )
            .await
            .is_err()
        {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        let updated = sqlx::query(
            "UPDATE human_decisions SET status = 'expired', version = version + 1, updated_at = now()
             WHERE workspace_id = $1 AND id = $2 AND status = 'pending'",
        )
        .bind(auth.workspace_id)
        .bind(decision_id)
        .execute(&mut *tx)
        .await;
        if updated.is_err()
            || insert_decision_event(
                &mut tx,
                auth.workspace_id,
                decision_id,
                "expired",
                Some(auth.user_id),
                serde_json::json!({"expected_version": request.expected_version}),
            )
            .await
            .is_err()
        {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        if tx.commit().await.is_err() {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        return error(
            StatusCode::CONFLICT,
            "decision_expired",
            "a validade da decisão expirou e ela não pode ser aplicada",
        );
    }
    let target_type = row.get::<String, _>("target_type");
    let target_id = row.get::<Uuid, _>("target_id");
    if target_type == "message_send" {
        let evidence = row.get::<serde_json::Value, _>("evidence");
        let expected_recipient = evidence
            .get("recipient_id")
            .and_then(|value| value.as_str())
            .unwrap_or_default();
        let expected_destination = evidence
            .get("recipient_destination")
            .and_then(|value| value.as_str())
            .unwrap_or_default();
        if request
            .recipient_id
            .is_some_and(|recipient| recipient.to_string() != expected_recipient)
            || request
                .destination
                .as_deref()
                .is_some_and(|destination| destination != expected_destination)
        {
            return error(
                StatusCode::CONFLICT,
                "decision_target_mismatch",
                "esta autorização vale somente para o destinatário e destino exibidos; ela não pode ser aplicada a outro destino",
            );
        }
    }
    let step_id = target_id;
    let current_digest = match target_type.as_str() {
        "goal_plan_step" => {
            let snapshot = match load_step_snapshot(&mut tx, auth.workspace_id, target_id).await {
                Ok(Some(snapshot)) => snapshot,
                Ok(None) => {
                    return error(
                        StatusCode::CONFLICT,
                        "decision_target_missing",
                        "o alvo da decisão não existe mais",
                    );
                }
                Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
            };
            snapshot_digest(&snapshot)
        }
        "message_send" => {
            match crate::send_decisions::send_target_digest(&mut tx, auth.workspace_id, target_id)
                .await
            {
                Ok(Some(digest)) => digest,
                Ok(None) => {
                    return error(
                        StatusCode::CONFLICT,
                        "decision_target_missing",
                        "o alvo da decisão não existe mais",
                    );
                }
                Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
            }
        }
        _ => {
            return error(
                StatusCode::CONFLICT,
                "unsupported_decision_target",
                "este tipo de decisão ainda não tem aplicação implementada",
            );
        }
    };
    if current_digest != row.get::<String, _>("target_digest") {
        if target_type == "message_send"
            && crate::send_decisions::close_send_request(
                &mut tx,
                auth.workspace_id,
                target_id,
                "superseded",
            )
            .await
            .is_err()
        {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        let updated = sqlx::query(
            "UPDATE human_decisions SET status = 'superseded', version = version + 1, updated_at = now()
             WHERE workspace_id = $1 AND id = $2 AND status = 'pending'",
        )
        .bind(auth.workspace_id)
        .bind(decision_id)
        .execute(&mut *tx)
        .await;
        if updated.is_err()
            || insert_decision_event(
                &mut tx,
                auth.workspace_id,
                decision_id,
                "superseded",
                Some(auth.user_id),
                serde_json::json!({
                    "expected_version": request.expected_version,
                    "target_digest_before": row.get::<String, _>("target_digest"),
                    "target_digest_now": current_digest,
                }),
            )
            .await
            .is_err()
        {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        if tx.commit().await.is_err() {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        return error(
            StatusCode::CONFLICT,
            "decision_stale",
            "objetivo, plano, orçamento, ferramenta ou HEAD mudaram; a decisão foi invalidada",
        );
    }

    let mut application_result = serde_json::json!({});
    let new_status;
    let mut alternative_key = String::new();
    let mut events = Vec::new();
    if action == "defer" {
        let minutes = request.defer_minutes.unwrap_or(60);
        if !(5..=10_080).contains(&minutes) {
            return error(
                StatusCode::BAD_REQUEST,
                "invalid_defer_window",
                "adiamento precisa ficar entre 5 minutos e 7 dias",
            );
        }
        new_status = "deferred";
        events.push(("deferred", serde_json::json!({"defer_minutes": minutes, "expected_version": request.expected_version})));
        application_result = serde_json::json!({"kind": "deferred", "defer_minutes": minutes});
    } else if action == "refuse" {
        if reason.is_empty() {
            return error(
                StatusCode::BAD_REQUEST,
                "refuse_reason_required",
                "registre o motivo da recusa",
            );
        }
        if target_type == "message_send"
            && crate::send_decisions::close_send_request(
                &mut tx,
                auth.workspace_id,
                target_id,
                "cancelled",
            )
            .await
            .is_err()
        {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        new_status = "refused";
        events.push((
            "refused",
            serde_json::json!({"reason": reason, "expected_version": request.expected_version}),
        ));
        application_result = if target_type == "message_send" {
            serde_json::json!({"kind": "refused", "effect": "rascunho_cancelado_reserva_liberada"})
        } else {
            serde_json::json!({"kind": "refused", "effect": "permanece pausado"})
        };
    } else {
        alternative_key = clean_text(&request.alternative_key, 80);
        let alternatives = row.get::<serde_json::Value, _>("alternatives");
        let alternative = alternatives.as_array().and_then(|items| {
            items.iter().find(|item| {
                item.get("key").and_then(|key| key.as_str()) == Some(alternative_key.as_str())
            })
        });
        let Some(alternative) = alternative else {
            return error(
                StatusCode::BAD_REQUEST,
                "unknown_decision_alternative",
                "escolha uma das alternativas apresentadas",
            );
        };
        let effect = alternative
            .get("effect")
            .and_then(|value| value.as_str())
            .unwrap_or_default();
        application_result = if target_type == "message_send" {
            match crate::send_decisions::apply_send_alternative(
                &mut tx,
                auth.workspace_id,
                decision_id,
                target_id,
                effect,
            )
            .await
            {
                Ok(result) => result,
                Err(reason) if reason == "send_authorization_invalid" => {
                    return error(
                        StatusCode::CONFLICT,
                        "send_authorization_invalid",
                        "destinatário, ambiente, reserva, ferramenta ou estado do objetivo não permitem este envio agora",
                    );
                }
                Err(reason) if reason == "plan_not_entitled" => {
                    return error(
                        StatusCode::FORBIDDEN,
                        "plan_not_entitled",
                        "período de assinatura ativo ausente ou vencido",
                    );
                }
                Err(reason) if reason == "plan_tool_not_included" => {
                    return error(
                        StatusCode::FORBIDDEN,
                        "plan_tool_not_included",
                        "o plano contratado não inclui envio de mensagens neste ambiente",
                    );
                }
                Err(reason) if reason == "plan_message_quota_exceeded" => {
                    return error(
                        StatusCode::CONFLICT,
                        "plan_message_quota_exceeded",
                        "a franquia de mensagens do período está esgotada",
                    );
                }
                Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
            }
        } else {
            match apply_alternative(
                &mut tx,
                auth.workspace_id,
                decision_id,
                row.get::<Uuid, _>("goal_id"),
                row.get::<Uuid, _>("plan_id"),
                step_id,
                effect,
            )
            .await
            {
                Ok(result) => result,
                Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
            }
        };
        new_status = "applied";
        events.push((
            "approved",
            serde_json::json!({"alternative_key": alternative_key}),
        ));
        events.push(("applied", application_result.clone()));
    }

    let digest = response_digest(
        decision_id,
        auth.user_id,
        request.expected_version,
        action,
        &alternative_key,
        &row.get::<String, _>("target_digest"),
        &valid_until,
    );
    let defer_until = if action == "defer" {
        Some(chrono::Utc::now() + chrono::Duration::minutes(request.defer_minutes.unwrap_or(60)))
    } else {
        None
    };
    let updated = sqlx::query(
        "UPDATE human_decisions
         SET status = $3, responded_by_user_id = $4, response_action = $5,
             response_alternative_key = $6, response_reason = $7, response_version = $11, response_digest = $8,
             responded_at = now(), applied_at = CASE WHEN $3 = 'applied' THEN now() ELSE applied_at END,
             application_result = $9, deferred_until = $10,
             version = version + 1, updated_at = now()
         WHERE workspace_id = $1 AND id = $2 AND status = 'pending' AND version = $11",
    )
    .bind(auth.workspace_id)
    .bind(decision_id)
    .bind(new_status)
    .bind(auth.user_id)
    .bind(action)
    .bind(&alternative_key)
    .bind(&reason)
    .bind(&digest)
    .bind(&application_result)
    .bind(defer_until)
    .bind(request.expected_version)
    .execute(&mut *tx)
    .await;
    let updated = match updated {
        Ok(updated) => updated,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if updated.rows_affected() != 1 {
        return error(
            StatusCode::CONFLICT,
            "decision_version_conflict",
            "outra resposta foi aplicada primeiro",
        );
    }
    for (event_type, payload) in events {
        if insert_decision_event(
            &mut tx,
            auth.workspace_id,
            decision_id,
            event_type,
            Some(auth.user_id),
            payload,
        )
        .await
        .is_err()
        {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
    }
    let refreshed =
        sqlx::query("SELECT * FROM human_decisions WHERE workspace_id = $1 AND id = $2")
            .bind(auth.workspace_id)
            .bind(decision_id)
            .fetch_one(&mut *tx)
            .await;
    let Ok(refreshed) = refreshed else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let decision = decision_json(&refreshed);
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (
        StatusCode::OK,
        Json(serde_json::json!({"decision": decision})),
    )
        .into_response()
}
