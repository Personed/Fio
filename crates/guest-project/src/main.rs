use fio_guest_protocol::{
    PROJECT_PAYLOAD_CHUNK_BYTES, PROJECT_PAYLOAD_MAX_BYTES, PROJECT_PROTOCOL_VERSION,
    PROJECT_VSOCK_PORT, ProjectGuestFrame, ProjectHostFrame, ProjectPackageFormat, ProjectResult,
    ProjectResultAuthFields, ProjectWorkContext, compute_project_auth, encode_frame,
    frame_payload_length,
};
use sha2::{Digest, Sha256};
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::os::unix::io::FromRawFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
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

fn extract_tar_static(payload: &[u8], entry_name: &str) -> Result<(), String> {
    if !valid_package_path(entry_name) {
        return Err("caminho de entrada do pacote inseguro".into());
    }
    let mut offset = 0_usize;
    let mut seen_end = false;
    let mut file_count = 0_u32;
    let mut extracted_bytes = 0_u64;
    let mut entry_found = false;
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
                if name == entry_name {
                    entry_found = mode & 0o111 != 0;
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
    if !entry_found {
        return Err("entrada executável ausente ou sem permissão de execução".into());
    }
    Ok(())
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

fn execute_payload(
    context: &ProjectWorkContext,
    payload: &[u8],
) -> Result<(Option<i32>, bool, String, std::fs::File, std::fs::File), String> {
    if payload.is_empty() || payload.len() as u64 > PROJECT_PAYLOAD_MAX_BYTES {
        return Err("payload fora do limite contratado".into());
    }
    let program = format!("/work/{}", context.entry_name);
    match context.package_format {
        ProjectPackageFormat::Executable => {
            if !valid_entry_name(&context.entry_name) {
                return Err("nome de entrada inseguro".into());
            }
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
        ProjectPackageFormat::TarStatic => extract_tar_static(payload, &context.entry_name)?,
    }
    let stdout_file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open("/work/stdout")
        .map_err(|error| format!("stdout: {error}"))?;
    let stderr_file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open("/work/stderr")
        .map_err(|error| format!("stderr: {error}"))?;
    let stdout_read = OpenOptions::new()
        .read(true)
        .open("/work/stdout")
        .map_err(|error| format!("leitura de stdout: {error}"))?;
    let stderr_read = OpenOptions::new()
        .read(true)
        .open("/work/stderr")
        .map_err(|error| format!("leitura de stderr: {error}"))?;

    let cpu_seconds = context.cpu_seconds;
    let max_processes = context.max_processes;
    let memory_bytes = context.memory_bytes;
    let mut command = Command::new(&program);
    command
        .args(&context.command_args)
        .stdin(Stdio::null())
        .stdout(Stdio::from(stdout_file))
        .stderr(Stdio::from(stderr_file))
        .env_clear()
        .current_dir("/work");
    unsafe {
        command.pre_exec(move || {
            if libc::setpgid(0, 0) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            for (resource, value) in [
                (libc::RLIMIT_CPU, cpu_seconds),
                (libc::RLIMIT_NPROC, max_processes),
                (libc::RLIMIT_AS, memory_bytes),
                (libc::RLIMIT_FSIZE, 1024 * 1024),
            ] {
                let limit = libc::rlimit {
                    rlim_cur: value,
                    rlim_max: value,
                };
                if libc::setrlimit(resource, &limit) != 0 {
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
    let timeout = Duration::from_millis(context.wall_timeout_ms);
    loop {
        if let Some(status) = child
            .try_wait()
            .map_err(|error| format!("aguardar payload: {error}"))?
        {
            return Ok((
                status.code(),
                false,
                String::new(),
                stdout_read,
                stderr_read,
            ));
        }
        if started.elapsed() >= timeout {
            unsafe {
                libc::kill(-(child.id() as i32), libc::SIGKILL);
            }
            let _ = child.wait();
            return Ok((
                None,
                true,
                "tempo limite excedido".into(),
                stdout_read,
                stderr_read,
            ));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn main() {
    eprintln!("fio-guest-project: iniciado");
    unsafe {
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
        || !valid_command_args(&context.command_args)
        || context.protocol_version != PROJECT_PROTOCOL_VERSION
        || context.credential_expires_at_unix <= now
        || context.wall_timeout_ms == 0
        || context.wall_timeout_ms > 30_000
        || context.output_bytes == 0
        || context.output_bytes > 16 * 1024
    {
        fail("contexto de projeto fora do contrato mínimo ou credencial vencida");
    }

    let payload = match read_payload(&mut stream, &context) {
        Ok(payload) => payload,
        Err(error) => fail(&error),
    };
    let (exit_code, timed_out, execution_error, mut stdout_read, mut stderr_read) =
        match execute_payload(&context, &payload) {
            Ok(result) => result,
            Err(error) => (
                None,
                false,
                error,
                std::fs::File::open("/work/stdout")
                    .unwrap_or_else(|_| std::fs::File::open("/dev/null").unwrap()),
                std::fs::File::open("/work/stderr")
                    .unwrap_or_else(|_| std::fs::File::open("/dev/null").unwrap()),
            ),
        };
    let (stdout, stdout_truncated) =
        read_capped(&mut stdout_read, context.output_bytes).unwrap_or_else(|_| (Vec::new(), false));
    let (stderr, stderr_truncated) =
        read_capped(&mut stderr_read, context.output_bytes).unwrap_or_else(|_| (Vec::new(), false));
    let mut stderr_bytes = stderr;
    if !execution_error.is_empty() {
        if !stderr_bytes.is_empty() {
            stderr_bytes.push(b'\n');
        }
        stderr_bytes.extend_from_slice(execution_error.as_bytes());
    }
    let stdout_text = String::from_utf8_lossy(&stdout).to_string();
    let stderr_text = String::from_utf8_lossy(&stderr_bytes).to_string();
    let stdout_digest = hex::encode(Sha256::digest(stdout_text.as_bytes()));
    let stderr_digest = hex::encode(Sha256::digest(stderr_text.as_bytes()));
    let truncated = stdout_truncated || stderr_truncated;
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
        response_auth,
    };
    if let Err(error) = write_frame(&mut stream, &ProjectGuestFrame::Result(result)) {
        fail(&error);
    }
    power_off()
}
