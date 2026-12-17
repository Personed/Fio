use fio_guest_protocol::{
    PROJECT_VSOCK_PORT, ProjectGuestFrame, ProjectHostFrame, ProjectResult,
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

fn valid_entry_name(name: &str) -> bool {
    !name.is_empty()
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
) -> Result<(Option<i32>, bool, String, std::fs::File, std::fs::File), String> {
    let payload =
        hex::decode(&context.payload_hex).map_err(|_| "payload não é hexadecimal".to_string())?;
    if payload.is_empty() || payload.len() > 16 * 1024 {
        return Err("payload fora do limite inicial".into());
    }
    if !valid_entry_name(&context.entry_name) {
        return Err("nome de entrada inseguro".into());
    }
    let program = format!("/work/{}", context.entry_name);
    std::fs::write(&program, payload).map_err(|error| format!("gravar payload: {error}"))?;
    let mut permissions = std::fs::metadata(&program)
        .map_err(|error| format!("permissões do payload: {error}"))?
        .permissions();
    use std::os::unix::fs::PermissionsExt;
    permissions.set_mode(0o500);
    std::fs::set_permissions(&program, permissions)
        .map_err(|error| format!("marcar payload executável: {error}"))?;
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
        Err(error) => fail(&error),
    };
    let hex64 =
        |value: &str| value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit());
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    if !hex64(&context.workspace_opaque)
        || !hex64(&context.credential_token)
        || context.credential_expires_at_unix <= now
        || context.wall_timeout_ms == 0
        || context.wall_timeout_ms > 30_000
        || context.output_bytes == 0
        || context.output_bytes > 16 * 1024
    {
        fail("contexto de projeto fora do contrato mínimo ou credencial vencida");
    }

    let (exit_code, timed_out, execution_error, mut stdout_read, mut stderr_read) =
        match execute_payload(&context) {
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
