use fio_guest_protocol::{
    PROJECT_ARTIFACT_CHUNK_BYTES, PROJECT_ARTIFACT_MAX_BYTES, PROJECT_ARTIFACT_MAX_FILE_BYTES,
    PROJECT_ARTIFACT_MAX_FILES, PROJECT_MAX_COMMANDS, PROJECT_PAYLOAD_CHUNK_BYTES,
    PROJECT_PAYLOAD_MAX_BYTES, PROJECT_PROTOCOL_VERSION, PROJECT_VSOCK_PORT, ProjectCommandContext,
    ProjectCommandResult, ProjectGuestFrame, ProjectHostFrame, ProjectPackageFormat, ProjectResult,
    ProjectResultAuthFields, ProjectWorkContext, compute_project_auth, encode_frame,
    frame_payload_length,
};
use sha2::{Digest, Sha256};
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::os::unix::fs::symlink;
use std::os::unix::io::FromRawFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn fail(message: &str) -> ! {
    eprintln!("fio-guest-project: {message}");
    power_off()
}

fn power_off() -> ! {
    std::thread::sleep(Duration::from_millis(200));
    unsafe {
        libc::syscall(
            libc::SYS_reboot,
            libc::LINUX_REBOOT_MAGIC1,
            libc::LINUX_REBOOT_MAGIC2,
            libc::LINUX_REBOOT_CMD_POWER_OFF,
            0,
        );
    }
    loop {
        std::thread::park();
    }
}

fn read_frame<T: serde::de::DeserializeOwned>(stream: &mut UnixStream) -> Result<T, String> {
    let mut prefix = [0_u8; 4];
    stream
        .read_exact(&mut prefix)
        .map_err(|error| format!("falha ao ler prefixo: {error}"))?;
    let length = frame_payload_length(&prefix).map_err(str::to_string)?;
    let mut payload = vec![0_u8; length];
    stream
        .read_exact(&mut payload)
        .map_err(|error| format!("falha ao ler quadro: {error}"))?;
    serde_json::from_slice(&payload).map_err(|error| format!("quadro inválido: {error}"))
}

fn write_frame<T: serde::Serialize>(stream: &mut UnixStream, value: &T) -> Result<(), String> {
    let frame = encode_frame(value).map_err(|error| format!("não serializou quadro: {error}"))?;
    stream
        .write_all(&frame)
        .and_then(|_| stream.flush())
        .map_err(|error| format!("falha ao responder: {error}"))
}

fn listen_vsock() -> Result<UnixStream, String> {
    let socket = unsafe { libc::socket(libc::AF_VSOCK, libc::SOCK_STREAM, 0) };
    if socket < 0 {
        return Err(format!("socket vsock: {}", std::io::Error::last_os_error()));
    }
    let address = libc::sockaddr_vm {
        svm_family: libc::AF_VSOCK as libc::sa_family_t,
        svm_reserved1: 0,
        svm_port: PROJECT_VSOCK_PORT,
        svm_cid: libc::VMADDR_CID_ANY,
        svm_zero: [0; 4],
    };
    if unsafe {
        libc::bind(
            socket,
            &address as *const libc::sockaddr_vm as *const libc::sockaddr,
            std::mem::size_of::<libc::sockaddr_vm>() as libc::socklen_t,
        )
    } != 0
    {
        return Err(format!("bind vsock: {}", std::io::Error::last_os_error()));
    }
    if unsafe { libc::listen(socket, 1) } != 0 {
        return Err(format!("listen vsock: {}", std::io::Error::last_os_error()));
    }
    let accepted = unsafe {
        libc::accept4(
            socket,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            libc::SOCK_CLOEXEC,
        )
    };
    if accepted < 0 {
        return Err(format!("accept vsock: {}", std::io::Error::last_os_error()));
    }
    unsafe { libc::close(socket) };
    Ok(unsafe { UnixStream::from_raw_fd(accepted) })
}

fn valid_hex64(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn read_payload(stream: &mut UnixStream, context: &ProjectWorkContext) -> Result<Vec<u8>, String> {
    let mut payload = Vec::new();
    let mut expected_sequence = 0_u32;
    loop {
        let frame = read_frame::<ProjectHostFrame>(stream)?;
        let ProjectHostFrame::PayloadChunk {
            sequence,
            data_hex,
            final_chunk,
        } = frame
        else {
            return Err("contexto de trabalho repetido no canal de payload".into());
        };
        if sequence != expected_sequence {
            return Err(format!(
                "sequência de payload divergente: esperada {expected_sequence}, recebida {sequence}"
            ));
        }
        if data_hex.len() % 2 != 0 {
            return Err("chunk de payload hexadecimal inválido".into());
        }
        let chunk = hex::decode(&data_hex).map_err(|_| "chunk não é hexadecimal".to_string())?;
        if chunk.is_empty()
            || chunk.len() > PROJECT_PAYLOAD_CHUNK_BYTES
            || (!final_chunk && chunk.len() != PROJECT_PAYLOAD_CHUNK_BYTES)
        {
            return Err("chunk de payload fora do limite contratado".into());
        }
        if payload.len().saturating_add(chunk.len()) as u64 > context.payload_bytes {
            return Err("payload excedeu o tamanho anunciado".into());
        }
        payload.extend_from_slice(&chunk);
        expected_sequence = expected_sequence
            .checked_add(1)
            .ok_or_else(|| "sequência de payload excedeu o limite".to_string())?;
        if final_chunk {
            if payload.len() as u64 != context.payload_bytes {
                return Err("tamanho final do payload diverge do contrato".into());
            }
            break;
        }
    }
    if payload.len() as u64 > PROJECT_PAYLOAD_MAX_BYTES {
        return Err("payload excede o limite do protocolo".into());
    }
    let digest = hex::encode(Sha256::digest(&payload));
    if digest != context.payload_digest {
        return Err("digest do payload diverge dentro do convidado".into());
    }
    Ok(payload)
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

fn valid_package_path(path: &str) -> bool {
    !path.is_empty() && path.len() <= 128 && path.split('/').all(valid_path_component)
}

fn valid_script_entry(path: &str) -> bool {
    valid_package_path(path) && (path.ends_with(".js") || path.ends_with(".mjs"))
}

fn tar_number(field: &[u8]) -> Result<u64, String> {
    let end = field
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(field.len());
    let text = std::str::from_utf8(&field[..end])
        .map_err(|_| "campo octal do pacote não é texto".to_string())?
        .trim();
    if text.is_empty() {
        return Ok(0);
    }
    if text.len() > 21 || !text.bytes().all(|byte| matches!(byte, b'0'..=b'7')) {
        return Err("campo octal do pacote inválido".into());
    }
    u64::from_str_radix(text, 8).map_err(|_| "campo octal excede o limite".into())
}

fn tar_text(field: &[u8]) -> Result<String, String> {
    let end = field
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(field.len());
    std::str::from_utf8(&field[..end])
        .map(str::to_string)
        .map_err(|_| "nome do pacote não é UTF-8".into())
}

fn validate_tar_checksum(header: &[u8]) -> Result<(), String> {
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
        return Err("checksum do pacote diverge".into());
    }
    Ok(())
}

fn extract_tar_static(
    payload: &[u8],
    entry_names: &[String],
    entry_requires_exec: bool,
    runtime_script: bool,
) -> Result<(), String> {
    if entry_names.is_empty()
        || entry_names
            .iter()
            .any(|entry_name| !valid_package_path(entry_name))
    {
        return Err("caminho de entrada do pacote inseguro".into());
    }
    let mut offset = 0_usize;
    let mut seen_end = false;
    let mut file_count = 0_u32;
    let mut extracted_bytes = 0_u64;
    let mut missing_entries = entry_names
        .iter()
        .cloned()
        .collect::<std::collections::BTreeSet<_>>();
    let mut paths = std::collections::BTreeSet::new();
    while offset.saturating_add(512) <= payload.len() {
        let header = &payload[offset..offset + 512];
        if header.iter().all(|byte| *byte == 0) {
            if !payload[offset..].iter().all(|byte| *byte == 0) {
                return Err("dado não nulo após o fim do pacote".into());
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
        let typeflag = header[156];
        if typeflag == b'5' {
            while name.ends_with('/') {
                name.pop();
            }
        }
        if !valid_package_path(&name) || !paths.insert(name.clone()) {
            return Err("caminho de pacote inseguro ou repetido".into());
        }
        if runtime_script && (name == "node_modules" || name.starts_with("node_modules/")) {
            return Err("pacote de script não pode substituir dependências do runtime".into());
        }
        let mode = tar_number(&header[100..108])? & 0o777;
        let size = tar_number(&header[124..136])?;
        if size > PROJECT_PAYLOAD_MAX_BYTES
            || extracted_bytes.saturating_add(size) > PROJECT_PAYLOAD_MAX_BYTES
        {
            return Err("conteúdo extraído excede o limite do pacote".into());
        }
        extracted_bytes = extracted_bytes.saturating_add(size);
        let data_start = offset
            .checked_add(512)
            .ok_or_else(|| "pacote excede offset".to_string())?;
        let data_end = data_start
            .checked_add(
                usize::try_from(size).map_err(|_| "arquivo do pacote grande demais".to_string())?,
            )
            .ok_or_else(|| "arquivo do pacote excede offset".to_string())?;
        if data_end > payload.len() {
            return Err("arquivo do pacote truncado".into());
        }
        let target = format!("/work/{name}");
        file_count = file_count.saturating_add(1);
        if file_count > 64 {
            return Err("pacote excede o limite de arquivos".into());
        }
        match typeflag {
            0 | b'0' => {
                if let Some(parent) = std::path::Path::new(&target).parent() {
                    std::fs::create_dir_all(parent)
                        .map_err(|error| format!("criar diretório do pacote: {error}"))?;
                }
                std::fs::write(&target, &payload[data_start..data_end])
                    .map_err(|error| format!("extrair arquivo do pacote: {error}"))?;
                let mut permissions = std::fs::metadata(&target)
                    .map_err(|error| format!("metadados do arquivo extraído: {error}"))?
                    .permissions();
                use std::os::unix::fs::PermissionsExt;
                permissions.set_mode(u32::try_from(mode).unwrap_or(0o500));
                std::fs::set_permissions(&target, permissions)
                    .map_err(|error| format!("permissões do arquivo extraído: {error}"))?;
                if missing_entries.contains(&name) && (!entry_requires_exec || mode & 0o111 != 0) {
                    missing_entries.remove(&name);
                }
            }
            b'5' => {
                if size != 0 {
                    return Err("diretório do pacote com conteúdo".into());
                }
                std::fs::create_dir_all(&target)
                    .map_err(|error| format!("criar diretório declarado do pacote: {error}"))?;
            }
            _ => return Err("pacote contém tipo não permitido".into()),
        }
        let padded = size
            .checked_add(511)
            .ok_or_else(|| "arquivo excede padding".to_string())?
            / 512
            * 512;
        offset = data_start
            .checked_add(usize::try_from(padded).map_err(|_| "padding grande demais".to_string())?)
            .ok_or_else(|| "pacote excede offset final".to_string())?;
    }
    if !seen_end {
        return Err("pacote sem bloco final".into());
    }
    if !missing_entries.is_empty() {
        return Err("entrada contratada ausente ou sem permissão necessária".into());
    }
    Ok(())
}

fn visit_artifact_dir(
    directory: &Path,
    prefix: &str,
    depth: u8,
    files: &mut Vec<(String, Vec<u8>)>,
    total_bytes: &mut u64,
    byte_limit: u64,
    count_limit: u32,
) -> Result<(), String> {
    if depth > 8 {
        return Err("árvore de artefatos excede a profundidade contratada".into());
    }
    let entries = std::fs::read_dir(directory)
        .map_err(|error| format!("ler diretório de artefatos: {error}"))?;
    for entry in entries {
        let entry = entry.map_err(|error| format!("ler entrada de artefato: {error}"))?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| "nome de artefato não é UTF-8".to_string())?;
        let relative = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        if !valid_package_path(&relative) {
            return Err("caminho de artefato inseguro".into());
        }
        let metadata = entry
            .metadata()
            .map_err(|error| format!("metadados de artefato: {error}"))?;
        if metadata.file_type().is_symlink() {
            return Err("link simbólico não é permitido em artefatos".into());
        }
        if metadata.file_type().is_dir() {
            visit_artifact_dir(
                &entry.path(),
                &relative,
                depth + 1,
                files,
                total_bytes,
                byte_limit,
                count_limit,
            )?;
            continue;
        }
        if !metadata.file_type().is_file() {
            return Err("tipo de artefato não permitido".into());
        }
        if metadata.len() > PROJECT_ARTIFACT_MAX_FILE_BYTES || metadata.len() > byte_limit {
            return Err("arquivo de artefato fora do limite contratado".into());
        }
        if files.len() as u32 >= count_limit.min(PROJECT_ARTIFACT_MAX_FILES) {
            return Err("quantidade de artefatos excede o limite contratado".into());
        }
        *total_bytes = total_bytes.saturating_add(metadata.len());
        if *total_bytes > byte_limit.min(PROJECT_ARTIFACT_MAX_BYTES) {
            return Err("artefatos excedem o limite total contratado".into());
        }
        let bytes =
            std::fs::read(entry.path()).map_err(|error| format!("ler artefato: {error}"))?;
        files.push((relative, bytes));
    }
    Ok(())
}

fn collect_artifact_files(
    byte_limit: u64,
    count_limit: u32,
) -> Result<Vec<(String, Vec<u8>)>, String> {
    let root = Path::new("/work/out");
    if !root.exists() {
        return Ok(Vec::new());
    }
    let metadata = std::fs::symlink_metadata(root)
        .map_err(|error| format!("metadados do diretório de artefatos: {error}"))?;
    if !metadata.file_type().is_dir() || metadata.file_type().is_symlink() {
        return Err("saída de artefatos não é um diretório regular".into());
    }
    let mut files = Vec::new();
    let mut total_bytes = 0_u64;
    visit_artifact_dir(
        root,
        "",
        0,
        &mut files,
        &mut total_bytes,
        byte_limit.min(PROJECT_ARTIFACT_MAX_BYTES),
        count_limit.min(PROJECT_ARTIFACT_MAX_FILES),
    )?;
    files.sort_by(|left, right| left.0.cmp(&right.0));
    Ok(files)
}

fn write_octal(field: &mut [u8], value: u64) {
    let width = field.len().saturating_sub(1);
    let text = format!("{:0width$o}", value, width = width);
    let bytes = text.as_bytes();
    let copy_len = bytes.len().min(field.len());
    field[..copy_len].copy_from_slice(&bytes[..copy_len]);
}

fn artifact_tar_header(path: &str, size: u64) -> Result<[u8; 512], String> {
    let mut header = [0_u8; 512];
    let (name, prefix) = if path.len() <= 100 {
        (path.to_string(), String::new())
    } else {
        let mut selected = None;
        for (index, byte) in path.bytes().enumerate() {
            if byte == b'/' {
                let prefix = &path[..index];
                let name = &path[index + 1..];
                if prefix.len() <= 155 && name.len() <= 100 {
                    selected = Some((name.to_string(), prefix.to_string()));
                }
            }
        }
        selected.ok_or_else(|| "caminho de artefato não cabe no formato tar".to_string())?
    };
    header[..name.len()].copy_from_slice(name.as_bytes());
    write_octal(&mut header[100..108], 0o400);
    write_octal(&mut header[108..116], 65534);
    write_octal(&mut header[116..124], 65534);
    write_octal(&mut header[124..136], size);
    write_octal(&mut header[136..148], 0);
    header[148..156].fill(b' ');
    header[156] = b'0';
    header[257..263].copy_from_slice(b"ustar\0");
    header[263..265].copy_from_slice(b"00");
    if !prefix.is_empty() {
        header[345..345 + prefix.len()].copy_from_slice(prefix.as_bytes());
    }
    let checksum = header.iter().map(|byte| u32::from(*byte)).sum::<u32>();
    let checksum_text = format!("{checksum:06o}\0 ");
    header[148..156].copy_from_slice(checksum_text.as_bytes());
    Ok(header)
}

fn pack_artifacts(files: &[(String, Vec<u8>)], max_bytes: u64) -> Result<Vec<u8>, String> {
    if files.is_empty() {
        return Ok(Vec::new());
    }
    let mut archive = Vec::new();
    for (path, bytes) in files {
        let padding = (512 - (bytes.len() % 512)) % 512;
        let projected = archive.len() as u64 + 512 + bytes.len() as u64 + padding as u64 + 1024;
        if projected > max_bytes.min(PROJECT_ARTIFACT_MAX_BYTES) {
            return Err("pacote de artefatos excede o limite".into());
        }
        archive.extend_from_slice(&artifact_tar_header(path, bytes.len() as u64)?);
        archive.extend_from_slice(bytes);
        archive.extend_from_slice(&vec![0_u8; padding]);
    }
    archive.extend_from_slice(&[0_u8; 1024]);
    Ok(archive)
}

fn collect_artifacts(byte_limit: u64, count_limit: u32) -> Result<(Vec<u8>, u32), String> {
    if byte_limit == 0 || count_limit == 0 {
        return Ok((Vec::new(), 0));
    }
    let files = collect_artifact_files(byte_limit, count_limit)?;
    let count = files.len() as u32;
    Ok((pack_artifacts(&files, byte_limit)?, count))
}

fn valid_command_args(args: &[String]) -> bool {
    args.len() <= 16
        && args.iter().map(String::len).sum::<usize>() <= 1024
        && args
            .iter()
            .all(|arg| !arg.is_empty() && arg.len() <= 128 && !arg.contains('\0'))
}

fn valid_entry_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && name.len() <= 64
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

fn read_capped(file: &mut std::fs::File, limit: u64) -> Result<(Vec<u8>, bool), String> {
    let mut bytes = Vec::new();
    let take = std::io::Read::by_ref(&mut *file)
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|error| format!("ler saída: {error}"))?;
    let truncated = take as u64 > limit;
    if truncated {
        bytes.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
    }
    Ok((bytes, truncated))
}

fn terminate_remaining_processes() {
    let self_pid = unsafe { libc::getpid() };
    for _ in 0..100 {
        loop {
            let mut status = 0;
            let reaped = unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) };
            if reaped <= 0 {
                break;
            }
        }
        let mut found = false;
        if let Ok(entries) = std::fs::read_dir("/proc") {
            for entry in entries.flatten() {
                let Some(pid) = entry
                    .file_name()
                    .to_str()
                    .and_then(|name| name.parse::<i32>().ok())
                else {
                    continue;
                };
                if pid == self_pid {
                    continue;
                }
                unsafe {
                    if libc::kill(pid, 0) == 0 {
                        libc::kill(pid, libc::SIGKILL);
                        found = true;
                    }
                }
            }
        }
        if !found {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn valid_entry_for_format(package_format: ProjectPackageFormat, entry_name: &str) -> bool {
    match package_format {
        ProjectPackageFormat::Executable => valid_entry_name(entry_name),
        ProjectPackageFormat::TarStatic => valid_package_path(entry_name),
        ProjectPackageFormat::Node22Script => valid_script_entry(entry_name),
    }
}

struct SpawnedCommandResult {
    exit_code: Option<i32>,
    timed_out: bool,
    execution_error: String,
    stdout_read: std::fs::File,
    stderr_read: std::fs::File,
}

fn finalize_command_result(
    index: u32,
    entry_name: &str,
    outcome: SpawnedCommandResult,
    output_bytes: u64,
    started: Instant,
) -> ProjectCommandResult {
    let SpawnedCommandResult {
        exit_code,
        timed_out,
        execution_error,
        mut stdout_read,
        mut stderr_read,
    } = outcome;
    let (stdout, stdout_truncated) =
        read_capped(&mut stdout_read, output_bytes).unwrap_or_else(|_| (Vec::new(), false));
    let (stderr, stderr_truncated) =
        read_capped(&mut stderr_read, output_bytes).unwrap_or_else(|_| (Vec::new(), false));
    let mut stderr_bytes = stderr;
    if !execution_error.is_empty() {
        if !stderr_bytes.is_empty() {
            stderr_bytes.push(b'\n');
        }
        stderr_bytes.extend_from_slice(execution_error.as_bytes());
    }
    let stdout_text = String::from_utf8_lossy(&stdout).to_string();
    let stderr_text = String::from_utf8_lossy(&stderr_bytes).to_string();
    ProjectCommandResult {
        index,
        entry_name: entry_name.to_string(),
        exit_code,
        timed_out,
        stdout_digest: hex::encode(Sha256::digest(stdout_text.as_bytes())),
        stderr_digest: hex::encode(Sha256::digest(stderr_text.as_bytes())),
        stdout: stdout_text,
        stderr: stderr_text,
        truncated: stdout_truncated || stderr_truncated,
        duration_ms: started.elapsed().as_millis() as u64,
    }
}

fn empty_command_result(
    index: u32,
    entry_name: &str,
    error: &str,
    timed_out: bool,
) -> ProjectCommandResult {
    let stderr_text = error.to_string();
    ProjectCommandResult {
        index,
        entry_name: entry_name.to_string(),
        exit_code: None,
        timed_out,
        stdout: String::new(),
        stderr_digest: hex::encode(Sha256::digest(stderr_text.as_bytes())),
        stderr: stderr_text,
        stdout_digest: hex::encode(Sha256::digest([])),
        truncated: false,
        duration_ms: 0,
    }
}

fn spawn_project_command(
    context: &ProjectWorkContext,
    command_spec: &ProjectCommandContext,
    index: u32,
    wall_timeout_ms: u64,
    cpu_seconds: u64,
) -> Result<SpawnedCommandResult, String> {
    let runtime_script = context.package_format == ProjectPackageFormat::Node22Script;
    let program = if runtime_script {
        "/opt/node/bin/node".to_string()
    } else {
        format!("/work/{}", command_spec.entry_name)
    };
    let stdout_path = format!("/work/stdout-{index}");
    let stderr_path = format!("/work/stderr-{index}");
    let stdout_file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(&stdout_path)
        .map_err(|error| format!("stdout: {error}"))?;
    let stderr_file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(&stderr_path)
        .map_err(|error| format!("stderr: {error}"))?;
    let stdout_read = OpenOptions::new()
        .read(true)
        .open(&stdout_path)
        .map_err(|error| format!("leitura de stdout: {error}"))?;
    let stderr_read = OpenOptions::new()
        .read(true)
        .open(&stderr_path)
        .map_err(|error| format!("leitura de stderr: {error}"))?;

    let max_processes = context.max_processes;
    let memory_bytes = context.memory_bytes;
    let enforce_address_space = !runtime_script;
    let artifact_file_bytes = context
        .artifact_bytes_limit
        .clamp(1024 * 1024, PROJECT_ARTIFACT_MAX_FILE_BYTES);
    let mut command = Command::new(&program);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::from(stdout_file))
        .stderr(Stdio::from(stderr_file))
        .env_clear()
        .current_dir("/work");
    if runtime_script {
        command
            .arg(format!("/work/{}", command_spec.entry_name))
            .env("HOME", "/tmp")
            .env("PLAYWRIGHT_BROWSERS_PATH", "/opt/pw-browsers")
            .env("NODE_ENV", "production");
    }
    command.args(&command_spec.args);
    unsafe {
        command.pre_exec(move || {
            if libc::setpgid(0, 0) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            for (resource, value) in [
                (libc::RLIMIT_CPU, cpu_seconds),
                (libc::RLIMIT_NPROC, max_processes),
                (libc::RLIMIT_FSIZE, artifact_file_bytes),
            ] {
                let limit = libc::rlimit {
                    rlim_cur: value,
                    rlim_max: value,
                };
                if libc::setrlimit(resource, &limit) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            if enforce_address_space {
                let limit = libc::rlimit {
                    rlim_cur: memory_bytes,
                    rlim_max: memory_bytes,
                };
                if libc::setrlimit(libc::RLIMIT_AS, &limit) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
    let mut child = command
        .spawn()
        .map_err(|error| format!("executar payload: {error}"))?;
    let started = Instant::now();
    let timeout = Duration::from_millis(wall_timeout_ms);
    loop {
        if let Some(status) = child
            .try_wait()
            .map_err(|error| format!("aguardar payload: {error}"))?
        {
            terminate_remaining_processes();
            return Ok(SpawnedCommandResult {
                exit_code: status.code(),
                timed_out: false,
                execution_error: String::new(),
                stdout_read,
                stderr_read,
            });
        }
        if started.elapsed() >= timeout {
            unsafe {
                libc::kill(-(child.id() as i32), libc::SIGKILL);
            }
            let _ = child.wait();
            terminate_remaining_processes();
            return Ok(SpawnedCommandResult {
                exit_code: None,
                timed_out: true,
                execution_error: "tempo limite excedido".into(),
                stdout_read,
                stderr_read,
            });
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn execute_project_command(
    context: &ProjectWorkContext,
    command_spec: &ProjectCommandContext,
    index: u32,
    wall_timeout_ms: u64,
    cpu_seconds: u64,
) -> ProjectCommandResult {
    let started = Instant::now();
    match spawn_project_command(context, command_spec, index, wall_timeout_ms, cpu_seconds) {
        Ok(outcome) => finalize_command_result(
            index,
            &command_spec.entry_name,
            outcome,
            context.output_bytes,
            started,
        ),
        Err(error) => empty_command_result(index, &command_spec.entry_name, &error, false),
    }
}

fn children_cpu_microseconds() -> u64 {
    let mut usage = std::mem::MaybeUninit::<libc::rusage>::uninit();
    if unsafe { libc::getrusage(libc::RUSAGE_CHILDREN, usage.as_mut_ptr()) } != 0 {
        return 0;
    }
    let usage = unsafe { usage.assume_init() };
    let user = usage.ru_utime.tv_sec as u64 * 1_000_000 + usage.ru_utime.tv_usec as u64;
    let system = usage.ru_stime.tv_sec as u64 * 1_000_000 + usage.ru_stime.tv_usec as u64;
    user.saturating_add(system)
}

fn execute_pipeline(
    context: &ProjectWorkContext,
    payload: &[u8],
) -> Result<Vec<ProjectCommandResult>, String> {
    if payload.is_empty() || payload.len() as u64 > PROJECT_PAYLOAD_MAX_BYTES {
        return Err("payload fora do limite contratado".into());
    }
    if context.commands.is_empty() || context.commands.len() > PROJECT_MAX_COMMANDS {
        return Err("pipeline fora do limite contratado".into());
    }
    if context.package_format == ProjectPackageFormat::Executable && context.commands.len() != 1 {
        return Err("executável único não forma pipeline".into());
    }
    for command_spec in &context.commands {
        if !valid_entry_for_format(context.package_format, &command_spec.entry_name)
            || !valid_command_args(&command_spec.args)
        {
            return Err("comando do pipeline fora do contrato confinado".into());
        }
    }
    if context
        .commands
        .iter()
        .flat_map(|command| command.args.iter())
        .map(String::len)
        .sum::<usize>()
        > 2048
    {
        return Err("argumentos agregados do pipeline fora do contrato".into());
    }

    let runtime_script = context.package_format == ProjectPackageFormat::Node22Script;
    let pipeline_started = Instant::now();
    match context.package_format {
        ProjectPackageFormat::Executable => {
            let command_spec = &context.commands[0];
            let program = format!("/work/{}", command_spec.entry_name);
            std::fs::write(&program, payload)
                .map_err(|error| format!("gravar payload: {error}"))?;
            let mut permissions = std::fs::metadata(&program)
                .map_err(|error| format!("permissões do payload: {error}"))?
                .permissions();
            use std::os::unix::fs::PermissionsExt;
            permissions.set_mode(0o500);
            std::fs::set_permissions(&program, permissions)
                .map_err(|error| format!("marcar payload executável: {error}"))?;
        }
        ProjectPackageFormat::TarStatic => {
            let entries = context
                .commands
                .iter()
                .map(|command| command.entry_name.clone())
                .collect::<Vec<_>>();
            extract_tar_static(payload, &entries, true, false)?
        }
        ProjectPackageFormat::Node22Script => {
            let entries = context
                .commands
                .iter()
                .map(|command| command.entry_name.clone())
                .collect::<Vec<_>>();
            extract_tar_static(payload, &entries, false, true)?
        }
    }
    if runtime_script {
        symlink("/opt/playwright/node_modules", "/work/node_modules")
            .map_err(|error| format!("ligar dependências fixadas do runtime: {error}"))?;
    }

    let mut results = Vec::new();
    let total_cpu_micros = context.cpu_seconds.saturating_mul(1_000_000);
    for (index, command_spec) in context.commands.iter().enumerate() {
        let used_cpu_micros = children_cpu_microseconds();
        if used_cpu_micros >= total_cpu_micros {
            results.push(empty_command_result(
                index as u32,
                &command_spec.entry_name,
                "limite total de CPU do pipeline excedido antes do início do comando",
                false,
            ));
            break;
        }
        let remaining_cpu_seconds = (total_cpu_micros - used_cpu_micros).div_ceil(1_000_000);
        let elapsed_ms = pipeline_started.elapsed().as_millis() as u64;
        if elapsed_ms >= context.wall_timeout_ms {
            results.push(empty_command_result(
                index as u32,
                &command_spec.entry_name,
                "tempo limite excedido antes do início do comando",
                true,
            ));
            break;
        }
        let remaining_ms = context.wall_timeout_ms - elapsed_ms;
        let result = execute_project_command(
            context,
            command_spec,
            index as u32,
            remaining_ms,
            remaining_cpu_seconds,
        );
        let stop = result.timed_out || result.exit_code != Some(0);
        results.push(result);
        if stop {
            break;
        }
    }
    Ok(results)
}

fn main() {
    eprintln!("fio-guest-project: iniciado");
    unsafe {
        let workdisk_mounted = libc::mount(
            c"/dev/vdb".as_ptr(),
            c"/work".as_ptr(),
            c"ext4".as_ptr(),
            (libc::MS_NOSUID | libc::MS_NODEV) as libc::c_ulong,
            std::ptr::null(),
        );
        if workdisk_mounted == 0 {
            if libc::chown(c"/work".as_ptr(), 65534, 65534) != 0
                || libc::chmod(c"/work".as_ptr(), 0o700) != 0
            {
                fail("não ajustou propriedade do disco efêmero de trabalho");
            }
            if std::fs::create_dir_all("/work/tmp").is_err()
                || libc::chown(c"/work/tmp".as_ptr(), 65534, 65534) != 0
                || libc::chmod(c"/work/tmp".as_ptr(), 0o1777) != 0
                || libc::mount(
                    c"/work/tmp".as_ptr(),
                    c"/tmp".as_ptr(),
                    std::ptr::null(),
                    libc::MS_BIND as libc::c_ulong,
                    std::ptr::null(),
                ) != 0
            {
                fail("não ligou /tmp ao disco efêmero de trabalho");
            }
        } else {
            let error = std::io::Error::last_os_error().raw_os_error();
            if error != Some(libc::ENODEV) && error != Some(libc::ENOENT) {
                fail("não montou disco efêmero de trabalho do convidado");
            }
        }
        let proc_mounted = libc::mount(
            c"proc".as_ptr(),
            c"/proc".as_ptr(),
            c"proc".as_ptr(),
            (libc::MS_NOSUID | libc::MS_NOEXEC | libc::MS_NODEV) as libc::c_ulong,
            std::ptr::null(),
        );
        if proc_mounted != 0 && std::io::Error::last_os_error().raw_os_error() != Some(libc::EBUSY)
        {
            fail("não montou procfs confinado do convidado");
        }
        libc::setgroups(0, std::ptr::null());
        if libc::setgid(65534) != 0 || libc::setuid(65534) != 0 {
            fail("não removeu privilégios do convidado");
        }
    }
    let mut stream = match listen_vsock() {
        Ok(stream) => stream,
        Err(error) => fail(&error),
    };
    let context = match read_frame::<ProjectHostFrame>(&mut stream) {
        Ok(ProjectHostFrame::WorkContext(context)) => context,
        Ok(ProjectHostFrame::PayloadChunk { .. }) => {
            fail("payload chegou antes do contexto de trabalho")
        }
        Err(error) => fail(&error),
    };
    let hex64 = valid_hex64;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    if !hex64(&context.workspace_opaque)
        || !hex64(&context.credential_token)
        || !hex64(&context.payload_digest)
        || context.payload_bytes == 0
        || context.payload_bytes > PROJECT_PAYLOAD_MAX_BYTES
        || context.commands.is_empty()
        || context.commands.len() > PROJECT_MAX_COMMANDS
        || context
            .commands
            .iter()
            .any(|command| !valid_command_args(&command.args))
        || context
            .commands
            .iter()
            .any(|command| !valid_entry_for_format(context.package_format, &command.entry_name))
        || context
            .commands
            .iter()
            .flat_map(|command| command.args.iter())
            .map(String::len)
            .sum::<usize>()
            > 2048
        || context.protocol_version != PROJECT_PROTOCOL_VERSION
        || context.credential_expires_at_unix <= now
        || context.wall_timeout_ms == 0
        || context.wall_timeout_ms > 30_000
        || context.cpu_seconds == 0
        || context.max_processes == 0
        || context.memory_bytes == 0
        || context.output_bytes == 0
        || context.output_bytes > 16 * 1024
        || context.artifact_bytes_limit > PROJECT_ARTIFACT_MAX_BYTES
        || context.artifact_count_limit > PROJECT_ARTIFACT_MAX_FILES
    {
        fail("contexto de projeto fora do contrato mínimo ou credencial vencida");
    }

    let payload = match read_payload(&mut stream, &context) {
        Ok(payload) => payload,
        Err(error) => fail(&error),
    };
    let command_results = match execute_pipeline(&context, &payload) {
        Ok(results) => results,
        Err(error) => {
            let entry_name = context
                .commands
                .first()
                .map(|command| command.entry_name.as_str())
                .unwrap_or("pipeline");
            vec![empty_command_result(0, entry_name, &error, false)]
        }
    };
    let (artifact_tar, artifact_count, artifact_error) =
        match collect_artifacts(context.artifact_bytes_limit, context.artifact_count_limit) {
            Ok((tar, count)) => (tar, count, String::new()),
            Err(error) => (Vec::new(), 0, error),
        };
    let outcome_index = command_results
        .iter()
        .position(|command| command.timed_out || command.exit_code != Some(0))
        .unwrap_or(command_results.len().saturating_sub(1));
    let outcome = &command_results[outcome_index];
    let exit_code = outcome.exit_code;
    let timed_out = outcome.timed_out;
    let stdout_text = outcome.stdout.clone();
    let mut stderr_text = outcome.stderr.clone();
    if !artifact_error.is_empty() {
        if !stderr_text.is_empty() {
            stderr_text.push('\n');
        }
        stderr_text.push_str(&artifact_error);
    }
    let stdout_digest = hex::encode(Sha256::digest(stdout_text.as_bytes()));
    let stderr_digest = hex::encode(Sha256::digest(stderr_text.as_bytes()));
    let truncated = command_results.iter().any(|command| command.truncated);
    let artifact_bytes = artifact_tar.len() as u64;
    let artifact_digest = hex::encode(Sha256::digest(&artifact_tar));
    let command_auth = command_results.iter().map(Into::into).collect::<Vec<_>>();
    let response_auth = compute_project_auth(
        &context.credential_token,
        &ProjectResultAuthFields {
            operation_id: context.operation_id,
            lease_generation: context.lease_generation,
            exit_code,
            timed_out,
            stdout_digest: stdout_digest.clone(),
            stderr_digest: stderr_digest.clone(),
            truncated,
            artifact_bytes,
            artifact_count,
            artifact_digest: artifact_digest.clone(),
            commands: command_auth,
        },
    );
    let result = ProjectResult {
        operation_id: context.operation_id,
        lease_generation: context.lease_generation,
        exit_code,
        timed_out,
        stdout: stdout_text,
        stderr: stderr_text,
        truncated,
        stdout_digest,
        stderr_digest,
        artifact_bytes,
        artifact_count,
        artifact_digest,
        commands: command_results,
        response_auth,
    };
    for (index, chunk) in artifact_tar
        .chunks(PROJECT_ARTIFACT_CHUNK_BYTES)
        .enumerate()
    {
        let frame = ProjectGuestFrame::ArtifactChunk {
            sequence: index as u32,
            data_hex: hex::encode(chunk),
            final_chunk: index + 1 == artifact_tar.chunks(PROJECT_ARTIFACT_CHUNK_BYTES).count(),
        };
        if let Err(error) = write_frame(&mut stream, &frame) {
            fail(&error);
        }
    }
    if let Err(error) = write_frame(&mut stream, &ProjectGuestFrame::Result(result)) {
        fail(&error);
    }
    power_off()
}
