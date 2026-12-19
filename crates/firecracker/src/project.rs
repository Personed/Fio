use crate::contract::{WorkKind, WorkRequest, issue_credential, microvm_spec_from_work, now_unix};
use crate::{DestroyReceipt, FirecrackerError, FirecrackerOrchestrator, MicroVm, Result};
use fio_guest_protocol::{
    PROJECT_PAYLOAD_CHUNK_BYTES, PROJECT_PAYLOAD_MAX_BYTES, PROJECT_PROTOCOL_VERSION,
    PROJECT_VSOCK_PORT, ProjectGuestFrame, ProjectHostFrame, ProjectPackageFormat, ProjectResult,
    ProjectResultAuthFields, ProjectWorkContext, compute_project_auth, encode_frame,
    frame_payload_length,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use uuid::Uuid;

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

pub struct ProjectRunInput {
    pub workspace_id: Uuid,
    pub work: WorkRequest,
    pub control_secret: Vec<u8>,
    pub payload: Vec<u8>,
    pub entry_name: String,
    pub package_format: ProjectPackageFormat,
    pub wall_timeout: Duration,
    pub cpu_seconds: u64,
    pub max_processes: u64,
    pub memory_bytes: u64,
    pub output_bytes: u64,
    pub kernel_image: PathBuf,
    pub rootfs_image: PathBuf,
}

#[derive(Debug, Serialize)]
pub struct ProjectRunOutput {
    pub operation_id: Uuid,
    pub microvm_id: Uuid,
    pub result: ProjectResult,
    pub boot_config_ms: u128,
    pub channel_ms: u128,
    pub total_ms: u128,
    pub destroyed_at_epoch_seconds: u64,
}

fn validate_result(
    result: &ProjectResult,
    operation_id: Uuid,
    lease_generation: u32,
    credential_token: &str,
    output_bytes: u64,
) -> Result<()> {
    if result.operation_id != operation_id || result.lease_generation != lease_generation {
        return Err(FirecrackerError::InvalidApiResponse(
            "resultado retornou operação ou lease divergente".into(),
        ));
    }
    if result.stdout.len() as u64 > output_bytes || result.stderr.len() as u64 > output_bytes {
        return Err(FirecrackerError::InvalidApiResponse(
            "saída do projeto excedeu o limite contratado".into(),
        ));
    }
    if hex::encode(Sha256::digest(result.stdout.as_bytes())) != result.stdout_digest
        || hex::encode(Sha256::digest(result.stderr.as_bytes())) != result.stderr_digest
    {
        return Err(FirecrackerError::InvalidApiResponse(
            "digest da saída do projeto diverge".into(),
        ));
    }
    let expected_auth = compute_project_auth(
        credential_token,
        &ProjectResultAuthFields {
            operation_id: result.operation_id,
            lease_generation: result.lease_generation,
            exit_code: result.exit_code,
            timed_out: result.timed_out,
            stdout_digest: result.stdout_digest.clone(),
            stderr_digest: result.stderr_digest.clone(),
            truncated: result.truncated,
        },
    );
    if !constant_time_eq(&expected_auth, &result.response_auth) {
        return Err(FirecrackerError::InvalidApiResponse(
            "autenticação do resultado do projeto diverge".into(),
        ));
    }
    Ok(())
}

async fn read_frame<T: serde::de::DeserializeOwned>(
    stream: &mut tokio::net::UnixStream,
) -> Result<T> {
    let mut prefix = [0_u8; 4];
    stream.read_exact(&mut prefix).await?;
    let length = frame_payload_length(&prefix)
        .map_err(|error| FirecrackerError::InvalidApiResponse(error.into()))?;
    let mut payload = vec![0_u8; length];
    stream.read_exact(&mut payload).await?;
    serde_json::from_slice(&payload).map_err(|error| {
        FirecrackerError::InvalidApiResponse(format!("quadro inválido do convidado: {error}"))
    })
}

async fn write_frame<T: serde::Serialize>(
    stream: &mut tokio::net::UnixStream,
    value: &T,
) -> Result<()> {
    let frame = encode_frame(value).map_err(|error| {
        FirecrackerError::InvalidApiResponse(format!("não serializou quadro: {error}"))
    })?;
    stream.write_all(&frame).await?;
    stream.flush().await?;
    Ok(())
}

async fn exchange_with_project(
    vm: &MicroVm,
    context: &ProjectWorkContext,
    payload: &[u8],
) -> Result<(ProjectResult, u128)> {
    let started = Instant::now();
    let mut stream =
        crate::connect_control_channel(vm.jail_root(), PROJECT_VSOCK_PORT, Duration::from_secs(15))
            .await?;
    vm.touch_activity().await;
    write_frame(&mut stream, &ProjectHostFrame::WorkContext(context.clone())).await?;
    let chunks = payload
        .chunks(PROJECT_PAYLOAD_CHUNK_BYTES)
        .collect::<Vec<_>>();
    for (index, chunk) in chunks.iter().enumerate() {
        write_frame(
            &mut stream,
            &ProjectHostFrame::PayloadChunk {
                sequence: u32::try_from(index).map_err(|_| {
                    FirecrackerError::InvalidApiResponse("sequência de payload excedeu u32".into())
                })?,
                data_hex: hex::encode(chunk),
                final_chunk: index + 1 == chunks.len(),
            },
        )
        .await?;
    }
    let frame: ProjectGuestFrame = tokio::time::timeout(
        Duration::from_millis(context.wall_timeout_ms).saturating_add(Duration::from_secs(8)),
        read_frame::<ProjectGuestFrame>(&mut stream),
    )
    .await
    .map_err(|_| {
        FirecrackerError::InvalidApiResponse("tempo esgotado aguardando projeto".into())
    })??;
    vm.touch_activity().await;
    match frame {
        ProjectGuestFrame::Result(result) => Ok((result, started.elapsed().as_millis())),
    }
}

fn valid_path_component(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && name.len() <= 64
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

fn valid_command_args(args: &[String]) -> bool {
    args.len() <= 16
        && args.iter().map(String::len).sum::<usize>() <= 1024
        && args
            .iter()
            .all(|arg| !arg.is_empty() && arg.len() <= 128 && !arg.contains('\0'))
}

fn valid_entry_for_format(entry_name: &str, package_format: ProjectPackageFormat) -> bool {
    match package_format {
        ProjectPackageFormat::Executable => valid_path_component(entry_name),
        ProjectPackageFormat::TarStatic => {
            !entry_name.is_empty()
                && entry_name.len() <= 128
                && entry_name.split('/').all(valid_path_component)
        }
    }
}

/// Executa um pacote de projeto em microVM exclusiva e sempre a destrói antes de retornar.
/// Formatos contratados: executável único estático ou pacote tar sem compressão com arquivos fixados pelo digest.
pub async fn run_project_once(
    orchestrator: &FirecrackerOrchestrator,
    input: ProjectRunInput,
) -> Result<ProjectRunOutput> {
    if input.work.work_kind != WorkKind::ProjectCode {
        return Err(FirecrackerError::InvalidSpec(
            "execução de projeto exige WorkKind::ProjectCode".into(),
        ));
    }
    if input.payload.is_empty() || input.payload.len() as u64 > PROJECT_PAYLOAD_MAX_BYTES {
        return Err(FirecrackerError::InvalidSpec(
            "payload de projeto fora do limite contratado".into(),
        ));
    }
    if !valid_entry_for_format(&input.entry_name, input.package_format) {
        return Err(FirecrackerError::InvalidSpec(
            "nome de entrada inseguro".into(),
        ));
    }
    if input.work.commands.len() != 1 {
        return Err(FirecrackerError::InvalidSpec(
            "execução inicial de projeto exige exatamente um comando contratado".into(),
        ));
    }
    let command = &input.work.commands[0];
    if command.program != input.entry_name || command.working_dir != "/work" {
        return Err(FirecrackerError::InvalidSpec(
            "comando contratado diverge da entrada confinada".into(),
        ));
    }
    if !valid_command_args(&command.args) {
        return Err(FirecrackerError::InvalidSpec(
            "argumentos do comando fora do limite contratado".into(),
        ));
    }
    let payload_digest = hex::encode(Sha256::digest(&input.payload));
    if payload_digest != input.work.input_package_digest {
        return Err(FirecrackerError::InvalidSpec(
            "digest do payload diverge do contrato".into(),
        ));
    }
    if input.wall_timeout.is_zero()
        || input.wall_timeout > Duration::from_secs(30)
        || input.wall_timeout.as_millis() as u64 > input.work.limits.max_runtime_ms
        || input.cpu_seconds == 0
        || input.max_processes == 0
        || input.max_processes > input.work.limits.process_limit as u64
        || input.memory_bytes < 1024 * 1024
        || input.memory_bytes > input.work.limits.memory_mib as u64 * 1024 * 1024
        || input.output_bytes == 0
        || input.output_bytes > 16 * 1024
        || input.output_bytes > input.work.limits.max_output_bytes
    {
        return Err(FirecrackerError::InvalidSpec(
            "limites de projeto fora do contrato inicial".into(),
        ));
    }
    let mut spec = microvm_spec_from_work(
        &input.work,
        input.workspace_id,
        input.kernel_image,
        input.rootfs_image,
    )
    .map_err(|error| FirecrackerError::InvalidSpec(error.to_string()))?;
    spec.init_path = Some("/fio-project".into());
    spec.vsock_port = Some(PROJECT_VSOCK_PORT);
    spec.validate()?;

    let operation_id = input.work.operation_id;
    let credential = issue_credential(&input.work, &input.control_secret, 1, 60, now_unix())
        .map_err(|error| FirecrackerError::InvalidSpec(error.to_string()))?;
    let context = ProjectWorkContext {
        operation_id,
        lease_generation: credential.lease_generation,
        workspace_opaque: input.work.workspace_opaque.clone(),
        credential_token: credential.token.clone(),
        credential_expires_at_unix: credential.expires_at_unix,
        entry_name: input.entry_name,
        package_format: input.package_format,
        command_args: command.args.clone(),
        payload_digest: payload_digest.clone(),
        payload_bytes: input.payload.len() as u64,
        protocol_version: PROJECT_PROTOCOL_VERSION,
        wall_timeout_ms: input.wall_timeout.as_millis() as u64,
        cpu_seconds: input.cpu_seconds,
        max_processes: input.max_processes,
        memory_bytes: input.memory_bytes,
        output_bytes: input.output_bytes,
    };

    let started = Instant::now();
    let vm = orchestrator.create_microvm(spec).await?;
    let boot_config_ms = started.elapsed().as_millis();
    let exchange = exchange_with_project(&vm, &context, &input.payload).await;
    let log_tail = crate::tail_text(&vm.jail_root().join("firecracker.log"), 8000).await;
    let microvm_id = vm.id();
    let receipt: DestroyReceipt = vm.destroy().await?;
    let (result, channel_ms) = exchange.map_err(|error| {
        if log_tail.trim().is_empty() {
            error
        } else {
            FirecrackerError::InvalidApiResponse(format!("{error}; log do convidado: {log_tail}"))
        }
    })?;
    validate_result(
        &result,
        operation_id,
        1,
        &credential.token,
        context.output_bytes,
    )?;
    Ok(ProjectRunOutput {
        operation_id,
        microvm_id,
        result,
        boot_config_ms,
        channel_ms,
        total_ms: started.elapsed().as_millis(),
        destroyed_at_epoch_seconds: receipt.destroyed_at_epoch_seconds,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resultado_alterado_e_recusado() {
        let operation_id = Uuid::new_v4();
        let token = "token-sintetico";
        let stdout_digest = hex::encode(Sha256::digest(b"saida"));
        let stderr_digest = hex::encode(Sha256::digest(b""));
        let auth = compute_project_auth(
            token,
            &ProjectResultAuthFields {
                operation_id,
                lease_generation: 1,
                exit_code: Some(0),
                timed_out: false,
                stdout_digest: stdout_digest.clone(),
                stderr_digest: stderr_digest.clone(),
                truncated: false,
            },
        );
        let mut result = ProjectResult {
            operation_id,
            lease_generation: 1,
            exit_code: Some(0),
            timed_out: false,
            stdout: "saida".into(),
            stderr: String::new(),
            truncated: false,
            stdout_digest,
            stderr_digest,
            response_auth: auth,
        };
        validate_result(&result, operation_id, 1, token, 4096).unwrap();
        result.stdout.push('!');
        assert!(validate_result(&result, operation_id, 1, token, 4096).is_err());
    }
}
