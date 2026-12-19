use crate::contract::{
    WorkCredential, WorkKind, WorkRequest, issue_credential, microvm_spec_from_work, now_unix,
};
use crate::{DestroyReceipt, FirecrackerError, FirecrackerOrchestrator, MicroVm, Result};
use fio_guest_protocol::{
    PROJECT_ARTIFACT_CHUNK_BYTES, PROJECT_ARTIFACT_MAX_BYTES, PROJECT_ARTIFACT_MAX_FILE_BYTES,
    PROJECT_ARTIFACT_MAX_FILES, PROJECT_MAX_COMMANDS, PROJECT_PAYLOAD_CHUNK_BYTES,
    PROJECT_PAYLOAD_MAX_BYTES, PROJECT_PROTOCOL_VERSION, PROJECT_VSOCK_PORT, ProjectCommandContext,
    ProjectGuestFrame, ProjectHostFrame, ProjectPackageFormat, ProjectResult,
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

#[derive(Debug, Clone)]
pub struct ProjectRunCommand {
    pub entry_name: String,
    pub args: Vec<String>,
}

pub struct ProjectRunInput {
    pub workspace_id: Uuid,
    pub work: WorkRequest,
    pub control_secret: Option<Vec<u8>>,
    pub credential: Option<WorkCredential>,
    pub payload: Vec<u8>,
    pub commands: Vec<ProjectRunCommand>,
    pub package_format: ProjectPackageFormat,
    pub wall_timeout: Duration,
    pub cpu_seconds: u64,
    pub max_processes: u64,
    pub memory_bytes: u64,
    pub output_bytes: u64,
    pub read_only_rootfs: bool,
    pub kernel_image: PathBuf,
    pub rootfs_image: PathBuf,
}

#[derive(Debug, Serialize)]
pub struct ProjectRunOutput {
    pub operation_id: Uuid,
    pub microvm_id: Uuid,
    pub result: ProjectResult,
    pub artifact_files: Vec<ProjectArtifactFile>,
    #[serde(skip)]
    pub artifacts_tar: Vec<u8>,
    pub boot_config_ms: u128,
    pub channel_ms: u128,
    pub total_ms: u128,
    pub destroyed_at_epoch_seconds: u64,
}

#[derive(Clone, Copy)]
pub struct ProjectResultValidation<'a> {
    pub operation_id: Uuid,
    pub lease_generation: u32,
    pub credential_token: &'a str,
    pub output_bytes: u64,
    pub artifacts_tar: &'a [u8],
    pub artifact_file_count: u32,
    pub expected_commands: &'a [ProjectCommandContext],
}

pub fn validate_project_result_receipt(
    result: &ProjectResult,
    validation: ProjectResultValidation<'_>,
) -> Result<()> {
    validate_result(result, validation)
}

fn validate_result(result: &ProjectResult, validation: ProjectResultValidation<'_>) -> Result<()> {
    let ProjectResultValidation {
        operation_id,
        lease_generation,
        credential_token,
        output_bytes,
        artifacts_tar,
        artifact_file_count,
        expected_commands,
    } = validation;
    if result.operation_id != operation_id || result.lease_generation != lease_generation {
        return Err(FirecrackerError::InvalidApiResponse(
            "resultado retornou operação ou lease divergente".into(),
        ));
    }
    if result.commands.is_empty()
        || result.commands.len() > expected_commands.len()
        || result.commands.len() > PROJECT_MAX_COMMANDS
    {
        return Err(FirecrackerError::InvalidApiResponse(
            "quantidade de comandos executados diverge do pipeline contratado".into(),
        ));
    }
    for (index, command) in result.commands.iter().enumerate() {
        let Some(expected) = expected_commands.get(index) else {
            return Err(FirecrackerError::InvalidApiResponse(
                "comando executado fora da sequência contratada".into(),
            ));
        };
        if command.index as usize != index
            || command.entry_name != expected.entry_name
            || command.stdout.len() as u64 > output_bytes
            || command.stderr.len() as u64 > output_bytes
            || hex::encode(Sha256::digest(command.stdout.as_bytes())) != command.stdout_digest
            || hex::encode(Sha256::digest(command.stderr.as_bytes())) != command.stderr_digest
        {
            return Err(FirecrackerError::InvalidApiResponse(
                "resultado separado de comando diverge do contrato".into(),
            ));
        }
    }
    let first_failure_index = result
        .commands
        .iter()
        .position(|command| command.timed_out || command.exit_code != Some(0));
    if first_failure_index.is_some_and(|index| index + 1 != result.commands.len()) {
        return Err(FirecrackerError::InvalidApiResponse(
            "pipeline continuou após a primeira falha".into(),
        ));
    }
    let outcome_index = first_failure_index.unwrap_or(result.commands.len().saturating_sub(1));
    let outcome = &result.commands[outcome_index];
    if result.exit_code != outcome.exit_code
        || result.timed_out != outcome.timed_out
        || result.stdout != outcome.stdout
        || !result.stderr.starts_with(&outcome.stderr)
        || result.truncated != result.commands.iter().any(|command| command.truncated)
    {
        return Err(FirecrackerError::InvalidApiResponse(
            "resultado agregado diverge dos comandos executados".into(),
        ));
    }
    if result.commands.len() < expected_commands.len()
        && !outcome.timed_out
        && outcome.exit_code == Some(0)
    {
        return Err(FirecrackerError::InvalidApiResponse(
            "pipeline parou antes do contratado sem falha".into(),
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
    if result.artifact_bytes != artifacts_tar.len() as u64
        || result.artifact_count != artifact_file_count
        || result.artifact_digest != hex::encode(Sha256::digest(artifacts_tar))
    {
        return Err(FirecrackerError::InvalidApiResponse(
            "metadados de artefatos divergem do pacote recebido".into(),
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
            artifact_bytes: result.artifact_bytes,
            artifact_count: result.artifact_count,
            artifact_digest: result.artifact_digest.clone(),
            commands: result.commands.iter().map(Into::into).collect(),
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
) -> Result<(ProjectResult, Vec<u8>, u128)> {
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
    let wait =
        Duration::from_millis(context.wall_timeout_ms).saturating_add(Duration::from_secs(8));
    let mut artifacts = Vec::new();
    let mut expected_sequence = 0_u32;
    let mut final_chunk_seen = false;
    let result = tokio::time::timeout(wait, async {
        loop {
            match read_frame::<ProjectGuestFrame>(&mut stream).await? {
                ProjectGuestFrame::ArtifactChunk {
                    sequence,
                    data_hex,
                    final_chunk,
                } => {
                    if final_chunk_seen || sequence != expected_sequence {
                        return Err(FirecrackerError::InvalidApiResponse(
                            "sequência de artefatos divergente".into(),
                        ));
                    }
                    if data_hex.len() % 2 != 0 {
                        return Err(FirecrackerError::InvalidApiResponse(
                            "chunk de artefato hexadecimal inválido".into(),
                        ));
                    }
                    let chunk = hex::decode(&data_hex).map_err(|_| {
                        FirecrackerError::InvalidApiResponse(
                            "chunk de artefato não é hexadecimal".into(),
                        )
                    })?;
                    if chunk.is_empty()
                        || chunk.len() > PROJECT_ARTIFACT_CHUNK_BYTES
                        || (!final_chunk && chunk.len() != PROJECT_ARTIFACT_CHUNK_BYTES)
                    {
                        return Err(FirecrackerError::InvalidApiResponse(
                            "chunk de artefato fora do limite contratado".into(),
                        ));
                    }
                    if artifacts.len().saturating_add(chunk.len()) as u64
                        > context.artifact_bytes_limit.min(PROJECT_ARTIFACT_MAX_BYTES)
                    {
                        return Err(FirecrackerError::InvalidApiResponse(
                            "artefatos excedem o limite contratado".into(),
                        ));
                    }
                    artifacts.extend_from_slice(&chunk);
                    expected_sequence = expected_sequence.checked_add(1).ok_or_else(|| {
                        FirecrackerError::InvalidApiResponse(
                            "sequência de artefatos excedeu o limite".into(),
                        )
                    })?;
                    final_chunk_seen = final_chunk;
                }
                ProjectGuestFrame::Result(result) => break Ok(result),
            }
        }
    })
    .await
    .map_err(|_| {
        FirecrackerError::InvalidApiResponse("tempo esgotado aguardando projeto".into())
    })??;
    if !artifacts.is_empty() && !final_chunk_seen {
        return Err(FirecrackerError::InvalidApiResponse(
            "pacote de artefatos terminou sem chunk final".into(),
        ));
    }
    vm.touch_activity().await;
    Ok((result, artifacts, started.elapsed().as_millis()))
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

fn valid_package_path(path: &str) -> bool {
    !path.is_empty() && path.len() <= 128 && path.split('/').all(valid_path_component)
}

fn valid_script_entry(path: &str) -> bool {
    valid_package_path(path) && (path.ends_with(".js") || path.ends_with(".mjs"))
}

fn valid_entry_for_format(entry_name: &str, package_format: ProjectPackageFormat) -> bool {
    match package_format {
        ProjectPackageFormat::Executable => valid_path_component(entry_name),
        ProjectPackageFormat::TarStatic => valid_package_path(entry_name),
        ProjectPackageFormat::Node22Script => valid_script_entry(entry_name),
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ProjectArtifactFile {
    pub path: String,
    pub size_bytes: u64,
    pub sha256: String,
    #[serde(skip)]
    pub bytes: Vec<u8>,
}

fn tar_number(field: &[u8]) -> Result<u64> {
    let end = field
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(field.len());
    let text = std::str::from_utf8(&field[..end])
        .map_err(|_| {
            FirecrackerError::InvalidApiResponse("campo octal do artefato inválido".into())
        })?
        .trim();
    if text.is_empty() {
        return Ok(0);
    }
    if text.len() > 21 || !text.bytes().all(|byte| matches!(byte, b'0'..=b'7')) {
        return Err(FirecrackerError::InvalidApiResponse(
            "campo octal do artefato inválido".into(),
        ));
    }
    u64::from_str_radix(text, 8).map_err(|_| {
        FirecrackerError::InvalidApiResponse("campo octal do artefato excede limite".into())
    })
}

fn tar_text(field: &[u8]) -> Result<String> {
    let end = field
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(field.len());
    std::str::from_utf8(&field[..end])
        .map(str::to_string)
        .map_err(|_| FirecrackerError::InvalidApiResponse("nome de artefato não é UTF-8".into()))
}

fn validate_tar_checksum(header: &[u8]) -> Result<()> {
    let stored = tar_number(&header[148..156])?;
    let calculated = header
        .iter()
        .enumerate()
        .map(|(index, byte)| {
            if (148..156).contains(&index) {
                u32::from(b' ')
            } else {
                u32::from(*byte)
            }
        })
        .sum::<u32>();
    if u64::from(calculated) != stored {
        return Err(FirecrackerError::InvalidApiResponse(
            "checksum do pacote de artefatos diverge".into(),
        ));
    }
    Ok(())
}

fn valid_artifact_path(path: &str) -> bool {
    !path.is_empty() && path.len() <= 128 && path.split('/').all(valid_path_component)
}

pub fn validate_project_artifact_tar(bytes: &[u8]) -> Result<Vec<ProjectArtifactFile>> {
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    if bytes.len() as u64 > PROJECT_ARTIFACT_MAX_BYTES {
        return Err(FirecrackerError::InvalidApiResponse(
            "pacote de artefatos excede o limite".into(),
        ));
    }
    let mut files = Vec::new();
    let mut paths = std::collections::BTreeSet::new();
    let mut offset = 0_usize;
    let mut total_bytes = 0_u64;
    let mut seen_end = false;
    while offset.saturating_add(512) <= bytes.len() {
        let header = &bytes[offset..offset + 512];
        if header.iter().all(|byte| *byte == 0) {
            if bytes[offset..].len() < 1024 || !bytes[offset..].iter().all(|byte| *byte == 0) {
                return Err(FirecrackerError::InvalidApiResponse(
                    "final do pacote de artefatos inválido".into(),
                ));
            }
            seen_end = true;
            break;
        }
        validate_tar_checksum(header)?;
        let mut name = tar_text(&header[0..100])?;
        let prefix = tar_text(&header[345..500])?;
        if !prefix.is_empty() {
            name = format!("{prefix}/{name}");
        }
        if !valid_artifact_path(&name) || !paths.insert(name.clone()) {
            return Err(FirecrackerError::InvalidApiResponse(
                "caminho de artefato inseguro ou repetido".into(),
            ));
        }
        if header[156] != b'0' && header[156] != 0 {
            return Err(FirecrackerError::InvalidApiResponse(
                "tipo de artefato não permitido".into(),
            ));
        }
        let size = tar_number(&header[124..136])?;
        if size > PROJECT_ARTIFACT_MAX_FILE_BYTES {
            return Err(FirecrackerError::InvalidApiResponse(
                "arquivo de artefato fora do limite".into(),
            ));
        }
        total_bytes = total_bytes.saturating_add(size);
        if files.len() as u32 >= PROJECT_ARTIFACT_MAX_FILES
            || total_bytes > PROJECT_ARTIFACT_MAX_BYTES
        {
            return Err(FirecrackerError::InvalidApiResponse(
                "artefatos excedem os limites contratados".into(),
            ));
        }
        let data_start = offset.checked_add(512).ok_or_else(|| {
            FirecrackerError::InvalidApiResponse("pacote de artefatos excede offset".into())
        })?;
        let data_end = data_start
            .checked_add(usize::try_from(size).map_err(|_| {
                FirecrackerError::InvalidApiResponse("arquivo de artefato grande demais".into())
            })?)
            .ok_or_else(|| {
                FirecrackerError::InvalidApiResponse("arquivo de artefato excede offset".into())
            })?;
        if data_end > bytes.len() {
            return Err(FirecrackerError::InvalidApiResponse(
                "arquivo de artefato truncado".into(),
            ));
        }
        let content = bytes[data_start..data_end].to_vec();
        files.push(ProjectArtifactFile {
            sha256: hex::encode(Sha256::digest(&content)),
            size_bytes: size,
            path: name,
            bytes: content,
        });
        let padded = size
            .checked_add(511)
            .ok_or_else(|| FirecrackerError::InvalidApiResponse("padding inválido".into()))?
            / 512
            * 512;
        offset = data_start
            .checked_add(usize::try_from(padded).map_err(|_| {
                FirecrackerError::InvalidApiResponse("padding grande demais".into())
            })?)
            .ok_or_else(|| {
                FirecrackerError::InvalidApiResponse("pacote de artefatos excede offset".into())
            })?;
    }
    if !seen_end {
        return Err(FirecrackerError::InvalidApiResponse(
            "pacote de artefatos sem bloco final".into(),
        ));
    }
    Ok(files)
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
    if input.commands.is_empty()
        || input.commands.len() > PROJECT_MAX_COMMANDS
        || input.commands.len() != input.work.commands.len()
        || (input.package_format == ProjectPackageFormat::Executable && input.commands.len() != 1)
    {
        return Err(FirecrackerError::InvalidSpec(
            "pipeline de projeto fora do limite contratado".into(),
        ));
    }
    if input
        .commands
        .iter()
        .flat_map(|command| command.args.iter())
        .map(String::len)
        .sum::<usize>()
        > 2048
    {
        return Err(FirecrackerError::InvalidSpec(
            "argumentos agregados do pipeline excedem o contrato".into(),
        ));
    }
    for (run_command, contracted) in input.commands.iter().zip(input.work.commands.iter()) {
        if !valid_entry_for_format(&run_command.entry_name, input.package_format) {
            return Err(FirecrackerError::InvalidSpec(
                "nome de entrada inseguro".into(),
            ));
        }
        let contracted_program_match = match input.package_format {
            ProjectPackageFormat::Executable | ProjectPackageFormat::TarStatic => {
                contracted.program == run_command.entry_name
            }
            ProjectPackageFormat::Node22Script => contracted.program == "runtime:node22",
        };
        if !contracted_program_match
            || contracted.working_dir != "/work"
            || contracted.args != run_command.args
            || contracted.package_entry.as_deref() != Some(run_command.entry_name.as_str())
        {
            return Err(FirecrackerError::InvalidSpec(
                "comando contratado diverge da entrada confinada".into(),
            ));
        }
        if !valid_command_args(&run_command.args) {
            return Err(FirecrackerError::InvalidSpec(
                "argumentos do comando fora do limite contratado".into(),
            ));
        }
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
        || input.work.output.max_total_bytes > PROJECT_ARTIFACT_MAX_BYTES
        || input.work.output.max_artifacts > PROJECT_ARTIFACT_MAX_FILES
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
    spec.rootfs_read_only = input.read_only_rootfs;
    spec.validate()?;

    let operation_id = input.work.operation_id;
    let credential = if let Some(credential) = input.credential.clone() {
        if credential.operation_id != input.work.operation_id
            || credential.lease_generation != 1
            || credential.expires_at_unix <= now_unix()
            || credential.token.len() != 64
            || !credential
                .token
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit())
        {
            return Err(FirecrackerError::InvalidSpec(
                "credencial pré-emitida diverge da operação de projeto".into(),
            ));
        }
        credential
    } else {
        let Some(control_secret) = input.control_secret.as_ref() else {
            return Err(FirecrackerError::InvalidSpec(
                "credencial de controle ausente para projeto".into(),
            ));
        };
        issue_credential(&input.work, control_secret, 1, 60, now_unix())
            .map_err(|error| FirecrackerError::InvalidSpec(error.to_string()))?
    };
    let file_artifacts_allowed = input
        .work
        .output
        .allowed_artifact_kinds
        .iter()
        .any(|kind| kind == "file");
    let context = ProjectWorkContext {
        operation_id,
        lease_generation: credential.lease_generation,
        workspace_opaque: input.work.workspace_opaque.clone(),
        credential_token: credential.token.clone(),
        credential_expires_at_unix: credential.expires_at_unix,
        package_format: input.package_format,
        commands: input
            .commands
            .iter()
            .map(|command| ProjectCommandContext {
                entry_name: command.entry_name.clone(),
                args: command.args.clone(),
            })
            .collect(),
        payload_digest: payload_digest.clone(),
        payload_bytes: input.payload.len() as u64,
        protocol_version: PROJECT_PROTOCOL_VERSION,
        wall_timeout_ms: input.wall_timeout.as_millis() as u64,
        cpu_seconds: input.cpu_seconds,
        max_processes: input.max_processes,
        memory_bytes: input.memory_bytes,
        output_bytes: input.output_bytes,
        artifact_bytes_limit: if file_artifacts_allowed {
            input.work.output.max_total_bytes
        } else {
            0
        },
        artifact_count_limit: if file_artifacts_allowed {
            input.work.output.max_artifacts
        } else {
            0
        },
    };

    let started = Instant::now();
    let vm = orchestrator.create_microvm(spec).await?;
    let boot_config_ms = started.elapsed().as_millis();
    let exchange = exchange_with_project(&vm, &context, &input.payload).await;
    let log_tail = crate::tail_text(&vm.jail_root().join("firecracker.log"), 8000).await;
    let microvm_id = vm.id();
    let receipt: DestroyReceipt = vm.destroy().await?;
    let (result, artifacts_tar, channel_ms) = exchange.map_err(|error| {
        if log_tail.trim().is_empty() {
            error
        } else {
            FirecrackerError::InvalidApiResponse(format!("{error}; log do convidado: {log_tail}"))
        }
    })?;
    let artifact_files = validate_project_artifact_tar(&artifacts_tar)?;
    if !artifact_files.is_empty() && !file_artifacts_allowed {
        return Err(FirecrackerError::InvalidApiResponse(
            "artefato de arquivo retornou fora da política contratada".into(),
        ));
    }
    if artifact_files.len() as u32 > context.artifact_count_limit {
        return Err(FirecrackerError::InvalidApiResponse(
            "quantidade de artefatos excede a política contratada".into(),
        ));
    }
    validate_result(
        &result,
        ProjectResultValidation {
            operation_id,
            lease_generation: 1,
            credential_token: &credential.token,
            output_bytes: context.output_bytes,
            artifacts_tar: &artifacts_tar,
            artifact_file_count: artifact_files.len() as u32,
            expected_commands: &context.commands,
        },
    )?;
    Ok(ProjectRunOutput {
        operation_id,
        microvm_id,
        result,
        artifact_files,
        artifacts_tar,
        boot_config_ms,
        channel_ms,
        total_ms: started.elapsed().as_millis(),
        destroyed_at_epoch_seconds: receipt.destroyed_at_epoch_seconds,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_tar(entries: &[(&str, u8, &[u8])]) -> Vec<u8> {
        fn octal(field: &mut [u8], value: u64) {
            let text = format!("{:0width$o}", value, width = field.len() - 1);
            field[..text.len()].copy_from_slice(text.as_bytes());
        }
        let mut archive = Vec::new();
        for (name, typeflag, content) in entries {
            let mut header = [0_u8; 512];
            header[..name.len()].copy_from_slice(name.as_bytes());
            octal(&mut header[100..108], 0o400);
            octal(&mut header[124..136], content.len() as u64);
            header[148..156].fill(b' ');
            header[156] = *typeflag;
            header[257..263].copy_from_slice(b"ustar\0");
            header[263..265].copy_from_slice(b"00");
            let checksum = header.iter().map(|byte| u32::from(*byte)).sum::<u32>();
            let checksum_text = format!("{checksum:06o}\0 ");
            header[148..156].copy_from_slice(checksum_text.as_bytes());
            archive.extend_from_slice(&header);
            archive.extend_from_slice(content);
            archive.extend_from_slice(&vec![0_u8; (512 - content.len() % 512) % 512]);
        }
        archive.extend_from_slice(&[0_u8; 1024]);
        archive
    }

    #[test]
    fn artefato_tar_valido_e_rejeicoes_de_seguranca() {
        let valid = test_tar(&[("out/empty.bin", b'0', b""), ("out/data.bin", b'0', b"abc")]);
        let files = validate_project_artifact_tar(&valid).unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(files[1].bytes, b"abc");

        let traversal = test_tar(&[("../evil", b'0', b"x")]);
        assert!(validate_project_artifact_tar(&traversal).is_err());
        let link = test_tar(&[("out/link", b'2', b"")]);
        assert!(validate_project_artifact_tar(&link).is_err());
        let mut corrupted = test_tar(&[("out/data.bin", b'0', b"abc")]);
        corrupted[0] = b'z';
        assert!(validate_project_artifact_tar(&corrupted).is_err());
    }

    #[test]
    fn resultado_alterado_e_recusado() {
        let operation_id = Uuid::new_v4();
        let token = "token-sintetico";
        let stdout_digest = hex::encode(Sha256::digest(b"saida"));
        let stderr_digest = hex::encode(Sha256::digest(b""));
        let command_result = fio_guest_protocol::ProjectCommandResult {
            index: 0,
            entry_name: "test.js".into(),
            exit_code: Some(0),
            timed_out: false,
            stdout: "saida".into(),
            stderr: String::new(),
            truncated: false,
            stdout_digest: stdout_digest.clone(),
            stderr_digest: stderr_digest.clone(),
            duration_ms: 1,
        };
        let expected_commands = vec![ProjectCommandContext {
            entry_name: "test.js".into(),
            args: vec![],
        }];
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
                artifact_bytes: 0,
                artifact_count: 0,
                artifact_digest: hex::encode(Sha256::digest(b"")),
                commands: vec![(&command_result).into()],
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
            artifact_bytes: 0,
            artifact_count: 0,
            artifact_digest: hex::encode(Sha256::digest(b"")),
            commands: vec![command_result],
            response_auth: auth,
        };
        let validation = ProjectResultValidation {
            operation_id,
            lease_generation: 1,
            credential_token: token,
            output_bytes: 4096,
            artifacts_tar: b"",
            artifact_file_count: 0,
            expected_commands: &expected_commands,
        };
        validate_result(&result, validation).unwrap();
        result.stdout.push('!');
        assert!(validate_result(&result, validation).is_err());
    }
}
