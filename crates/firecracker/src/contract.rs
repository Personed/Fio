use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};
use thiserror::Error;
use uuid::Uuid;

pub const EXECUTOR_CONTRACT_VERSION: u16 = 3;
const SHA256_HEX_LEN: usize = 64;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ContractError {
    #[error("versão de contrato incompatível: {0}")]
    IncompatibleVersion(u16),
    #[error("pedido de execução inválido: {0}")]
    InvalidRequest(&'static str),
    #[error("credencial de execução inválida ou vencida")]
    InvalidCredential,
    #[error("KVM/Firecracker indisponível; execução no host é proibida")]
    KvmUnavailableNoFallback,
    #[error("falha do executor: {0}")]
    ExecutorFault(&'static str),
    #[error("operação desconhecida")]
    UnknownOperation,
    #[error("resultado em versão ou geração incorreta")]
    StaleResult,
    #[error("resultado chegou após cancelamento")]
    LateResult,
    #[error("recibo inválido")]
    InvalidReceipt,
    #[error("transição de estado inválida")]
    InvalidTransition,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkKind {
    AgentRuntime,
    ProjectCode,
    MediaJob,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandSpec {
    pub program: String,
    pub args: Vec<String>,
    pub working_dir: String,
    /// Entrada confinada do pacote associada ao comando, quando aplicável.
    #[serde(default)]
    pub package_entry: Option<String>,
    /// Somente nomes de variáveis permitidas. Valores de ambiente e segredos nunca entram no contrato.
    pub allowed_env_keys: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceLimits {
    pub vcpu_count: u8,
    pub memory_mib: u32,
    pub disk_mib: u32,
    pub process_limit: u32,
    pub max_runtime_ms: u64,
    pub inactivity_timeout_ms: u64,
    pub max_output_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutputPolicy {
    pub allowed_artifact_kinds: Vec<String>,
    pub max_artifacts: u32,
    pub max_total_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkPolicy {
    pub default_deny: bool,
    pub allowed_control_channels: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextRestore {
    pub logical_state_digest: String,
    pub previous_operation_id: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkRequest {
    pub contract_version: u16,
    pub operation_id: Uuid,
    pub operation_key: String,
    pub workspace_opaque: String,
    pub work_kind: WorkKind,
    pub revision_set_digest: String,
    pub input_package_digest: String,
    pub kernel_digest: String,
    pub rootfs_digest: String,
    pub commands: Vec<CommandSpec>,
    pub limits: ResourceLimits,
    pub network: NetworkPolicy,
    pub output: OutputPolicy,
    pub context: Option<ContextRestore>,
    pub issued_at_unix: u64,
    pub expires_at_unix: u64,
}

impl WorkRequest {
    pub fn validate(&self, now_unix: u64) -> Result<(), ContractError> {
        if self.contract_version != EXECUTOR_CONTRACT_VERSION {
            return Err(ContractError::IncompatibleVersion(self.contract_version));
        }
        if self.operation_key.trim().is_empty() || self.operation_key.len() > 160 {
            return Err(ContractError::InvalidRequest(
                "operation_key obrigatória e limitada",
            ));
        }
        for (field, value) in [
            ("workspace", &self.workspace_opaque),
            ("revision_set", &self.revision_set_digest),
            ("input_package", &self.input_package_digest),
            ("kernel", &self.kernel_digest),
            ("rootfs", &self.rootfs_digest),
        ] {
            if !is_sha256_hex(value) {
                return Err(ContractError::InvalidRequest(match field {
                    "workspace" => "identificador opaco do espaço precisa ser sha256 hex",
                    "revision_set" => "digest do conjunto de revisão inválido",
                    "input_package" => "digest do pacote inválido",
                    "kernel" => "digest do kernel inválido",
                    _ => "digest da rootfs inválido",
                }));
            }
        }
        if self.commands.is_empty() {
            return Err(ContractError::InvalidRequest(
                "ao menos um comando permitido é obrigatório",
            ));
        }
        if self.commands.iter().any(|command| {
            command.program.trim().is_empty()
                || ((command.package_entry.is_none() || self.work_kind != WorkKind::ProjectCode)
                    && command.program.contains('/'))
        }) {
            return Err(ContractError::InvalidRequest(
                "comandos sem pacote precisam nomear programa permitido, sem caminho arbitrário",
            ));
        }
        if self.work_kind == WorkKind::ProjectCode
            && self
                .commands
                .iter()
                .any(|command| command.package_entry.is_none())
        {
            return Err(ContractError::InvalidRequest(
                "código de projeto exige entrada de pacote por comando",
            ));
        }
        if self.commands.iter().any(|command| {
            command.package_entry.as_deref().is_some_and(|entry| {
                entry.is_empty()
                    || entry.len() > 128
                    || entry.starts_with('/')
                    || entry.split('/').any(|component| {
                        component.is_empty()
                            || component == "."
                            || component == ".."
                            || component.len() > 64
                            || !component.bytes().all(|byte| {
                                byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-')
                            })
                    })
            })
        }) {
            return Err(ContractError::InvalidRequest(
                "entrada de pacote precisa ser caminho confinado relativo",
            ));
        }
        if self
            .commands
            .iter()
            .flat_map(|command| command.allowed_env_keys.iter())
            .any(|key| {
                key.to_ascii_lowercase().contains("secret")
                    || key.to_ascii_lowercase().contains("token")
            })
        {
            return Err(ContractError::InvalidRequest(
                "contrato não transporta segredos ou tokens pela variável de ambiente",
            ));
        }
        if self.limits.vcpu_count == 0
            || !(64..=131072).contains(&self.limits.memory_mib)
            || self.limits.disk_mib < 32
            || self.limits.process_limit == 0
            || self.limits.max_runtime_ms == 0
            || self.limits.inactivity_timeout_ms == 0
            || self.limits.max_output_bytes == 0
        {
            return Err(ContractError::InvalidRequest(
                "limites incompletos ou fora do intervalo",
            ));
        }
        if !self.network.default_deny || self.network.allowed_control_channels.is_empty() {
            return Err(ContractError::InvalidRequest(
                "rede precisa ser negada por padrão com canal de controle explícito",
            ));
        }
        if self.output.max_artifacts == 0
            || self.output.max_total_bytes == 0
            || self.output.max_total_bytes > self.limits.max_output_bytes
        {
            return Err(ContractError::InvalidRequest(
                "política de saída inconsistente",
            ));
        }
        if self.expires_at_unix <= now_unix || self.issued_at_unix > self.expires_at_unix {
            return Err(ContractError::InvalidRequest(
                "pedido vencido ou vigência invertida",
            ));
        }
        if let Some(context) = &self.context {
            if !is_sha256_hex(&context.logical_state_digest) {
                return Err(ContractError::InvalidRequest(
                    "digest de estado lógico inválido",
                ));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkCredential {
    pub operation_id: Uuid,
    pub lease_generation: u32,
    pub expires_at_unix: u64,
    pub token: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutorWorkState {
    Accepted,
    Running,
    Finished,
    Cancelled,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Consumption {
    pub cpu_ms: u64,
    pub memory_mib_peak: u32,
    pub disk_bytes_written: u64,
    pub output_bytes: u64,
    pub runtime_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecutionReceipt {
    pub contract_version: u16,
    pub operation_id: Uuid,
    pub lease_generation: u32,
    pub outcome: ExecutorWorkState,
    pub consumption: Consumption,
    pub output_digest: String,
    pub started_at_unix: u64,
    pub finished_at_unix: u64,
    pub receipt_auth: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperationStatus {
    pub operation_id: Uuid,
    pub state: ExecutorWorkState,
    pub lease_generation: u32,
    pub receipt: Option<ExecutionReceipt>,
    pub late_receipts: Vec<ExecutionReceipt>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FinishDisposition {
    Accepted,
    DuplicateIgnored,
}

#[derive(Debug, Clone)]
struct OperationRecord {
    request: WorkRequest,
    state: ExecutorWorkState,
    lease_generation: u32,
    receipt: Option<ExecutionReceipt>,
    late_receipts: Vec<ExecutionReceipt>,
}

fn is_sha256_hex(value: &str) -> bool {
    value.len() == SHA256_HEX_LEN && value.bytes().all(|byte| byte.is_ascii_hexdigit())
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

fn constant_time_eq(left: &str, right: &str) -> bool {
    let left = left.as_bytes();
    let right = right.as_bytes();
    left.len() == right.len()
        && left
            .iter()
            .zip(right.iter())
            .fold(0_u8, |acc, (left, right)| acc | (left ^ right))
            == 0
}

fn hmac_hex(secret: &[u8], payload: &[u8]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret).expect("HMAC aceita qualquer tamanho");
    mac.update(payload);
    hex::encode(mac.finalize().into_bytes())
}

pub fn issue_credential(
    request: &WorkRequest,
    control_secret: &[u8],
    lease_generation: u32,
    ttl_seconds: u64,
    now_unix: u64,
) -> Result<WorkCredential, ContractError> {
    request.validate(now_unix)?;
    let expires_at = request
        .expires_at_unix
        .min(now_unix.saturating_add(ttl_seconds));
    let payload = serde_json::json!({
        "purpose": "executor-work-credential",
        "request": request,
        "lease_generation": lease_generation,
        "expires_at_unix": expires_at,
    });
    let token = hmac_hex(control_secret, canonical_json(&payload).as_bytes());
    Ok(WorkCredential {
        operation_id: request.operation_id,
        lease_generation,
        expires_at_unix: expires_at,
        token,
    })
}

pub fn verify_credential(
    request: &WorkRequest,
    credential: &WorkCredential,
    control_secret: &[u8],
    now_unix: u64,
) -> Result<(), ContractError> {
    if credential.operation_id != request.operation_id || credential.expires_at_unix <= now_unix {
        return Err(ContractError::InvalidCredential);
    }
    let payload = serde_json::json!({
        "purpose": "executor-work-credential",
        "request": request,
        "lease_generation": credential.lease_generation,
        "expires_at_unix": credential.expires_at_unix,
    });
    let expected = hmac_hex(control_secret, canonical_json(&payload).as_bytes());
    if constant_time_eq(&expected, &credential.token) {
        Ok(())
    } else {
        Err(ContractError::InvalidCredential)
    }
}

fn receipt_signing_payload(receipt: &ExecutionReceipt) -> serde_json::Value {
    serde_json::json!({
        "purpose": "executor-work-receipt",
        "contract_version": receipt.contract_version,
        "operation_id": receipt.operation_id,
        "lease_generation": receipt.lease_generation,
        "outcome": receipt.outcome,
        "consumption": receipt.consumption,
        "output_digest": receipt.output_digest,
        "started_at_unix": receipt.started_at_unix,
        "finished_at_unix": receipt.finished_at_unix,
    })
}

pub fn sign_receipt(
    mut receipt: ExecutionReceipt,
    control_secret: &[u8],
) -> Result<ExecutionReceipt, ContractError> {
    let payload = receipt_signing_payload(&receipt);
    receipt.receipt_auth = hmac_hex(control_secret, canonical_json(&payload).as_bytes());
    Ok(receipt)
}

pub fn verify_receipt(
    receipt: &ExecutionReceipt,
    control_secret: &[u8],
) -> Result<(), ContractError> {
    if receipt.contract_version != EXECUTOR_CONTRACT_VERSION {
        return Err(ContractError::IncompatibleVersion(receipt.contract_version));
    }
    if !is_sha256_hex(&receipt.output_digest)
        || receipt.finished_at_unix < receipt.started_at_unix
        || receipt.receipt_auth.len() != SHA256_HEX_LEN
    {
        return Err(ContractError::InvalidReceipt);
    }
    let payload = receipt_signing_payload(receipt);
    let expected = hmac_hex(control_secret, canonical_json(&payload).as_bytes());
    if constant_time_eq(&expected, &receipt.receipt_auth) {
        Ok(())
    } else {
        Err(ContractError::InvalidReceipt)
    }
}

pub trait ExecutorGateway {
    fn kvm_available(&self) -> bool;
    fn submit(
        &mut self,
        request: &WorkRequest,
        credential: &WorkCredential,
    ) -> Result<(), ContractError>;
    fn cancel(&mut self, operation_id: Uuid, lease_generation: u32) -> Result<(), ContractError>;
}

pub struct ContractSupervisor {
    credential_secret: Vec<u8>,
    receipt_secret: Vec<u8>,
    operations: HashMap<Uuid, OperationRecord>,
}

impl ContractSupervisor {
    pub fn new(shared_test_secret: Vec<u8>) -> Self {
        Self::with_secrets(shared_test_secret.clone(), shared_test_secret)
    }

    /// Separa a chave do canal de admissão da chave de recibos do executor. Nenhuma entra no convidado.
    pub fn with_secrets(credential_secret: Vec<u8>, receipt_secret: Vec<u8>) -> Self {
        Self {
            credential_secret,
            receipt_secret,
            operations: HashMap::new(),
        }
    }

    pub fn submit_work(
        &mut self,
        request: WorkRequest,
        gateway: &mut dyn ExecutorGateway,
        now_unix: u64,
        credential_ttl_seconds: u64,
    ) -> Result<WorkCredential, ContractError> {
        request.validate(now_unix)?;
        if self.operations.contains_key(&request.operation_id)
            || self
                .operations
                .values()
                .any(|operation| operation.request.operation_key == request.operation_key)
        {
            return Err(ContractError::InvalidRequest(
                "operação ou chave lógica duplicada",
            ));
        }
        if !gateway.kvm_available() {
            return Err(ContractError::KvmUnavailableNoFallback);
        }
        let credential = issue_credential(
            &request,
            &self.credential_secret,
            1,
            credential_ttl_seconds,
            now_unix,
        )?;
        gateway.submit(&request, &credential)?;
        self.operations.insert(
            request.operation_id,
            OperationRecord {
                request,
                state: ExecutorWorkState::Accepted,
                lease_generation: 1,
                receipt: None,
                late_receipts: Vec::new(),
            },
        );
        Ok(credential)
    }

    pub fn mark_running(
        &mut self,
        operation_id: Uuid,
        lease_generation: u32,
    ) -> Result<(), ContractError> {
        let operation = self
            .operations
            .get_mut(&operation_id)
            .ok_or(ContractError::UnknownOperation)?;
        if operation.lease_generation != lease_generation
            || !matches!(operation.state, ExecutorWorkState::Accepted)
        {
            return Err(ContractError::InvalidTransition);
        }
        operation.state = ExecutorWorkState::Running;
        Ok(())
    }

    pub fn finish_work(
        &mut self,
        receipt: ExecutionReceipt,
    ) -> Result<FinishDisposition, ContractError> {
        let operation = self
            .operations
            .get_mut(&receipt.operation_id)
            .ok_or(ContractError::UnknownOperation)?;
        if operation.state == ExecutorWorkState::Cancelled {
            if receipt.outcome != ExecutorWorkState::Finished
                || receipt.lease_generation.checked_add(1) != Some(operation.lease_generation)
            {
                return Err(ContractError::StaleResult);
            }
            verify_receipt(&receipt, &self.receipt_secret)?;
            if !operation.late_receipts.contains(&receipt) {
                operation.late_receipts.push(receipt);
            }
            return Err(ContractError::LateResult);
        }
        if operation.state == ExecutorWorkState::Finished {
            if operation.receipt.as_ref() == Some(&receipt) {
                return Ok(FinishDisposition::DuplicateIgnored);
            }
            return Err(ContractError::StaleResult);
        }
        if operation.state != ExecutorWorkState::Running
            || operation.lease_generation != receipt.lease_generation
            || receipt.outcome != ExecutorWorkState::Finished
        {
            return Err(ContractError::StaleResult);
        }
        verify_receipt(&receipt, &self.receipt_secret)?;
        operation.state = ExecutorWorkState::Finished;
        operation.receipt = Some(receipt);
        Ok(FinishDisposition::Accepted)
    }

    pub fn cancel_work(
        &mut self,
        operation_id: Uuid,
        gateway: &mut dyn ExecutorGateway,
    ) -> Result<(), ContractError> {
        let operation = self
            .operations
            .get_mut(&operation_id)
            .ok_or(ContractError::UnknownOperation)?;
        if matches!(
            operation.state,
            ExecutorWorkState::Finished | ExecutorWorkState::Cancelled
        ) {
            return Err(ContractError::InvalidTransition);
        }
        if gateway
            .cancel(operation_id, operation.lease_generation)
            .is_err()
        {
            operation.state = ExecutorWorkState::Unknown;
            return Err(ContractError::ExecutorFault("cancelamento incerto"));
        }
        operation.lease_generation += 1;
        operation.state = ExecutorWorkState::Cancelled;
        Ok(())
    }

    pub fn mark_executor_loss(&mut self, operation_id: Uuid) -> Result<(), ContractError> {
        let operation = self
            .operations
            .get_mut(&operation_id)
            .ok_or(ContractError::UnknownOperation)?;
        if matches!(
            operation.state,
            ExecutorWorkState::Accepted | ExecutorWorkState::Running
        ) {
            operation.state = ExecutorWorkState::Unknown;
            Ok(())
        } else {
            Err(ContractError::InvalidTransition)
        }
    }

    pub fn reconcile_loss_as_cancelled(&mut self, operation_id: Uuid) -> Result<(), ContractError> {
        let operation = self
            .operations
            .get_mut(&operation_id)
            .ok_or(ContractError::UnknownOperation)?;
        if operation.state != ExecutorWorkState::Unknown {
            return Err(ContractError::InvalidTransition);
        }
        operation.lease_generation += 1;
        operation.state = ExecutorWorkState::Cancelled;
        Ok(())
    }

    pub fn status(&self, operation_id: Uuid) -> Result<OperationStatus, ContractError> {
        let operation = self
            .operations
            .get(&operation_id)
            .ok_or(ContractError::UnknownOperation)?;
        Ok(OperationStatus {
            operation_id,
            state: operation.state,
            lease_generation: operation.lease_generation,
            receipt: operation.receipt.clone(),
            late_receipts: operation.late_receipts.clone(),
        })
    }

    pub fn work_kind(&self, operation_id: Uuid) -> Result<WorkKind, ContractError> {
        Ok(self
            .operations
            .get(&operation_id)
            .ok_or(ContractError::UnknownOperation)?
            .request
            .work_kind)
    }
}

#[derive(Debug, Clone)]
pub struct FakeExecutor {
    pub kvm_available: bool,
    pub crash_before_ack: bool,
    pub ack_delay_ms: u64,
    pub submitted: Vec<(Uuid, u32)>,
    pub cancelled: Vec<(Uuid, u32)>,
    pub fail_cancel: bool,
}

impl Default for FakeExecutor {
    fn default() -> Self {
        Self {
            kvm_available: true,
            crash_before_ack: false,
            ack_delay_ms: 0,
            submitted: Vec::new(),
            cancelled: Vec::new(),
            fail_cancel: false,
        }
    }
}

impl ExecutorGateway for FakeExecutor {
    fn kvm_available(&self) -> bool {
        self.kvm_available
    }

    fn submit(
        &mut self,
        request: &WorkRequest,
        credential: &WorkCredential,
    ) -> Result<(), ContractError> {
        if self.ack_delay_ms > 0 {
            std::thread::sleep(std::time::Duration::from_millis(self.ack_delay_ms));
        }
        if self.crash_before_ack {
            return Err(ContractError::ExecutorFault("queda antes do aceite"));
        }
        if credential.operation_id != request.operation_id {
            return Err(ContractError::InvalidCredential);
        }
        self.submitted
            .push((request.operation_id, credential.lease_generation));
        Ok(())
    }

    fn cancel(&mut self, operation_id: Uuid, lease_generation: u32) -> Result<(), ContractError> {
        if self.fail_cancel {
            return Err(ContractError::ExecutorFault("cancelamento sem resposta"));
        }
        self.cancelled.push((operation_id, lease_generation));
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ImageDigestKey {
    canonical_path: std::path::PathBuf,
    device: u64,
    inode: u64,
    len: u64,
    mtime: i64,
    mtime_nsec: i64,
}

fn image_digest_cache() -> &'static Mutex<HashMap<ImageDigestKey, String>> {
    static CACHE: OnceLock<Mutex<HashMap<ImageDigestKey, String>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn image_digest_key(path: &std::path::Path) -> Option<ImageDigestKey> {
    use std::os::unix::fs::MetadataExt;
    let canonical_path = path.canonicalize().ok()?;
    let metadata = std::fs::metadata(&canonical_path).ok()?;
    Some(ImageDigestKey {
        canonical_path,
        device: metadata.dev(),
        inode: metadata.ino(),
        len: metadata.len(),
        mtime: metadata.mtime(),
        mtime_nsec: metadata.mtime_nsec(),
    })
}

fn image_digest_sidecar(path: &std::path::Path, key: &ImageDigestKey) -> Option<String> {
    let sidecar = std::path::PathBuf::from(format!("{}.sha256", path.display()));
    let content = std::fs::read_to_string(sidecar).ok()?;
    let value: serde_json::Value = serde_json::from_str(&content).ok()?;
    if value.get("schema")?.as_str()? != "fio-image-digest-cache-v1" {
        return None;
    }
    let number = |name: &str| value.get(name).and_then(|item| item.as_i64());
    if number("device")? != key.device as i64
        || number("inode")? != key.inode as i64
        || number("len")? != key.len as i64
        || number("mtime")? != key.mtime
        || number("mtime_nsec")? != key.mtime_nsec
    {
        return None;
    }
    let digest = value.get("sha256")?.as_str()?;
    if digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        Some(digest.to_ascii_lowercase())
    } else {
        None
    }
}

pub fn sha256_file_hex(path: &std::path::Path) -> Result<String, ContractError> {
    use std::io::Read;
    let key = image_digest_key(path);
    if let Some(key) = &key {
        if let Ok(cache) = image_digest_cache().lock() {
            if let Some(cached) = cache.get(key).cloned() {
                return Ok(cached);
            }
        }
        if let Some(cached) = image_digest_sidecar(path, key) {
            return Ok(cached);
        }
    }
    let mut file =
        std::fs::File::open(path).map_err(|_| ContractError::InvalidRequest("imagem ilegível"))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|_| ContractError::InvalidRequest("imagem ilegível"))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let digest = hex::encode(hasher.finalize());
    if let Some(key) = key {
        if let Ok(mut cache) = image_digest_cache().lock() {
            if cache.len() >= 64 {
                cache.clear();
            }
            cache.insert(key, digest.clone());
        }
    }
    Ok(digest)
}

/// Converte um pedido verificado na especificação concreta da microVM. O UUID interno do espaço
/// permanece no controle; o convidado e o executor recebem somente o identificador opaco do pedido.
pub fn microvm_spec_from_work(
    request: &WorkRequest,
    workspace_id: Uuid,
    kernel_path: std::path::PathBuf,
    rootfs_path: std::path::PathBuf,
) -> Result<crate::MicroVmSpec, ContractError> {
    validate_image_digests(request, &kernel_path, &rootfs_path)?;
    Ok(crate::MicroVmSpec {
        workspace_id,
        operation_id: request.operation_id,
        kernel_image: kernel_path,
        rootfs_image: rootfs_path,
        vcpu_count: request.limits.vcpu_count,
        memory_mib: request.limits.memory_mib,
        disk_mib: request.limits.disk_mib,
        process_limit: request.limits.process_limit,
        max_runtime: std::time::Duration::from_millis(request.limits.max_runtime_ms),
        inactivity_timeout: Some(std::time::Duration::from_millis(
            request.limits.inactivity_timeout_ms,
        )),
        network: crate::NetworkPolicy::Disabled,
        init_path: None,
        vsock_port: None,
        rootfs_read_only: false,
    })
}

pub fn validate_input_package_digest(
    request: &WorkRequest,
    package_path: &std::path::Path,
) -> Result<(), ContractError> {
    if sha256_file_hex(package_path)? != request.input_package_digest {
        return Err(ContractError::InvalidRequest(
            "digest do pacote de entrada diverge do arquivo",
        ));
    }
    Ok(())
}

pub fn validate_image_digests(
    request: &WorkRequest,
    kernel_path: &std::path::Path,
    rootfs_path: &std::path::Path,
) -> Result<(), ContractError> {
    if sha256_file_hex(kernel_path)? != request.kernel_digest
        || sha256_file_hex(rootfs_path)? != request.rootfs_digest
    {
        return Err(ContractError::InvalidRequest(
            "digest de kernel/rootfs diverge da imagem",
        ));
    }
    Ok(())
}

pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digest_de_imagem_invalida_cache_ao_modificar_arquivo() {
        let path = std::env::temp_dir().join(format!("fio-digest-test-{}", Uuid::new_v4()));
        std::fs::write(&path, b"base").unwrap();
        let first = sha256_file_hex(&path).unwrap();
        std::fs::write(&path, b"modificado").unwrap();
        let second = sha256_file_hex(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_ne!(first, second);
    }

    fn digest(char: char) -> String {
        char.to_string().repeat(64)
    }

    fn request(kind: WorkKind) -> WorkRequest {
        let now = now_unix();
        WorkRequest {
            contract_version: EXECUTOR_CONTRACT_VERSION,
            operation_id: Uuid::new_v4(),
            operation_key: format!("op-{}", Uuid::new_v4()),
            workspace_opaque: digest('a'),
            work_kind: kind,
            revision_set_digest: digest('b'),
            input_package_digest: digest('c'),
            kernel_digest: digest('d'),
            rootfs_digest: digest('e'),
            commands: vec![CommandSpec {
                program: "fio-worker".into(),
                args: vec!["--contract".into()],
                working_dir: "/work".into(),
                package_entry: (kind == WorkKind::ProjectCode).then(|| "fio-worker".to_string()),
                allowed_env_keys: vec!["LANG".into()],
            }],
            limits: ResourceLimits {
                vcpu_count: 1,
                memory_mib: 128,
                disk_mib: 128,
                process_limit: 64,
                max_runtime_ms: 60_000,
                inactivity_timeout_ms: 5_000,
                max_output_bytes: 1024 * 1024,
            },
            network: NetworkPolicy {
                default_deny: true,
                allowed_control_channels: vec!["control-vsock".into()],
            },
            output: OutputPolicy {
                allowed_artifact_kinds: vec!["report".into()],
                max_artifacts: 2,
                max_total_bytes: 512 * 1024,
            },
            context: Some(ContextRestore {
                logical_state_digest: digest('f'),
                previous_operation_id: None,
            }),
            issued_at_unix: now,
            expires_at_unix: now + 120,
        }
    }

    fn receipt(operation_id: Uuid, lease_generation: u32, secret: &[u8]) -> ExecutionReceipt {
        let now = now_unix();
        sign_receipt(
            ExecutionReceipt {
                contract_version: EXECUTOR_CONTRACT_VERSION,
                operation_id,
                lease_generation,
                outcome: ExecutorWorkState::Finished,
                consumption: Consumption {
                    cpu_ms: 120,
                    memory_mib_peak: 74,
                    disk_bytes_written: 2048,
                    output_bytes: 512,
                    runtime_ms: 300,
                },
                output_digest: digest('9'),
                started_at_unix: now,
                finished_at_unix: now + 1,
                receipt_auth: String::new(),
            },
            secret,
        )
        .unwrap()
    }

    #[test]
    fn contrato_valida_agente_e_codigo_como_trabalhos_separados() {
        let now = now_unix();
        let secret = b"control-secret".to_vec();
        let mut supervisor = ContractSupervisor::new(secret);
        let mut gateway = FakeExecutor::default();
        for kind in [
            WorkKind::AgentRuntime,
            WorkKind::ProjectCode,
            WorkKind::MediaJob,
        ] {
            let work = request(kind);
            let operation_id = work.operation_id;
            let credential = supervisor.submit_work(work, &mut gateway, now, 30).unwrap();
            assert_eq!(credential.lease_generation, 1);
            assert_eq!(supervisor.work_kind(operation_id).unwrap(), kind);
        }
        assert_eq!(gateway.submitted.len(), 3);
    }

    #[test]
    fn versao_incompativel_vencimento_e_segredo_sao_recusados() {
        let now = now_unix();
        let mut incompatible = request(WorkKind::ProjectCode);
        incompatible.contract_version = 99;
        assert_eq!(
            incompatible.validate(now),
            Err(ContractError::IncompatibleVersion(99))
        );

        let mut expired = request(WorkKind::ProjectCode);
        expired.expires_at_unix = now;
        assert!(matches!(
            expired.validate(now),
            Err(ContractError::InvalidRequest(_))
        ));

        let mut secret_env = request(WorkKind::ProjectCode);
        secret_env.commands[0]
            .allowed_env_keys
            .push("GITHUB_TOKEN".into());
        assert!(matches!(
            secret_env.validate(now),
            Err(ContractError::InvalidRequest(_))
        ));

        let mut missing_entry = request(WorkKind::ProjectCode);
        missing_entry.commands[0].package_entry = None;
        assert!(matches!(
            missing_entry.validate(now),
            Err(ContractError::InvalidRequest(_))
        ));
        let mut unsafe_entry = request(WorkKind::ProjectCode);
        unsafe_entry.commands[0].package_entry = Some("../evil".into());
        assert!(matches!(
            unsafe_entry.validate(now),
            Err(ContractError::InvalidRequest(_))
        ));

        let mut nested_entry = request(WorkKind::ProjectCode);
        nested_entry.commands[0].program = "bin/test".into();
        nested_entry.commands[0].package_entry = Some("bin/test".into());
        nested_entry.validate(now).unwrap();

        let mut agent_path = request(WorkKind::AgentRuntime);
        agent_path.commands[0].program = "bin/agent".into();
        agent_path.commands[0].package_entry = Some("bin/agent".into());
        assert!(matches!(
            agent_path.validate(now),
            Err(ContractError::InvalidRequest(_))
        ));
    }

    #[test]
    fn credencial_curta_e_vinculada_a_operacao_e_lease() {
        let now = now_unix();
        let work = request(WorkKind::AgentRuntime);
        let secret = b"control-secret";
        let credential = issue_credential(&work, secret, 1, 10, now).unwrap();
        verify_credential(&work, &credential, secret, now).unwrap();
        assert!(credential.expires_at_unix <= now + 10);

        let mut tampered = credential.clone();
        tampered.lease_generation = 2;
        assert_eq!(
            verify_credential(&work, &tampered, secret, now),
            Err(ContractError::InvalidCredential)
        );
        assert_eq!(
            verify_credential(&work, &credential, secret, credential.expires_at_unix),
            Err(ContractError::InvalidCredential)
        );
    }

    #[test]
    fn ausencia_de_kvm_nao_tem_fallback_no_host() {
        let now = now_unix();
        let secret = b"control-secret".to_vec();
        let mut supervisor = ContractSupervisor::new(secret);
        let mut gateway = FakeExecutor {
            kvm_available: false,
            ..FakeExecutor::default()
        };
        assert_eq!(
            supervisor.submit_work(request(WorkKind::ProjectCode), &mut gateway, now, 30),
            Err(ContractError::KvmUnavailableNoFallback)
        );
        assert!(gateway.submitted.is_empty());
    }

    #[test]
    fn atraso_aceite_recibo_verificavel_consulta_e_repeticao() {
        let now = now_unix();
        let credential_secret = b"credential-secret".to_vec();
        let receipt_secret = b"receipt-secret".to_vec();
        let mut supervisor =
            ContractSupervisor::with_secrets(credential_secret, receipt_secret.clone());
        let mut gateway = FakeExecutor {
            ack_delay_ms: 2,
            ..FakeExecutor::default()
        };
        let work = request(WorkKind::ProjectCode);
        let operation_id = work.operation_id;
        let started = std::time::Instant::now();
        supervisor.submit_work(work, &mut gateway, now, 30).unwrap();
        assert!(started.elapsed() >= std::time::Duration::from_millis(2));
        assert_eq!(gateway.submitted, vec![(operation_id, 1)]);
        supervisor.mark_running(operation_id, 1).unwrap();

        let receipt = receipt(operation_id, 1, &receipt_secret);
        assert_eq!(
            supervisor.finish_work(receipt.clone()).unwrap(),
            FinishDisposition::Accepted
        );
        assert_eq!(
            supervisor.finish_work(receipt.clone()).unwrap(),
            FinishDisposition::DuplicateIgnored
        );
        let status = supervisor.status(operation_id).unwrap();
        assert_eq!(status.state, ExecutorWorkState::Finished);
        assert_eq!(status.receipt.unwrap().consumption.memory_mib_peak, 74);

        let mut stale = receipt;
        stale.lease_generation = 2;
        stale = sign_receipt(stale, &receipt_secret).unwrap();
        assert_eq!(
            supervisor.finish_work(stale),
            Err(ContractError::StaleResult)
        );
    }

    #[test]
    fn resultado_tardio_apos_cancelamento_nao_altera_estado() {
        let now = now_unix();
        let secret_vec = b"control-secret".to_vec();
        let mut supervisor = ContractSupervisor::new(secret_vec.clone());
        let mut gateway = FakeExecutor::default();
        let work = request(WorkKind::ProjectCode);
        let operation_id = work.operation_id;
        supervisor.submit_work(work, &mut gateway, now, 30).unwrap();
        supervisor.mark_running(operation_id, 1).unwrap();
        supervisor.cancel_work(operation_id, &mut gateway).unwrap();
        assert_eq!(gateway.cancelled, vec![(operation_id, 1)]);
        assert_eq!(
            supervisor.status(operation_id).unwrap().state,
            ExecutorWorkState::Cancelled
        );

        let late = receipt(operation_id, 1, &secret_vec);
        assert_eq!(supervisor.finish_work(late), Err(ContractError::LateResult));
        assert_eq!(
            supervisor.status(operation_id).unwrap().state,
            ExecutorWorkState::Cancelled
        );
        let status = supervisor.status(operation_id).unwrap();
        assert!(status.receipt.is_none());
        assert_eq!(status.late_receipts.len(), 1);
        assert_eq!(status.late_receipts[0].consumption.cpu_ms, 120);
    }

    #[test]
    fn queda_cancelamento_incerto_e_reconciliacao_marcam_desconhecido() {
        let now = now_unix();
        let secret_vec = b"control-secret".to_vec();
        let mut supervisor = ContractSupervisor::new(secret_vec);
        let mut gateway = FakeExecutor {
            crash_before_ack: true,
            ..FakeExecutor::default()
        };
        assert!(matches!(
            supervisor.submit_work(request(WorkKind::ProjectCode), &mut gateway, now, 30),
            Err(ContractError::ExecutorFault(_))
        ));

        let mut gateway = FakeExecutor {
            fail_cancel: true,
            ..FakeExecutor::default()
        };
        let work = request(WorkKind::AgentRuntime);
        let operation_id = work.operation_id;
        supervisor.submit_work(work, &mut gateway, now, 30).unwrap();
        assert!(supervisor.cancel_work(operation_id, &mut gateway).is_err());
        assert_eq!(
            supervisor.status(operation_id).unwrap().state,
            ExecutorWorkState::Unknown
        );
        supervisor
            .reconcile_loss_as_cancelled(operation_id)
            .unwrap();
        assert_eq!(
            supervisor.status(operation_id).unwrap().state,
            ExecutorWorkState::Cancelled
        );
    }

    #[test]
    fn recibo_alterado_e_digest_de_imagem_divergente_sao_recusados() {
        let secret = b"control-secret";
        let operation_id = Uuid::new_v4();
        let mut forged = receipt(operation_id, 1, secret);
        forged.consumption.cpu_ms += 1;
        assert_eq!(
            verify_receipt(&forged, secret),
            Err(ContractError::InvalidReceipt)
        );

        let directory = std::env::temp_dir().join(format!("fio-contract-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&directory).unwrap();
        let kernel = directory.join("kernel");
        let rootfs = directory.join("rootfs");
        std::fs::write(&kernel, b"kernel").unwrap();
        std::fs::write(&rootfs, b"rootfs").unwrap();
        let package = directory.join("package");
        std::fs::write(&package, b"pacote").unwrap();
        let mut work = request(WorkKind::ProjectCode);
        work.kernel_digest = sha256_file_hex(&kernel).unwrap();
        work.rootfs_digest = sha256_file_hex(&rootfs).unwrap();
        work.input_package_digest = sha256_file_hex(&package).unwrap();
        validate_input_package_digest(&work, &package).unwrap();
        validate_image_digests(&work, &kernel, &rootfs).unwrap();
        let spec =
            microvm_spec_from_work(&work, Uuid::new_v4(), kernel.clone(), rootfs.clone()).unwrap();
        assert_eq!(spec.operation_id, work.operation_id);
        assert_eq!(spec.memory_mib, work.limits.memory_mib);
        std::fs::write(&rootfs, b"rootfs-alterada").unwrap();
        assert!(matches!(
            validate_image_digests(&work, &kernel, &rootfs),
            Err(ContractError::InvalidRequest(_))
        ));
        let _ = std::fs::remove_dir_all(directory);
    }
}
