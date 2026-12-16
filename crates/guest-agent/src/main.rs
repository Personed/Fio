use fio_guest_protocol::{
    AgentProposal, AgentWorkContext, CONTROL_VSOCK_PORT, compute_proposal_auth, encode_frame,
    frame_payload_length,
};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::os::unix::io::FromRawFd;
use std::os::unix::net::UnixStream;

fn fail(message: &str) -> ! {
    eprintln!("fio-guest-agent: {message}");
    power_off()
}

fn power_off() -> ! {
    std::thread::sleep(std::time::Duration::from_millis(200));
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

fn read_frame(stream: &mut UnixStream) -> Result<AgentWorkContext, String> {
    let mut prefix = [0_u8; 4];
    stream
        .read_exact(&mut prefix)
        .map_err(|error| format!("falha ao ler prefixo: {error}"))?;
    let length = frame_payload_length(&prefix).map_err(str::to_string)?;
    let mut payload = vec![0_u8; length];
    stream
        .read_exact(&mut payload)
        .map_err(|error| format!("falha ao ler quadro: {error}"))?;
    serde_json::from_slice(&payload).map_err(|error| format!("contexto inválido: {error}"))
}

fn listen_vsock() -> Result<UnixStream, String> {
    let socket = unsafe { libc::socket(libc::AF_VSOCK, libc::SOCK_STREAM, 0) };
    if socket < 0 {
        return Err(format!("socket vsock: {}", std::io::Error::last_os_error()));
    }
    let address = libc::sockaddr_vm {
        svm_family: libc::AF_VSOCK as libc::sa_family_t,
        svm_reserved1: 0,
        svm_port: CONTROL_VSOCK_PORT,
        svm_cid: libc::VMADDR_CID_ANY,
        svm_zero: [0; 4],
    };
    let bind_result = unsafe {
        libc::bind(
            socket,
            &address as *const libc::sockaddr_vm as *const libc::sockaddr,
            std::mem::size_of::<libc::sockaddr_vm>() as libc::socklen_t,
        )
    };
    if bind_result != 0 {
        return Err(format!("bind vsock: {}", std::io::Error::last_os_error()));
    }
    if unsafe { libc::listen(socket, 1) } != 0 {
        return Err(format!("listen vsock: {}", std::io::Error::last_os_error()));
    }
    let accepted = unsafe { libc::accept(socket, std::ptr::null_mut(), std::ptr::null_mut()) };
    if accepted < 0 {
        return Err(format!("accept vsock: {}", std::io::Error::last_os_error()));
    }
    unsafe { libc::close(socket) };
    Ok(unsafe { UnixStream::from_raw_fd(accepted) })
}

fn main() {
    eprintln!("fio-guest-agent: iniciado");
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
    let context = match read_frame(&mut stream) {
        Ok(context) => context,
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
        || context.objective_summary.len() > 2048
        || context.credential_expires_at_unix <= now
    {
        fail("contexto fora do contrato mínimo ou credencial vencida");
    }
    let restored = context.logical_state_digest.is_some();
    let summary = if restored {
        "contexto lógico restaurado; propor validação antes da próxima ação".to_string()
    } else {
        "contexto mínimo recebido; propor leitura autorizada como primeiro passo".to_string()
    };
    let digest_input = format!(
        "{}:{}:{summary}",
        context.operation_id, context.lease_generation
    );
    let output_digest = hex::encode(Sha256::digest(digest_input.as_bytes()));
    let response_auth = compute_proposal_auth(
        &context.credential_token,
        context.operation_id,
        context.lease_generation,
        "read_first",
        &summary,
        restored,
        &output_digest,
    );
    let proposal = AgentProposal {
        operation_id: context.operation_id,
        lease_generation: context.lease_generation,
        proposal_kind: "read_first".into(),
        summary,
        restored_from_digest: restored,
        output_digest,
        response_auth,
    };
    let frame = match encode_frame(&proposal) {
        Ok(frame) => frame,
        Err(error) => fail(&format!("não serializou proposta: {error}")),
    };
    if let Err(error) = stream.write_all(&frame).and_then(|_| stream.flush()) {
        fail(&format!("falha ao responder: {error}"));
    }
    power_off()
}
