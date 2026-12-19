use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use fio_model::{ModelPlan, PlanAction, PlanStep, extract_report_fields, validate_plan_json};
use serde::Deserialize;
use sqlx::Row;
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

use crate::AppState;
use crate::auth::{authenticate, valid_csrf};
use crate::costs::begin_cost_tx;

const DEFAULT_MAX_DURATION_MS: i64 = 15 * 60 * 1000;
const DEFAULT_MAX_REPETITIONS: i32 = 3;

#[derive(Deserialize)]
pub struct CreateGoalPlanRequest {
    idempotency_key: String,
    model_invocation_id: Uuid,
}

#[derive(Deserialize)]
pub struct PatchGoalPlanRequest {
    expected_revision: i32,
    intent: String,
    steps: Vec<PlanStep>,
}

#[derive(Deserialize)]
pub struct ActivateGoalPlanRequest {
    expected_revision: i32,
    #[serde(default)]
    acknowledge_questions: bool,
    #[serde(default)]
    resolution_note: String,
    #[serde(default)]
    question_answers: BTreeMap<String, String>,
    max_duration_ms: Option<i64>,
    max_repetitions: Option<i32>,
}

fn error(status: StatusCode, code: &str, message: &str) -> Response {
    (
        status,
        Json(serde_json::json!({"error": code, "message": message})),
    )
        .into_response()
}

fn safe_key(value: &str) -> bool {
    !value.trim().is_empty()
        && value.len() <= 140
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b':'))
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

fn line_field(text: &str, prefixes: &[&str]) -> Option<String> {
    text.lines().find_map(|line| {
        let trimmed = line.trim();
        let lower = trimmed.to_lowercase();
        prefixes.iter().find_map(|prefix| {
            if !lower.starts_with(prefix) || !trimmed.is_char_boundary(prefix.len()) {
                return None;
            }
            let value = trimmed[prefix.len()..]
                .trim_start_matches([':', '=', '-'])
                .trim();
            if value.is_empty() {
                None
            } else {
                Some(clean_text(value, 240))
            }
        })
    })
}

fn extraction_json(
    title: &str,
    request_text: &str,
    expected_outcome: &str,
    budget_amount: i64,
    budget_currency: &str,
    project_names: Vec<String>,
    criteria: Vec<String>,
) -> serde_json::Value {
    let lower = request_text.to_lowercase();
    let deadline = line_field(request_text, &["prazo", "deadline"]);
    let dependencies = line_field(
        request_text,
        &["dependências", "dependencias", "depende de"],
    )
    .map(|value| vec![value])
    .unwrap_or_default();
    let observed = line_field(request_text, &["observado", "bug observado"])
        .unwrap_or_else(|| clean_text(request_text, 240));
    let hypotheses = request_text
        .lines()
        .filter_map(|line| line_field(line, &["hipótese", "hipotese", "causa"]))
        .collect::<Vec<_>>();
    let mut questions = Vec::new();
    let mut ambiguities = Vec::new();
    for marker in [
        "talvez",
        "não sei",
        "as vezes",
        "às vezes",
        "não tenho certeza",
    ] {
        if lower.contains(marker) {
            ambiguities.push(serde_json::json!({"marker": marker, "decision": "human"}));
        }
    }
    if !ambiguities.is_empty() {
        questions.push(serde_json::json!({
            "key": "ambiguidade-do-pedido",
            "kind": "human_decision",
            "input": "text",
            "essential": true,
            "text": "Confirmar a condição ambígua do relato antes de autorizar ações.",
        }));
    }
    if expected_outcome.trim().is_empty() {
        questions.push(serde_json::json!({
            "key": "resultado-ausente",
            "kind": "missing_essential",
            "input": "text",
            "essential": true,
            "text": "Informe o resultado esperado que permite distinguir sucesso de falha.",
        }));
    }
    if criteria.is_empty() {
        questions.push(serde_json::json!({
            "key": "criterio-aceite-ausente",
            "kind": "missing_essential",
            "input": "text",
            "essential": true,
            "text": "Informe ao menos um critério de aceite verificável.",
        }));
    }
    if deadline.is_none()
        && ["urgente", "assim que possível", "quanto antes"]
            .iter()
            .any(|marker| lower.contains(marker))
    {
        questions.push(serde_json::json!({
            "key": "prazo-ambiguo",
            "kind": "missing_essential",
            "input": "text",
            "essential": true,
            "text": "Informe o prazo real ou confirme explicitamente que não há prazo.",
        }));
    }
    let report = extract_report_fields(request_text);
    serde_json::json!({
        "outcome": clean_text(expected_outcome, 300),
        "deadline": deadline,
        "projects": project_names,
        "dependencies": dependencies,
        "max_cost": {"amount": budget_amount, "currency": budget_currency.trim()},
        "acceptance_criteria": criteria,
        "observed_bug": observed,
        "cause_hypotheses": hypotheses,
        "ambiguities": ambiguities,
        "reproduction_steps": report.reproduction_steps,
        "report_expected_result": report.report_expected_result,
        "required_proof": report.required_proof,
        "transcription_confirmed": report.transcription_confirmed,
        "questions": questions,
        "source_title": clean_text(title, 160),
    })
}

fn sanitize_question_answers(
    questions: &serde_json::Value,
    supplied: &BTreeMap<String, String>,
) -> Result<serde_json::Value, Response> {
    let required = questions
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.get("key").and_then(|key| key.as_str()))
                .map(str::to_string)
                .collect::<BTreeSet<_>>()
        })
        .unwrap_or_default();
    if let Some(unknown) = supplied.keys().find(|key| !required.contains(*key)) {
        let unknown = clean_text(unknown, 80);
        return Err(error(
            StatusCode::CONFLICT,
            "unknown_question_answer",
            &format!("a resposta `{unknown}` não pertence a uma pergunta essencial desta revisão"),
        ));
    }
    let mut sanitized = serde_json::Map::new();
    for key in required {
        let answer = supplied
            .get(&key)
            .map(|value| clean_text(value, 240))
            .unwrap_or_default();
        if answer.is_empty() {
            return Err(error(
                StatusCode::CONFLICT,
                "question_answer_required",
                &format!("responda a pergunta essencial `{key}` antes de ativar"),
            ));
        }
        sanitized.insert(key, serde_json::Value::String(answer));
    }
    Ok(serde_json::Value::Object(sanitized))
}

fn resolved_extraction_with_answers(
    extraction: &serde_json::Value,
    answers: &serde_json::Value,
) -> serde_json::Value {
    let mut resolved = extraction.clone();
    let Some(object) = resolved.as_object_mut() else {
        return resolved;
    };
    let Some(answers) = answers.as_object() else {
        return resolved;
    };
    let mut applied = Vec::new();
    for (key, value) in answers {
        let Some(answer) = value.as_str() else {
            continue;
        };
        match key.as_str() {
            "resultado-ausente" => {
                object.insert("outcome".into(), serde_json::json!(answer));
                applied.push(key.clone());
            }
            "criterio-aceite-ausente" => {
                object.insert("acceptance_criteria".into(), serde_json::json!([answer]));
                applied.push(key.clone());
            }
            "prazo-ambiguo" => {
                object.insert("deadline".into(), serde_json::json!(answer));
                applied.push(key.clone());
            }
            "ambiguidade-do-pedido" => {
                object.insert("ambiguity_resolution".into(), serde_json::json!(answer));
                applied.push(key.clone());
            }
            _ => {}
        }
    }
    if !applied.is_empty() {
        object.insert("clarified_by_activation".into(), serde_json::json!(applied));
    }
    resolved
}

async fn known_tools(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
) -> Result<BTreeSet<String>, StatusCode> {
    let rows =
        sqlx::query("SELECT key FROM tool_registry WHERE enabled = true AND pilot_allowed = true")
            .fetch_all(&mut **tx)
            .await;
    match rows {
        Ok(rows) => Ok(rows.iter().map(|row| row.get::<String, _>("key")).collect()),
        Err(_) => Err(StatusCode::SERVICE_UNAVAILABLE),
    }
}

fn validate_editable_plan(
    intent: &str,
    steps: &[PlanStep],
    tools: &BTreeSet<String>,
) -> Result<ModelPlan, Response> {
    let plan = ModelPlan {
        schema_version: fio_model::MODEL_CONTRACT_VERSION,
        intent: intent.trim().to_string(),
        steps: steps.to_vec(),
    };
    let encoded = serde_json::to_vec(&plan).map_err(|_| {
        error(
            StatusCode::BAD_REQUEST,
            "invalid_plan",
            "plano não serializa no esquema tipado",
        )
    })?;
    validate_plan_json(&encoded, tools).map_err(|plan_error| {
        error(
            StatusCode::BAD_REQUEST,
            "invalid_plan",
            match plan_error {
                fio_model::ModelError::InvalidPlan(reason) => reason,
                _ => "plano fora do contrato",
            },
        )
    })?;
    Ok(plan)
}

fn dependency_step_key(predecessor_goal_id: Uuid, criterion_key: &str) -> String {
    let criterion = criterion_key
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_') {
                ch
            } else {
                '-'
            }
        })
        .take(24)
        .collect::<String>()
        .trim_matches('-')
        .to_string();
    format!(
        "dep-{}-{}",
        predecessor_goal_id.simple(),
        if criterion.is_empty() {
            "criterio"
        } else {
            &criterion
        }
    )
    .chars()
    .take(80)
    .collect()
}

fn inject_dependency_wait_steps(
    mut steps: Vec<PlanStep>,
    dependencies: &[(Uuid, String, i32)],
) -> Vec<PlanStep> {
    for (predecessor_goal_id, criterion_key, expected_revision) in dependencies {
        let wait_condition = serde_json::json!({
            "type": "event",
            "event": "goal_dependency",
            "predecessor_goal_id": predecessor_goal_id,
            "criterion_key": criterion_key,
        })
        .to_string();
        let step_key = dependency_step_key(*predecessor_goal_id, criterion_key);
        let already_present = steps.iter().any(|step| {
            step.wait_condition.as_deref() == Some(wait_condition.as_str()) || step.id == step_key
        });
        if already_present {
            continue;
        }
        let position = steps
            .iter()
            .position(|step| step.action == PlanAction::Act)
            .or_else(|| {
                steps
                    .iter()
                    .position(|step| step.action == PlanAction::Verify)
            })
            .or_else(|| {
                steps
                    .iter()
                    .position(|step| step.action == PlanAction::Wait)
            })
            .unwrap_or(steps.len());
        steps.insert(
            position,
            PlanStep {
                id: step_key,
                action: PlanAction::Wait,
                tool: None,
                target: Some(
                    "aguardar prova compatível da dependência antes de qualquer efeito".into(),
                ),
                expected_revision: Some(expected_revision.to_string()),
                max_units: 0,
                required_evidence: vec!["prova compatível da dependência persistida".into()],
                wait_condition: Some(wait_condition),
            },
        );
    }
    steps
}

fn step_insert_values(step: &PlanStep, seq: usize) -> serde_json::Value {
    serde_json::json!({
        "seq": seq,
        "step_key": step.id,
        "action": step.action,
        "tool": step.tool,
        "target": step.target,
        "expected_revision": step.expected_revision,
        "max_units": step.max_units,
        "required_evidence": step.required_evidence,
        "wait_condition": step.wait_condition,
    })
}

async fn insert_steps(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    plan_id: Uuid,
    steps: &[PlanStep],
) -> Result<(), StatusCode> {
    for (index, step) in steps.iter().enumerate() {
        let values = step_insert_values(step, index + 1);
        let inserted = sqlx::query(
            "INSERT INTO goal_plan_steps (
               workspace_id, id, plan_id, seq, step_key, action, tool, target,
               expected_revision, max_units, required_evidence, wait_condition, status
             ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,'pending')",
        )
        .bind(workspace_id)
        .bind(Uuid::new_v4())
        .bind(plan_id)
        .bind(values["seq"].as_i64().unwrap_or(0) as i32)
        .bind(values["step_key"].as_str().unwrap_or(""))
        .bind(values["action"].as_str().unwrap_or(""))
        .bind(values["tool"].as_str())
        .bind(values["target"].as_str())
        .bind(values["expected_revision"].as_str())
        .bind(values["max_units"].as_i64().unwrap_or(0))
        .bind(values["required_evidence"].clone())
        .bind(values["wait_condition"].as_str())
        .execute(&mut **tx)
        .await;
        if inserted.is_err() {
            return Err(StatusCode::SERVICE_UNAVAILABLE);
        }
    }
    Ok(())
}

async fn steps_json(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    plan_id: Uuid,
) -> Result<Vec<serde_json::Value>, StatusCode> {
    let rows = sqlx::query(
        "SELECT * FROM goal_plan_steps
         WHERE workspace_id = $1 AND plan_id = $2 ORDER BY seq",
    )
    .bind(workspace_id)
    .bind(plan_id)
    .fetch_all(&mut **tx)
    .await;
    let rows = rows.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    Ok(rows
        .iter()
        .map(|row| {
            serde_json::json!({
                "id": row.get::<Uuid, _>("id"),
                "seq": row.get::<i32, _>("seq"),
                "step_key": row.get::<String, _>("step_key"),
                "action": row.get::<String, _>("action"),
                "tool": row.get::<Option<String>, _>("tool"),
                "target": row.get::<Option<String>, _>("target"),
                "expected_revision": row.get::<Option<String>, _>("expected_revision"),
                "max_units": row.get::<i64, _>("max_units"),
                "required_evidence": row.get::<serde_json::Value, _>("required_evidence"),
                "wait_condition": row.get::<Option<String>, _>("wait_condition"),
                "status": row.get::<String, _>("status"),
                "attempts": row.get::<i32, _>("attempts"),
                "no_progress_count": row.get::<i32, _>("no_progress_count"),
                "result": row.get::<serde_json::Value, _>("result"),
                "last_error": row.get::<String, _>("last_error"),
            })
        })
        .collect())
}

async fn cancel_pending_plan_jobs(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    plan_id: Uuid,
    reason: &str,
) -> Result<(), StatusCode> {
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
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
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
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    }
    Ok(())
}

fn plan_json(row: &sqlx::postgres::PgRow, steps: Vec<serde_json::Value>) -> serde_json::Value {
    serde_json::json!({
        "id": row.get::<Uuid, _>("id"),
        "goal_id": row.get::<Uuid, _>("goal_id"),
        "model_invocation_id": row.get::<Uuid, _>("model_invocation_id"),
        "goal_version": row.get::<i32, _>("goal_version"),
        "goal_revision": row.get::<i32, _>("goal_revision"),
        "revision": row.get::<i32, _>("revision"),
        "status": row.get::<String, _>("status"),
        "schema_version": row.get::<i32, _>("schema_version"),
        "intent": row.get::<String, _>("intent"),
        "extraction": row.get::<serde_json::Value, _>("extraction"),
        "questions": row.get::<serde_json::Value, _>("questions"),
        "plan": row.get::<serde_json::Value, _>("plan"),
        "cursor": row.get::<serde_json::Value, _>("cursor"),
        "activation_notes": row.get::<serde_json::Value, _>("activation_notes"),
        "tool_revisions": row.get::<serde_json::Value, _>("tool_revisions"),
        "interruption": row.get::<serde_json::Value, _>("interruption"),
        "cancelled_at": row
            .get::<Option<chrono::DateTime<chrono::Utc>>, _>("cancelled_at")
            .map(|value| value.to_rfc3339()),
        "max_duration_ms": row.get::<i64, _>("max_duration_ms"),
        "max_repetitions": row.get::<i32, _>("max_repetitions"),
        "steps": steps,
        "created_at": row.get::<chrono::DateTime<chrono::Utc>, _>("created_at").to_rfc3339(),
        "updated_at": row.get::<chrono::DateTime<chrono::Utc>, _>("updated_at").to_rfc3339(),
        "activated_at": row.get::<Option<chrono::DateTime<chrono::Utc>>, _>("activated_at").map(|value| value.to_rfc3339()),
        "completed_at": row.get::<Option<chrono::DateTime<chrono::Utc>>, _>("completed_at").map(|value| value.to_rfc3339()),
    })
}

pub(crate) struct PlanContinuation {
    pub status: &'static str,
    pub next_step_id: Option<Uuid>,
}

pub(crate) async fn complete_waiting_plan_step_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    plan_id: Uuid,
    step_id: Uuid,
    result: serde_json::Value,
    transition_reason: &str,
) -> Result<Option<PlanContinuation>, sqlx::Error> {
    let plan = sqlx::query(
        "SELECT goal_id, goal_version, goal_revision, revision, status
         FROM goal_plans
         WHERE workspace_id = $1 AND id = $2
         FOR UPDATE",
    )
    .bind(workspace_id)
    .bind(plan_id)
    .fetch_optional(&mut **tx)
    .await?;
    let Some(plan) = plan else {
        return Ok(None);
    };
    if plan.get::<String, _>("status") != "active" {
        return Ok(None);
    }
    let current_goal = sqlx::query(
        "SELECT g.version, r.revision
         FROM goals g
         JOIN LATERAL (
           SELECT revision FROM goal_revisions r
           WHERE r.workspace_id = g.workspace_id AND r.goal_id = g.id
           ORDER BY revision DESC LIMIT 1
         ) r ON true
         WHERE g.workspace_id = $1 AND g.id = $2",
    )
    .bind(workspace_id)
    .bind(plan.get::<Uuid, _>("goal_id"))
    .fetch_optional(&mut **tx)
    .await?;
    let Some(current_goal) = current_goal else {
        return Ok(None);
    };
    if current_goal.get::<i32, _>("version") != plan.get::<i32, _>("goal_version")
        || current_goal.get::<i32, _>("revision") != plan.get::<i32, _>("goal_revision")
    {
        return Ok(None);
    }
    let updated_step = sqlx::query(
        "UPDATE goal_plan_steps
         SET status = 'succeeded', result = $3, finished_at = now(), updated_at = now()
         WHERE workspace_id = $1 AND id = $2 AND plan_id = $4 AND status = 'waiting'",
    )
    .bind(workspace_id)
    .bind(step_id)
    .bind(&result)
    .bind(plan_id)
    .execute(&mut **tx)
    .await?;
    if updated_step.rows_affected() != 1 {
        return Ok(None);
    }
    let next = sqlx::query(
        "SELECT id, seq, step_key, action FROM goal_plan_steps
         WHERE workspace_id = $1 AND plan_id = $2 AND status = 'pending'
         ORDER BY seq LIMIT 1",
    )
    .bind(workspace_id)
    .bind(plan_id)
    .fetch_optional(&mut **tx)
    .await?;
    let revision = plan.get::<i32, _>("revision");
    if let Some(next) = next {
        let next_id = next.get::<Uuid, _>("id");
        let next_seq = next.get::<i32, _>("seq");
        let next_cursor = serde_json::json!({
            "seq": next_seq,
            "step_id": next_id,
            "step_key": next.get::<String, _>("step_key"),
            "cycle": next.get::<String, _>("action"),
            "revision": revision,
        });
        sqlx::query(
            "UPDATE goal_plans SET cursor = $3, updated_at = now() WHERE workspace_id = $1 AND id = $2",
        )
        .bind(workspace_id)
        .bind(plan_id)
        .bind(&next_cursor)
        .execute(&mut **tx)
        .await?;
        let job_id = Uuid::new_v4();
        let operation_key = format!("plan-step:{plan_id}:r{revision}:seq{next_seq}");
        let payload = serde_json::json!({
            "plan_id": plan_id,
            "goal_id": plan.get::<Uuid, _>("goal_id"),
            "expected_goal_version": plan.get::<i32, _>("goal_version"),
            "expected_plan_revision": revision,
            "step_id": next_id,
            "step_seq": next_seq,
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
        .await?;
        sqlx::query(
            "INSERT INTO job_queue_index
             (workspace_id, id, kind, state, priority, run_at_unix, max_attempts)
             VALUES ($1,$2,'agent.plan_step','pending',75,$3,1)",
        )
        .bind(workspace_id)
        .bind(job_id)
        .bind(chrono::Utc::now().timestamp())
        .execute(&mut **tx)
        .await?;
        sqlx::query(
            "INSERT INTO work_transitions (workspace_id, id, job_id, to_state, reason)
             VALUES ($1,$2,$3,'pending',$4)",
        )
        .bind(workspace_id)
        .bind(Uuid::new_v4())
        .bind(job_id)
        .bind(transition_reason)
        .execute(&mut **tx)
        .await?;
        Ok(Some(PlanContinuation {
            status: "active",
            next_step_id: Some(next_id),
        }))
    } else {
        sqlx::query(
            "UPDATE goal_plans
             SET status = 'completed', completed_at = now(), cursor = $3, updated_at = now()
             WHERE workspace_id = $1 AND id = $2",
        )
        .bind(workspace_id)
        .bind(plan_id)
        .bind(serde_json::json!({"cycle":"completed","revision":revision}))
        .execute(&mut **tx)
        .await?;
        Ok(Some(PlanContinuation {
            status: "completed",
            next_step_id: None,
        }))
    }
}

fn dependency_wait_parts(value: Option<&str>) -> Option<(Uuid, String)> {
    let parsed: serde_json::Value = serde_json::from_str(value?).ok()?;
    if parsed.get("type").and_then(|item| item.as_str()) != Some("event")
        || parsed.get("event").and_then(|item| item.as_str()) != Some("goal_dependency")
    {
        return None;
    }
    let predecessor_goal_id = parsed
        .get("predecessor_goal_id")
        .and_then(|item| item.as_str())
        .and_then(|item| Uuid::parse_str(item).ok())?;
    let criterion_key = parsed
        .get("criterion_key")
        .and_then(|item| item.as_str())
        .map(str::trim)
        .filter(|item| !item.is_empty() && item.len() <= 120)?
        .to_string();
    Some((predecessor_goal_id, criterion_key))
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn apply_dependency_signal_to_plan_waits_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    dependent_goal_id: Uuid,
    predecessor_goal_id: Uuid,
    criterion_key: &str,
    signal_type: &str,
    signal_key: &str,
    release_mode: &str,
) -> Result<usize, sqlx::Error> {
    let candidates = sqlx::query(
        "SELECT gp.id AS plan_id, gps.id AS step_id, gps.wait_condition
         FROM goal_plan_steps gps
         JOIN goal_plans gp
           ON gp.workspace_id = gps.workspace_id AND gp.id = gps.plan_id
         JOIN goals g
           ON g.workspace_id = gp.workspace_id AND g.id = gp.goal_id
         JOIN LATERAL (
           SELECT revision FROM goal_revisions current_revision
           WHERE current_revision.workspace_id = g.workspace_id
             AND current_revision.goal_id = g.id
           ORDER BY revision DESC LIMIT 1
         ) current_goal ON true
         WHERE gps.workspace_id = $1
           AND gp.goal_id = $2
           AND gps.status = 'waiting'
           AND gp.status = 'active'
           AND g.version = gp.goal_version
           AND current_goal.revision = gp.goal_revision
           AND gps.wait_condition LIKE '%goal_dependency%'
         ORDER BY gp.id, gps.seq
         FOR UPDATE OF gp, gps",
    )
    .bind(workspace_id)
    .bind(dependent_goal_id)
    .fetch_all(&mut **tx)
    .await?;
    let mut affected = 0;
    for candidate in candidates {
        let wait_condition = candidate.get::<Option<String>, _>("wait_condition");
        let matches_wait = dependency_wait_parts(wait_condition.as_deref()).is_some_and(
            |(wait_predecessor, wait_criterion)| {
                wait_predecessor == predecessor_goal_id && wait_criterion == criterion_key
            },
        );
        if !matches_wait {
            continue;
        }
        let plan_id = candidate.get::<Uuid, _>("plan_id");
        let step_id = candidate.get::<Uuid, _>("step_id");
        let result = serde_json::json!({
            "kind": "dependency_resume",
            "summary": "dependência específica comprovada; continuação enfileirada sem nova inferência",
            "proof": {
                "event": "goal_dependency",
                "predecessor_goal_id": predecessor_goal_id,
                "dependent_goal_id": dependent_goal_id,
                "criterion_key": criterion_key,
                "signal_type": signal_type,
                "signal_key": signal_key,
                "release_mode": release_mode,
                "model_invocations": 0,
            },
        });
        if complete_waiting_plan_step_tx(
            tx,
            workspace_id,
            plan_id,
            step_id,
            result,
            "passo retomado após prova de dependência entre objetivos",
        )
        .await?
        .is_some()
        {
            affected += 1;
        }
    }
    Ok(affected)
}

fn check_wait_parts(value: Option<&str>) -> Option<(Uuid, String, String)> {
    let parsed: serde_json::Value = serde_json::from_str(value?).ok()?;
    if parsed.get("type").and_then(|item| item.as_str()) != Some("event")
        || parsed.get("event").and_then(|item| item.as_str()) != Some("github.check_run")
    {
        return None;
    }
    let project_id = parsed
        .get("project_id")
        .and_then(|item| item.as_str())
        .and_then(|item| Uuid::parse_str(item).ok())?;
    let check_name = parsed
        .get("check_name")
        .and_then(|item| item.as_str())
        .map(str::trim)
        .filter(|item| !item.is_empty() && item.len() <= 160)?
        .to_string();
    let sha = parsed
        .get("sha")
        .and_then(|item| item.as_str())
        .map(str::trim)
        .filter(|item| item.len() >= 7 && item.len() <= 64)?
        .to_string();
    Some((project_id, check_name, sha))
}

pub(crate) async fn apply_check_signal_to_plan_waits_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    project_id: Uuid,
    check_name: &str,
    sha: &str,
    conclusion: &str,
    details_url: Option<&str>,
) -> Result<usize, sqlx::Error> {
    let candidates = sqlx::query(
        "SELECT gp.id AS plan_id, gps.id AS step_id, gps.wait_condition
         FROM goal_plan_steps gps
         JOIN goal_plans gp
           ON gp.workspace_id = gps.workspace_id AND gp.id = gps.plan_id
         JOIN goal_projects link
           ON link.workspace_id = gp.workspace_id
          AND link.goal_id = gp.goal_id
          AND link.revision = gp.goal_revision
          AND link.project_id = $2
         JOIN goals g
           ON g.workspace_id = gp.workspace_id AND g.id = gp.goal_id
         JOIN LATERAL (
           SELECT revision FROM goal_revisions current_revision
           WHERE current_revision.workspace_id = g.workspace_id
             AND current_revision.goal_id = g.id
           ORDER BY revision DESC LIMIT 1
         ) current_goal ON true
         WHERE gps.workspace_id = $1
           AND gps.status = 'waiting'
           AND gp.status = 'active'
           AND g.version = gp.goal_version
           AND current_goal.revision = gp.goal_revision
           AND gps.wait_condition LIKE '%github.check_run%'
         ORDER BY gp.id, gps.seq
         FOR UPDATE OF gp, gps",
    )
    .bind(workspace_id)
    .bind(project_id)
    .fetch_all(&mut **tx)
    .await?;
    let clean_url = details_url.map(|value| clean_text(value, 300));
    let proof = serde_json::json!({
        "event": "github.check_run",
        "project_id": project_id,
        "check_name": check_name,
        "sha": sha,
        "conclusion": conclusion,
        "url": clean_url,
        "evidence_scope": "check_especifico",
        "does_not_prove": ["teste_funcional", "revisao_independente", "publicacao"],
    });
    let mut affected = 0;
    for candidate in candidates {
        let wait_condition = candidate.get::<Option<String>, _>("wait_condition");
        let matches_wait = check_wait_parts(wait_condition.as_deref()).is_some_and(
            |(wait_project, wait_check, wait_sha)| {
                wait_project == project_id && wait_check == check_name && wait_sha == sha
            },
        );
        if !matches_wait {
            continue;
        }
        let plan_id = candidate.get::<Uuid, _>("plan_id");
        let step_id = candidate.get::<Uuid, _>("step_id");
        if conclusion == "success" {
            let result = serde_json::json!({
                "kind": "event_resume",
                "summary": format!("check {check_name} concluído com sucesso em {sha}"),
                "proof": proof,
            });
            let reason = format!("passo retomado após check GitHub {check_name}");
            if complete_waiting_plan_step_tx(tx, workspace_id, plan_id, step_id, result, &reason)
                .await?
                .is_some()
            {
                affected += 1;
            }
        } else {
            let summary = format!(
                "check {check_name} concluído como {conclusion}; decisão humana necessária"
            );
            let result = serde_json::json!({
                "kind": "event_check_failed",
                "summary": summary,
                "proof": proof,
            });
            let updated_step = sqlx::query(
                "UPDATE goal_plan_steps
                 SET status = 'blocked', result = $3, last_error = $4, finished_at = now(), updated_at = now()
                 WHERE workspace_id = $1 AND id = $2 AND plan_id = $5 AND status = 'waiting'",
            )
            .bind(workspace_id)
            .bind(step_id)
            .bind(&result)
            .bind(&summary)
            .bind(plan_id)
            .execute(&mut **tx)
            .await?;
            if updated_step.rows_affected() == 1 {
                let interruption = serde_json::json!({
                    "kind": "event_check_failed",
                    "reason": summary,
                    "resumed": false,
                    "check_name": check_name,
                    "sha": sha,
                });
                sqlx::query(
                    "UPDATE goal_plans
                     SET status = 'paused', interruption = $3, updated_at = now()
                     WHERE workspace_id = $1 AND id = $2 AND status = 'active'",
                )
                .bind(workspace_id)
                .bind(plan_id)
                .bind(&interruption)
                .execute(&mut **tx)
                .await?;
                affected += 1;
            }
        }
    }
    Ok(affected)
}

pub async fn create_goal_plan(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(goal_id): Path<Uuid>,
    Json(request): Json<CreateGoalPlanRequest>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let idempotency_key = request.idempotency_key.trim();
    if !safe_key(idempotency_key) {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_plan_request",
            "chave idempotente curta e segura é obrigatória",
        );
    }
    let mut tx = match begin_cost_tx(&state, &auth).await {
        Ok(tx) => tx,
        Err(status) => return status.into_response(),
    };
    if sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1), hashtext($2))")
        .bind(auth.workspace_id.to_string())
        .bind(format!("goal-plan:{idempotency_key}"))
        .execute(&mut *tx)
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let existing =
        sqlx::query("SELECT * FROM goal_plans WHERE workspace_id = $1 AND idempotency_key = $2")
            .bind(auth.workspace_id)
            .bind(idempotency_key)
            .fetch_optional(&mut *tx)
            .await;
    match existing {
        Ok(Some(row)) => {
            if row.get::<Uuid, _>("goal_id") != goal_id
                || row.get::<Uuid, _>("model_invocation_id") != request.model_invocation_id
            {
                return error(
                    StatusCode::CONFLICT,
                    "idempotency_conflict",
                    "a chave já foi usada com outro objetivo ou invocação",
                );
            }
            let steps = match steps_json(&mut tx, auth.workspace_id, row.get("id")).await {
                Ok(steps) => steps,
                Err(status) => return status.into_response(),
            };
            let response = plan_json(&row, steps);
            let _ = tx.commit().await;
            return (StatusCode::OK, Json(response)).into_response();
        }
        Ok(None) => {}
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }

    let goal = sqlx::query(
        "SELECT g.id, g.version, g.budget_amount, trim(g.budget_currency) AS budget_currency,
                r.revision, r.title, r.request_text, r.expected_outcome
         FROM goals g
         JOIN LATERAL (
           SELECT revision, title, request_text, expected_outcome FROM goal_revisions r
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
    let invocation = sqlx::query(
        "SELECT id, goal_id, status, plan, goal_version, goal_revision FROM model_invocations
         WHERE workspace_id = $1 AND id = $2
         FOR UPDATE",
    )
    .bind(auth.workspace_id)
    .bind(request.model_invocation_id)
    .fetch_optional(&mut *tx)
    .await;
    let invocation = match invocation {
        Ok(Some(invocation)) => invocation,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if invocation.get::<Uuid, _>("goal_id") != goal_id
        || invocation.get::<String, _>("status") != "succeeded"
    {
        return error(
            StatusCode::CONFLICT,
            "invocation_not_ready",
            "somente inferência concluída do mesmo objetivo pode gerar plano",
        );
    }
    let source_goal_version = invocation.get::<Option<i32>, _>("goal_version");
    let source_goal_revision = invocation.get::<Option<i32>, _>("goal_revision");
    if source_goal_version.is_none() || source_goal_revision.is_none() {
        return error(
            StatusCode::CONFLICT,
            "invocation_source_missing",
            "a inferência não preserva a versão do objetivo que autorizou o plano",
        );
    }
    let tools = match known_tools(&mut tx).await {
        Ok(tools) => tools,
        Err(status) => return status.into_response(),
    };
    let plan_value = invocation.get::<serde_json::Value, _>("plan");
    let plan_bytes = match serde_json::to_vec(&plan_value) {
        Ok(bytes) => bytes,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let model_plan = match validate_plan_json(&plan_bytes, &tools) {
        Ok(plan) => plan,
        Err(_) => {
            return error(
                StatusCode::CONFLICT,
                "plan_invalid",
                "a inferência concluída não contém plano estruturado válido",
            );
        }
    };
    let dependency_rows = sqlx::query(
        "SELECT predecessor_goal_id, criterion_key, expected_revision
         FROM dependencies
         WHERE workspace_id = $1 AND dependent_goal_id = $2 AND status = 'active' AND release_mode = 'wait_fix'
         ORDER BY created_at, predecessor_goal_id, criterion_key",
    )
    .bind(auth.workspace_id)
    .bind(goal_id)
    .fetch_all(&mut *tx)
    .await;
    let Ok(dependency_rows) = dependency_rows else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let dependencies = dependency_rows
        .iter()
        .map(|row| {
            (
                row.get::<Uuid, _>("predecessor_goal_id"),
                row.get::<String, _>("criterion_key"),
                row.get::<i32, _>("expected_revision"),
            )
        })
        .collect::<Vec<_>>();
    let augmented_steps = inject_dependency_wait_steps(model_plan.steps.clone(), &dependencies);
    let model_plan = match validate_editable_plan(&model_plan.intent, &augmented_steps, &tools) {
        Ok(plan) => plan,
        Err(response) => return response,
    };
    let stored_plan_value = match serde_json::to_value(&model_plan) {
        Ok(value) => value,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let project_names = sqlx::query(
        "SELECT p.name FROM goal_projects gp
         JOIN projects p ON p.workspace_id = gp.workspace_id AND p.id = gp.project_id
         WHERE gp.workspace_id = $1 AND gp.goal_id = $2 AND gp.revision = $3
         ORDER BY p.name",
    )
    .bind(auth.workspace_id)
    .bind(goal_id)
    .bind(goal.get::<i32, _>("revision"))
    .fetch_all(&mut *tx)
    .await
    .map(|rows| {
        rows.iter()
            .map(|row| row.get::<String, _>("name"))
            .collect::<Vec<_>>()
    })
    .unwrap_or_default();
    let criteria = sqlx::query(
        "SELECT description FROM criteria
         WHERE workspace_id = $1 AND goal_id = $2 AND revision = $3 ORDER BY criterion_key",
    )
    .bind(auth.workspace_id)
    .bind(goal_id)
    .bind(goal.get::<i32, _>("revision"))
    .fetch_all(&mut *tx)
    .await
    .map(|rows| {
        rows.iter()
            .map(|row| clean_text(row.get::<String, _>("description").as_str(), 200))
            .collect::<Vec<_>>()
    })
    .unwrap_or_default();
    let extraction = extraction_json(
        goal.get::<String, _>("title").as_str(),
        goal.get::<String, _>("request_text").as_str(),
        goal.get::<String, _>("expected_outcome").as_str(),
        goal.get::<i64, _>("budget_amount"),
        goal.get::<String, _>("budget_currency").as_str(),
        project_names,
        criteria,
    );
    let questions = extraction
        .get("questions")
        .cloned()
        .unwrap_or_else(|| serde_json::json!([]));
    let plan_id = Uuid::new_v4();
    let inserted = sqlx::query(
        "INSERT INTO goal_plans (
           workspace_id, id, goal_id, model_invocation_id, goal_version, goal_revision,
           idempotency_key, revision, status, schema_version, intent, extraction, questions,
           plan, cursor, max_duration_ms, max_repetitions, created_by_user_id
         ) VALUES ($1,$2,$3,$4,$5,$6,$7,1,'draft',1,$8,$9,$10,$11,'{}',$12,$13,$14)
         RETURNING *",
    )
    .bind(auth.workspace_id)
    .bind(plan_id)
    .bind(goal_id)
    .bind(request.model_invocation_id)
    .bind(source_goal_version.unwrap_or_default())
    .bind(source_goal_revision.unwrap_or_default())
    .bind(idempotency_key)
    .bind(&model_plan.intent)
    .bind(&extraction)
    .bind(&questions)
    .bind(&stored_plan_value)
    .bind(DEFAULT_MAX_DURATION_MS)
    .bind(DEFAULT_MAX_REPETITIONS)
    .bind(auth.user_id)
    .fetch_optional(&mut *tx)
    .await;
    let row = match inserted {
        Ok(Some(row)) => row,
        _ => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let revision_inserted = sqlx::query(
        "INSERT INTO goal_plan_revisions (
           workspace_id, plan_id, revision, intent, extraction, questions, plan, created_by_user_id
         ) VALUES ($1,$2,1,$3,$4,$5,$6,$7)",
    )
    .bind(auth.workspace_id)
    .bind(plan_id)
    .bind(&model_plan.intent)
    .bind(&extraction)
    .bind(&questions)
    .bind(&stored_plan_value)
    .bind(auth.user_id)
    .execute(&mut *tx)
    .await;
    if revision_inserted.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if let Err(status) = insert_steps(&mut tx, auth.workspace_id, plan_id, &model_plan.steps).await
    {
        return status.into_response();
    }
    let steps = match steps_json(&mut tx, auth.workspace_id, plan_id).await {
        Ok(steps) => steps,
        Err(status) => return status.into_response(),
    };
    let response = plan_json(&row, steps);
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (StatusCode::CREATED, Json(response)).into_response()
}

pub async fn list_goal_plans(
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
        "SELECT * FROM goal_plans WHERE workspace_id = $1 AND goal_id = $2
         ORDER BY created_at DESC, id DESC LIMIT 20",
    )
    .bind(auth.workspace_id)
    .bind(goal_id)
    .fetch_all(&mut *tx)
    .await;
    let rows = match rows {
        Ok(rows) => rows,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let mut output = Vec::new();
    for row in &rows {
        let steps = match steps_json(&mut tx, auth.workspace_id, row.get("id")).await {
            Ok(steps) => steps,
            Err(status) => return status.into_response(),
        };
        output.push(plan_json(row, steps));
    }
    let _ = tx.commit().await;
    Json(output).into_response()
}

pub async fn patch_goal_plan(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(plan_id): Path<Uuid>,
    Json(request): Json<PatchGoalPlanRequest>,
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
    let row =
        sqlx::query("SELECT * FROM goal_plans WHERE workspace_id = $1 AND id = $2 FOR UPDATE")
            .bind(auth.workspace_id)
            .bind(plan_id)
            .fetch_optional(&mut *tx)
            .await;
    let row = match row {
        Ok(Some(row)) => row,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if row.get::<String, _>("status") != "draft" {
        return error(
            StatusCode::CONFLICT,
            "plan_not_editable",
            "somente rascunho pode ser editado; pause ou crie nova revisão a partir de outra inferência",
        );
    }
    if row.get::<i32, _>("revision") != request.expected_revision {
        return error(
            StatusCode::CONFLICT,
            "revision_conflict",
            "o rascunho mudou em outra sessão; recarregue antes de editar",
        );
    }
    let tools = match known_tools(&mut tx).await {
        Ok(tools) => tools,
        Err(status) => return status.into_response(),
    };
    let model_plan = match validate_editable_plan(&request.intent, &request.steps, &tools) {
        Ok(plan) => plan,
        Err(response) => return response,
    };
    let plan_value = match serde_json::to_value(&model_plan) {
        Ok(value) => value,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let new_revision = row.get::<i32, _>("revision") + 1;
    let extraction = row.get::<serde_json::Value, _>("extraction");
    let questions = row.get::<serde_json::Value, _>("questions");
    let revision_inserted = sqlx::query(
        "INSERT INTO goal_plan_revisions (
           workspace_id, plan_id, revision, intent, extraction, questions, plan, created_by_user_id
         ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8)",
    )
    .bind(auth.workspace_id)
    .bind(plan_id)
    .bind(new_revision)
    .bind(&model_plan.intent)
    .bind(&extraction)
    .bind(&questions)
    .bind(&plan_value)
    .bind(auth.user_id)
    .execute(&mut *tx)
    .await;
    if revision_inserted.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let deleted =
        sqlx::query("DELETE FROM goal_plan_steps WHERE workspace_id = $1 AND plan_id = $2")
            .bind(auth.workspace_id)
            .bind(plan_id)
            .execute(&mut *tx)
            .await;
    if deleted.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if let Err(status) = insert_steps(&mut tx, auth.workspace_id, plan_id, &model_plan.steps).await
    {
        return status.into_response();
    }
    let updated = sqlx::query(
        "UPDATE goal_plans
         SET revision = $3, intent = $4, plan = $5, updated_at = now()
         WHERE workspace_id = $1 AND id = $2 AND revision = $6 AND status = 'draft'
         RETURNING *",
    )
    .bind(auth.workspace_id)
    .bind(plan_id)
    .bind(new_revision)
    .bind(&model_plan.intent)
    .bind(&plan_value)
    .bind(request.expected_revision)
    .fetch_optional(&mut *tx)
    .await;
    let row = match updated {
        Ok(Some(row)) => row,
        _ => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let steps = match steps_json(&mut tx, auth.workspace_id, plan_id).await {
        Ok(steps) => steps,
        Err(status) => return status.into_response(),
    };
    let response = plan_json(&row, steps);
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (StatusCode::OK, Json(response)).into_response()
}

pub async fn activate_goal_plan(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(plan_id): Path<Uuid>,
    Json(request): Json<ActivateGoalPlanRequest>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let max_duration = request.max_duration_ms.unwrap_or(DEFAULT_MAX_DURATION_MS);
    let max_repetitions = request.max_repetitions.unwrap_or(DEFAULT_MAX_REPETITIONS);
    if !(1_000..=3_600_000).contains(&max_duration) || !(1..=100).contains(&max_repetitions) {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_execution_limit",
            "duração e repetições precisam ficar dentro dos limites do contrato",
        );
    }
    let mut tx = match begin_cost_tx(&state, &auth).await {
        Ok(tx) => tx,
        Err(status) => return status.into_response(),
    };
    let row =
        sqlx::query("SELECT * FROM goal_plans WHERE workspace_id = $1 AND id = $2 FOR UPDATE")
            .bind(auth.workspace_id)
            .bind(plan_id)
            .fetch_optional(&mut *tx)
            .await;
    let row = match row {
        Ok(Some(row)) => row,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if row.get::<String, _>("status") != "draft" {
        return error(
            StatusCode::CONFLICT,
            "plan_not_activatable",
            "somente um rascunho revisado pode ser ativado",
        );
    }
    if row.get::<i32, _>("revision") != request.expected_revision {
        return error(
            StatusCode::CONFLICT,
            "revision_conflict",
            "o rascunho mudou; revise a versão atual antes de ativar",
        );
    }
    let questions = row.get::<serde_json::Value, _>("questions");
    let resolution_note = clean_text(&request.resolution_note, 240);
    let has_questions = questions.as_array().is_some_and(|items| !items.is_empty());
    if has_questions && !request.acknowledge_questions {
        return error(
            StatusCode::CONFLICT,
            "questions_unacknowledged",
            "há perguntas essenciais reservadas para decisão humana",
        );
    }
    let question_answers = match sanitize_question_answers(&questions, &request.question_answers) {
        Ok(answers) => answers,
        Err(response) => return response,
    };
    let resolved_extraction = resolved_extraction_with_answers(
        &row.get::<serde_json::Value, _>("extraction"),
        &question_answers,
    );
    let goal_id = row.get::<Uuid, _>("goal_id");
    let dependency_rows = sqlx::query(
        "SELECT predecessor_goal_id, criterion_key
         FROM dependencies
         WHERE workspace_id = $1 AND dependent_goal_id = $2 AND status = 'active' AND release_mode = 'wait_fix'",
    )
    .bind(auth.workspace_id)
    .bind(goal_id)
    .fetch_all(&mut *tx)
    .await;
    let Ok(dependency_rows) = dependency_rows else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    for dependency in dependency_rows {
        let wait_condition = serde_json::json!({
            "type": "event",
            "event": "goal_dependency",
            "predecessor_goal_id": dependency.get::<Uuid, _>("predecessor_goal_id"),
            "criterion_key": dependency.get::<String, _>("criterion_key"),
        })
        .to_string();
        let wait_exists = sqlx::query_scalar::<_, i32>(
            "SELECT 1 FROM goal_plan_steps
             WHERE workspace_id = $1 AND plan_id = $2 AND action = 'wait' AND wait_condition = $3
             LIMIT 1",
        )
        .bind(auth.workspace_id)
        .bind(plan_id)
        .bind(&wait_condition)
        .fetch_optional(&mut *tx)
        .await;
        match wait_exists {
            Ok(Some(_)) => {}
            Ok(None) => {
                return error(
                    StatusCode::CONFLICT,
                    "dependency_wait_missing",
                    "a dependência ativa exige passo de espera correspondente antes da ativação",
                );
            }
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        }
    }
    if sqlx::query("SELECT pg_advisory_xact_lock(hashtext('goal-plan-active'), hashtext($1))")
        .bind(goal_id.to_string())
        .execute(&mut *tx)
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if sqlx::query("SELECT pg_advisory_xact_lock(hashtext('goal-plan-simultaneous'), hashtext($1))")
        .bind(auth.workspace_id.to_string())
        .execute(&mut *tx)
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let first_step = sqlx::query(
        "SELECT id, seq, step_key, action FROM goal_plan_steps
         WHERE workspace_id = $1 AND plan_id = $2 AND status = 'pending'
         ORDER BY seq LIMIT 1",
    )
    .bind(auth.workspace_id)
    .bind(plan_id)
    .fetch_optional(&mut *tx)
    .await;
    let first_step = match first_step {
        Ok(Some(step)) => step,
        Ok(None) => {
            return error(
                StatusCode::CONFLICT,
                "plan_without_pending_step",
                "o plano não tem passo pendente para iniciar",
            );
        }
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let active_exists = sqlx::query(
        "SELECT 1 AS found FROM goal_plans
         WHERE workspace_id = $1 AND goal_id = $2 AND status = 'active' AND id <> $3",
    )
    .bind(auth.workspace_id)
    .bind(goal_id)
    .bind(plan_id)
    .fetch_optional(&mut *tx)
    .await;
    match active_exists {
        Ok(Some(_)) => {
            return error(
                StatusCode::CONFLICT,
                "active_plan_exists",
                "já existe plano ativo para este objetivo",
            );
        }
        Ok(None) => {}
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
    let simultaneous_limit = match sqlx::query_scalar::<_, i32>(
        "SELECT simultaneous_limit FROM workspace_notification_preferences WHERE workspace_id = $1",
    )
    .bind(auth.workspace_id)
    .fetch_optional(&mut *tx)
    .await
    {
        Ok(value) => value.unwrap_or(2),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let active_plans = sqlx::query_scalar::<_, i64>(
        "SELECT count(DISTINCT goal_id) FROM goal_plans WHERE workspace_id = $1 AND status = 'active'",
    )
    .bind(auth.workspace_id)
    .fetch_one(&mut *tx)
    .await;
    match active_plans {
        Ok(count) if count >= simultaneous_limit as i64 => {
            return error(
                StatusCode::CONFLICT,
                "simultaneous_limit_reached",
                "o limite simultâneo do espaço já está ocupado; aguarde ou ajuste as preferências",
            );
        }
        Ok(_) => {}
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
    let current_goal = sqlx::query(
        "SELECT g.version, r.revision
         FROM goals g
         JOIN LATERAL (
           SELECT revision FROM goal_revisions r
           WHERE r.workspace_id = g.workspace_id AND r.goal_id = g.id
           ORDER BY revision DESC LIMIT 1
         ) r ON true
         WHERE g.workspace_id = $1 AND g.id = $2",
    )
    .bind(auth.workspace_id)
    .bind(goal_id)
    .fetch_optional(&mut *tx)
    .await;
    match current_goal {
        Ok(Some(current))
            if current.get::<i32, _>("version") == row.get::<i32, _>("goal_version")
                && current.get::<i32, _>("revision") == row.get::<i32, _>("goal_revision") => {}
        Ok(Some(_)) => {
            return error(
                StatusCode::CONFLICT,
                "stale_plan",
                "o objetivo mudou depois da inferência; gere e revise um novo plano",
            );
        }
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
    let tool_keys: Vec<String> = match sqlx::query_scalar(
        "SELECT DISTINCT tool FROM goal_plan_steps
         WHERE workspace_id = $1 AND plan_id = $2 AND tool IS NOT NULL
         ORDER BY tool",
    )
    .bind(auth.workspace_id)
    .bind(plan_id)
    .fetch_all(&mut *tx)
    .await
    {
        Ok(keys) => keys,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let mut tool_revisions = serde_json::Map::new();
    if !tool_keys.is_empty() {
        let registry_rows = match sqlx::query(
            "SELECT key, enabled, pilot_allowed, registry_revision
             FROM tool_registry WHERE key = ANY($1)
             ORDER BY key
             FOR UPDATE",
        )
        .bind(&tool_keys)
        .fetch_all(&mut *tx)
        .await
        {
            Ok(rows) => rows,
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
        if registry_rows.len() != tool_keys.len()
            || registry_rows.iter().any(|registry| {
                !registry.get::<bool, _>("enabled") || !registry.get::<bool, _>("pilot_allowed")
            })
        {
            return error(
                StatusCode::CONFLICT,
                "tool_unavailable",
                "uma ferramenta do plano está ausente, desabilitada ou fora do piloto",
            );
        }
        for registry in registry_rows {
            tool_revisions.insert(
                registry.get::<String, _>("key"),
                serde_json::json!(registry.get::<i32, _>("registry_revision")),
            );
        }
    }
    let tool_revisions = serde_json::Value::Object(tool_revisions);
    let cursor = serde_json::json!({
        "seq": first_step.get::<i32, _>("seq"),
        "step_id": first_step.get::<Uuid, _>("id"),
        "step_key": first_step.get::<String, _>("step_key"),
        "cycle": first_step.get::<String, _>("action"),
        "revision": row.get::<i32, _>("revision"),
    });
    let updated = sqlx::query(
        "UPDATE goal_plans
         SET status = 'active', cursor = $3, max_duration_ms = $4, max_repetitions = $5,
             activation_notes = $7, tool_revisions = $8, activated_at = now(), updated_at = now()
         WHERE workspace_id = $1 AND id = $2 AND revision = $6 AND status = 'draft'
         RETURNING *",
    )
    .bind(auth.workspace_id)
    .bind(plan_id)
    .bind(&cursor)
    .bind(max_duration)
    .bind(max_repetitions)
    .bind(request.expected_revision)
    .bind(serde_json::json!({
        "resolution_note": resolution_note,
        "question_answers": question_answers,
        "resolved_extraction": resolved_extraction,
        "answer_schema_version": 1,
        "answered_by_user_id": auth.user_id,
    }))
    .bind(&tool_revisions)
    .fetch_optional(&mut *tx)
    .await;
    let row = match updated {
        Ok(Some(row)) => row,
        Ok(None) => return StatusCode::CONFLICT.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let job_id = Uuid::new_v4();
    let operation_key = format!("plan-step:{plan_id}:r{}", row.get::<i32, _>("revision"));
    let goal_version: i32 =
        match sqlx::query_scalar("SELECT version FROM goals WHERE workspace_id = $1 AND id = $2")
            .bind(auth.workspace_id)
            .bind(goal_id)
            .fetch_optional(&mut *tx)
            .await
        {
            Ok(Some(version)) => version,
            Ok(None) => return StatusCode::NOT_FOUND.into_response(),
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
    let payload = serde_json::json!({
        "plan_id": plan_id,
        "goal_id": goal_id,
        "expected_goal_version": goal_version,
        "expected_plan_revision": row.get::<i32, _>("revision"),
        "step_id": first_step.get::<Uuid, _>("id"),
        "step_seq": first_step.get::<i32, _>("seq"),
    });
    let job_inserted = sqlx::query(
        "INSERT INTO jobs (workspace_id, id, kind, dedupe_key, payload)
         VALUES ($1,$2,'agent.plan_step',$3,$4)",
    )
    .bind(auth.workspace_id)
    .bind(job_id)
    .bind(&operation_key)
    .bind(&payload)
    .execute(&mut *tx)
    .await;
    if job_inserted.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let now_unix = chrono::Utc::now().timestamp();
    let index_inserted = sqlx::query(
        "INSERT INTO job_queue_index
         (workspace_id, id, kind, state, priority, run_at_unix, max_attempts)
         VALUES ($1,$2,'agent.plan_step','pending',75,$3,1)",
    )
    .bind(auth.workspace_id)
    .bind(job_id)
    .bind(now_unix)
    .execute(&mut *tx)
    .await;
    if index_inserted.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let transition = sqlx::query(
        "INSERT INTO work_transitions (workspace_id, id, job_id, to_state, reason)
         VALUES ($1,$2,$3,'pending','plano revisado ativado para execução somente leitura')",
    )
    .bind(auth.workspace_id)
    .bind(Uuid::new_v4())
    .bind(job_id)
    .execute(&mut *tx)
    .await;
    if transition.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let steps = match steps_json(&mut tx, auth.workspace_id, plan_id).await {
        Ok(steps) => steps,
        Err(status) => return status.into_response(),
    };
    let response = plan_json(&row, steps);
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (StatusCode::OK, Json(response)).into_response()
}

#[derive(Deserialize)]
pub struct InterruptGoalPlanRequest {
    expected_revision: i32,
    reason: String,
}

pub async fn interrupt_goal_plan(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(plan_id): Path<Uuid>,
    Json(request): Json<InterruptGoalPlanRequest>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let reason = clean_text(&request.reason, 240);
    if reason.is_empty() {
        return error(
            StatusCode::BAD_REQUEST,
            "interruption_reason_required",
            "registre o motivo da interrupção",
        );
    }
    let mut tx = match begin_cost_tx(&state, &auth).await {
        Ok(tx) => tx,
        Err(status) => return status.into_response(),
    };
    let updated = sqlx::query(
        "UPDATE goal_plans
         SET status = 'paused', interruption = $4, updated_at = now()
         WHERE workspace_id = $1 AND id = $2 AND revision = $3 AND status = 'active'
         RETURNING *",
    )
    .bind(auth.workspace_id)
    .bind(plan_id)
    .bind(request.expected_revision)
    .bind(serde_json::json!({
        "kind": "manual_interrupt",
        "reason": reason,
    }))
    .fetch_optional(&mut *tx)
    .await;
    let row = match updated {
        Ok(Some(row)) => row,
        Ok(None) => {
            return error(
                StatusCode::CONFLICT,
                "interrupt_conflict",
                "somente o plano ativo na revisão esperada pode ser interrompido",
            );
        }
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if cancel_pending_plan_jobs(
        &mut tx,
        auth.workspace_id,
        plan_id,
        "plano interrompido antes do efeito",
    )
    .await
    .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let steps = match steps_json(&mut tx, auth.workspace_id, plan_id).await {
        Ok(steps) => steps,
        Err(status) => return status.into_response(),
    };
    let response = plan_json(&row, steps);
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (StatusCode::OK, Json(response)).into_response()
}

#[derive(Deserialize)]
pub struct CancelGoalPlanRequest {
    expected_revision: i32,
    reason: String,
}

pub async fn cancel_goal_plan(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(plan_id): Path<Uuid>,
    Json(request): Json<CancelGoalPlanRequest>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let reason = clean_text(&request.reason, 240);
    if reason.is_empty() {
        return error(
            StatusCode::BAD_REQUEST,
            "cancel_reason_required",
            "registre o motivo do cancelamento",
        );
    }
    let mut tx = match begin_cost_tx(&state, &auth).await {
        Ok(tx) => tx,
        Err(status) => return status.into_response(),
    };
    let updated = sqlx::query(
        "UPDATE goal_plans
         SET status = 'cancelled', cancelled_at = now(), interruption = $4, updated_at = now()
         WHERE workspace_id = $1 AND id = $2 AND revision = $3 AND status IN ('active','paused')
         RETURNING *",
    )
    .bind(auth.workspace_id)
    .bind(plan_id)
    .bind(request.expected_revision)
    .bind(serde_json::json!({
        "kind": "cancelled",
        "reason": reason,
    }))
    .fetch_optional(&mut *tx)
    .await;
    let row = match updated {
        Ok(Some(row)) => row,
        Ok(None) => {
            return error(
                StatusCode::CONFLICT,
                "cancel_conflict",
                "somente um plano ativo ou pausado na revisão esperada pode ser cancelado",
            );
        }
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if cancel_pending_plan_jobs(
        &mut tx,
        auth.workspace_id,
        plan_id,
        "plano cancelado antes do efeito",
    )
    .await
    .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let steps = match steps_json(&mut tx, auth.workspace_id, plan_id).await {
        Ok(steps) => steps,
        Err(status) => return status.into_response(),
    };
    let response = plan_json(&row, steps);
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (StatusCode::OK, Json(response)).into_response()
}

#[derive(Deserialize)]
pub struct ResumeGoalPlanRequest {
    expected_revision: i32,
    #[serde(default)]
    reason: String,
}

pub async fn resume_goal_plan(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(plan_id): Path<Uuid>,
    Json(request): Json<ResumeGoalPlanRequest>,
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
    let row =
        sqlx::query("SELECT * FROM goal_plans WHERE workspace_id = $1 AND id = $2 FOR UPDATE")
            .bind(auth.workspace_id)
            .bind(plan_id)
            .fetch_optional(&mut *tx)
            .await;
    let row = match row {
        Ok(Some(row)) => row,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let plan_status = row.get::<String, _>("status");
    let resuming_manual_interrupt = plan_status == "paused"
        && row
            .get::<serde_json::Value, _>("interruption")
            .get("kind")
            .and_then(|value| value.as_str())
            == Some("manual_interrupt");
    if row.get::<i32, _>("revision") != request.expected_revision
        || (plan_status != "active" && !resuming_manual_interrupt)
    {
        return error(
            StatusCode::CONFLICT,
            "resume_conflict",
            "somente o plano ativo ou uma interrupção manual na revisão esperada pode ser retomado",
        );
    }
    let goal_id_for_resume = row.get::<Uuid, _>("goal_id");
    let current_goal = sqlx::query(
        "SELECT g.version, r.revision
         FROM goals g
         JOIN LATERAL (
           SELECT revision FROM goal_revisions r
           WHERE r.workspace_id = g.workspace_id AND r.goal_id = g.id
           ORDER BY revision DESC LIMIT 1
         ) r ON true
         WHERE g.workspace_id = $1 AND g.id = $2",
    )
    .bind(auth.workspace_id)
    .bind(goal_id_for_resume)
    .fetch_optional(&mut *tx)
    .await;
    match current_goal {
        Ok(Some(current))
            if current.get::<i32, _>("version") == row.get::<i32, _>("goal_version")
                && current.get::<i32, _>("revision") == row.get::<i32, _>("goal_revision") => {}
        Ok(Some(_)) => {
            return error(
                StatusCode::CONFLICT,
                "stale_plan",
                "o objetivo mudou; a espera não pode ser retomada pela autorização antiga",
            );
        }
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
    let cursor = row.get::<serde_json::Value, _>("cursor");
    let Some(step_id) = cursor
        .get("step_id")
        .and_then(|value| value.as_str())
        .and_then(|value| Uuid::parse_str(value).ok())
    else {
        return error(
            StatusCode::CONFLICT,
            "not_waiting",
            "o cursor não identifica uma espera retomável",
        );
    };
    let step = sqlx::query(
        "SELECT * FROM goal_plan_steps
         WHERE workspace_id = $1 AND id = $2 AND plan_id = $3 FOR UPDATE",
    )
    .bind(auth.workspace_id)
    .bind(step_id)
    .bind(plan_id)
    .fetch_optional(&mut *tx)
    .await;
    let step = match step {
        Ok(Some(step)) => step,
        Ok(None) => return StatusCode::CONFLICT.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let reason = clean_text(&request.reason, 240);
    if resuming_manual_interrupt {
        let step_status = step.get::<String, _>("status");
        if !matches!(step_status.as_str(), "pending" | "waiting") {
            return error(
                StatusCode::CONFLICT,
                "resume_conflict",
                "o passo da interrupção não está pendente nem em espera retomável",
            );
        }
        if let Some(tool_key) = step.get::<Option<String>, _>("tool") {
            let registry = sqlx::query(
                "SELECT enabled, pilot_allowed, registry_revision FROM tool_registry WHERE key = $1",
            )
            .bind(&tool_key)
            .fetch_optional(&mut *tx)
            .await;
            let authorized_revision = row
                .get::<serde_json::Value, _>("tool_revisions")
                .get(&tool_key)
                .and_then(|value| value.as_i64());
            let current_revision = match registry {
                Ok(Some(registry))
                    if registry.get::<bool, _>("enabled")
                        && registry.get::<bool, _>("pilot_allowed") =>
                {
                    Some(i64::from(registry.get::<i32, _>("registry_revision")))
                }
                Ok(Some(_)) => None,
                Ok(None) => None,
                Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
            };
            if current_revision.is_none() || current_revision != authorized_revision {
                return error(
                    StatusCode::CONFLICT,
                    "stale_plan",
                    "a ferramenta mudou; cancele este plano e autorize uma nova revisão",
                );
            }
        }
        if step_status == "pending" {
            let job = sqlx::query(
                "SELECT queue.id, queue.state
                 FROM jobs job
                 JOIN job_queue_index queue ON queue.workspace_id = job.workspace_id AND queue.id = job.id
                 WHERE job.workspace_id = $1 AND job.kind = 'agent.plan_step'
                   AND job.payload->>'plan_id' = $2 AND job.payload->>'step_id' = $3
                 ORDER BY job.created_at DESC
                 LIMIT 1
                 FOR UPDATE OF queue",
            )
            .bind(auth.workspace_id)
            .bind(plan_id.to_string())
            .bind(step_id.to_string())
            .fetch_optional(&mut *tx)
            .await;
            let job = match job {
                Ok(Some(job)) => job,
                Ok(None) => {
                    return error(
                        StatusCode::CONFLICT,
                        "plan_job_missing",
                        "o trabalho persistido do passo interrompido não foi encontrado",
                    );
                }
                Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
            };
            let state = job.get::<String, _>("state");
            if matches!(state.as_str(), "done" | "dead" | "cancelled") {
                let revision = row.get::<i32, _>("revision");
                let step_seq = step.get::<i32, _>("seq");
                let goal_id = row.get::<Uuid, _>("goal_id");
                let goal_version = row.get::<i32, _>("goal_version");
                let old_job_id = job.get::<Uuid, _>("id");
                let new_job_id = Uuid::new_v4();
                let operation_key = format!(
                    "plan-step:{plan_id}:r{revision}:seq{step_seq}:resume-after:{old_job_id}"
                );
                let payload = serde_json::json!({
                    "plan_id": plan_id,
                    "goal_id": goal_id,
                    "expected_goal_version": goal_version,
                    "expected_plan_revision": revision,
                    "step_id": step_id,
                    "step_seq": step_seq,
                });
                let inserted_job = sqlx::query(
                    "INSERT INTO jobs (workspace_id, id, kind, dedupe_key, payload)
                     VALUES ($1,$2,'agent.plan_step',$3,$4)",
                )
                .bind(auth.workspace_id)
                .bind(new_job_id)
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
                     VALUES ($1,$2,'agent.plan_step','pending',75,$3,1)",
                )
                .bind(auth.workspace_id)
                .bind(new_job_id)
                .bind(chrono::Utc::now().timestamp())
                .execute(&mut *tx)
                .await;
                if inserted_index.is_err() {
                    return StatusCode::SERVICE_UNAVAILABLE.into_response();
                }
                let transition = sqlx::query(
                    "INSERT INTO work_transitions (workspace_id, id, job_id, to_state, reason)
                     VALUES ($1,$2,$3,'pending',$4)",
                )
                .bind(auth.workspace_id)
                .bind(Uuid::new_v4())
                .bind(new_job_id)
                .bind(format!(
                    "interrupção manual retomada; trabalho anterior {old_job_id} terminou como {state} sem efeito"
                ))
                .execute(&mut *tx)
                .await;
                if transition.is_err() {
                    return StatusCode::SERVICE_UNAVAILABLE.into_response();
                }
            }
        }
        let mut interruption = row.get::<serde_json::Value, _>("interruption");
        if let Some(object) = interruption.as_object_mut() {
            object.insert("resumed".into(), serde_json::json!(true));
            object.insert("resume_reason".into(), serde_json::json!(reason));
        }
        let updated_plan = sqlx::query(
            "UPDATE goal_plans
             SET status = 'active', interruption = $3, updated_at = now()
             WHERE workspace_id = $1 AND id = $2 AND status = 'paused'",
        )
        .bind(auth.workspace_id)
        .bind(plan_id)
        .bind(&interruption)
        .execute(&mut *tx)
        .await;
        match updated_plan {
            Ok(done) if done.rows_affected() == 1 => {}
            Ok(_) => return StatusCode::CONFLICT.into_response(),
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        }
        if tx.commit().await.is_err() {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        return (
            StatusCode::OK,
            Json(serde_json::json!({
                "id": plan_id,
                "status": "active",
                "resumed_step_id": step_id,
                "resumed_from": "manual_interrupt",
            })),
        )
            .into_response();
    }
    if step.get::<String, _>("status") != "waiting" {
        return error(
            StatusCode::CONFLICT,
            "not_waiting",
            "o passo atual não está aguardando decisão ou evento",
        );
    }
    let result = serde_json::json!({
        "kind": "human_resume",
        "summary": if reason.is_empty() { "espera encerrada por retomada autorizada" } else { reason.as_str() },
    });
    let continuation = match complete_waiting_plan_step_tx(
        &mut tx,
        auth.workspace_id,
        plan_id,
        step_id,
        result,
        "passo retomado após decisão humana",
    )
    .await
    {
        Ok(Some(continuation)) => continuation,
        Ok(None) => return StatusCode::CONFLICT.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "id": plan_id,
            "status": continuation.status,
            "resumed_step_id": step_id,
            "next_step_id": continuation.next_step_id,
        })),
    )
        .into_response()
}

pub async fn list_goal_plan_revisions(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(plan_id): Path<Uuid>,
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
        "SELECT revision, intent, extraction, questions, plan, created_at
         FROM goal_plan_revisions
         WHERE workspace_id = $1 AND plan_id = $2 ORDER BY revision",
    )
    .bind(auth.workspace_id)
    .bind(plan_id)
    .fetch_all(&mut *tx)
    .await;
    match rows {
        Ok(rows) => {
            let output = rows
                .iter()
                .map(|row| {
                    serde_json::json!({
                        "revision": row.get::<i32, _>("revision"),
                        "intent": row.get::<String, _>("intent"),
                        "extraction": row.get::<serde_json::Value, _>("extraction"),
                        "questions": row.get::<serde_json::Value, _>("questions"),
                        "plan": row.get::<serde_json::Value, _>("plan"),
                        "created_at": row.get::<chrono::DateTime<chrono::Utc>, _>("created_at").to_rfc3339(),
                    })
                })
                .collect::<Vec<_>>();
            let _ = tx.commit().await;
            Json(output).into_response()
        }
        Err(_) => StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_inject_dependency_wait_steps_before_effect_and_idempotent() {
        let predecessor = Uuid::parse_str("11111111-1111-1111-1111-111111111111").unwrap();
        let steps = vec![
            PlanStep {
                id: "observar".into(),
                action: PlanAction::Observe,
                tool: Some("project.read".into()),
                target: None,
                expected_revision: None,
                max_units: 0,
                required_evidence: vec![],
                wait_condition: None,
            },
            PlanStep {
                id: "agir".into(),
                action: PlanAction::Act,
                tool: Some("project.read".into()),
                target: None,
                expected_revision: None,
                max_units: 0,
                required_evidence: vec![],
                wait_condition: None,
            },
        ];
        let dependencies = [(predecessor, "correção crítica".to_string(), 2)];
        let injected = inject_dependency_wait_steps(steps.clone(), &dependencies);
        assert_eq!(injected.len(), 3);
        assert_eq!(injected[1].action, PlanAction::Wait);
        assert!(injected[1].id.len() <= 80);
        assert!(
            injected[1]
                .wait_condition
                .as_deref()
                .unwrap_or_default()
                .contains("goal_dependency")
        );
        let repeated = inject_dependency_wait_steps(injected, &dependencies);
        assert_eq!(repeated.len(), 3);
    }
}
