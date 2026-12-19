use fio_adapters::queue::{JobClaim, claim_jobs_for_kinds, load_job_payload};
use fio_firecracker::agent::{AgentRunInput, AgentRunOutput, run_agent_once};
use fio_firecracker::contract::{
    CommandSpec, NetworkPolicy, OutputPolicy, ResourceLimits, WorkKind, WorkRequest, now_unix,
    sha256_file_hex,
};
use fio_firecracker::{FirecrackerConfig, FirecrackerOrchestrator};
use fio_model::{DeterministicAdapter, DeterministicBehavior, OpenAiCompatibleAdapter, PriceBook};
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Postgres, Row, Transaction};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

const JOB_KIND: &str = "agent.model_inference";

#[derive(Clone)]
struct WorkerConfig {
    database_url: String,
    worker_id: String,
    control_secret: Option<Vec<u8>>,
    provider: String,
    allowed_models: Vec<String>,
    price_version: String,
    price_currency: String,
    usage_unit: String,
    input_price: u64,
    output_price: u64,
    kernel: PathBuf,
    rootfs: PathBuf,
    package: PathBuf,
    firecracker: FirecrackerConfig,
}

impl WorkerConfig {
    fn from_env() -> Self {
        Self {
            database_url: std::env::var("DATABASE_URL")
                .unwrap_or_else(|_| "postgres://fio_app:fio_app@127.0.0.1:5432/fio".into()),
            worker_id: std::env::var("FIO_ORCHESTRATOR_ID")
                .unwrap_or_else(|_| format!("orchestrator-{}", std::process::id())),
            control_secret: std::env::var("FIO_CONTROL_SECRET")
                .ok()
                .map(String::into_bytes)
                .filter(|secret| secret.len() >= 32),
            provider: std::env::var("FIO_MODEL_PROVIDER")
                .unwrap_or_else(|_| "deterministic-test".into()),
            allowed_models: std::env::var("FIO_MODEL_ALLOWED_MODELS")
                .unwrap_or_else(|_| "modelo-teste-v1".into())
                .split(',')
                .map(str::trim)
                .filter(|model| !model.is_empty())
                .map(str::to_string)
                .collect(),
            price_version: std::env::var("FIO_MODEL_PRICE_VERSION")
                .unwrap_or_else(|_| "precos-teste-2026-12-16".into()),
            price_currency: std::env::var("FIO_MODEL_PRICE_CURRENCY")
                .unwrap_or_else(|_| "USD".into()),
            usage_unit: std::env::var("FIO_MODEL_USAGE_UNIT").unwrap_or_else(|_| "token".into()),
            input_price: std::env::var("FIO_MODEL_INPUT_MICRO_MINOR_PER_MILLION")
                .ok()
                .and_then(|value| value.parse().ok())
                .unwrap_or(100_000_000),
            output_price: std::env::var("FIO_MODEL_OUTPUT_MICRO_MINOR_PER_MILLION")
                .ok()
                .and_then(|value| value.parse().ok())
                .unwrap_or(300_000_000),
            kernel: PathBuf::from(
                std::env::var("FIO_FC_KERNEL")
                    .unwrap_or_else(|_| "ops/firecracker/vmlinux-6.18.65".into()),
            ),
            rootfs: PathBuf::from(
                std::env::var("FIO_FC_AGENT_ROOTFS")
                    .unwrap_or_else(|_| "ops/firecracker/agent-runtime.ext4".into()),
            ),
            package: PathBuf::from(
                std::env::var("FIO_FC_EMPTY_PACKAGE")
                    .unwrap_or_else(|_| "ops/firecracker/empty-package.bin".into()),
            ),
            firecracker: FirecrackerConfig {
                binary_path: PathBuf::from(
                    std::env::var("FIO_FIRECRACKER_BIN")
                        .unwrap_or_else(|_| "ops/firecracker/firecracker".into()),
                ),
                jailer_path: PathBuf::from(
                    std::env::var("FIO_JAILER_BIN")
                        .unwrap_or_else(|_| "ops/firecracker/jailer".into()),
                ),
                jailer_base_dir: PathBuf::from(
                    std::env::var("FIO_FC_WORKDIR").unwrap_or_else(|_| "ops/jailer".into()),
                ),
                kvm_path: PathBuf::from(
                    std::env::var("FIO_KVM_PATH").unwrap_or_else(|_| "/dev/kvm".into()),
                ),
                startup_timeout: Duration::from_secs(5),
                ..FirecrackerConfig::default()
            },
        }
    }
}

fn unix_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

fn digest_text(value: &str) -> String {
    hex::encode(Sha256::digest(value.as_bytes()))
}

fn clean_prompt_text(value: &str, max_chars: usize) -> String {
    value
        .chars()
        .filter(|character| !character.is_control() || *character == '\n' || *character == '\t')
        .take(max_chars)
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn parse_uuid(payload: &serde_json::Value, key: &str) -> Result<Uuid, String> {
    payload
        .get(key)
        .and_then(|value| value.as_str())
        .and_then(|value| Uuid::parse_str(value).ok())
        .ok_or_else(|| format!("payload sem UUID válido em {key}"))
}

fn price_book_from_payload(payload: &serde_json::Value) -> Result<PriceBook, String> {
    let price = payload
        .get("price_book")
        .ok_or("payload sem tabela de preço")?;
    Ok(PriceBook {
        version: price
            .get("version")
            .and_then(|value| value.as_str())
            .ok_or("preço sem versão")?
            .to_string(),
        currency: price
            .get("currency")
            .and_then(|value| value.as_str())
            .ok_or("preço sem moeda")?
            .to_string(),
        usage_unit: price
            .get("usage_unit")
            .and_then(|value| value.as_str())
            .ok_or("preço sem unidade de uso")?
            .to_string(),
        input_micro_minor_per_million: price
            .get("input_micro_minor_per_million")
            .and_then(|value| value.as_u64())
            .ok_or("preço de entrada inválido")?,
        output_micro_minor_per_million: price
            .get("output_micro_minor_per_million")
            .and_then(|value| value.as_u64())
            .ok_or("preço de saída inválido")?,
    })
}

fn validate_payload_against_control(
    config: &WorkerConfig,
    payload: &serde_json::Value,
) -> Result<(), String> {
    let selected_model = payload
        .get("selected_model")
        .and_then(|value| value.as_str())
        .ok_or("payload sem modelo selecionado")?;
    if !config
        .allowed_models
        .iter()
        .any(|model| model == selected_model)
    {
        return Err("modelo não pertence mais à lista autorizada".into());
    }
    let provider = payload
        .get("provider")
        .and_then(|value| value.as_str())
        .ok_or("payload sem provedor")?;
    if provider != config.provider {
        return Err("provedor mudou após a autorização".into());
    }
    let price = price_book_from_payload(payload)?;
    if price.version != config.price_version
        || price.currency != config.price_currency
        || price.usage_unit != config.usage_unit
        || price.input_micro_minor_per_million != config.input_price
        || price.output_micro_minor_per_million != config.output_price
    {
        return Err("preço versionado mudou após a autorização".into());
    }
    Ok(())
}

async fn set_workspace_context(
    tx: &mut Transaction<'_, Postgres>,
    workspace_id: Uuid,
) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace_id.to_string())
        .execute(&mut **tx)
        .await?;
    Ok(())
}

struct InvocationStart {
    invocation_id: Uuid,
    goal_id: Uuid,
    operation_key: String,
    selected_model: String,
    provider: String,
    objective_summary: String,
    goal_version: i32,
    revision: i32,
}

async fn load_and_mark_running(
    pool: &PgPool,
    claim: &JobClaim,
    payload: &serde_json::Value,
) -> Result<Result<InvocationStart, String>, sqlx::Error> {
    let invocation_id = parse_uuid(payload, "invocation_id")
        .map_err(|error| sqlx::Error::Protocol(format!("payload inválido: {error}")))?;
    let mut tx = pool.begin().await?;
    set_workspace_context(&mut tx, claim.workspace_id).await?;
    let row = sqlx::query(
        "SELECT mi.id, mi.goal_id, mi.reservation_id, mi.operation_key, mi.selected_model,
                mi.provider, mi.attempt, mi.status, g.version, r.revision,
                r.title, r.request_text, r.expected_outcome
         FROM model_invocations mi
         JOIN goals g ON g.workspace_id = mi.workspace_id AND g.id = mi.goal_id
         JOIN LATERAL (
           SELECT revision, title, request_text, expected_outcome
           FROM goal_revisions r
           WHERE r.workspace_id = mi.workspace_id AND r.goal_id = mi.goal_id
           ORDER BY revision DESC LIMIT 1
         ) r ON true
         WHERE mi.workspace_id = $1 AND mi.id = $2 AND mi.job_id = $3
         FOR UPDATE OF mi, g",
    )
    .bind(claim.workspace_id)
    .bind(invocation_id)
    .bind(claim.job_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(row) = row else {
        tx.rollback().await?;
        return Ok(Err("invocação ausente no espaço do trabalho".into()));
    };
    let status: String = row.get("status");
    let expected_version = payload
        .get("expected_goal_version")
        .and_then(|value| value.as_i64())
        .unwrap_or_default() as i32;
    let expected_revision = payload
        .get("expected_goal_revision")
        .and_then(|value| value.as_i64())
        .unwrap_or_default() as i32;
    if status != "pending" {
        tx.rollback().await?;
        return Ok(Err(format!("invocação em estado inesperado {status}")));
    }
    if row.get::<i32, _>("version") != expected_version
        || row.get::<i32, _>("revision") != expected_revision
    {
        tx.rollback().await?;
        return Ok(Err(
            "objetivo mudou antes da execução; autorização expirou".into()
        ));
    }
    let updated = sqlx::query(
        "UPDATE model_invocations
         SET status = 'running', started_at = now()
         WHERE workspace_id = $1 AND id = $2 AND status = 'pending'",
    )
    .bind(claim.workspace_id)
    .bind(invocation_id)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if updated != 1 {
        tx.rollback().await?;
        return Ok(Err("invocação já estava em execução".into()));
    }
    let title = clean_prompt_text(row.get::<String, _>("title").as_str(), 220);
    let request = clean_prompt_text(row.get::<String, _>("request_text").as_str(), 700);
    let outcome = clean_prompt_text(row.get::<String, _>("expected_outcome").as_str(), 700);
    let start = InvocationStart {
        invocation_id,
        goal_id: row.get("goal_id"),
        operation_key: row.get("operation_key"),
        selected_model: row.get("selected_model"),
        provider: row.get("provider"),
        objective_summary: format!(
            "{title}. Pedido autorizado: {request}. Resultado esperado: {outcome}."
        ),
        goal_version: expected_version,
        revision: expected_revision,
    };
    tx.commit().await?;
    Ok(Ok(start))
}

fn work_request(
    config: &WorkerConfig,
    start: &InvocationStart,
    workspace_id: Uuid,
) -> Result<WorkRequest, String> {
    let now = now_unix();
    let revision_digest = digest_text(&format!(
        "{}:{}:{}:{}",
        start.goal_id, start.goal_version, start.revision, start.operation_key
    ));
    Ok(WorkRequest {
        contract_version: fio_firecracker::contract::EXECUTOR_CONTRACT_VERSION,
        operation_id: start.invocation_id,
        operation_key: start.operation_key.clone(),
        workspace_opaque: digest_text(&workspace_id.to_string()),
        work_kind: WorkKind::AgentRuntime,
        revision_set_digest: revision_digest,
        input_package_digest: sha256_file_hex(&config.package)
            .map_err(|error| format!("digest do pacote: {error}"))?,
        kernel_digest: sha256_file_hex(&config.kernel)
            .map_err(|error| format!("digest do kernel: {error}"))?,
        rootfs_digest: sha256_file_hex(&config.rootfs)
            .map_err(|error| format!("digest da rootfs: {error}"))?,
        commands: vec![CommandSpec {
            program: "fio-agent".into(),
            args: vec![],
            working_dir: "/".into(),
            allowed_env_keys: vec![],
        }],
        limits: ResourceLimits {
            vcpu_count: 1,
            memory_mib: 128,
            disk_mib: 32,
            process_limit: 64,
            max_runtime_ms: 30_000,
            inactivity_timeout_ms: 8_000,
            max_output_bytes: 64 * 1024,
        },
        network: NetworkPolicy {
            default_deny: true,
            allowed_control_channels: vec![format!(
                "vsock:{}",
                fio_guest_protocol::CONTROL_VSOCK_PORT
            )],
        },
        output: OutputPolicy {
            allowed_artifact_kinds: vec!["proposal".into()],
            max_artifacts: 1,
            max_total_bytes: 64 * 1024,
        },
        context: None,
        issued_at_unix: now,
        expires_at_unix: now + 120,
    })
}

fn validate_local_executor_material(
    config: &WorkerConfig,
    payload: &serde_json::Value,
) -> Result<(), String> {
    if config
        .control_secret
        .as_ref()
        .is_none_or(|secret| secret.len() < 32)
    {
        return Err("FIO_CONTROL_SECRET ausente ou menor que 32 bytes".into());
    }
    for (label, path) in [
        ("kernel", &config.kernel),
        ("rootfs", &config.rootfs),
        ("pacote", &config.package),
    ] {
        sha256_file_hex(path).map_err(|error| format!("digest de {label}: {error}"))?;
    }
    if payload.get("provider").and_then(|value| value.as_str()) == Some("openai-compatible") {
        let base_url = std::env::var("FIO_MODEL_BASE_URL")
            .map_err(|_| "FIO_MODEL_BASE_URL ausente".to_string())?;
        let api_key = std::env::var("FIO_MODEL_API_KEY")
            .map_err(|_| "FIO_MODEL_API_KEY ausente".to_string())?;
        OpenAiCompatibleAdapter::new(base_url, api_key).map_err(|error| error.to_string())?;
    }
    Ok(())
}

async fn run_model_work(
    config: &WorkerConfig,
    orchestrator: &FirecrackerOrchestrator,
    workspace_id: Uuid,
    start: InvocationStart,
    price_book: PriceBook,
) -> Result<AgentRunOutput, String> {
    let secret = config
        .control_secret
        .clone()
        .ok_or("FIO_CONTROL_SECRET ausente ou menor que 32 bytes")?;
    let work = work_request(config, &start, workspace_id)?;
    let input = AgentRunInput {
        workspace_id,
        work,
        objective_summary: start.objective_summary,
        control_secret: secret,
        selected_model: start.selected_model.clone(),
        price_book,
        known_tools: BTreeSet::from(["project.read".to_string()]),
        kernel_image: config.kernel.clone(),
        rootfs_image: config.rootfs.clone(),
    };
    match start.provider.as_str() {
        "deterministic-test" => {
            let behavior = match std::env::var("FIO_TEST_MODEL_BEHAVIOR")
                .unwrap_or_else(|_| "valid".into())
                .as_str()
            {
                "valid" => DeterministicBehavior::ValidPlan,
                "invalid_json" => DeterministicBehavior::InvalidJson,
                "truncated" => DeterministicBehavior::Truncated,
                "wrong_model" => DeterministicBehavior::WrongModel,
                "unavailable" => DeterministicBehavior::Unavailable,
                other => return Err(format!("comportamento de teste desconhecido: {other}")),
            };
            let adapter = DeterministicAdapter { behavior };
            run_agent_once(orchestrator, input, &adapter)
                .await
                .map_err(|error| error.to_string())
        }
        "openai-compatible" => {
            let base_url = std::env::var("FIO_MODEL_BASE_URL")
                .map_err(|_| "FIO_MODEL_BASE_URL ausente".to_string())?;
            let api_key = std::env::var("FIO_MODEL_API_KEY")
                .map_err(|_| "FIO_MODEL_API_KEY ausente".to_string())?;
            let adapter = OpenAiCompatibleAdapter::new(base_url, api_key)
                .map_err(|error| error.to_string())?;
            run_agent_once(orchestrator, input, &adapter)
                .await
                .map_err(|error| error.to_string())
        }
        provider => Err(format!("provedor não suportado pelo worker: {provider}")),
    }
}

struct SuccessReceipt {
    model: String,
    latency_ms: i64,
    input_units: i64,
    output_units: i64,
    usage_unit: String,
    estimated_cost: i64,
    input_digest: String,
    output_digest: String,
    provider_operation_id: Option<String>,
    proposal: serde_json::Value,
    microvm_id: Uuid,
}

fn parse_success(output: &AgentRunOutput) -> Result<SuccessReceipt, String> {
    let receipt = output
        .model_receipt
        .clone()
        .ok_or("execução sem recibo de modelo")?;
    Ok(SuccessReceipt {
        model: receipt
            .get("model")
            .and_then(|value| value.as_str())
            .ok_or("recibo sem modelo")?
            .to_string(),
        latency_ms: receipt
            .get("latency_ms")
            .and_then(|value| value.as_i64())
            .ok_or("recibo sem latência")?,
        input_units: receipt
            .pointer("/usage/input_units")
            .and_then(|value| value.as_i64())
            .ok_or("recibo sem uso de entrada")?,
        output_units: receipt
            .pointer("/usage/output_units")
            .and_then(|value| value.as_i64())
            .ok_or("recibo sem uso de saída")?,
        usage_unit: receipt
            .pointer("/usage/unit")
            .and_then(|value| value.as_str())
            .ok_or("recibo sem unidade")?
            .to_string(),
        estimated_cost: receipt
            .get("estimated_cost_minor_units")
            .and_then(|value| value.as_i64())
            .ok_or("recibo sem custo estimado")?,
        input_digest: receipt
            .get("input_digest")
            .and_then(|value| value.as_str())
            .ok_or("recibo sem digest de entrada")?
            .to_string(),
        output_digest: receipt
            .get("output_digest")
            .and_then(|value| value.as_str())
            .ok_or("recibo sem digest de saída")?
            .to_string(),
        provider_operation_id: receipt
            .get("provider_operation_id")
            .and_then(|value| value.as_str())
            .map(str::to_string),
        proposal: serde_json::json!({
            "kind": output.proposal.proposal_kind,
            "summary": output.proposal.summary,
            "restored_from_digest": output.proposal.restored_from_digest,
            "output_digest": output.proposal.output_digest,
        }),
        microvm_id: output.microvm_id,
    })
}

async fn lock_period(
    tx: &mut Transaction<'_, Postgres>,
    workspace_id: Uuid,
    period_start: chrono::NaiveDate,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "SELECT 1 AS found FROM usage_periods
         WHERE workspace_id = $1 AND period_start = $2 FOR UPDATE",
    )
    .bind(workspace_id)
    .bind(period_start)
    .fetch_one(&mut **tx)
    .await?;
    Ok(())
}

async fn finish_success(
    pool: &PgPool,
    worker_id: &str,
    claim: &JobClaim,
    receipt: SuccessReceipt,
) -> Result<bool, sqlx::Error> {
    let mut tx = pool.begin().await?;
    set_workspace_context(&mut tx, claim.workspace_id).await?;
    let invocation = sqlx::query(
        "SELECT id, goal_id, reservation_id, operation_key, status, currency
         FROM model_invocations WHERE workspace_id = $1 AND job_id = $2",
    )
    .bind(claim.workspace_id)
    .bind(claim.job_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(invocation) = invocation else {
        tx.rollback().await?;
        return Ok(false);
    };
    let reservation_id: Uuid = invocation.get("reservation_id");
    let goal_id: Uuid = invocation.get("goal_id");
    let period_start: chrono::NaiveDate = sqlx::query_scalar(
        "SELECT period_start FROM cost_reservations WHERE workspace_id = $1 AND id = $2",
    )
    .bind(claim.workspace_id)
    .bind(reservation_id)
    .fetch_one(&mut *tx)
    .await?;
    lock_period(&mut tx, claim.workspace_id, period_start).await?;
    sqlx::query("SELECT 1 AS found FROM goals WHERE workspace_id = $1 AND id = $2 FOR UPDATE")
        .bind(claim.workspace_id)
        .bind(goal_id)
        .fetch_one(&mut *tx)
        .await?;
    sqlx::query(
        "SELECT 1 AS found FROM cost_reservations WHERE workspace_id = $1 AND id = $2 FOR UPDATE",
    )
    .bind(claim.workspace_id)
    .bind(reservation_id)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query(
        "SELECT 1 AS found FROM model_invocations WHERE workspace_id = $1 AND id = $2 FOR UPDATE",
    )
    .bind(claim.workspace_id)
    .bind(invocation.get::<Uuid, _>("id"))
    .fetch_one(&mut *tx)
    .await?;

    let receipt_key = format!(
        "model-invocation:{}",
        invocation.get::<String, _>("operation_key")
    );
    sqlx::query(
        "INSERT INTO usage_entries (
           workspace_id, id, reservation_id, goal_id, period_start, receipt_key,
           entry_kind, amount, external_amount, currency, reason
         ) VALUES ($1,$2,$3,$4,$5,$6,'debit',$7,0,$8,$9)",
    )
    .bind(claim.workspace_id)
    .bind(Uuid::new_v4())
    .bind(reservation_id)
    .bind(goal_id)
    .bind(period_start)
    .bind(&receipt_key)
    .bind(receipt.estimated_cost)
    .bind(invocation.get::<String, _>("currency"))
    .bind(format!(
        "modelo {}; referência de operação {}",
        receipt.model,
        receipt
            .provider_operation_id
            .as_deref()
            .map(|value| digest_text(value)[..16].to_string())
            .unwrap_or_else(|| "sem-id".into())
    ))
    .execute(&mut *tx)
    .await?;
    let settled = sqlx::query(
        "UPDATE cost_reservations
         SET state = 'settled', updated_at = now()
         WHERE workspace_id = $1 AND id = $2 AND state IN ('reserved', 'uncertain')",
    )
    .bind(claim.workspace_id)
    .bind(reservation_id)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if settled != 1 {
        tx.rollback().await?;
        return Ok(false);
    }
    let updated_invocation = sqlx::query(
        "UPDATE model_invocations
         SET status = 'succeeded', input_digest = $3, output_digest = $4,
             latency_ms = $5, input_units = $6, output_units = $7, usage_unit = $8,
             estimated_cost_amount = $9, microvm_id = $10, proposal = $11,
             error_kind = NULL, finished_at = now()
         WHERE workspace_id = $1 AND id = $2 AND status = 'running'",
    )
    .bind(claim.workspace_id)
    .bind(invocation.get::<Uuid, _>("id"))
    .bind(&receipt.input_digest)
    .bind(&receipt.output_digest)
    .bind(receipt.latency_ms)
    .bind(receipt.input_units)
    .bind(receipt.output_units)
    .bind(&receipt.usage_unit)
    .bind(receipt.estimated_cost)
    .bind(receipt.microvm_id)
    .bind(&receipt.proposal)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if updated_invocation != 1 {
        tx.rollback().await?;
        return Ok(false);
    }
    let finished = sqlx::query(
        "UPDATE job_queue_index
         SET state = 'done', lease_owner = NULL, lease_expires_at_unix = NULL, updated_at = now()
         WHERE workspace_id = $1 AND id = $2 AND state = 'running'
           AND lease_owner = $3 AND lease_generation = $4",
    )
    .bind(claim.workspace_id)
    .bind(claim.job_id)
    .bind(worker_id)
    .bind(claim.lease_generation)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if finished != 1 {
        tx.rollback().await?;
        return Ok(false);
    }
    sqlx::query(
        "INSERT INTO work_transitions (workspace_id, id, job_id, from_state, to_state, reason)
         VALUES ($1,$2,$3,'running','done','inferência concluída e custo reconciliado')",
    )
    .bind(claim.workspace_id)
    .bind(Uuid::new_v4())
    .bind(claim.job_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(true)
}

async fn finish_failure(
    pool: &PgPool,
    worker_id: &str,
    claim: &JobClaim,
    error_kind: &str,
    before_effect: bool,
) -> Result<bool, sqlx::Error> {
    let mut tx = pool.begin().await?;
    set_workspace_context(&mut tx, claim.workspace_id).await?;
    let invocation = sqlx::query(
        "SELECT id, reservation_id, status FROM model_invocations
         WHERE workspace_id = $1 AND job_id = $2",
    )
    .bind(claim.workspace_id)
    .bind(claim.job_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(invocation) = invocation else {
        tx.rollback().await?;
        return Ok(false);
    };
    let invocation_id = invocation.get::<Uuid, _>("id");
    let invocation_status = if before_effect { "failed" } else { "uncertain" };
    let reservation_status = if before_effect {
        "released"
    } else {
        "uncertain"
    };
    let reservation_updated = sqlx::query(
        "UPDATE cost_reservations
         SET state = $3, updated_at = now()
         WHERE workspace_id = $1 AND id = $2 AND state = 'reserved'",
    )
    .bind(claim.workspace_id)
    .bind(invocation.get::<Uuid, _>("reservation_id"))
    .bind(reservation_status)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if reservation_updated != 1 {
        tx.rollback().await?;
        return Ok(false);
    }
    let invocation = sqlx::query(
        "SELECT id FROM model_invocations
         WHERE workspace_id = $1 AND id = $2 FOR UPDATE",
    )
    .bind(claim.workspace_id)
    .bind(invocation.get::<Uuid, _>("id"))
    .fetch_optional(&mut *tx)
    .await?;
    if invocation.is_none() {
        tx.rollback().await?;
        return Ok(false);
    }
    let invocation_updated = sqlx::query(
        "UPDATE model_invocations
         SET status = $3, error_kind = $4, finished_at = now()
         WHERE workspace_id = $1 AND id = $2 AND status IN ('pending', 'running')",
    )
    .bind(claim.workspace_id)
    .bind(invocation_id)
    .bind(invocation_status)
    .bind(error_kind)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if invocation_updated != 1 {
        tx.rollback().await?;
        return Ok(false);
    }
    let finished = sqlx::query(
        "UPDATE job_queue_index
         SET state = 'done', lease_owner = NULL, lease_expires_at_unix = NULL, updated_at = now()
         WHERE workspace_id = $1 AND id = $2 AND state = 'running'
           AND lease_owner = $3 AND lease_generation = $4",
    )
    .bind(claim.workspace_id)
    .bind(claim.job_id)
    .bind(worker_id)
    .bind(claim.lease_generation)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if finished != 1 {
        tx.rollback().await?;
        return Ok(false);
    }
    sqlx::query(
        "INSERT INTO work_transitions (workspace_id, id, job_id, from_state, to_state, reason)
         VALUES ($1,$2,$3,'running','done',$4)",
    )
    .bind(claim.workspace_id)
    .bind(Uuid::new_v4())
    .bind(claim.job_id)
    .bind(if before_effect {
        "inferência recusada antes do efeito; reserva liberada"
    } else {
        "resultado da inferência incerto; reserva preservada para reconciliação"
    })
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(true)
}

fn error_kind(error: &str) -> &'static str {
    let lower = error.to_lowercase();
    if lower.contains("firecracker ou jailer indisponível") {
        "executor_unavailable"
    } else if lower.contains("plano inválido") || lower.contains("json inválido") {
        "invalid_plan"
    } else if lower.contains("modelo indisponível") || lower.contains("indisponível") {
        "model_unavailable"
    } else if lower.contains("truncada") {
        "output_truncated"
    } else if lower.contains("trocou o modelo") || lower.contains("modelo selecionado") {
        "model_mismatch"
    } else if lower.contains("kvm") {
        "executor_unavailable"
    } else {
        "execution_error"
    }
}

async fn process_claim(
    pool: &PgPool,
    config: &WorkerConfig,
    orchestrator: &FirecrackerOrchestrator,
    claim: &JobClaim,
) -> Result<serde_json::Value, String> {
    let payload = load_job_payload(pool, claim.workspace_id, claim.job_id)
        .await
        .map_err(|error| error.to_string())?
        .ok_or("trabalho sem payload")?;
    let price_book = price_book_from_payload(&payload)?;
    if let Err(reason) = validate_payload_against_control(config, &payload) {
        finish_failure(
            pool,
            &config.worker_id,
            claim,
            "authorization_expired",
            true,
        )
        .await
        .map_err(|error| error.to_string())?;
        return Ok(serde_json::json!({
            "processed": true,
            "outcome": "rejected_before_effect",
            "reason": reason,
        }));
    }
    if let Err(reason) = validate_local_executor_material(config, &payload) {
        finish_failure(pool, &config.worker_id, claim, "executor_unavailable", true)
            .await
            .map_err(|error| error.to_string())?;
        return Ok(serde_json::json!({
            "processed": true,
            "outcome": "failed_before_effect",
            "error_kind": "executor_unavailable",
            "reason": reason,
        }));
    }
    let start = match load_and_mark_running(pool, claim, &payload).await {
        Ok(Ok(start)) => start,
        Ok(Err(reason)) => {
            let before_effect = !reason.contains("running");
            let kind = if before_effect {
                "authorization_expired"
            } else {
                "execution_in_progress_uncertain"
            };
            finish_failure(pool, &config.worker_id, claim, kind, before_effect)
                .await
                .map_err(|error| error.to_string())?;
            return Ok(serde_json::json!({
                "processed": true,
                "outcome": if before_effect { "rejected_before_effect" } else { "uncertain" },
                "reason": reason,
            }));
        }
        Err(error) => return Err(error.to_string()),
    };

    let preflight = orchestrator.preflight().map_err(|error| error.to_string());
    if let Err(error) = preflight {
        finish_failure(pool, &config.worker_id, claim, "executor_unavailable", true)
            .await
            .map_err(|finish_error| finish_error.to_string())?;
        return Ok(
            serde_json::json!({"processed": true, "outcome": "failed_before_effect", "error_kind": "executor_unavailable", "detail": error}),
        );
    }

    let run = run_model_work(config, orchestrator, claim.workspace_id, start, price_book).await;
    match run {
        Ok(output) => {
            let receipt = parse_success(&output)?;
            let finished = finish_success(pool, &config.worker_id, claim, receipt)
                .await
                .map_err(|error| error.to_string())?;
            Ok(serde_json::json!({
                "processed": true,
                "outcome": if finished { "succeeded" } else { "stale_result_discarded" },
                "microvm_id": output.microvm_id,
                "destroyed_at": output.destroyed_at_epoch_seconds,
            }))
        }
        Err(error) => {
            let kind = error_kind(&error);
            finish_failure(pool, &config.worker_id, claim, kind, false)
                .await
                .map_err(|finish_error| finish_error.to_string())?;
            Ok(serde_json::json!({
                "processed": true,
                "outcome": "uncertain",
                "error_kind": kind,
                "detail": clean_prompt_text(&error, 240),
            }))
        }
    }
}

async fn process_once(pool: &PgPool, config: &WorkerConfig) -> Result<serde_json::Value, String> {
    let orchestrator = FirecrackerOrchestrator::new(config.firecracker.clone());
    let claims = claim_jobs_for_kinds(
        pool,
        &config.worker_id,
        1,
        unix_seconds(),
        45,
        &[JOB_KIND.to_string()],
    )
    .await
    .map_err(|error| error.to_string())?;
    let Some(claim) = claims.first() else {
        return Ok(serde_json::json!({"processed": false}));
    };
    process_claim(pool, config, &orchestrator, claim).await
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let config = WorkerConfig::from_env();
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(2)
        .connect(&config.database_url)
        .await?;
    if std::env::args().any(|argument| argument == "--once") {
        let result = process_once(&pool, &config).await?;
        println!("{}", serde_json::to_string_pretty(&result)?);
        return Ok(());
    }
    loop {
        match process_once(&pool, &config).await {
            Ok(result)
                if result.get("processed").and_then(|value| value.as_bool()) == Some(true) =>
            {
                tracing::info!(%result, "trabalho de inferência processado");
            }
            Ok(_) => tokio::time::sleep(Duration::from_millis(250)).await,
            Err(error) => {
                tracing::warn!(%error, "falha no laço do orquestrador");
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        }
    }
}
