use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use regex::Regex;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use sqlx::{Postgres, Row, Transaction};
use std::path::PathBuf;
use std::sync::OnceLock;
use uuid::Uuid;

use crate::AppState;
use crate::auth::{AuthenticatedSession, authenticate, now_unix, set_context, valid_csrf};
use fio_adapters::plan_entitlements::current_plan_access;

const MAX_OBJECTS_PER_MANIFEST: i64 = 20;
const MAX_LINK_TTL_SECONDS: i64 = 3600;
const EVIDENCE_RETENTION_JOB_KIND: &str = "evidence_retention";
const EVIDENCE_IDEMPOTENCY_LOCK_NAMESPACE: i32 = 840_260;

#[derive(Clone)]
pub struct EvidenceConfig {
    pub storage_root: PathBuf,
    pub max_object_bytes: usize,
}

impl EvidenceConfig {
    pub fn from_env() -> Self {
        Self {
            storage_root: PathBuf::from(
                std::env::var("FIO_EVIDENCE_DIR").unwrap_or_else(|_| "ops/evidence-objects".into()),
            ),
            max_object_bytes: std::env::var("FIO_EVIDENCE_MAX_OBJECT_BYTES")
                .ok()
                .and_then(|value| value.parse().ok())
                .unwrap_or(2 * 1024 * 1024)
                .clamp(1024, 2 * 1024 * 1024),
        }
    }

    #[cfg(test)]
    pub fn test() -> Self {
        Self {
            storage_root: PathBuf::from("/tmp/fio-evidence-test"),
            max_object_bytes: 2 * 1024 * 1024,
        }
    }
}

fn error(status: StatusCode, code: &str, message: &str) -> Response {
    (
        status,
        Json(serde_json::json!({"error": code, "message": message})),
    )
        .into_response()
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn short_text(value: &str, max: usize) -> bool {
    !value.trim().is_empty() && value.len() <= max
}

fn valid_revision(value: &str) -> bool {
    (7..=64).contains(&value.len()) && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn valid_file_name(value: &str) -> bool {
    short_text(value, 160)
        && value != "."
        && value != ".."
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

fn canonical_hash<T: serde::Serialize>(value: &T) -> String {
    sha256_hex(serde_json::to_string(value).unwrap_or_default().as_bytes())
}

#[derive(Deserialize, serde::Serialize)]
pub struct EvidenceAssertionInput {
    criterion_key: String,
    result: String,
    statement: String,
}

#[derive(Deserialize, serde::Serialize)]
pub struct CreateEvidenceManifestRequest {
    criterion_key: String,
    repositories: Vec<String>,
    base_revision: String,
    tree_revision: String,
    environment: String,
    environment_details: Option<serde_json::Value>,
    test_name: String,
    test_digest: String,
    test_result: String,
    output_summary: String,
    origin: String,
    clock_source: String,
    retention_days: i32,
    assertions: Vec<EvidenceAssertionInput>,
    idempotency_key: String,
}

fn valid_manifest_input(input: &CreateEvidenceManifestRequest) -> Result<(), &'static str> {
    if !short_text(&input.criterion_key, 120)
        || !short_text(&input.environment, 160)
        || !short_text(&input.test_name, 160)
        || !short_text(&input.clock_source, 80)
        || !short_text(&input.output_summary, 1000)
        || !short_text(&input.idempotency_key, 160)
    {
        return Err("campos obrigatórios do manifesto fora do limite");
    }
    if input.repositories.is_empty()
        || input.repositories.len() > 8
        || input
            .repositories
            .iter()
            .any(|repository| !short_text(repository, 160) || repository.contains("://"))
    {
        return Err("repositórios do manifesto inválidos");
    }
    if !valid_revision(&input.base_revision) || !valid_revision(&input.tree_revision) {
        return Err("revisões base/árvore precisam ser hexadecimais de 7 a 64 caracteres");
    }
    if !valid_revision(&input.test_digest) {
        return Err("SHA ou digest do teste inválido");
    }
    if !matches!(input.test_result.as_str(), "passed" | "failed" | "blocked") {
        return Err("resultado do teste inválido");
    }
    if !matches!(
        input.origin.as_str(),
        "unit" | "integration" | "browser" | "kvm" | "ci" | "manual"
    ) {
        return Err("origem de evidência desconhecida");
    }
    if !(1..=365).contains(&input.retention_days) {
        return Err("retenção fora do limite de 1 a 365 dias");
    }
    if input.assertions.len() > 40
        || input.assertions.iter().any(|assertion| {
            !short_text(&assertion.criterion_key, 120)
                || !matches!(assertion.result.as_str(), "pending" | "passed" | "failed")
                || !short_text(&assertion.statement, 500)
        })
    {
        return Err("asserções do manifesto inválidas");
    }
    Ok(())
}

fn manifest_json(row: &sqlx::postgres::PgRow) -> serde_json::Value {
    serde_json::json!({
        "id": row.get::<Uuid, _>("id"),
        "goal_id": row.get::<Uuid, _>("goal_id"),
        "criterion_key": row.get::<String, _>("criterion_key"),
        "repositories": row.get::<serde_json::Value, _>("repositories"),
        "base_revision": row.get::<String, _>("base_revision"),
        "tree_revision": row.get::<String, _>("tree_revision"),
        "environment": row.get::<String, _>("environment"),
        "environment_details": row.get::<serde_json::Value, _>("environment_details"),
        "test_name": row.get::<String, _>("test_name"),
        "test_digest": row.get::<String, _>("test_digest"),
        "test_result": row.get::<String, _>("test_result"),
        "output_summary": row.get::<String, _>("output_summary"),
        "origin": row.get::<String, _>("origin"),
        "clock_source": row.get::<String, _>("clock_source"),
        "retention_days": row.get::<i32, _>("retention_days"),
        "assertions": row.get::<serde_json::Value, _>("assertions"),
        "sanitization_report": row.get::<serde_json::Value, _>("sanitization_report"),
        "status": row.get::<String, _>("status"),
        "created_at_unix": row.get::<i64, _>("created_at_unix"),
        "updated_at_unix": row.get::<i64, _>("updated_at_unix"),
    })
}

async fn begin_evidence_tx<'a>(
    state: &'a AppState,
    auth: &AuthenticatedSession,
) -> Result<Transaction<'a, Postgres>, StatusCode> {
    let mut tx: Transaction<'_, Postgres> = match state.db.pool().begin().await {
        Ok(tx) => tx,
        Err(error) => {
            tracing::warn!(?error, "falha ao abrir transação de evidência");
            return Err(StatusCode::SERVICE_UNAVAILABLE);
        }
    };
    if let Err(error) = set_context(&mut tx, auth.workspace_id, auth.user_id).await {
        tracing::warn!(?error, "falha ao configurar contexto de evidência");
        return Err(StatusCode::SERVICE_UNAVAILABLE);
    }
    Ok(tx)
}

pub async fn create_manifest(
    State(state): State<AppState>,
    Path(goal_id): Path<Uuid>,
    headers: HeaderMap,
    Json(mut input): Json<CreateEvidenceManifestRequest>,
) -> Response {
    let Ok(auth) = authenticate(&state, &headers).await else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if let Err(message) = valid_manifest_input(&input) {
        return error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_manifest",
            message,
        );
    }
    let request_hash = canonical_hash(&input);
    let sanitization_report = sanitize_manifest_metadata(&mut input);
    let Ok(mut tx) = begin_evidence_tx(&state, &auth).await else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let lock_key = format!("{}:manifest:{}", auth.workspace_id, input.idempotency_key);
    if sqlx::query("SELECT pg_advisory_xact_lock($1, hashtext($2))")
        .bind(EVIDENCE_IDEMPOTENCY_LOCK_NAMESPACE)
        .bind(lock_key)
        .execute(&mut *tx)
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let existing = sqlx::query(
        "SELECT * FROM evidence_manifests WHERE workspace_id = $1 AND idempotency_key = $2",
    )
    .bind(auth.workspace_id)
    .bind(&input.idempotency_key)
    .fetch_optional(&mut *tx)
    .await;
    let existing = match existing {
        Ok(existing) => existing,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if let Some(row) = existing {
        let same = row.get::<String, _>("request_hash") == request_hash;
        let goal_matches = row.get::<Uuid, _>("goal_id") == goal_id;
        let body = manifest_json(&row);
        let _ = tx.commit().await;
        if same && goal_matches {
            return (StatusCode::OK, Json(body)).into_response();
        }
        return error(
            StatusCode::CONFLICT,
            "idempotency_conflict",
            "a chave já foi usada com outro manifesto",
        );
    }
    let goal_exists =
        sqlx::query_scalar::<_, bool>("SELECT true FROM goals WHERE workspace_id = $1 AND id = $2")
            .bind(auth.workspace_id)
            .bind(goal_id)
            .fetch_optional(&mut *tx)
            .await;
    match goal_exists {
        Ok(Some(_)) => {}
        Ok(None) => {
            return error(
                StatusCode::NOT_FOUND,
                "goal_not_found",
                "objetivo não encontrado",
            );
        }
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
    let plan = match current_plan_access(&mut tx, auth.workspace_id).await {
        Ok(plan) => plan,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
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
            "assinatura em modo de leitura não permite nova evidência",
        );
    }
    if input.retention_days > plan.media_retention_days {
        let message = format!(
            "retenção solicitada excede a franquia de {} dias do plano",
            plan.media_retention_days
        );
        return error(
            StatusCode::FORBIDDEN,
            "plan_media_retention_exceeded",
            &message,
        );
    }

    let id = Uuid::new_v4();
    let now = now_unix();
    let inserted = sqlx::query(
        "INSERT INTO evidence_manifests (
           workspace_id, id, goal_id, criterion_key, repositories, base_revision, tree_revision,
           environment, environment_details, test_name, test_digest, test_result, output_summary,
           origin, clock_source, retention_days, assertions, sanitization_report, status,
           idempotency_key, request_hash, created_by, created_at_unix, updated_at_unix
         ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,'active',$19,$20,$21,$22,$22)",
    )
    .bind(auth.workspace_id)
    .bind(id)
    .bind(goal_id)
    .bind(&input.criterion_key)
    .bind(serde_json::json!(input.repositories))
    .bind(&input.base_revision)
    .bind(&input.tree_revision)
    .bind(&input.environment)
    .bind(input.environment_details.unwrap_or_else(|| serde_json::json!({})))
    .bind(&input.test_name)
    .bind(&input.test_digest)
    .bind(&input.test_result)
    .bind(&input.output_summary)
    .bind(&input.origin)
    .bind(&input.clock_source)
    .bind(input.retention_days)
    .bind(serde_json::json!(input.assertions))
    .bind(sanitization_report)
    .bind(&input.idempotency_key)
    .bind(request_hash)
    .bind(auth.user_id)
    .bind(now)
    .execute(&mut *tx)
    .await;
    if inserted.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let row = sqlx::query("SELECT * FROM evidence_manifests WHERE workspace_id=$1 AND id=$2")
        .bind(auth.workspace_id)
        .bind(id)
        .fetch_one(&mut *tx)
        .await;
    let Ok(row) = row else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let body = manifest_json(&row);
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (StatusCode::CREATED, Json(body)).into_response()
}

fn object_json(row: &sqlx::postgres::PgRow) -> serde_json::Value {
    let expired = row.get::<i64, _>("expires_at_unix") <= now_unix();
    serde_json::json!({
        "id": row.get::<Uuid, _>("id"),
        "manifest_id": row.get::<Uuid, _>("manifest_id"),
        "object_kind": row.get::<String, _>("object_kind"),
        "artifact_format": row.get::<String, _>("artifact_format"),
        "file_name": row.get::<String, _>("file_name"),
        "media_type": row.get::<String, _>("media_type"),
        "size_bytes": row.get::<i32, _>("size_bytes"),
        "sha256": row.get::<String, _>("sha256"),
        "state": row.get::<String, _>("state"),
        "available": row.get::<String, _>("state") == "active" && !expired,
        "sanitization_status": row.get::<String, _>("sanitization_status"),
        "sanitization_report": row.get::<serde_json::Value, _>("sanitization_report"),
        "created_at_unix": row.get::<i64, _>("created_at_unix"),
        "expires_at_unix": row.get::<i64, _>("expires_at_unix"),
        "deleted_at_unix": row.get::<Option<i64>, _>("deleted_at_unix"),
    })
}

fn object_path(config: &EvidenceConfig, storage_key: &str) -> PathBuf {
    let mut path = config.storage_root.clone();
    for component in storage_key.split('/') {
        path.push(component);
    }
    path
}

async fn delete_storage_key(config: &EvidenceConfig, key: &str) -> Result<(), std::io::Error> {
    match tokio::fs::remove_file(object_path(config, key)).await {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

async fn expire_workspace_objects(
    state: &AppState,
    auth: &AuthenticatedSession,
) -> Result<(), StatusCode> {
    let mut tx = begin_evidence_tx(state, auth).await?;
    let now = now_unix();
    sqlx::query(
        "UPDATE evidence_objects
         SET state = 'expired'
         WHERE workspace_id = $1 AND state IN ('pending','active','quarantined') AND expires_at_unix <= $2",
    )
    .bind(auth.workspace_id)
    .bind(now)
    .execute(&mut *tx)
    .await
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    tx.commit()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    Ok(())
}

pub async fn list_goal_manifests(
    State(state): State<AppState>,
    Path(goal_id): Path<Uuid>,
    headers: HeaderMap,
) -> Response {
    let Ok(auth) = authenticate(&state, &headers).await else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    if expire_workspace_objects(&state, &auth).await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let Ok(mut tx) = begin_evidence_tx(&state, &auth).await else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let manifests = sqlx::query(
        "SELECT * FROM evidence_manifests
         WHERE workspace_id = $1 AND goal_id = $2
         ORDER BY created_at_unix DESC, id DESC
         LIMIT 100",
    )
    .bind(auth.workspace_id)
    .bind(goal_id)
    .fetch_all(&mut *tx)
    .await;
    let Ok(manifests) = manifests else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let mut items = Vec::new();
    for manifest in manifests {
        let manifest_id = manifest.get::<Uuid, _>("id");
        let objects = sqlx::query(
            "SELECT * FROM evidence_objects
             WHERE workspace_id = $1 AND manifest_id = $2
             ORDER BY created_at_unix DESC, id DESC
             LIMIT 100",
        )
        .bind(auth.workspace_id)
        .bind(manifest_id)
        .fetch_all(&mut *tx)
        .await;
        let Ok(objects) = objects else {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        };
        let mut value = manifest_json(&manifest);
        value["objects"] = serde_json::json!(objects.iter().map(object_json).collect::<Vec<_>>());
        items.push(value);
    }
    let _ = tx.commit().await;
    Json(serde_json::json!({"manifests": items})).into_response()
}

#[derive(Deserialize, serde::Serialize)]
pub struct CreateEvidenceObjectRequest {
    object_kind: String,
    artifact_format: String,
    file_name: String,
    media_type: String,
    content_base64: String,
    idempotency_key: String,
}

fn valid_media_type(format: &str, media_type: &str) -> bool {
    matches!(
        (format, media_type),
        ("text", "text/plain")
            | ("json", "application/json")
            | ("image", "image/png")
            | ("image", "image/webp")
            | ("video", "video/mp4")
            | ("video", "video/webm")
    )
}

fn sanitizer_patterns() -> &'static Vec<(Regex, &'static str)> {
    static PATTERNS: OnceLock<Vec<(Regex, &'static str)>> = OnceLock::new();
    PATTERNS.get_or_init(|| {
        vec![
            (
                Regex::new(r"(?s)-----BEGIN [A-Z ]*PRIVATE KEY-----.*?-----END [A-Z ]*PRIVATE KEY-----").expect("regex chave privada"),
                "private_key",
            ),
            (
                Regex::new(r"(?i)\bbearer\s+[A-Za-z0-9._~+/=-]{12,}").expect("regex bearer"),
                "bearer_token",
            ),
            (
                Regex::new(r"(?i)\b(?:ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9_]{20,}\b|\bgithub_pat_[A-Za-z0-9_]{20,}\b").expect("regex github token"),
                "github_token",
            ),
            (
                Regex::new(r"(?i)\b(?:password|senha|token|secret|api[_-]?key)\s*[:=]\s*[^\s,;]+").expect("regex segredo nomeado"),
                "named_secret",
            ),
            (
                Regex::new(r"(?i)\b[A-Z0-9._%+-]+@[A-Z0-9.-]+\.[A-Z]{2,}\b").expect("regex email"),
                "email",
            ),
            (
                Regex::new(r"\+\d[\d().\-\s]{8,}\d|\b\d{2,3}[\s().-]+\d{4,5}[\s().-]*\d{4}\b|\b\d{10,11}\b").expect("regex telefone"),
                "phone",
            ),
        ]
    })
}

fn merge_redaction(
    target: &mut serde_json::Map<String, serde_json::Value>,
    label: &str,
    count: usize,
) {
    let current = target
        .get(label)
        .and_then(|value| value.as_u64())
        .unwrap_or(0) as usize;
    target.insert(label.into(), serde_json::json!(current + count));
}

fn redact_text(text: &str) -> (String, serde_json::Map<String, serde_json::Value>) {
    let mut sanitized = text.to_string();
    let mut redactions = serde_json::Map::new();
    for (regex, label) in sanitizer_patterns() {
        let count = regex.find_iter(&sanitized).count();
        if count > 0 {
            merge_redaction(&mut redactions, label, count);
            sanitized = regex
                .replace_all(&sanitized, format!("[removido:{label}]"))
                .into_owned();
        }
    }
    (sanitized, redactions)
}

fn merge_redaction_report(
    target: &mut serde_json::Map<String, serde_json::Value>,
    source: serde_json::Map<String, serde_json::Value>,
) {
    for (label, count) in source {
        if let Some(count) = count.as_u64() {
            merge_redaction(target, &label, count as usize);
        }
    }
}

fn redact_json_value(
    value: &mut serde_json::Value,
    redactions: &mut serde_json::Map<String, serde_json::Value>,
) {
    match value {
        serde_json::Value::String(text) => {
            let (sanitized, found) = redact_text(text);
            if !found.is_empty() {
                *text = sanitized;
                merge_redaction_report(redactions, found);
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                redact_json_value(item, redactions);
            }
        }
        serde_json::Value::Object(object) => {
            for item in object.values_mut() {
                redact_json_value(item, redactions);
            }
        }
        _ => {}
    }
}

fn sanitize_manifest_metadata(input: &mut CreateEvidenceManifestRequest) -> serde_json::Value {
    let mut report = serde_json::Map::new();
    let mut total = serde_json::Map::new();
    for (field, text) in [
        ("environment", &mut input.environment),
        ("test_name", &mut input.test_name),
        ("output_summary", &mut input.output_summary),
    ] {
        let (sanitized, found) = redact_text(text);
        if !found.is_empty() {
            *text = sanitized;
            report.insert(field.into(), serde_json::json!(found));
            merge_redaction_report(&mut total, found);
        }
    }
    for assertion in &mut input.assertions {
        let (sanitized, found) = redact_text(&assertion.statement);
        if !found.is_empty() {
            assertion.statement = sanitized;
            merge_redaction_report(&mut total, found);
        }
    }
    if !total.is_empty() {
        report.insert("assertions".into(), serde_json::json!(total));
    }
    if let Some(details) = input.environment_details.as_mut() {
        let mut found = serde_json::Map::new();
        redact_json_value(details, &mut found);
        if !found.is_empty() {
            report.insert("environment_details".into(), serde_json::json!(found));
        }
    }
    serde_json::json!({
        "metadata_redactions": report,
        "visibility": "metadata_sanitized",
    })
}

fn valid_binary_magic(artifact_format: &str, media_type: &str, bytes: &[u8]) -> bool {
    match (artifact_format, media_type) {
        ("image", "image/png") => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        ("image", "image/webp") => {
            bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP"
        }
        ("video", "video/mp4") => bytes.len() >= 12 && &bytes[4..8] == b"ftyp",
        ("video", "video/webm") => bytes.starts_with(b"\x1a\x45\xdf\xa3"),
        _ => false,
    }
}

fn sanitize_object(
    object_kind: &str,
    artifact_format: &str,
    media_type: &str,
    bytes: &[u8],
) -> Result<(Vec<u8>, &'static str, serde_json::Value), String> {
    if matches!(artifact_format, "image" | "video") {
        if !valid_binary_magic(artifact_format, media_type, bytes) {
            return Err("assinatura binária não corresponde ao tipo declarado".into());
        }
        if object_kind == "client_media" {
            return Err(
                "mídia de cliente binária não pode ser sanitizada automaticamente nesta fatia"
                    .into(),
            );
        }
        return Ok((
            bytes.to_vec(),
            "restricted_original",
            serde_json::json!({
                "visibility": "internal_only",
                "binary_inspection": "formato_validado_conteudo_nao_sanitizado",
            }),
        ));
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|_| "artefato de texto precisa ser UTF-8".to_string())?;
    if artifact_format == "json" && serde_json::from_str::<serde_json::Value>(text).is_err() {
        return Err("artefato JSON inválido".into());
    }
    let mut redactions = serde_json::Map::new();
    let mut hard_secret = false;
    for (regex, label) in sanitizer_patterns() {
        let count = regex.find_iter(text).count();
        if count > 0 {
            redactions.insert((*label).to_string(), serde_json::json!(count));
            if matches!(
                *label,
                "private_key" | "bearer_token" | "github_token" | "named_secret"
            ) {
                hard_secret = true;
            }
        }
    }
    if hard_secret && object_kind == "technical_original" {
        return Err("segredo detectado; artefato bloqueado antes do armazenamento".into());
    }
    if object_kind == "technical_original" {
        return Ok((
            bytes.to_vec(),
            "restricted_original",
            serde_json::json!({
                "visibility": "internal_only",
                "personal_data_indicators": redactions,
            }),
        ));
    }
    let (sanitized, found) = redact_text(text);
    let total = found
        .values()
        .filter_map(|value| value.as_u64())
        .sum::<u64>() as usize;
    merge_redaction_report(&mut redactions, found);
    Ok((
        sanitized.into_bytes(),
        if total > 0 { "redacted" } else { "passed" },
        serde_json::json!({
            "visibility": "client_safe_text",
            "redactions": redactions,
        }),
    ))
}

async fn write_object_bytes(
    config: &EvidenceConfig,
    storage_key: &str,
    bytes: &[u8],
) -> Result<std::path::PathBuf, std::io::Error> {
    let path = object_path(config, storage_key);
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for directory in [parent, parent.parent().unwrap_or(parent)] {
                let mut permissions = std::fs::metadata(directory)?.permissions();
                permissions.set_mode(0o700);
                std::fs::set_permissions(directory, permissions)?;
            }
        }
    }
    let temporary = path.with_extension("tmp");
    tokio::fs::write(&temporary, bytes).await?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = std::fs::metadata(&temporary)?.permissions();
        permissions.set_mode(0o600);
        std::fs::set_permissions(&temporary, permissions)?;
    }
    tokio::fs::rename(&temporary, &path).await?;
    Ok(path)
}

async fn activate_pending_object(
    state: &AppState,
    auth: &AuthenticatedSession,
    object_id: Uuid,
    sha256: &str,
) -> Result<Option<serde_json::Value>, StatusCode> {
    let mut tx = begin_evidence_tx(state, auth).await?;
    let activated = sqlx::query(
        "UPDATE evidence_objects
         SET state='active'
         WHERE workspace_id=$1 AND id=$2 AND state='pending' AND sha256=$3 AND expires_at_unix>$4",
    )
    .bind(auth.workspace_id)
    .bind(object_id)
    .bind(sha256)
    .bind(now_unix())
    .execute(&mut *tx)
    .await
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let row = sqlx::query("SELECT * FROM evidence_objects WHERE workspace_id=$1 AND id=$2")
        .bind(auth.workspace_id)
        .bind(object_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let state_row = row.get::<String, _>("state");
    let body = object_json(&row);
    tx.commit()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    if activated.rows_affected() == 1 || state_row == "active" {
        Ok(Some(body))
    } else {
        Ok(None)
    }
}

async fn schedule_retention_job_tx(
    tx: &mut Transaction<'_, Postgres>,
    workspace_id: Uuid,
    object_id: Uuid,
    created_by: Uuid,
    expires_at_unix: i64,
) -> Result<(), sqlx::Error> {
    let dedupe_key = format!("evidence-retention:{object_id}");
    let job_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO jobs (workspace_id, id, kind, dedupe_key, payload)
         VALUES ($1,$2,$3,$4,$5)
         ON CONFLICT (workspace_id, kind, dedupe_key) DO NOTHING",
    )
    .bind(workspace_id)
    .bind(job_id)
    .bind(EVIDENCE_RETENTION_JOB_KIND)
    .bind(&dedupe_key)
    .bind(serde_json::json!({
        "object_id": object_id,
        "created_by_user_id": created_by,
        "expires_at_unix": expires_at_unix,
    }))
    .execute(&mut **tx)
    .await?;
    let job_id = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM jobs WHERE workspace_id=$1 AND kind=$2 AND dedupe_key=$3",
    )
    .bind(workspace_id)
    .bind(EVIDENCE_RETENTION_JOB_KIND)
    .bind(&dedupe_key)
    .fetch_one(&mut **tx)
    .await?;
    sqlx::query(
        "INSERT INTO job_queue_index (workspace_id, id, kind, state, priority, run_at_unix, max_attempts)
         VALUES ($1,$2,$3,'pending',90,$4,3)
         ON CONFLICT (workspace_id, id) DO NOTHING",
    )
    .bind(workspace_id)
    .bind(job_id)
    .bind(EVIDENCE_RETENTION_JOB_KIND)
    .bind(expires_at_unix)
    .execute(&mut **tx)
    .await?;
    sqlx::query(
        "INSERT INTO work_transitions (workspace_id, id, job_id, to_state, reason)
         VALUES ($1,$2,$3,'pending','retenção de evidência agendada')",
    )
    .bind(workspace_id)
    .bind(Uuid::new_v4())
    .bind(job_id)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

pub async fn create_object(
    State(state): State<AppState>,
    Path(manifest_id): Path<Uuid>,
    headers: HeaderMap,
    Json(input): Json<CreateEvidenceObjectRequest>,
) -> Response {
    let Ok(auth) = authenticate(&state, &headers).await else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if !matches!(
        input.object_kind.as_str(),
        "technical_original" | "client_media"
    ) || !matches!(
        input.artifact_format.as_str(),
        "text" | "json" | "image" | "video"
    ) || !valid_media_type(&input.artifact_format, &input.media_type)
        || !valid_file_name(&input.file_name)
        || !short_text(&input.idempotency_key, 160)
    {
        return error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_object",
            "tipo, nome ou metadados do artefato inválidos",
        );
    }
    let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(&input.content_base64) else {
        return error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_base64",
            "conteúdo não é base64 válido",
        );
    };
    if bytes.is_empty() || bytes.len() > state.evidence.max_object_bytes {
        return error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "object_too_large",
            "artefato fora do limite de tamanho",
        );
    }
    let (bytes, sanitization_status, sanitization_report) = match sanitize_object(
        &input.object_kind,
        &input.artifact_format,
        &input.media_type,
        &bytes,
    ) {
        Ok(result) => result,
        Err(message) => {
            return error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "sanitization_blocked",
                &message,
            );
        }
    };
    let sha256 = sha256_hex(&bytes);
    let size_bytes = match i32::try_from(bytes.len()) {
        Ok(size) => size,
        Err(_) => {
            return error(
                StatusCode::PAYLOAD_TOO_LARGE,
                "object_too_large",
                "artefato excede o limite",
            );
        }
    };
    let request_hash = canonical_hash(&serde_json::json!({
        "manifest_id": manifest_id,
        "object_kind": input.object_kind,
        "artifact_format": input.artifact_format,
        "file_name": input.file_name,
        "media_type": input.media_type,
        "sha256": sha256,
        "idempotency_key": input.idempotency_key,
    }));
    let Ok(mut tx) = begin_evidence_tx(&state, &auth).await else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let lock_key = format!("{}:object:{}", auth.workspace_id, input.idempotency_key);
    if sqlx::query("SELECT pg_advisory_xact_lock($1, hashtext($2))")
        .bind(EVIDENCE_IDEMPOTENCY_LOCK_NAMESPACE)
        .bind(lock_key)
        .execute(&mut *tx)
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let existing =
        sqlx::query("SELECT * FROM evidence_objects WHERE workspace_id=$1 AND idempotency_key=$2")
            .bind(auth.workspace_id)
            .bind(&input.idempotency_key)
            .fetch_optional(&mut *tx)
            .await;
    let Ok(existing) = existing else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    if let Some(row) = existing {
        let same = row.get::<String, _>("request_hash") == request_hash
            && row.get::<Uuid, _>("manifest_id") == manifest_id;
        if !same {
            let _ = tx.commit().await;
            return error(
                StatusCode::CONFLICT,
                "idempotency_conflict",
                "a chave já foi usada com outro artefato",
            );
        }
        let object_state = row.get::<String, _>("state");
        let object_id = row.get::<Uuid, _>("id");
        let storage_key = row.get::<String, _>("storage_key");
        let expired = row.get::<i64, _>("expires_at_unix") <= now_unix();
        let body = object_json(&row);
        if tx.commit().await.is_err() {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        if object_state == "pending" && !expired {
            let Ok(path) = write_object_bytes(&state.evidence, &storage_key, &bytes).await else {
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            };
            return match activate_pending_object(&state, &auth, object_id, &sha256).await {
                Ok(Some(body)) => (StatusCode::OK, Json(body)).into_response(),
                Ok(None) => {
                    let _ = tokio::fs::remove_file(&path).await;
                    StatusCode::CONFLICT.into_response()
                }
                Err(status) => {
                    let _ = tokio::fs::remove_file(&path).await;
                    status.into_response()
                }
            };
        }
        return (StatusCode::OK, Json(body)).into_response();
    }
    let manifest = sqlx::query(
        "SELECT retention_days FROM evidence_manifests
         WHERE workspace_id=$1 AND id=$2 AND status='active'
         FOR UPDATE",
    )
    .bind(auth.workspace_id)
    .bind(manifest_id)
    .fetch_optional(&mut *tx)
    .await;
    let manifest = match manifest {
        Ok(Some(row)) => row,
        Ok(None) => {
            return error(
                StatusCode::NOT_FOUND,
                "manifest_not_found",
                "manifesto não encontrado",
            );
        }
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let count = sqlx::query_scalar::<_, i64>(
        "SELECT count(*) FROM evidence_objects WHERE workspace_id=$1 AND manifest_id=$2",
    )
    .bind(auth.workspace_id)
    .bind(manifest_id)
    .fetch_one(&mut *tx)
    .await;
    match count {
        Ok(count) if count < MAX_OBJECTS_PER_MANIFEST => {}
        Ok(_) => {
            return error(
                StatusCode::CONFLICT,
                "object_limit_reached",
                "limite de artefatos por manifesto atingido",
            );
        }
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
    let object_id = Uuid::new_v4();
    let now = now_unix();
    let expires = now + i64::from(manifest.get::<i32, _>("retention_days")) * 86_400;
    let storage_key = format!("{}/{}/{}.bin", auth.workspace_id, object_id, sha256);
    let inserted = sqlx::query(
        "INSERT INTO evidence_objects (
           workspace_id, id, manifest_id, object_kind, artifact_format, file_name, media_type,
           size_bytes, sha256, storage_key, state, sanitization_status, sanitization_report,
           idempotency_key, request_hash, created_by, created_at_unix, expires_at_unix
         ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,'pending',$11,$12,$13,$14,$15,$16,$17)",
    )
    .bind(auth.workspace_id)
    .bind(object_id)
    .bind(manifest_id)
    .bind(&input.object_kind)
    .bind(&input.artifact_format)
    .bind(&input.file_name)
    .bind(&input.media_type)
    .bind(size_bytes)
    .bind(&sha256)
    .bind(&storage_key)
    .bind(sanitization_status)
    .bind(&sanitization_report)
    .bind(&input.idempotency_key)
    .bind(request_hash)
    .bind(auth.user_id)
    .bind(now)
    .bind(expires)
    .execute(&mut *tx)
    .await;
    if inserted.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if schedule_retention_job_tx(&mut tx, auth.workspace_id, object_id, auth.user_id, expires)
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }

    let Ok(path) = write_object_bytes(&state.evidence, &storage_key, &bytes).await else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    match activate_pending_object(&state, &auth, object_id, &sha256).await {
        Ok(Some(body)) => (StatusCode::CREATED, Json(body)).into_response(),
        Ok(None) => {
            let _ = tokio::fs::remove_file(&path).await;
            StatusCode::CONFLICT.into_response()
        }
        Err(status) => {
            let _ = tokio::fs::remove_file(&path).await;
            status.into_response()
        }
    }
}

pub struct EvidenceRetentionJobHandler {
    state: AppState,
}

impl EvidenceRetentionJobHandler {
    pub fn new(state: AppState) -> Self {
        Self { state }
    }
}

impl fio_adapters::scheduler::JobHandler for EvidenceRetentionJobHandler {
    fn handle<'a>(
        &'a self,
        workspace_id: Uuid,
        _job_id: Uuid,
        payload: serde_json::Value,
    ) -> fio_adapters::scheduler::BoxedFuture<'a, fio_adapters::scheduler::JobOutcome> {
        Box::pin(async move {
            match process_retention_job(&self.state, workspace_id, payload).await {
                Ok(()) => fio_adapters::scheduler::JobOutcome::Complete { outbox: None },
                Err(error) => {
                    tracing::warn!(%error, "falha ao expirar objeto de evidência");
                    fio_adapters::scheduler::JobOutcome::RetryableFailure
                }
            }
        })
    }
}

async fn process_retention_job(
    state: &AppState,
    workspace_id: Uuid,
    payload: serde_json::Value,
) -> Result<(), String> {
    let Some(object_id) = payload
        .get("object_id")
        .and_then(|value| value.as_str())
        .and_then(|value| Uuid::parse_str(value).ok())
    else {
        return Ok(());
    };
    let Some(user_id) = payload
        .get("created_by_user_id")
        .and_then(|value| value.as_str())
        .and_then(|value| Uuid::parse_str(value).ok())
    else {
        return Ok(());
    };
    let now = now_unix();
    let mut tx = state
        .db
        .pool()
        .begin()
        .await
        .map_err(|error| error.to_string())?;
    set_context(&mut tx, workspace_id, user_id)
        .await
        .map_err(|error| error.to_string())?;
    let row = sqlx::query(
        "UPDATE evidence_objects
         SET state='expired'
         WHERE workspace_id=$1 AND id=$2
           AND (
             (expires_at_unix<=$3 AND state IN ('pending','active','quarantined'))
             OR (state='expired' AND deleted_at_unix IS NULL)
           )
         RETURNING storage_key",
    )
    .bind(workspace_id)
    .bind(object_id)
    .bind(now)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|error| error.to_string())?;
    let key = row.map(|row| row.get::<String, _>("storage_key"));
    tx.commit().await.map_err(|error| error.to_string())?;
    let Some(key) = key else {
        return Ok(());
    };
    delete_storage_key(&state.evidence, &key)
        .await
        .map_err(|error| error.to_string())?;
    let mut tx = state
        .db
        .pool()
        .begin()
        .await
        .map_err(|error| error.to_string())?;
    set_context(&mut tx, workspace_id, user_id)
        .await
        .map_err(|error| error.to_string())?;
    sqlx::query(
        "UPDATE evidence_objects
         SET deleted_at_unix=$3
         WHERE workspace_id=$1 AND id=$2 AND state='expired' AND deleted_at_unix IS NULL",
    )
    .bind(workspace_id)
    .bind(object_id)
    .bind(now_unix())
    .execute(&mut *tx)
    .await
    .map_err(|error| error.to_string())?;
    tx.commit().await.map_err(|error| error.to_string())?;
    Ok(())
}

#[derive(Deserialize)]
pub struct CreateEvidenceLinkRequest {
    ttl_seconds: Option<i64>,
}

pub async fn create_link(
    State(state): State<AppState>,
    Path(object_id): Path<Uuid>,
    headers: HeaderMap,
    Json(input): Json<CreateEvidenceLinkRequest>,
) -> Response {
    let Ok(auth) = authenticate(&state, &headers).await else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let ttl = input.ttl_seconds.unwrap_or(900);
    if !(60..=MAX_LINK_TTL_SECONDS).contains(&ttl) {
        return error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_link_ttl",
            "validade do link fora do limite",
        );
    }
    let Ok(mut tx) = begin_evidence_tx(&state, &auth).await else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let now = now_unix();
    let object = sqlx::query_scalar::<_, bool>(
        "SELECT true FROM evidence_objects
         WHERE workspace_id=$1 AND id=$2 AND state='active' AND expires_at_unix>$3",
    )
    .bind(auth.workspace_id)
    .bind(object_id)
    .bind(now)
    .fetch_optional(&mut *tx)
    .await;
    match object {
        Ok(Some(_)) => {}
        Ok(None) => {
            return error(
                StatusCode::GONE,
                "object_unavailable",
                "artefato ausente, expirado ou indisponível",
            );
        }
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
    let mut token_bytes = [0_u8; 32];
    rand::Rng::fill(&mut rand::rng(), &mut token_bytes[..]);
    let token = hex::encode(token_bytes);
    let link_id = Uuid::new_v4();
    let inserted = sqlx::query(
        "INSERT INTO evidence_links (
           workspace_id, id, object_id, token_hash, created_by, created_at_unix, expires_at_unix
         ) VALUES ($1,$2,$3,$4,$5,$6,$7)",
    )
    .bind(auth.workspace_id)
    .bind(link_id)
    .bind(object_id)
    .bind(sha256_hex(token.as_bytes()))
    .bind(auth.user_id)
    .bind(now)
    .bind(now + ttl)
    .execute(&mut *tx)
    .await;
    if inserted.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (
        StatusCode::CREATED,
        Json(serde_json::json!({
            "id": link_id,
            "object_id": object_id,
            "path": format!("/v1/evidence-objects/{object_id}/content?token={token}"),
            "expires_at_unix": now + ttl,
        })),
    )
        .into_response()
}

#[derive(Deserialize)]
pub struct EvidenceContentQuery {
    token: Option<String>,
}

pub async fn get_content(
    State(state): State<AppState>,
    Path(object_id): Path<Uuid>,
    Query(query): Query<EvidenceContentQuery>,
    headers: HeaderMap,
) -> Response {
    let Ok(auth) = authenticate(&state, &headers).await else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let Some(token) = query.token.filter(|token| token.len() == 64) else {
        return StatusCode::FORBIDDEN.into_response();
    };
    let token_hash = sha256_hex(token.as_bytes());
    let now = now_unix();
    let Ok(mut tx) = begin_evidence_tx(&state, &auth).await else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let object =
        sqlx::query("SELECT * FROM evidence_objects WHERE workspace_id=$1 AND id=$2 FOR UPDATE")
            .bind(auth.workspace_id)
            .bind(object_id)
            .fetch_optional(&mut *tx)
            .await;
    let object = match object {
        Ok(Some(row)) => row,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if object.get::<String, _>("state") != "active"
        || object.get::<i64, _>("expires_at_unix") <= now
    {
        return error(
            StatusCode::GONE,
            "object_unavailable",
            "artefato expirado ou indisponível",
        );
    }
    let link = sqlx::query(
        "SELECT id FROM evidence_links
         WHERE workspace_id=$1 AND object_id=$2 AND token_hash=$3
           AND revoked_at_unix IS NULL AND expires_at_unix>$4
         FOR UPDATE",
    )
    .bind(auth.workspace_id)
    .bind(object_id)
    .bind(&token_hash)
    .bind(now)
    .fetch_optional(&mut *tx)
    .await;
    let link = match link {
        Ok(Some(row)) => row,
        Ok(None) => return StatusCode::FORBIDDEN.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let updated = sqlx::query(
        "UPDATE evidence_links
         SET last_accessed_at_unix=$3, access_count=access_count+1
         WHERE workspace_id=$1 AND id=$2",
    )
    .bind(auth.workspace_id)
    .bind(link.get::<Uuid, _>("id"))
    .bind(now)
    .execute(&mut *tx)
    .await;
    if updated.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }

    let storage_key = object.get::<String, _>("storage_key");
    let path = object_path(&state.evidence, &storage_key);
    let Ok(bytes) = tokio::fs::read(&path).await else {
        return error(
            StatusCode::GONE,
            "object_missing",
            "objeto não está mais disponível",
        );
    };
    if sha256_hex(&bytes) != object.get::<String, _>("sha256") {
        if let Ok(mut tx) = begin_evidence_tx(&state, &auth).await {
            let _ = sqlx::query(
                "UPDATE evidence_objects SET state='quarantined' WHERE workspace_id=$1 AND id=$2",
            )
            .bind(auth.workspace_id)
            .bind(object_id)
            .execute(&mut *tx)
            .await;
            let _ = tx.commit().await;
        }
        return error(
            StatusCode::CONFLICT,
            "checksum_mismatch",
            "checksum do objeto diverge do manifesto",
        );
    }
    let media_type = object.get::<String, _>("media_type");
    let mut response = bytes.into_response();
    if let Ok(value) = HeaderValue::from_str(&media_type) {
        response.headers_mut().insert(header::CONTENT_TYPE, value);
    }
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    response
}
