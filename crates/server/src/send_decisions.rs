use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use sqlx::{Postgres, Row, Transaction};
use uuid::Uuid;

use crate::AppState;
use crate::auth::{authenticate, set_context, sha256_hex, valid_csrf};
use crate::costs::{lock_current_period, totals_for_goal, totals_for_period};
use fio_adapters::plan_entitlements::current_plan_access;

#[derive(Deserialize)]
pub struct CreateSendDecisionRequest {
    idempotency_key: String,
    project_id: Uuid,
    client_id: Uuid,
    recipient_id: Uuid,
    purpose: Option<String>,
    exact_text: String,
    media: Option<serde_json::Value>,
}

fn error(status: StatusCode, code: &str, message: &str) -> Response {
    (
        status,
        Json(serde_json::json!({"error": code, "message": message})),
    )
        .into_response()
}

fn clean_text(value: &str, max_chars: usize) -> String {
    value
        .chars()
        .filter(|ch| !ch.is_control())
        .take(max_chars)
        .collect::<String>()
        .trim()
        .to_string()
}

fn exact_text(value: &str) -> Option<String> {
    if value.chars().count() > 2000 {
        return None;
    }
    let text = value
        .chars()
        .filter(|ch| !ch.is_control() || matches!(ch, '\n' | '\r' | '\t'))
        .collect::<String>();
    if text.trim().is_empty() {
        None
    } else {
        Some(text)
    }
}

fn canonical_json(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Object(map) => {
            let mut keys = map.keys().collect::<Vec<_>>();
            keys.sort();
            let body = keys
                .into_iter()
                .map(|key| {
                    format!(
                        "{}:{}",
                        serde_json::to_string(key).unwrap_or_default(),
                        canonical_json(&map[key])
                    )
                })
                .collect::<Vec<_>>()
                .join(",");
            format!("{{{body}}}")
        }
        serde_json::Value::Array(items) => format!(
            "[{}]",
            items
                .iter()
                .map(canonical_json)
                .collect::<Vec<_>>()
                .join(",")
        ),
        _ => serde_json::to_string(value).unwrap_or_default(),
    }
}

fn sanitize_media(value: Option<serde_json::Value>) -> Result<serde_json::Value, Response> {
    let Some(value) = value else {
        return Ok(serde_json::json!([]));
    };
    let Some(items) = value.as_array() else {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_send_media",
            "mídia precisa ser uma lista de referências tipadas com digest",
        ));
    };
    if items.len() > 5 {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_send_media",
            "no máximo cinco referências de mídia por envio de teste",
        ));
    }
    let mut output = Vec::new();
    for item in items {
        let Some(object) = item.as_object() else {
            return Err(error(
                StatusCode::BAD_REQUEST,
                "invalid_send_media",
                "cada mídia precisa ser um objeto tipado",
            ));
        };
        let kind = object
            .get("kind")
            .and_then(|value| value.as_str())
            .map(|value| clean_text(value, 40))
            .unwrap_or_default();
        let label = object
            .get("label")
            .and_then(|value| value.as_str())
            .map(|value| clean_text(value, 120))
            .unwrap_or_default();
        let digest = object
            .get("digest")
            .and_then(|value| value.as_str())
            .unwrap_or_default()
            .to_lowercase();
        let source_key = object
            .get("source_key")
            .and_then(|value| value.as_str())
            .map(|value| clean_text(value, 120))
            .unwrap_or_default();
        if kind.is_empty()
            || label.is_empty()
            || digest.len() != 64
            || !digest.chars().all(|ch| ch.is_ascii_hexdigit())
        {
            return Err(error(
                StatusCode::BAD_REQUEST,
                "invalid_send_media",
                "mídia exige tipo, rótulo e digest hexadecimal de 64 caracteres",
            ));
        }
        output.push(serde_json::json!({
            "kind": kind,
            "label": label,
            "digest": digest,
            "source_key": source_key,
        }));
    }
    Ok(serde_json::Value::Array(output))
}

fn content_digest(
    goal_id: Uuid,
    project_id: Uuid,
    client_id: Uuid,
    recipient_id: Uuid,
    purpose: &str,
    exact_text: &str,
    media: &serde_json::Value,
) -> String {
    let canonical = serde_json::json!({
        "schema": 1,
        "goal_id": goal_id,
        "project_id": project_id,
        "client_id": client_id,
        "recipient_id": recipient_id,
        "environment": "test",
        "purpose": purpose,
        "exact_text": exact_text,
        "media": media,
    });
    hex::encode(sha256_hex(&canonical_json(&canonical)))
}

pub(crate) async fn send_target_digest(
    tx: &mut Transaction<'_, Postgres>,
    workspace_id: Uuid,
    send_request_id: Uuid,
) -> Result<Option<String>, sqlx::Error> {
    let row = sqlx::query(
        "SELECT sr.status, sr.revision, sr.environment, sr.purpose, sr.exact_text, sr.media,
                sr.estimated_cost_amount, sr.currency, sr.reservation_key,
                sr.goal_id, sr.project_id, sr.client_id, sr.recipient_id,
                g.version AS goal_version, COALESCE((SELECT max(gr.revision) FROM goal_revisions gr WHERE gr.workspace_id = sr.workspace_id AND gr.goal_id = sr.goal_id), 1) AS goal_revision, g.state AS goal_state,
                g.budget_amount, g.budget_currency,
                p.status AS project_status, COALESCE(p.head_sha, '') AS head_sha,
                c.display_name AS client_name,
                r.display_name AS recipient_name, r.email AS recipient_email, r.channel AS recipient_channel,
                cr.state AS reservation_state, cr.worst_case_amount AS reservation_amount, cr.currency AS reservation_currency,
                tr.enabled AS tool_enabled, tr.pilot_allowed AS tool_pilot_allowed,
                tr.registry_revision AS tool_revision, tr.estimated_cost_amount AS tool_cost, tr.currency AS tool_currency
         FROM send_requests sr
         JOIN goals g ON g.workspace_id = sr.workspace_id AND g.id = sr.goal_id
         JOIN projects p ON p.workspace_id = sr.workspace_id AND p.id = sr.project_id
         JOIN clients c ON c.workspace_id = sr.workspace_id AND c.id = sr.client_id
         JOIN recipients r ON r.workspace_id = sr.workspace_id AND r.client_id = sr.client_id AND r.id = sr.recipient_id
         JOIN cost_reservations cr ON cr.workspace_id = sr.workspace_id AND cr.operation_kind = 'message' AND cr.operation_key = sr.reservation_key
         JOIN tool_registry tr ON tr.key = 'message.send'
         WHERE sr.workspace_id = $1 AND sr.id = $2
         FOR UPDATE",
    )
    .bind(workspace_id)
    .bind(send_request_id)
    .fetch_optional(&mut **tx)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let canonical = serde_json::json!({
        "schema": 1,
        "status": row.get::<String, _>("status"),
        "revision": row.get::<i32, _>("revision"),
        "environment": row.get::<String, _>("environment"),
        "purpose": row.get::<String, _>("purpose"),
        "exact_text": row.get::<String, _>("exact_text"),
        "media": row.get::<serde_json::Value, _>("media"),
        "estimated_cost_amount": row.get::<i64, _>("estimated_cost_amount"),
        "currency": row.get::<String, _>("currency"),
        "reservation_key": row.get::<String, _>("reservation_key"),
        "reservation_state": row.get::<String, _>("reservation_state"),
        "reservation_amount": row.get::<i64, _>("reservation_amount"),
        "reservation_currency": row.get::<String, _>("reservation_currency"),
        "goal_id": row.get::<Uuid, _>("goal_id"),
        "goal_version": row.get::<i32, _>("goal_version"),
        "goal_revision": row.get::<i32, _>("goal_revision"),
        "goal_state": row.get::<String, _>("goal_state"),
        "budget_amount": row.get::<i64, _>("budget_amount"),
        "budget_currency": row.get::<String, _>("budget_currency"),
        "project_id": row.get::<Uuid, _>("project_id"),
        "project_status": row.get::<String, _>("project_status"),
        "head_sha": row.get::<String, _>("head_sha"),
        "client_id": row.get::<Uuid, _>("client_id"),
        "client_name": row.get::<String, _>("client_name"),
        "recipient_id": row.get::<Uuid, _>("recipient_id"),
        "recipient_name": row.get::<String, _>("recipient_name"),
        "recipient_email": row.get::<String, _>("recipient_email"),
        "recipient_channel": row.get::<String, _>("recipient_channel"),
        "tool_enabled": row.get::<bool, _>("tool_enabled"),
        "tool_pilot_allowed": row.get::<bool, _>("tool_pilot_allowed"),
        "tool_revision": row.get::<i32, _>("tool_revision"),
        "tool_cost": row.get::<i64, _>("tool_cost"),
        "tool_currency": row.get::<String, _>("tool_currency"),
    });
    let encoded = canonical_json(&canonical);
    Ok(Some(hex::encode(sha256_hex(&encoded))))
}

fn send_request_json(row: &sqlx::postgres::PgRow) -> serde_json::Value {
    serde_json::json!({
        "id": row.get::<Uuid, _>("id"),
        "goal_id": row.get::<Uuid, _>("goal_id"),
        "project_id": row.get::<Uuid, _>("project_id"),
        "client_id": row.get::<Uuid, _>("client_id"),
        "recipient_id": row.get::<Uuid, _>("recipient_id"),
        "environment": row.get::<String, _>("environment"),
        "purpose": row.get::<String, _>("purpose"),
        "exact_text": row.get::<String, _>("exact_text"),
        "media": row.get::<serde_json::Value, _>("media"),
        "estimated_cost_amount": row.get::<i64, _>("estimated_cost_amount"),
        "currency": row.get::<String, _>("currency"),
        "reservation_key": row.get::<String, _>("reservation_key"),
        "status": row.get::<String, _>("status"),
        "revision": row.get::<i32, _>("revision"),
        "content_digest": row.get::<String, _>("content_digest"),
    })
}

pub async fn create_send_decision(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(goal_id): Path<Uuid>,
    Json(request): Json<CreateSendDecisionRequest>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let idempotency_key = clean_text(&request.idempotency_key, 180);
    let purpose = request
        .purpose
        .as_deref()
        .map(|value| clean_text(value, 120))
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "delivery_update".to_string());
    let Some(text) = exact_text(&request.exact_text) else {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_send_text",
            "o texto exato é obrigatório e precisa ter no máximo 2000 caracteres",
        );
    };
    let media = match sanitize_media(request.media) {
        Ok(media) => media,
        Err(response) => return response,
    };
    if idempotency_key.is_empty() {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_send_idempotency",
            "chave de idempotência é obrigatória",
        );
    }
    let digest_input = content_digest(
        goal_id,
        request.project_id,
        request.client_id,
        request.recipient_id,
        &purpose,
        &text,
        &media,
    );
    let mut tx = match state.db.pool().begin().await {
        Ok(tx) => tx,
        Err(error) => {
            tracing::warn!(%error, "send decision database failure");
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
    };
    if let Err(error) = set_context(&mut tx, auth.workspace_id, auth.user_id).await {
        tracing::warn!(%error, "send decision context failure");
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(format!(
            "send-decision:{}:{idempotency_key}",
            auth.workspace_id
        ))
        .execute(&mut *tx)
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let existing =
        sqlx::query("SELECT * FROM send_requests WHERE workspace_id = $1 AND idempotency_key = $2")
            .bind(auth.workspace_id)
            .bind(&idempotency_key)
            .fetch_optional(&mut *tx)
            .await;
    let existing = match existing {
        Ok(existing) => existing,
        Err(error) => {
            tracing::warn!(%error, "send decision database failure");
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
    };
    if let Some(existing) = existing {
        if existing.get::<String, _>("content_digest") != digest_input {
            return error(
                StatusCode::CONFLICT,
                "send_operation_conflict",
                "a chave de envio já foi usada com outro destinatário, texto, mídia ou escopo",
            );
        }
        let decision_id = sqlx::query_scalar::<_, Uuid>(
            "SELECT id FROM human_decisions WHERE workspace_id = $1 AND target_type = 'message_send' AND target_id = $2",
        )
        .bind(auth.workspace_id)
        .bind(existing.get::<Uuid, _>("id"))
        .fetch_optional(&mut *tx)
        .await;
        let Ok(decision_id) = decision_id else {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        };
        let body = serde_json::json!({
            "send_request": send_request_json(&existing),
            "decision_id": decision_id,
        });
        if tx.commit().await.is_err() {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        return (StatusCode::OK, Json(body)).into_response();
    }

    let goal = sqlx::query(
        "SELECT g.id,
                COALESCE((SELECT max(gr.revision) FROM goal_revisions gr WHERE gr.workspace_id = g.workspace_id AND gr.goal_id = g.id), 1) AS revision,
                g.state, g.budget_amount, g.budget_currency
         FROM goals g
         WHERE g.workspace_id = $1 AND g.id = $2 FOR UPDATE",
    )
    .bind(auth.workspace_id)
    .bind(goal_id)
    .fetch_optional(&mut *tx)
    .await;
    let goal = match goal {
        Ok(Some(goal)) => goal,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(error) => {
            tracing::warn!(%error, "send decision database failure");
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
    };
    if !matches!(
        goal.get::<String, _>("state").as_str(),
        "ready" | "running" | "waiting_event" | "waiting_decision" | "verifying"
    ) {
        return error(
            StatusCode::CONFLICT,
            "goal_not_sendable",
            "o objetivo não admite nova autorização de envio neste estado",
        );
    }
    let project =
        sqlx::query("SELECT name, status, COALESCE(head_sha, '') AS head_sha FROM projects WHERE workspace_id = $1 AND id = $2 FOR UPDATE")
            .bind(auth.workspace_id)
            .bind(request.project_id)
            .fetch_optional(&mut *tx)
            .await;
    let project = match project {
        Ok(Some(project)) => project,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(error) => {
            tracing::warn!(%error, "send decision database failure");
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
    };
    if project.get::<String, _>("status") != "active" {
        return error(
            StatusCode::CONFLICT,
            "project_not_active",
            "o projeto precisa estar ativo para preparar envio",
        );
    }
    let links = sqlx::query(
        "SELECT
           EXISTS(SELECT 1 FROM goal_projects WHERE workspace_id = $1 AND goal_id = $2 AND revision = $3 AND project_id = $4) AS project_linked,
           EXISTS(SELECT 1 FROM goal_clients WHERE workspace_id = $1 AND goal_id = $2 AND revision = $3 AND client_id = $5 AND (recipient_id IS NULL OR recipient_id = $6)) AS client_linked",
    )
    .bind(auth.workspace_id)
    .bind(goal_id)
    .bind(goal.get::<i32, _>("revision"))
    .bind(request.project_id)
    .bind(request.client_id)
    .bind(request.recipient_id)
    .fetch_one(&mut *tx)
    .await;
    let links = match links {
        Ok(links) => links,
        Err(error) => {
            tracing::warn!(%error, "send decision database failure");
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
    };
    if !links.get::<bool, _>("project_linked") || !links.get::<bool, _>("client_linked") {
        return error(
            StatusCode::CONFLICT,
            "send_scope_mismatch",
            "destinatário, cliente, projeto e objetivo precisam pertencer à mesma revisão autorizada",
        );
    }
    let recipient = sqlx::query(
        "SELECT r.id, r.display_name, r.email, r.channel
         FROM recipients r
         JOIN clients c ON c.workspace_id = r.workspace_id AND c.id = r.client_id
         WHERE r.workspace_id = $1 AND r.client_id = $2 AND r.id = $3
         FOR UPDATE",
    )
    .bind(auth.workspace_id)
    .bind(request.client_id)
    .bind(request.recipient_id)
    .fetch_optional(&mut *tx)
    .await;
    let recipient = match recipient {
        Ok(Some(recipient)) => recipient,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(error) => {
            tracing::warn!(%error, "send decision database failure");
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
    };
    let tool = sqlx::query(
        "SELECT enabled, pilot_allowed, estimated_cost_amount, currency FROM tool_registry WHERE key = 'message.send' FOR UPDATE",
    )
    .fetch_one(&mut *tx)
    .await;
    let tool = match tool {
        Ok(tool) => tool,
        Err(error) => {
            tracing::warn!(%error, "send decision database failure");
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
    };
    if !tool.get::<bool, _>("enabled") || !tool.get::<bool, _>("pilot_allowed") {
        return error(
            StatusCode::CONFLICT,
            "send_tool_unavailable",
            "a ferramenta de envio está indisponível neste piloto",
        );
    }
    let plan = match current_plan_access(&mut tx, auth.workspace_id).await {
        Ok(plan) => plan,
        Err(error) => {
            tracing::warn!(%error, "send decision plan access failure");
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
    };
    let Some(plan) = plan else {
        return error(
            StatusCode::FORBIDDEN,
            "plan_not_entitled",
            "período de assinatura ativo ausente ou vencido",
        );
    };
    if !matches!(plan.access_state.as_str(), "trialing" | "active") {
        return error(
            StatusCode::FORBIDDEN,
            "plan_not_entitled",
            "a assinatura atual permite leitura, não preparação de envio",
        );
    }
    if !plan.includes_test_tool("message.send") {
        return error(
            StatusCode::FORBIDDEN,
            "plan_tool_not_included",
            "o plano contratado não inclui envio de mensagens neste ambiente",
        );
    }
    let estimated_cost = tool.get::<i64, _>("estimated_cost_amount");
    let currency = tool.get::<String, _>("currency");
    if currency != goal.get::<String, _>("budget_currency").trim() {
        return error(
            StatusCode::CONFLICT,
            "currency_mismatch",
            "a moeda do envio diverge do objetivo",
        );
    }
    let send_id = Uuid::new_v4();
    let reservation_key = format!("send-request:{send_id}");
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
    if currency != workspace_currency {
        return error(
            StatusCode::CONFLICT,
            "currency_mismatch",
            "a moeda do envio diverge do período do espaço",
        );
    }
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
    if workspace_used + workspace_reserved + estimated_cost > workspace_limit {
        return error(
            StatusCode::CONFLICT,
            "insufficient_workspace_limit",
            "saldo do período insuficiente para reservar o envio",
        );
    }
    let (goal_used, goal_reserved) =
        match totals_for_goal(&mut tx, auth.workspace_id, goal_id).await {
            Ok(totals) => totals,
            Err(status) => return status.into_response(),
        };
    if goal_used + goal_reserved + estimated_cost > goal.get::<i64, _>("budget_amount") {
        return error(
            StatusCode::CONFLICT,
            "insufficient_goal_budget",
            "teto do objetivo insuficiente para reservar o envio",
        );
    }
    let reservation = sqlx::query(
        "INSERT INTO cost_reservations (
           workspace_id, id, goal_id, period_start, provider_subscription_id, operation_kind, operation_key,
           worst_case_amount, currency, state, covered_externally, reason, created_by_user_id
         ) VALUES ($1,$2,$3,$4,$5,'message',$6,$7,$8,'reserved',false,$9,$10)",
    )
    .bind(auth.workspace_id)
    .bind(Uuid::new_v4())
    .bind(goal_id)
    .bind(period_start)
    .bind(&provider_subscription_id)
    .bind(&reservation_key)
    .bind(estimated_cost)
    .bind(&currency)
    .bind("reserva de envio em modo teste aguardando decisão humana")
    .bind(auth.user_id)
    .execute(&mut *tx)
    .await;
    if let Err(error) = reservation {
        tracing::warn!(%error, "send decision reservation insert failure");
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let inserted = sqlx::query(
        "INSERT INTO send_requests (
           workspace_id, id, idempotency_key, goal_id, project_id, client_id, recipient_id,
           environment, purpose, exact_text, media, estimated_cost_amount, currency,
           reservation_key, status, revision, content_digest, created_by_user_id
         ) VALUES ($1,$2,$3,$4,$5,$6,$7,'test',$8,$9,$10,$11,$12,$13,'pending_approval',1,$14,$15)
         RETURNING *",
    )
    .bind(auth.workspace_id)
    .bind(send_id)
    .bind(&idempotency_key)
    .bind(goal_id)
    .bind(request.project_id)
    .bind(request.client_id)
    .bind(request.recipient_id)
    .bind(&purpose)
    .bind(&text)
    .bind(&media)
    .bind(estimated_cost)
    .bind(&currency)
    .bind(&reservation_key)
    .bind(&digest_input)
    .bind(auth.user_id)
    .fetch_one(&mut *tx)
    .await;
    let inserted = match inserted {
        Ok(inserted) => inserted,
        Err(error) => {
            tracing::warn!(%error, "send decision database failure");
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
    };
    let target_digest = match send_target_digest(&mut tx, auth.workspace_id, send_id).await {
        Ok(Some(digest)) => digest,
        _ => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let media_count = media.as_array().map(|items| items.len()).unwrap_or(0);
    let evidence = serde_json::json!({
        "send_request_id": send_id,
        "recipient_id": request.recipient_id,
        "recipient_name": recipient.get::<String, _>("display_name"),
        "recipient_channel": recipient.get::<String, _>("channel"),
        "recipient_destination": recipient.get::<String, _>("email"),
        "exact_text": text,
        "media": media,
        "media_count": media_count,
        "environment": "test",
        "purpose": purpose,
        "cost_amount": estimated_cost,
        "currency": currency,
    });
    let alternatives = serde_json::json!([
        {
            "key": "hold_send",
            "label": "Manter rascunho sem enviar",
            "summary": "Preserva o rascunho e a reserva sem criar intenção de envio.",
            "cost_delta_amount": 0,
            "currency": currency,
            "consequence": "Nenhuma mensagem é enfileirada; a decisão pode expirar ou ser revista.",
            "effect": "hold_send"
        },
        {
            "key": "authorize_send",
            "label": "Autorizar e enfileirar envio de teste",
            "summary": "Consome esta autorização uma única vez e grava a intenção durável na caixa de saída.",
            "cost_delta_amount": estimated_cost,
            "currency": currency,
            "consequence": "Cria um item pendente de envio em modo teste; isto não é aceite do cliente nem confirmação de entrega.",
            "effect": "authorize_send"
        },
        {
            "key": "cancel_send",
            "label": "Cancelar rascunho",
            "summary": "Descarta o rascunho e libera a reserva antes de qualquer envio.",
            "cost_delta_amount": 0,
            "currency": currency,
            "consequence": "Nenhuma mensagem é enfileirada e a reserva é liberada.",
            "effect": "cancel_send"
        }
    ]);
    let project_json = serde_json::json!([{
        "project_id": request.project_id,
        "name": project.get::<String, _>("name"),
        "head_sha": project.get::<String, _>("head_sha"),
        "status": "active",
    }]);
    let decision_id = Uuid::new_v4();
    let decision = sqlx::query(
        "INSERT INTO human_decisions (
           workspace_id, id, decision_key, kind, status, title, question, alternatives,
           recommendation_key, evidence, cost_delta_amount, currency, refusal_effect,
           affected_projects, valid_from, valid_until, target_type, target_id, target_version,
           target_revision, target_digest, goal_id, created_by_user_id, version
         ) VALUES ($1,$2,$3,'send','pending',$4,$5,$6,'hold_send',$7,$8,$9,$10,$11,now(),now() + interval '24 hours',
                   'message_send',$12,1,1,$13,$14,$15,1)",
    )
    .bind(auth.workspace_id)
    .bind(decision_id)
    .bind(format!("send-request:{send_id}"))
    .bind("Autorizar envio em modo teste")
    .bind("Autorizar enfileirar exatamente este texto para este destinatário verificado, neste ambiente de teste?")
    .bind(&alternatives)
    .bind(&evidence)
    .bind(estimated_cost)
    .bind(&currency)
    .bind("A recusa cancela o rascunho, libera a reserva e nenhuma mensagem é enfileirada.")
    .bind(&project_json)
    .bind(send_id)
    .bind(&target_digest)
    .bind(goal_id)
    .bind(auth.user_id)
    .execute(&mut *tx)
    .await;
    if let Err(error) = decision {
        tracing::warn!(%error, "send decision human decision insert failure");
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if let Err(error) = crate::decision_requests::insert_decision_event(
        &mut tx,
        auth.workspace_id,
        decision_id,
        "created",
        Some(auth.user_id),
        serde_json::json!({"send_request_id": send_id, "kind": "send"}),
    )
    .await
    {
        tracing::warn!(%error, "send decision event insert failure");
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let body = serde_json::json!({
        "send_request": send_request_json(&inserted),
        "decision_id": decision_id,
    });
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (StatusCode::CREATED, Json(body)).into_response()
}

pub(crate) async fn close_send_request(
    tx: &mut Transaction<'_, Postgres>,
    workspace_id: Uuid,
    send_request_id: Uuid,
    status: &str,
) -> Result<(), sqlx::Error> {
    let updated = sqlx::query(
        "UPDATE send_requests
         SET status = $3, revision = revision + 1, updated_at = now()
         WHERE workspace_id = $1 AND id = $2 AND status = 'pending_approval'
         RETURNING reservation_key",
    )
    .bind(workspace_id)
    .bind(send_request_id)
    .bind(status)
    .fetch_optional(&mut **tx)
    .await?;
    if let Some(row) = updated {
        sqlx::query(
            "UPDATE cost_reservations
             SET state = 'released', updated_at = now()
             WHERE workspace_id = $1 AND operation_kind = 'message' AND operation_key = $2 AND state = 'reserved'",
        )
        .bind(workspace_id)
        .bind(row.get::<String, _>("reservation_key"))
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

pub(crate) async fn apply_send_alternative(
    tx: &mut Transaction<'_, Postgres>,
    workspace_id: Uuid,
    decision_id: Uuid,
    send_request_id: Uuid,
    effect: &str,
) -> Result<serde_json::Value, String> {
    if effect == "hold_send" {
        return Ok(serde_json::json!({"kind": "hold_send", "send_status": "pending_approval"}));
    }
    if effect == "cancel_send" {
        close_send_request(tx, workspace_id, send_request_id, "cancelled")
            .await
            .map_err(|_| "db".to_string())?;
        return Ok(serde_json::json!({"kind": "cancel_send", "send_status": "cancelled"}));
    }
    if effect != "authorize_send" {
        return Err("unsupported".to_string());
    }
    let row = sqlx::query(
        "SELECT sr.status, sr.exact_text, sr.media, sr.purpose, sr.environment, sr.reservation_key,
                sr.estimated_cost_amount, sr.currency, sr.goal_id,
                r.email AS recipient_email, r.channel AS recipient_channel,
                g.state AS goal_state, p.status AS project_status,
                cr.state AS reservation_state, cr.worst_case_amount AS reservation_amount, cr.currency AS reservation_currency,
                tr.enabled AS tool_enabled, tr.pilot_allowed AS tool_pilot_allowed
         FROM send_requests sr
         JOIN recipients r ON r.workspace_id = sr.workspace_id AND r.client_id = sr.client_id AND r.id = sr.recipient_id
         JOIN goals g ON g.workspace_id = sr.workspace_id AND g.id = sr.goal_id
         JOIN projects p ON p.workspace_id = sr.workspace_id AND p.id = sr.project_id
         JOIN cost_reservations cr ON cr.workspace_id = sr.workspace_id AND cr.operation_kind = 'message' AND cr.operation_key = sr.reservation_key
         JOIN tool_registry tr ON tr.key = 'message.send'
         WHERE sr.workspace_id = $1 AND sr.id = $2
         FOR UPDATE",
    )
    .bind(workspace_id)
    .bind(send_request_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|_| "db".to_string())?;
    let Some(row) = row else {
        return Err("missing".to_string());
    };
    if row.get::<String, _>("status") != "pending_approval"
        || row.get::<String, _>("reservation_state") != "reserved"
        || row.get::<i64, _>("reservation_amount") < row.get::<i64, _>("estimated_cost_amount")
        || row.get::<String, _>("reservation_currency") != row.get::<String, _>("currency")
        || !row.get::<bool, _>("tool_enabled")
        || !row.get::<bool, _>("tool_pilot_allowed")
        || row.get::<String, _>("project_status") != "active"
        || !matches!(
            row.get::<String, _>("goal_state").as_str(),
            "ready" | "running" | "waiting_event" | "waiting_decision" | "verifying"
        )
    {
        return Err("send_authorization_invalid".to_string());
    }
    let plan = current_plan_access(tx, workspace_id)
        .await
        .map_err(|_| "db".to_string())?;
    let Some(plan) = plan else {
        return Err("plan_not_entitled".to_string());
    };
    if !matches!(plan.access_state.as_str(), "trialing" | "active")
        || !plan.includes_test_tool("message.send")
    {
        return Err("plan_tool_not_included".to_string());
    }
    let used_messages = sqlx::query_scalar::<_, i64>(
        "SELECT count(*) FROM outbox_messages
         WHERE workspace_id = $1
           AND message_unit_key IS NOT NULL
           AND provider_subscription_id = $2
           AND created_at >= $3::date::timestamptz
           AND created_at < $4::date::timestamptz",
    )
    .bind(workspace_id)
    .bind(&plan.provider_subscription_id)
    .bind(plan.period_start)
    .bind(plan.period_end)
    .fetch_one(&mut **tx)
    .await
    .map_err(|_| "db".to_string())?;
    if used_messages >= i64::from(plan.message_units) {
        return Err("plan_message_quota_exceeded".to_string());
    }
    let outbox_id = Uuid::new_v4();
    let dedupe_key = format!("send-request:{send_request_id}");
    let effect_key = format!("send-decision:{decision_id}");
    let payload = serde_json::json!({
        "schema": 1,
        "environment": row.get::<String, _>("environment"),
        "purpose": row.get::<String, _>("purpose"),
        "text": row.get::<String, _>("exact_text"),
        "media": row.get::<serde_json::Value, _>("media"),
        "send_request_id": send_request_id,
        "decision_id": decision_id,
    });
    sqlx::query(
        "INSERT INTO outbox_messages (
           workspace_id, id, channel, destination, transport_dedupe_key, business_effect_key, payload, message_unit_key, provider_subscription_id
         ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)",
    )
    .bind(workspace_id)
    .bind(outbox_id)
    .bind(row.get::<String, _>("recipient_channel"))
    .bind(row.get::<String, _>("recipient_email"))
    .bind(&dedupe_key)
    .bind(&effect_key)
    .bind(&payload)
    .bind(&effect_key)
    .bind(&plan.provider_subscription_id)
    .execute(&mut **tx)
    .await
    .map_err(|_| "db".to_string())?;
    sqlx::query(
        "INSERT INTO outbox_queue_index (workspace_id, id, state, run_at_unix, attempts, max_attempts)
         VALUES ($1,$2,'pending',$3,0,3)",
    )
    .bind(workspace_id)
    .bind(outbox_id)
    .bind(chrono::Utc::now().timestamp())
    .execute(&mut **tx)
    .await
    .map_err(|_| "db".to_string())?;
    sqlx::query(
        "UPDATE send_requests
         SET status = 'queued', revision = revision + 1, updated_at = now()
         WHERE workspace_id = $1 AND id = $2 AND status = 'pending_approval'",
    )
    .bind(workspace_id)
    .bind(send_request_id)
    .execute(&mut **tx)
    .await
    .map_err(|_| "db".to_string())?;
    Ok(serde_json::json!({
        "kind": "send_queued",
        "send_status": "queued",
        "outbox_id": outbox_id,
        "transport": "pending_test_outbox",
        "delivery_state": "not_dispatched",
    }))
}
