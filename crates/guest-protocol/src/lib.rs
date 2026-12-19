use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use uuid::Uuid;

pub const CONTROL_VSOCK_PORT: u32 = 1052;
pub const PROJECT_VSOCK_PORT: u32 = 1053;
pub const MAX_FRAME_BYTES: u32 = 64 * 1024;
pub const PROJECT_PROTOCOL_VERSION: u16 = 5;
pub const PROJECT_MAX_COMMANDS: usize = 4;
pub const PROJECT_PAYLOAD_MAX_BYTES: u64 = 1024 * 1024;
pub const PROJECT_PAYLOAD_CHUNK_BYTES: usize = 16 * 1024;
pub const PROJECT_ARTIFACT_MAX_BYTES: u64 = 8 * 1024 * 1024;
pub const PROJECT_ARTIFACT_CHUNK_BYTES: usize = 16 * 1024;
pub const PROJECT_ARTIFACT_MAX_FILES: u32 = 32;
pub const PROJECT_ARTIFACT_MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentWorkContext {
    pub operation_id: Uuid,
    pub lease_generation: u32,
    pub workspace_opaque: String,
    pub credential_token: String,
    pub credential_expires_at_unix: u64,
    pub selected_model: String,
    pub logical_state_digest: Option<String>,
    pub objective_summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentProposal {
    pub operation_id: Uuid,
    pub lease_generation: u32,
    pub proposal_kind: String,
    pub summary: String,
    pub restored_from_digest: bool,
    pub output_digest: String,
    pub response_auth: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum HostFrame {
    WorkContext(AgentWorkContext),
    ModelResult {
        request_id: Uuid,
        content: Option<String>,
        error: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum GuestFrame {
    ModelRequest {
        request_id: Uuid,
        model: String,
        prompt: String,
        max_output_bytes: usize,
    },
    Proposal(AgentProposal),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectPackageFormat {
    Executable,
    TarStatic,
    Node22Script,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectCommandContext {
    pub entry_name: String,
    pub args: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectWorkContext {
    pub operation_id: Uuid,
    pub lease_generation: u32,
    pub workspace_opaque: String,
    pub credential_token: String,
    pub credential_expires_at_unix: u64,
    pub package_format: ProjectPackageFormat,
    pub commands: Vec<ProjectCommandContext>,
    pub payload_digest: String,
    pub payload_bytes: u64,
    pub protocol_version: u16,
    pub wall_timeout_ms: u64,
    pub cpu_seconds: u64,
    pub max_processes: u64,
    pub memory_bytes: u64,
    pub output_bytes: u64,
    pub artifact_bytes_limit: u64,
    pub artifact_count_limit: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectCommandResult {
    pub index: u32,
    pub entry_name: String,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub stdout: String,
    pub stderr: String,
    pub truncated: bool,
    pub stdout_digest: String,
    pub stderr_digest: String,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectResult {
    pub operation_id: Uuid,
    pub lease_generation: u32,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub stdout: String,
    pub stderr: String,
    pub truncated: bool,
    pub stdout_digest: String,
    pub stderr_digest: String,
    pub artifact_bytes: u64,
    pub artifact_count: u32,
    pub artifact_digest: String,
    pub commands: Vec<ProjectCommandResult>,
    pub response_auth: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProjectHostFrame {
    WorkContext(ProjectWorkContext),
    PayloadChunk {
        sequence: u32,
        data_hex: String,
        final_chunk: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProjectGuestFrame {
    ArtifactChunk {
        sequence: u32,
        data_hex: String,
        final_chunk: bool,
    },
    Result(ProjectResult),
}

pub fn encode_frame<T: Serialize>(value: &T) -> Result<Vec<u8>, serde_json::Error> {
    let payload = serde_json::to_vec(value)?;
    let length = u32::try_from(payload.len())
        .map_err(|_| serde_json::Error::io(std::io::Error::other("quadro excede u32")))?;
    if length > MAX_FRAME_BYTES {
        return Err(serde_json::Error::io(std::io::Error::other(
            "quadro excede o limite",
        )));
    }
    let mut frame = length.to_le_bytes().to_vec();
    frame.extend_from_slice(&payload);
    Ok(frame)
}

pub fn frame_payload_length(prefix: &[u8; 4]) -> Result<usize, &'static str> {
    let length = u32::from_le_bytes(*prefix);
    if length == 0 || length > MAX_FRAME_BYTES {
        return Err("comprimento de quadro fora do limite");
    }
    Ok(length as usize)
}

pub fn compute_proposal_auth(
    credential_token: &str,
    operation_id: Uuid,
    lease_generation: u32,
    proposal_kind: &str,
    summary: &str,
    restored_from_digest: bool,
    output_digest: &str,
) -> String {
    let payload = serde_json::json!([
        "fio-agent-proposal-v1",
        operation_id,
        lease_generation,
        proposal_kind,
        summary,
        restored_from_digest,
        output_digest,
    ]);
    let bytes = serde_json::to_vec(&payload).unwrap_or_default();
    let mut mac = Hmac::<Sha256>::new_from_slice(credential_token.as_bytes())
        .expect("HMAC aceita qualquer tamanho");
    mac.update(&bytes);
    hex::encode(mac.finalize().into_bytes())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectCommandAuthFields {
    pub index: u32,
    pub entry_name: String,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub stdout_digest: String,
    pub stderr_digest: String,
    pub truncated: bool,
    pub duration_ms: u64,
}

impl From<&ProjectCommandResult> for ProjectCommandAuthFields {
    fn from(result: &ProjectCommandResult) -> Self {
        Self {
            index: result.index,
            entry_name: result.entry_name.clone(),
            exit_code: result.exit_code,
            timed_out: result.timed_out,
            stdout_digest: result.stdout_digest.clone(),
            stderr_digest: result.stderr_digest.clone(),
            truncated: result.truncated,
            duration_ms: result.duration_ms,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectResultAuthFields {
    pub operation_id: Uuid,
    pub lease_generation: u32,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub stdout_digest: String,
    pub stderr_digest: String,
    pub truncated: bool,
    pub artifact_bytes: u64,
    pub artifact_count: u32,
    pub artifact_digest: String,
    pub commands: Vec<ProjectCommandAuthFields>,
}

pub fn compute_project_auth(credential_token: &str, fields: &ProjectResultAuthFields) -> String {
    let payload = serde_json::json!([
        "fio-project-result-v2",
        fields.operation_id,
        fields.lease_generation,
        fields.exit_code,
        fields.timed_out,
        fields.stdout_digest,
        fields.stderr_digest,
        fields.truncated,
        fields.artifact_bytes,
        fields.artifact_count,
        fields.artifact_digest,
        fields.commands,
    ]);
    let bytes = serde_json::to_vec(&payload).unwrap_or_default();
    let mut mac = Hmac::<Sha256>::new_from_slice(credential_token.as_bytes())
        .expect("HMAC aceita qualquer tamanho");
    mac.update(&bytes);
    hex::encode(mac.finalize().into_bytes())
}
