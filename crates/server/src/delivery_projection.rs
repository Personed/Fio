use std::collections::HashMap;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use sqlx::Row;
use uuid::Uuid;

use crate::AppState;
use crate::auth::{authenticate, set_context, sha256_hex};
use crate::goals::{CriterionLinkResponse, GoalResponse, load_goal};

const PROJECTION_SCHEMA_VERSION: u32 = 1;

fn clean_text(value: &str, max_chars: usize) -> String {
    let mut output = String::new();
    for character in value.chars() {
        if output.chars().count() >= max_chars {
            break;
        }
        if character == '\n' || character == '\t' || !character.is_control() {
            output.push(character);
        }
    }
    output.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn proof_label(kind: &str) -> &'static str {
    match kind {
        "check" | "check_especifico" => "verificação técnica",
        "functional_test" | "teste_funcional" => "teste funcional",
        "independent_review" | "revisao_independente" => "revisão independente",
        "publication" | "publicacao" => "publicação",
        _ => "prova adicional",
    }
}

fn proof_summary(result: &str, proof: &serde_json::Value) -> String {
    let missing = proof
        .get("missing_proof")
        .and_then(|value| value.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(proof_label))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    match result {
        "proven" if !missing.is_empty() => format!(
            "verificação específica comprovada; ainda faltam: {}",
            missing.join(", ")
        ),
        "proven" => "prova registrada para o recorte observado".into(),
        "blocked" => "sinal falhou ou ficou bloqueado; nova decisão é necessária".into(),
        "outdated" => "prova pertence a uma revisão ou vínculo anterior".into(),
        _ => {
            if missing.is_empty() {
                "prova ainda não registrada".into()
            } else {
                format!("prova ausente; faltam: {}", missing.join(", "))
            }
        }
    }
}

fn criterion_status(result: Option<&str>) -> &'static str {
    match result {
        Some("proven") => "comprovado no recorte",
        Some("blocked") => "bloqueado",
        Some("outdated") => "desatualizado",
        _ => "sem prova suficiente",
    }
}

fn state_label(state: &str) -> &'static str {
    match state {
        "ready" => "pronta para iniciar",
        "running" => "em execução",
        "waiting_event" => "aguardando evento verificável",
        "waiting_decision" => "aguardando decisão do responsável",
        "verifying" => "em verificação",
        "paused" => "pausada",
        "cancelled" => "cancelada",
        _ => "em acompanhamento",
    }
}

fn private_preview(goal: &GoalResponse, blocker: Option<&str>, next_action: &str) -> String {
    let situation = if blocker.is_some() {
        "encontramos um impedimento na verificação e a próxima correção está sendo avaliada"
    } else {
        match goal.state.as_str() {
            "verifying" => {
                "uma verificação técnica foi concluída, mas a comprovação completa ainda está pendente"
            }
            "waiting_event" => "estamos aguardando o resultado verificável da revisão em andamento",
            "waiting_decision" => "há uma decisão pendente antes da próxima etapa",
            "paused" => "o acompanhamento está pausado",
            "cancelled" => "o acompanhamento foi cancelado",
            _ => "o pedido está registrado e em acompanhamento",
        }
    };
    let missing = if next_action.trim().is_empty() {
        "comprovar o resultado combinado"
    } else {
        "concluir a próxima verificação combinada"
    };
    clean_text(
        &format!(
            "Olá! Seu pedido foi registrado. Situação atual: {situation}. O que ainda falta: {missing}. Quando houver uma versão para conferir, a resposta poderá ser revisada antes de qualquer envio."
        ),
        700,
    )
}

fn command(transition: &str, label: &str, version: i32) -> serde_json::Value {
    serde_json::json!({
        "id": transition,
        "kind": "goal_transition",
        "transition": transition,
        "label": label,
        "expected_version": version,
    })
}

fn typed_commands(goal: &GoalResponse) -> Vec<serde_json::Value> {
    let mut commands = Vec::new();
    if matches!(
        goal.state.as_str(),
        "ready" | "running" | "waiting_event" | "waiting_decision" | "verifying"
    ) {
        commands.push(command("pause", "Pausar entrega", goal.version));
    }
    if goal.state == "paused" {
        commands.push(command("resume", "Retomar entrega", goal.version));
    }
    if goal.state != "cancelled" {
        commands.push(command("cancel", "Cancelar entrega", goal.version));
    }
    commands
}

fn fingerprint(parts: &[serde_json::Value]) -> String {
    hex::encode(sha256_hex(
        &serde_json::to_string(parts).unwrap_or_default(),
    ))
}

fn linked_facts(links: &[CriterionLinkResponse], criterion_key: &str) -> Vec<serde_json::Value> {
    links
        .iter()
        .filter(|link| link.criterion_key == criterion_key)
        .map(|link| {
            serde_json::json!({
                "fact_type": link.fact_type,
                "fact_key": link.fact_key,
                "role": link.role,
                "sha": link.sha,
            })
        })
        .collect()
}

pub async fn delivery_projection(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(goal_id): Path<Uuid>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    let goal = match load_goal(&state, auth.workspace_id, auth.user_id, goal_id).await {
        Ok(Some(goal)) => goal,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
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
    let signal_rows = sqlx::query(
        "SELECT seq, revision, criterion_key, signal_type, signal_key, sha, result, evidence_kind, proof
         FROM goal_signal_results
         WHERE workspace_id = $1 AND goal_id = $2 AND revision <= $3
         ORDER BY criterion_key, revision DESC, seq DESC",
    )
    .bind(auth.workspace_id)
    .bind(goal_id)
    .bind(goal.revision)
    .fetch_all(&mut *tx)
    .await;
    let reservation_rows = sqlx::query(
        "SELECT state, worst_case_amount, covered_externally, operation_kind, operation_key, currency
         FROM cost_reservations WHERE workspace_id = $1 AND goal_id = $2
         ORDER BY operation_kind, operation_key LIMIT 500",
    )
    .bind(auth.workspace_id)
    .bind(goal_id)
    .fetch_all(&mut *tx)
    .await;
    let usage_rows = sqlx::query(
        "SELECT entry_kind, amount, external_amount, receipt_key, currency
         FROM usage_entries WHERE workspace_id = $1 AND goal_id = $2
         ORDER BY receipt_key LIMIT 500",
    )
    .bind(auth.workspace_id)
    .bind(goal_id)
    .fetch_all(&mut *tx)
    .await;
    let (Ok(signal_rows), Ok(reservation_rows), Ok(usage_rows)) =
        (signal_rows, reservation_rows, usage_rows)
    else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let _ = tx.commit().await;

    let mut latest_by_criterion: HashMap<String, &sqlx::postgres::PgRow> = HashMap::new();
    let mut signal_parts = Vec::new();
    for row in &signal_rows {
        let criterion_key = row.get::<String, _>("criterion_key");
        latest_by_criterion.entry(criterion_key).or_insert(row);
        signal_parts.push(serde_json::json!({
            "seq": row.get::<i64, _>("seq"),
            "revision": row.get::<i32, _>("revision"),
            "criterion_key": row.get::<String, _>("criterion_key"),
            "signal_key": row.get::<String, _>("signal_key"),
            "sha": row.get::<Option<String>, _>("sha"),
            "result": row.get::<String, _>("result"),
            "evidence_kind": row.get::<String, _>("evidence_kind"),
        }));
    }
    let signal_fingerprint = fingerprint(&signal_parts);
    let mut cost_parts = Vec::new();
    let mut reserved = 0_i64;
    for row in &reservation_rows {
        let amount = row.get::<i64, _>("worst_case_amount");
        let state_name = row.get::<String, _>("state");
        let covered = row.get::<bool, _>("covered_externally");
        if matches!(state_name.as_str(), "reserved" | "uncertain") && !covered {
            reserved += amount;
        }
        cost_parts.push(serde_json::json!({
            "kind": "reservation",
            "state": state_name,
            "amount": amount,
            "covered": covered,
            "operation": row.get::<String, _>("operation_key"),
        }));
    }
    let mut used = 0_i64;
    for row in &usage_rows {
        let amount = row.get::<i64, _>("amount");
        if row.get::<String, _>("entry_kind") == "debit" {
            used += amount;
        } else {
            used -= amount;
        }
        cost_parts.push(serde_json::json!({
            "kind": "usage",
            "entry_kind": row.get::<String, _>("entry_kind"),
            "amount": amount,
            "receipt": row.get::<String, _>("receipt_key"),
        }));
    }
    let cost_fingerprint = fingerprint(&cost_parts);
    let cursor = format!(
        "v{}.r{}.s{}.c{}",
        goal.version,
        goal.revision,
        &signal_fingerprint[..16],
        &cost_fingerprint[..16]
    );
    if query.get("since_cursor") == Some(&cursor) {
        return Json(serde_json::json!({
            "schema_version": PROJECTION_SCHEMA_VERSION,
            "changed": false,
            "cursor": cursor,
        }))
        .into_response();
    }

    let criteria = goal
        .criteria
        .iter()
        .map(|criterion| {
            let signal = latest_by_criterion.get(&criterion.key).copied();
            let result = signal.map(|row| row.get::<String, _>("result"));
            let proof = signal
                .map(|row| row.get::<serde_json::Value, _>("proof"))
                .unwrap_or_else(|| serde_json::json!({}));
            serde_json::json!({
                "key": criterion.key,
                "description": clean_text(&criterion.description, 500),
                "required": criterion.required,
                "status": criterion_status(result.as_deref()),
                "proof_state": result.clone().unwrap_or_else(|| "unknown".into()),
                "proof_summary": proof_summary(result.as_deref().unwrap_or("unknown"), &proof),
                "evidence_kind": signal.map(|row| row.get::<String, _>("evidence_kind")),
                "signal_key": signal.map(|row| row.get::<String, _>("signal_key")),
                "linked_facts": linked_facts(&goal.criterion_links, &criterion.key),
            })
        })
        .collect::<Vec<_>>();
    let blocked = criteria.iter().find_map(|criterion| {
        (criterion
            .get("proof_state")
            .and_then(|value| value.as_str())
            == Some("blocked"))
        .then(|| {
            criterion
                .get("proof_summary")
                .and_then(|value| value.as_str())
                .unwrap_or("bloqueio sem detalhe")
                .to_string()
        })
    });
    let missing = criteria
        .iter()
        .filter(|criterion| {
            matches!(
                criterion
                    .get("proof_state")
                    .and_then(|value| value.as_str()),
                None | Some("unknown") | Some("outdated") | Some("blocked")
            )
        })
        .count();
    let next_action = if goal.next_step.trim().is_empty() {
        if missing == 0 {
            "conferir o conjunto completo de provas antes da entrega".to_string()
        } else {
            format!("comprovar {missing} critério(s) ainda pendente(s)")
        }
    } else {
        goal.next_step.clone()
    };
    let situation = blocked
        .as_ref()
        .map(|_| "bloqueada")
        .unwrap_or(state_label(&goal.state));
    let preview = private_preview(&goal, blocked.as_deref(), &next_action);
    let technical_summary = clean_text(
        &format!(
            "{} · {} · revisão {} · {} critério(s), {} pendente(s). Próxima ação: {}.",
            goal.title,
            state_label(&goal.state),
            goal.revision,
            criteria.len(),
            missing,
            next_action
        ),
        900,
    );
    let cost = serde_json::json!({
        "currency": goal.budget_currency,
        "budget": goal.budget_amount,
        "used": used,
        "reserved": reserved,
        "available": goal.budget_amount - used - reserved,
    });
    let sources = goal
        .sources
        .iter()
        .map(|source| {
            serde_json::json!({
                "key": source.key,
                "kind": source.kind,
                "version": source.version,
                "origin": source.origin,
                "digest_present": source.digest.is_some(),
            })
        })
        .collect::<Vec<_>>();
    let fallback_lines = [
        format!("Entrega: {}", clean_text(&goal.title, 160)),
        format!("Situação: {situation}"),
        format!("Próxima ação: {next_action}"),
        format!(
            "Critérios: {}",
            criteria
                .iter()
                .map(|criterion| format!(
                    "{} ({})",
                    criterion
                        .get("key")
                        .and_then(|value| value.as_str())
                        .unwrap_or("critério"),
                    criterion
                        .get("status")
                        .and_then(|value| value.as_str())
                        .unwrap_or("sem prova")
                ))
                .collect::<Vec<_>>()
                .join("; ")
        ),
        format!("Prévia privada: {preview}"),
    ];
    let client_schema_version = query
        .get("client_schema_version")
        .and_then(|value| value.parse::<u32>().ok())
        .unwrap_or(PROJECTION_SCHEMA_VERSION);
    let client_outdated = client_schema_version < PROJECTION_SCHEMA_VERSION;
    Json(serde_json::json!({
        "schema_version": PROJECTION_SCHEMA_VERSION,
        "client_outdated": client_outdated,
        "changed": true,
        "goal_id": goal.id,
        "title": goal.title,
        "state": goal.state,
        "situation": situation,
        "version": goal.version,
        "revision": goal.revision,
        "cursor": cursor,
        "criteria": criteria,
        "cost": cost,
        "blocker": blocked,
        "next_action": next_action,
        "commands": typed_commands(&goal),
        "technical_summary": technical_summary,
        "private_preview": {
            "generator": "deterministic_template_v1",
            "send_allowed": false,
            "text": preview,
        },
        "sources": sources,
        "text_fallback": fallback_lines.join("\n"),
    }))
    .into_response()
}
