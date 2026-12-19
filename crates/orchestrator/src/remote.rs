use super::*;
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    routing::post,
};
use base64::Engine as _;
use fio_firecracker::project::{
    ProjectResultValidation, ProjectRunOutput, validate_project_artifact_tar,
    validate_project_result_receipt,
};
use fio_guest_protocol::ProjectCommandContext;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::os::unix::io::AsRawFd;
use std::sync::Arc;

const REMOTE_PROJECT_PATH: &str = "/internal/executor/project";
const REMOTE_MAX_BODY_BYTES: usize = 20 * 1024 * 1024;
const REMOTE_OUTPUT_BYTES: u64 = 16 * 1024;

#[derive(Clone)]
struct ControlBridgeState {
    pool: PgPool,
    control_secret: Vec<u8>,
    channel_secret: Vec<u8>,
}

fn worker_id_for_node(node_id: &str) -> String {
    format!("executor-node:{node_id}")
}

fn channel_token(secret: &[u8]) -> String {
    hex::encode(secret)
}

fn constant_time_text_eq(left: &str, right: &str) -> bool {
    let left = left.as_bytes();
    let right = right.as_bytes();
    left.len() == right.len()
        && left
            .iter()
            .zip(right.iter())
            .fold(0_u8, |acc, (left, right)| acc | (left ^ right))
            == 0
}

fn channel_authorized(headers: &HeaderMap, secret: &[u8]) -> bool {
    let Some(value) = headers.get(axum::http::header::AUTHORIZATION) else {
        return false;
    };
    let Ok(value) = value.to_str() else {
        return false;
    };
    let Some(token) = value.strip_prefix("Bearer ") else {
        return false;
    };
    constant_time_text_eq(token, &channel_token(secret))
}

fn bridge_error(status: StatusCode, message: &str) -> (StatusCode, Json<serde_json::Value>) {
    (
        status,
        Json(serde_json::json!({
            "error": message,
        })),
    )
}

fn valid_node_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
        && value
            .bytes()
            .next()
            .is_some_and(|byte| byte.is_ascii_alphanumeric())
}

fn valid_digest64(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn valid_version_text(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .chars()
            .all(|character| !character.is_control() || character == ' ')
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ExecutorHeartbeatRequest {
    node_id: String,
    slots: u16,
    kernel_digest: String,
    project_rootfs_digest: String,
    firecracker_version: String,
    jailer_version: String,
    inventory: serde_json::Value,
}

fn valid_heartbeat(request: &ExecutorHeartbeatRequest) -> bool {
    valid_node_id(&request.node_id)
        && (1..=16).contains(&request.slots)
        && valid_digest64(&request.kernel_digest)
        && valid_digest64(&request.project_rootfs_digest)
        && valid_version_text(&request.firecracker_version)
        && valid_version_text(&request.jailer_version)
        && request.inventory.is_object()
        && serde_json::to_vec(&request.inventory)
            .map(|bytes| bytes.len() <= 4096)
            .unwrap_or(false)
}

async fn executor_heartbeat(
    State(state): State<Arc<ControlBridgeState>>,
    headers: HeaderMap,
    Json(request): Json<ExecutorHeartbeatRequest>,
) -> (StatusCode, Json<serde_json::Value>) {
    if !channel_authorized(&headers, &state.channel_secret) {
        return bridge_error(StatusCode::UNAUTHORIZED, "executor_channel_unauthorized");
    }
    if !valid_heartbeat(&request) {
        return bridge_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "executor_inventory_invalid",
        );
    }
    let result = sqlx::query(
        "INSERT INTO executor_nodes (
           node_id, contract_version, slots, kernel_digest, project_rootfs_digest,
           firecracker_version, jailer_version, inventory, last_seen_at
         ) VALUES ($1,3,$2,$3,$4,$5,$6,$7,now())
         ON CONFLICT (node_id) DO UPDATE SET
           contract_version = EXCLUDED.contract_version,
           slots = EXCLUDED.slots,
           kernel_digest = EXCLUDED.kernel_digest,
           project_rootfs_digest = EXCLUDED.project_rootfs_digest,
           firecracker_version = EXCLUDED.firecracker_version,
           jailer_version = EXCLUDED.jailer_version,
           inventory = EXCLUDED.inventory,
           last_seen_at = now()",
    )
    .bind(&request.node_id)
    .bind(i32::from(request.slots))
    .bind(&request.kernel_digest)
    .bind(&request.project_rootfs_digest)
    .bind(&request.firecracker_version)
    .bind(&request.jailer_version)
    .bind(&request.inventory)
    .execute(&state.pool)
    .await;
    match result {
        Ok(_) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "accepted": true,
                "node_id": request.node_id,
            })),
        ),
        Err(error) => {
            tracing::warn!(%error, "falha ao registrar inventário do executor");
            bridge_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "executor_inventory_store_failed",
            )
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ExecutorClaimRequest {
    node_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ExecutorProjectClaim {
    outcome: String,
    workspace_id: Uuid,
    job_id: Uuid,
    lease_generation: i32,
    execution_id: Uuid,
    work_request: WorkRequest,
    credential: WorkCredential,
    package_base64: String,
    package_format: ProjectPackageFormat,
    commands: Vec<ProjectExecutionCommandStart>,
    dependencies: Vec<ProjectRuntimeDependency>,
}

async fn executor_project_claim(
    State(state): State<Arc<ControlBridgeState>>,
    headers: HeaderMap,
    Json(request): Json<ExecutorClaimRequest>,
) -> (StatusCode, Json<serde_json::Value>) {
    if !channel_authorized(&headers, &state.channel_secret) {
        return bridge_error(StatusCode::UNAUTHORIZED, "executor_channel_unauthorized");
    }
    if !valid_node_id(&request.node_id) {
        return bridge_error(StatusCode::UNPROCESSABLE_ENTITY, "executor_node_invalid");
    }
    let node = sqlx::query(
        "SELECT slots, kernel_digest, project_rootfs_digest,
                last_seen_at > now() - interval '20 seconds' AS fresh
         FROM executor_nodes WHERE node_id = $1",
    )
    .bind(&request.node_id)
    .fetch_optional(&state.pool)
    .await;
    let node = match node {
        Ok(Some(node)) => node,
        Ok(None) => {
            return bridge_error(StatusCode::CONFLICT, "executor_inventory_missing");
        }
        Err(error) => {
            tracing::warn!(%error, "falha ao ler inventário do executor");
            return bridge_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "executor_inventory_read_failed",
            );
        }
    };
    if !node.get::<bool, _>("fresh") {
        return bridge_error(StatusCode::CONFLICT, "executor_inventory_stale");
    }
    let worker_id = worker_id_for_node(&request.node_id);
    let running = match sqlx::query_scalar::<_, i64>(
        "SELECT count(*) FROM job_queue_index
         WHERE state = 'running' AND lease_owner = $1
           AND (lease_expires_at_unix IS NULL OR lease_expires_at_unix > $2)",
    )
    .bind(&worker_id)
    .bind(unix_seconds())
    .fetch_one(&state.pool)
    .await
    {
        Ok(count) => count,
        Err(error) => {
            tracing::warn!(%error, "falha ao medir capacidade do executor");
            return bridge_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "executor_capacity_read_failed",
            );
        }
    };
    if running >= i64::from(node.get::<i32, _>("slots")) {
        return (
            StatusCode::OK,
            Json(serde_json::json!({"outcome": "capacity_wait"})),
        );
    }
    let claims = match claim_jobs_for_kinds(
        &state.pool,
        &worker_id,
        1,
        unix_seconds(),
        45,
        &[PROJECT_TEST_JOB_KIND.to_string()],
    )
    .await
    {
        Ok(claims) => claims,
        Err(error) => {
            tracing::warn!(%error, "falha ao reivindicar trabalho remoto de projeto");
            return bridge_error(StatusCode::INTERNAL_SERVER_ERROR, "executor_claim_failed");
        }
    };
    let Some(claim) = claims.first() else {
        return (
            StatusCode::OK,
            Json(serde_json::json!({"outcome": "empty"})),
        );
    };
    let payload = match load_job_payload(&state.pool, claim.workspace_id, claim.job_id).await {
        Ok(Some(payload)) => payload,
        Ok(None) => {
            return bridge_error(StatusCode::CONFLICT, "executor_job_payload_missing");
        }
        Err(error) => {
            tracing::warn!(%error, "falha ao ler payload de trabalho remoto");
            return bridge_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "executor_payload_read_failed",
            );
        }
    };
    let remote_input = ProjectExecutionRemoteLeaseInput {
        node_id: request.node_id.clone(),
        kernel_digest: node.get::<String, _>("kernel_digest"),
        rootfs_digest: node.get::<String, _>("project_rootfs_digest"),
        control_secret: state.control_secret.clone(),
    };
    let loaded =
        load_project_execution_start(&state.pool, claim, &payload, Some(remote_input)).await;
    let (start, remote) = match loaded {
        Ok(Ok((start, Some(remote)))) => (start, remote),
        Ok(Ok((_start, None))) => {
            return bridge_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "executor_lease_not_persisted",
            );
        }
        Ok(Err(reason)) => {
            let outcome = fail_project_execution_before_start(
                &state.pool,
                &worker_id,
                claim,
                &payload,
                &reason,
            )
            .await;
            return match outcome {
                Ok(result) => (
                    StatusCode::OK,
                    Json(serde_json::json!({
                        "outcome": "discarded_before_assignment",
                        "result": result,
                    })),
                ),
                Err(error) => {
                    tracing::warn!(%error, "falha ao descartar trabalho remoto inválido");
                    bridge_error(StatusCode::INTERNAL_SERVER_ERROR, "executor_discard_failed")
                }
            };
        }
        Err(error) => {
            tracing::warn!(%error, "falha ao admitir trabalho remoto de projeto");
            return bridge_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "executor_admission_failed",
            );
        }
    };
    let package_format = match project_package_format(&start.package_format) {
        Ok(format) => format,
        Err(error) => {
            return bridge_error(StatusCode::INTERNAL_SERVER_ERROR, &error);
        }
    };
    let response = ExecutorProjectClaim {
        outcome: "claimed".into(),
        workspace_id: claim.workspace_id,
        job_id: claim.job_id,
        lease_generation: claim.lease_generation,
        execution_id: start.execution_id,
        work_request: remote.work_request,
        credential: remote.credential,
        package_base64: base64::engine::general_purpose::STANDARD.encode(&start.package),
        package_format,
        commands: start.commands.clone(),
        dependencies: start.dependencies.clone(),
    };
    (StatusCode::OK, Json(serde_json::json!(response)))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ExecutorProjectStateRequest {
    node_id: String,
    workspace_id: Uuid,
    job_id: Uuid,
    lease_generation: i32,
    execution_id: Uuid,
    credential: WorkCredential,
}

struct ExecutorLeaseRow {
    start: ProjectExecutionStart,
    node_id: String,
    execution_id: Uuid,
    credential_digest: String,
    credential_expires_at_unix: i64,
}

async fn load_executor_lease(
    pool: &PgPool,
    workspace_id: Uuid,
    job_id: Uuid,
    lease_generation: i32,
) -> Result<Option<ExecutorLeaseRow>, sqlx::Error> {
    let mut tx = pool.begin().await?;
    set_workspace_context(&mut tx, workspace_id).await?;
    let row = sqlx::query(
        "SELECT node_id, execution_id, start_snapshot, credential_digest, credential_expires_at_unix
         FROM executor_project_leases
         WHERE workspace_id = $1 AND job_id = $2 AND lease_generation = $3",
    )
    .bind(workspace_id)
    .bind(job_id)
    .bind(lease_generation)
    .fetch_optional(&mut *tx)
    .await?;
    tx.rollback().await?;
    row.map(|row| {
        let snapshot = row.get::<serde_json::Value, _>("start_snapshot");
        serde_json::from_value::<ProjectExecutionStart>(snapshot)
            .map(|start| ExecutorLeaseRow {
                start,
                node_id: row.get("node_id"),
                execution_id: row.get("execution_id"),
                credential_digest: row.get("credential_digest"),
                credential_expires_at_unix: row.get("credential_expires_at_unix"),
            })
            .map_err(|error| {
                sqlx::Error::Protocol(format!("snapshot de lease do executor inválido: {error}"))
            })
    })
    .transpose()
}

async fn executor_job_done(
    pool: &PgPool,
    workspace_id: Uuid,
    job_id: Uuid,
) -> Result<bool, sqlx::Error> {
    let mut tx = pool.begin().await?;
    set_workspace_context(&mut tx, workspace_id).await?;
    let done = sqlx::query_scalar::<_, bool>(
        "SELECT state = 'done' FROM job_queue_index WHERE workspace_id = $1 AND id = $2",
    )
    .bind(workspace_id)
    .bind(job_id)
    .fetch_optional(&mut *tx)
    .await?
    .unwrap_or(false);
    tx.rollback().await?;
    Ok(done)
}

async fn executor_project_state(
    State(state): State<Arc<ControlBridgeState>>,
    headers: HeaderMap,
    Json(request): Json<ExecutorProjectStateRequest>,
) -> (StatusCode, Json<serde_json::Value>) {
    if !channel_authorized(&headers, &state.channel_secret) {
        return bridge_error(StatusCode::UNAUTHORIZED, "executor_channel_unauthorized");
    }
    if !valid_node_id(&request.node_id) {
        return bridge_error(StatusCode::UNPROCESSABLE_ENTITY, "executor_node_invalid");
    }
    let lease = match load_executor_lease(
        &state.pool,
        request.workspace_id,
        request.job_id,
        request.lease_generation,
    )
    .await
    {
        Ok(Some(lease)) => lease,
        Ok(None) => return bridge_error(StatusCode::NOT_FOUND, "executor_lease_not_found"),
        Err(error) => {
            tracing::warn!(%error, "falha ao ler lease remoto");
            return bridge_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "executor_lease_read_failed",
            );
        }
    };
    if lease.node_id != request.node_id
        || lease.execution_id != request.execution_id
        || request.credential.operation_id != request.execution_id
        || request.credential.lease_generation != 1
        || request.credential.expires_at_unix as i64 != lease.credential_expires_at_unix
    {
        return bridge_error(StatusCode::CONFLICT, "executor_lease_mismatch");
    }
    let credential_digest = hex::encode(Sha256::digest(request.credential.token.as_bytes()));
    if !constant_time_text_eq(&credential_digest, &lease.credential_digest)
        || lease.credential_expires_at_unix <= unix_seconds()
    {
        return bridge_error(StatusCode::CONFLICT, "executor_credential_invalid");
    }
    match project_cancellation_requested(&state.pool, request.workspace_id, request.execution_id)
        .await
    {
        Ok(cancel_requested) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "cancel_requested": cancel_requested,
            })),
        ),
        Err(error) => {
            tracing::warn!(%error, "falha ao consultar cancelamento remoto");
            bridge_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "executor_cancellation_read_failed",
            )
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct RemoteProjectOutput {
    microvm_id: Uuid,
    result: fio_guest_protocol::ProjectResult,
    artifacts_tar_base64: String,
    boot_config_ms: u128,
    channel_ms: u128,
    total_ms: u128,
    destroyed_at_epoch_seconds: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ExecutorProjectCompletionRequest {
    node_id: String,
    workspace_id: Uuid,
    job_id: Uuid,
    lease_generation: i32,
    execution_id: Uuid,
    credential: WorkCredential,
    outcome: String,
    error_kind: Option<String>,
    before_effect: bool,
    output: Option<RemoteProjectOutput>,
}

async fn executor_project_complete(
    State(state): State<Arc<ControlBridgeState>>,
    headers: HeaderMap,
    Json(request): Json<ExecutorProjectCompletionRequest>,
) -> (StatusCode, Json<serde_json::Value>) {
    if !channel_authorized(&headers, &state.channel_secret) {
        return bridge_error(StatusCode::UNAUTHORIZED, "executor_channel_unauthorized");
    }
    if !valid_node_id(&request.node_id) {
        return bridge_error(StatusCode::UNPROCESSABLE_ENTITY, "executor_node_invalid");
    }
    let lease = match load_executor_lease(
        &state.pool,
        request.workspace_id,
        request.job_id,
        request.lease_generation,
    )
    .await
    {
        Ok(Some(lease)) => lease,
        Ok(None) => return bridge_error(StatusCode::NOT_FOUND, "executor_lease_not_found"),
        Err(error) => {
            tracing::warn!(%error, "falha ao ler lease remoto para conclusão");
            return bridge_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "executor_lease_read_failed",
            );
        }
    };
    if lease.node_id != request.node_id
        || lease.execution_id != request.execution_id
        || lease.start.execution_id != request.execution_id
        || request.credential.operation_id != request.execution_id
        || request.credential.lease_generation != 1
        || request.credential.expires_at_unix as i64 != lease.credential_expires_at_unix
    {
        return bridge_error(StatusCode::CONFLICT, "executor_completion_mismatch");
    }
    let credential_digest = hex::encode(Sha256::digest(request.credential.token.as_bytes()));
    if !constant_time_text_eq(&credential_digest, &lease.credential_digest) {
        return bridge_error(StatusCode::CONFLICT, "executor_credential_mismatch");
    }
    match executor_job_done(&state.pool, request.workspace_id, request.job_id).await {
        Ok(true) => {
            return (
                StatusCode::OK,
                Json(serde_json::json!({"accepted": true, "outcome": "already_reconciled"})),
            );
        }
        Ok(false) => {}
        Err(error) => {
            tracing::warn!(%error, "falha ao verificar reconciliação anterior do executor");
            return bridge_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "executor_completion_state_read_failed",
            );
        }
    }
    if lease.credential_expires_at_unix <= unix_seconds() {
        return bridge_error(StatusCode::CONFLICT, "executor_credential_expired");
    }
    let claim = JobClaim {
        workspace_id: request.workspace_id,
        job_id: request.job_id,
        lease_generation: request.lease_generation,
    };
    let worker_id = worker_id_for_node(&request.node_id);
    if request.outcome == "completed" {
        let Some(remote_output) = request.output.as_ref() else {
            return bridge_error(StatusCode::UNPROCESSABLE_ENTITY, "executor_output_missing");
        };
        if remote_output.microvm_id != request.execution_id
            || remote_output.result.operation_id != request.execution_id
        {
            return bridge_error(StatusCode::CONFLICT, "executor_output_mismatch");
        }
        if remote_output.destroyed_at_epoch_seconds == 0 || remote_output.total_ms == 0 {
            return bridge_error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "executor_output_incomplete",
            );
        }
        if remote_output.artifacts_tar_base64.len() > 12 * 1024 * 1024 {
            return bridge_error(
                StatusCode::PAYLOAD_TOO_LARGE,
                "executor_artifacts_too_large",
            );
        }
        let artifacts_tar = match base64::engine::general_purpose::STANDARD
            .decode(&remote_output.artifacts_tar_base64)
        {
            Ok(bytes) => bytes,
            Err(_) => {
                return bridge_error(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "executor_artifacts_invalid",
                );
            }
        };
        let artifact_files = match validate_project_artifact_tar(&artifacts_tar) {
            Ok(files) => files,
            Err(_) => {
                return bridge_error(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "executor_artifacts_invalid",
                );
            }
        };
        let expected_commands = lease
            .start
            .commands
            .iter()
            .map(|command| ProjectCommandContext {
                entry_name: command.entry_name.clone(),
                args: command.command_args.clone(),
            })
            .collect::<Vec<_>>();
        if validate_project_result_receipt(
            &remote_output.result,
            ProjectResultValidation {
                operation_id: request.execution_id,
                lease_generation: 1,
                credential_token: &request.credential.token,
                output_bytes: REMOTE_OUTPUT_BYTES,
                artifacts_tar: &artifacts_tar,
                artifact_file_count: artifact_files.len() as u32,
                expected_commands: &expected_commands,
            },
        )
        .is_err()
        {
            return bridge_error(StatusCode::CONFLICT, "executor_result_auth_invalid");
        }
        let output = ProjectRunOutput {
            operation_id: request.execution_id,
            microvm_id: remote_output.microvm_id,
            result: remote_output.result.clone(),
            artifact_files,
            artifacts_tar,
            boot_config_ms: remote_output.boot_config_ms,
            channel_ms: remote_output.channel_ms,
            total_ms: remote_output.total_ms,
            destroyed_at_epoch_seconds: remote_output.destroyed_at_epoch_seconds,
        };
        return match finish_project_execution_success(
            &state.pool,
            &worker_id,
            &claim,
            &lease.start,
            &output,
        )
        .await
        {
            Ok(true) => (
                StatusCode::OK,
                Json(serde_json::json!({"accepted": true, "outcome": "completed"})),
            ),
            Ok(false) => match executor_job_done(&state.pool, request.workspace_id, request.job_id)
                .await
            {
                Ok(true) => (
                    StatusCode::OK,
                    Json(serde_json::json!({"accepted": true, "outcome": "already_reconciled"})),
                ),
                _ => (
                    StatusCode::CONFLICT,
                    Json(
                        serde_json::json!({"accepted": false, "outcome": "stale_result_discarded"}),
                    ),
                ),
            },
            Err(error) => {
                tracing::warn!(%error, "falha ao reconciliar conclusão remota");
                bridge_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "executor_completion_store_failed",
                )
            }
        };
    }
    if request.outcome != "failed" {
        return bridge_error(StatusCode::UNPROCESSABLE_ENTITY, "executor_outcome_invalid");
    }
    let Some(error_kind) = request.error_kind.as_deref() else {
        return bridge_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "executor_error_kind_missing",
        );
    };
    if error_kind.len() > 96
        || !error_kind
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    {
        return bridge_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "executor_error_kind_invalid",
        );
    }
    let before_effect = matches!(
        error_kind,
        "invalid_execution_contract" | "executor_unavailable" | "cancelled_before_effect"
    );
    match finish_project_execution_failure(
        &state.pool,
        &worker_id,
        &claim,
        &lease.start,
        error_kind,
        before_effect,
    )
    .await
    {
        Ok(true) => (
            StatusCode::OK,
            Json(serde_json::json!({"accepted": true, "outcome": "failed"})),
        ),
        Ok(false) => match executor_job_done(&state.pool, request.workspace_id, request.job_id)
            .await
        {
            Ok(true) => (
                StatusCode::OK,
                Json(serde_json::json!({"accepted": true, "outcome": "already_reconciled"})),
            ),
            _ => (
                StatusCode::CONFLICT,
                Json(serde_json::json!({"accepted": false, "outcome": "stale_result_discarded"})),
            ),
        },
        Err(error) => {
            tracing::warn!(%error, "falha ao reconciliar falha remota");
            bridge_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "executor_completion_store_failed",
            )
        }
    }
}

pub async fn run_control_bridge(config: WorkerConfig, pool: PgPool) -> Result<(), String> {
    let Some(control_secret) = config.control_secret.clone() else {
        return Err(
            "FIO_CONTROL_SECRET de pelo menos 32 bytes é obrigatório na ponte de controle".into(),
        );
    };
    let Some(channel_secret) = config.executor_channel_secret.clone() else {
        return Err(
            "FIO_EXECUTOR_CHANNEL_SECRET de pelo menos 32 bytes é obrigatório na ponte de controle"
                .into(),
        );
    };
    if control_secret == channel_secret {
        return Err(
            "FIO_EXECUTOR_CHANNEL_SECRET precisa ser distinto de FIO_CONTROL_SECRET".into(),
        );
    }
    let state = Arc::new(ControlBridgeState {
        pool,
        control_secret,
        channel_secret,
    });
    let app = Router::new()
        .route(
            &format!("{REMOTE_PROJECT_PATH}/heartbeat"),
            post(executor_heartbeat),
        )
        .route(
            &format!("{REMOTE_PROJECT_PATH}/claim"),
            post(executor_project_claim),
        )
        .route(
            &format!("{REMOTE_PROJECT_PATH}/state"),
            post(executor_project_state),
        )
        .route(
            &format!("{REMOTE_PROJECT_PATH}/complete"),
            post(executor_project_complete),
        )
        .layer(axum::extract::DefaultBodyLimit::max(REMOTE_MAX_BODY_BYTES))
        .with_state(state);
    let listener = tokio::net::TcpListener::bind(&config.executor_control_bind)
        .await
        .map_err(|error| format!("falha ao abrir ponte de controle do executor: {error}"))?;
    tracing::info!(bind = %config.executor_control_bind, "ponte de controle do executor ativa");
    axum::serve(listener, app)
        .await
        .map_err(|error| format!("ponte de controle do executor encerrada: {error}"))
}

fn control_url(base: &str, suffix: &str) -> String {
    format!(
        "{}{REMOTE_PROJECT_PATH}{suffix}",
        base.trim_end_matches('/')
    )
}

fn binary_version(path: &std::path::Path) -> Result<String, String> {
    let output = std::process::Command::new(path)
        .arg("--version")
        .output()
        .map_err(|error| format!("falha ao consultar versão de {}: {error}", path.display()))?;
    if !output.status.success() {
        return Err(format!(
            "versão de {} indisponível com status {}",
            path.display(),
            output.status
        ));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    stdout
        .lines()
        .next()
        .map(str::trim)
        .filter(|line| !line.is_empty() && line.len() <= 128)
        .map(str::to_string)
        .ok_or_else(|| format!("versão de {} fora do contrato", path.display()))
}

fn remote_inventory(config: &WorkerConfig) -> Result<ExecutorHeartbeatRequest, String> {
    Ok(ExecutorHeartbeatRequest {
        node_id: config.executor_node_id.clone(),
        // Esta fatia executa um trabalho por vez no processo remoto; concorrência maior exige supervisor próprio.
        slots: 1,
        kernel_digest: sha256_file_hex(&config.kernel)
            .map_err(|error| format!("digest do kernel: {error}"))?,
        project_rootfs_digest: sha256_file_hex(&config.project_rootfs)
            .map_err(|error| format!("digest da rootfs de projeto: {error}"))?,
        firecracker_version: binary_version(&config.firecracker.binary_path)?,
        jailer_version: binary_version(&config.firecracker.jailer_path)?,
        inventory: serde_json::json!({
            "schema": "fio-executor-inventory-v1",
            "kernel": config.kernel.file_name().and_then(|name| name.to_str()).unwrap_or("kernel"),
            "project_rootfs": config.project_rootfs.file_name().and_then(|name| name.to_str()).unwrap_or("project-rootfs"),
            "workdir": config.firecracker.jailer_base_dir.file_name().and_then(|name| name.to_str()).unwrap_or("executor-workdir"),
        }),
    })
}

async fn post_channel<Request, Response>(
    client: &reqwest::Client,
    secret: &[u8],
    url: &str,
    request: &Request,
) -> Result<Response, String>
where
    Request: Serialize + ?Sized,
    Response: DeserializeOwned,
{
    let response = client
        .post(url)
        .bearer_auth(channel_token(secret))
        .json(request)
        .send()
        .await
        .map_err(|error| format!("canal do executor indisponível: {error}"))?;
    if !response.status().is_success() {
        return Err(format!(
            "canal do executor recusado com status {}",
            response.status()
        ));
    }
    response
        .json::<Response>()
        .await
        .map_err(|error| format!("resposta do canal do executor inválida: {error}"))
}

#[derive(Debug, Deserialize)]
struct ExecutorCancellationState {
    cancel_requested: bool,
}

#[derive(Debug, Deserialize)]
struct ExecutorCompletionResponse {
    accepted: bool,
    outcome: String,
}

async fn post_completion(
    client: &reqwest::Client,
    secret: &[u8],
    url: &str,
    request: &ExecutorProjectCompletionRequest,
) -> Result<ExecutorCompletionResponse, String> {
    let mut last_error = String::new();
    for attempt in 0..5 {
        match post_channel(client, secret, url, request).await {
            Ok(response) => return Ok(response),
            Err(error) => {
                last_error = error;
                if attempt < 4 {
                    tokio::time::sleep(Duration::from_millis(150)).await;
                }
            }
        }
    }
    Err(format!(
        "não foi possível reconciliar conclusão no controle: {last_error}"
    ))
}

pub fn lock_executor_workdir(config: &WorkerConfig) -> Result<std::fs::File, String> {
    std::fs::create_dir_all(&config.firecracker.jailer_base_dir)
        .map_err(|error| format!("falha ao criar workdir do executor remoto: {error}"))?;
    let lock_path = config.firecracker.jailer_base_dir.join("executor.lock");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&lock_path)
        .map_err(|error| format!("falha ao abrir lock do executor remoto: {error}"))?;
    let result = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if result != 0 {
        return Err(format!(
            "workdir {} já está em uso por outro executor remoto",
            config.firecracker.jailer_base_dir.display()
        ));
    }
    Ok(file)
}

pub async fn run_remote_project_once(config: &WorkerConfig) -> Result<serde_json::Value, String> {
    let _workdir_lock = lock_executor_workdir(config)?;
    run_remote_project_once_with_setup(config, true).await
}

pub async fn run_remote_project_once_with_setup(
    config: &WorkerConfig,
    perform_setup: bool,
) -> Result<serde_json::Value, String> {
    if std::env::var_os("FIO_CONTROL_SECRET").is_some() {
        return Err("FIO_CONTROL_SECRET não pode estar presente no executor remoto".into());
    }
    let Some(channel_secret) = config.executor_channel_secret.clone() else {
        return Err(
            "FIO_EXECUTOR_CHANNEL_SECRET de pelo menos 32 bytes é obrigatório no executor remoto"
                .into(),
        );
    };
    if !valid_node_id(&config.executor_node_id) {
        return Err("FIO_EXECUTOR_NODE_ID fora do contrato".into());
    }
    let orchestrator = FirecrackerOrchestrator::new(config.firecracker.clone());
    orchestrator
        .preflight()
        .map_err(|error| format!("executor remoto sem preflight KVM: {error}"))?;
    let orphans_reconciled = if perform_setup {
        orchestrator
            .reconcile_orphans()
            .await
            .map_err(|error| format!("falha ao reconciliar órfãos do executor remoto: {error}"))?
    } else {
        0
    };
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|error| format!("cliente do executor remoto inválido: {error}"))?;
    if perform_setup {
        let inventory = remote_inventory(config)?;
        let heartbeat: serde_json::Value = post_channel(
            &client,
            &channel_secret,
            &control_url(&config.executor_control_url, "/heartbeat"),
            &inventory,
        )
        .await?;
        if heartbeat.get("accepted").and_then(|value| value.as_bool()) != Some(true) {
            return Err("inventário do executor remoto não aceito".into());
        }
    }
    let claim_response: serde_json::Value = post_channel(
        &client,
        &channel_secret,
        &control_url(&config.executor_control_url, "/claim"),
        &ExecutorClaimRequest {
            node_id: config.executor_node_id.clone(),
        },
    )
    .await?;
    if claim_response
        .get("outcome")
        .and_then(|value| value.as_str())
        != Some("claimed")
    {
        let outcome = claim_response
            .get("outcome")
            .and_then(|value| value.as_str())
            .unwrap_or("empty");
        return Ok(serde_json::json!({
            "processed": outcome == "discarded_before_assignment",
            "outcome": outcome,
            "orphans_reconciled": orphans_reconciled,
            "database_url_used": false,
        }));
    }
    let claim: ExecutorProjectClaim = serde_json::from_value(claim_response)
        .map_err(|error| format!("atribuição remota fora do contrato: {error}"))?;
    let payload = base64::engine::general_purpose::STANDARD
        .decode(&claim.package_base64)
        .map_err(|_| "pacote remoto em base64 inválido".to_string())?;
    if let Err(error) =
        validate_project_runtime_dependency_list(&config.project_rootfs, &claim.dependencies)
    {
        let completion = ExecutorProjectCompletionRequest {
            node_id: config.executor_node_id.clone(),
            workspace_id: claim.workspace_id,
            job_id: claim.job_id,
            lease_generation: claim.lease_generation,
            execution_id: claim.execution_id,
            credential: claim.credential.clone(),
            outcome: "failed".into(),
            error_kind: Some("invalid_execution_contract".into()),
            before_effect: true,
            output: None,
        };
        let response = post_completion(
            &client,
            &channel_secret,
            &control_url(&config.executor_control_url, "/complete"),
            &completion,
        )
        .await?;
        return Ok(serde_json::json!({
            "processed": true,
            "outcome": response.outcome,
            "accepted": response.accepted,
            "execution_id": claim.execution_id,
            "error_kind": "invalid_execution_contract",
            "detail": error,
            "database_url_used": false,
        }));
    }
    let input = ProjectRunInput {
        workspace_id: claim.workspace_id,
        work: claim.work_request.clone(),
        control_secret: None,
        credential: Some(claim.credential.clone()),
        payload,
        commands: claim
            .commands
            .iter()
            .map(|command| ProjectRunCommand {
                entry_name: command.entry_name.clone(),
                args: command.command_args.clone(),
            })
            .collect(),
        package_format: claim.package_format,
        wall_timeout: Duration::from_secs(30),
        cpu_seconds: 20,
        max_processes: if claim.package_format == ProjectPackageFormat::Node22Script {
            96
        } else {
            24
        },
        memory_bytes: if claim.package_format == ProjectPackageFormat::Node22Script {
            384 * 1024 * 1024
        } else {
            64 * 1024 * 1024
        },
        output_bytes: REMOTE_OUTPUT_BYTES,
        read_only_rootfs: true,
        kernel_image: config.kernel.clone(),
        rootfs_image: config.project_rootfs.clone(),
    };
    let run = run_project_once(&orchestrator, input);
    tokio::pin!(run);
    let mut cancellation_requested = false;
    let mut cancellation_cleanup_pending = false;
    let output = loop {
        tokio::select! {
            output = &mut run => break output,
            _ = tokio::time::sleep(Duration::from_millis(200)) => {
                if !cancellation_requested || cancellation_cleanup_pending {
                    let state_request = ExecutorProjectStateRequest {
                        node_id: config.executor_node_id.clone(),
                        workspace_id: claim.workspace_id,
                        job_id: claim.job_id,
                        lease_generation: claim.lease_generation,
                        execution_id: claim.execution_id,
                        credential: claim.credential.clone(),
                    };
                    if let Ok(state) = post_channel::<_, ExecutorCancellationState>(
                        &client,
                        &channel_secret,
                        &control_url(&config.executor_control_url, "/state"),
                        &state_request,
                    ).await {
                        if state.cancel_requested {
                            cancellation_requested = true;
                            cancellation_cleanup_pending = !orchestrator
                                .cleanup_instance(claim.execution_id)
                                .await
                                .unwrap_or(false);
                        }
                    }
                }
            }
        }
    };
    let completion = match output {
        Ok(output) => ExecutorProjectCompletionRequest {
            node_id: config.executor_node_id.clone(),
            workspace_id: claim.workspace_id,
            job_id: claim.job_id,
            lease_generation: claim.lease_generation,
            execution_id: claim.execution_id,
            credential: claim.credential.clone(),
            outcome: "completed".into(),
            error_kind: None,
            before_effect: false,
            output: Some(RemoteProjectOutput {
                microvm_id: output.microvm_id,
                result: output.result.clone(),
                artifacts_tar_base64: base64::engine::general_purpose::STANDARD
                    .encode(&output.artifacts_tar),
                boot_config_ms: output.boot_config_ms,
                channel_ms: output.channel_ms,
                total_ms: output.total_ms,
                destroyed_at_epoch_seconds: output.destroyed_at_epoch_seconds,
            }),
        },
        Err(error) => {
            let error_kind = if cancellation_requested {
                "cancelled_during_execution"
            } else {
                match error {
                    fio_firecracker::FirecrackerError::InvalidSpec(_) => {
                        "invalid_execution_contract"
                    }
                    fio_firecracker::FirecrackerError::KvmUnavailable(_)
                    | fio_firecracker::FirecrackerError::FirecrackerUnavailable(_) => {
                        "executor_unavailable"
                    }
                    _ => "execution_uncertain",
                }
            };
            ExecutorProjectCompletionRequest {
                node_id: config.executor_node_id.clone(),
                workspace_id: claim.workspace_id,
                job_id: claim.job_id,
                lease_generation: claim.lease_generation,
                execution_id: claim.execution_id,
                credential: claim.credential.clone(),
                outcome: "failed".into(),
                error_kind: Some(error_kind.into()),
                before_effect: !cancellation_requested
                    && matches!(
                        error_kind,
                        "invalid_execution_contract" | "executor_unavailable"
                    ),
                output: None,
            }
        }
    };
    let response = post_completion(
        &client,
        &channel_secret,
        &control_url(&config.executor_control_url, "/complete"),
        &completion,
    )
    .await?;
    let completion_replay_outcome = if std::env::var("FIO_EXECUTOR_TEST_COMPLETION_REPLAY")
        .ok()
        .as_deref()
        == Some("true")
    {
        Some(
            post_completion(
                &client,
                &channel_secret,
                &control_url(&config.executor_control_url, "/complete"),
                &completion,
            )
            .await?
            .outcome,
        )
    } else {
        None
    };
    Ok(serde_json::json!({
        "processed": true,
        "outcome": if completion.outcome == "completed" { "completed".to_string() } else { completion.error_kind.clone().unwrap_or_else(|| "failed".into()) },
        "accepted": response.accepted,
        "reconciled_outcome": response.outcome,
        "completion_replay_outcome": completion_replay_outcome,
        "execution_id": claim.execution_id,
        "microvm_id": completion.output.as_ref().map(|output| output.microvm_id),
        "exit_code": completion.output.as_ref().and_then(|output| output.result.exit_code),
        "timed_out": completion.output.as_ref().map(|output| output.result.timed_out),
        "destroyed_at": completion.output.as_ref().map(|output| output.destroyed_at_epoch_seconds),
        "database_url_used": false,
        "orphans_reconciled": orphans_reconciled,
    }))
}
