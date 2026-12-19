pub mod agent;
pub mod contract;
pub mod project;

use serde::Serialize;
use std::ffi::CString;
use std::fs::OpenOptions;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use thiserror::Error;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, Command};
use uuid::Uuid;

const MIB: u64 = 1024 * 1024;

#[derive(Debug, Error)]
pub enum FirecrackerError {
    #[error("KVM indisponível ou sem permissão de acesso: {0}")]
    KvmUnavailable(String),
    #[error("Firecracker ou jailer indisponível: {0}")]
    FirecrackerUnavailable(String),
    #[error("configuração inválida da microVM: {0}")]
    InvalidSpec(String),
    #[error("falha de entrada e saída: {0}")]
    Io(#[from] std::io::Error),
    #[error("falha na API do Firecracker em {path}: HTTP {status}: {body}")]
    Api {
        path: String,
        status: u16,
        body: String,
    },
    #[error("resposta inválida da API do Firecracker: {0}")]
    InvalidApiResponse(String),
}

pub type Result<T> = std::result::Result<T, FirecrackerError>;

#[derive(Debug, Clone)]
pub struct FirecrackerConfig {
    pub binary_path: PathBuf,
    pub jailer_path: PathBuf,
    pub jailer_base_dir: PathBuf,
    pub jailer_uid: u32,
    pub jailer_gid: u32,
    pub cgroup_parent: String,
    pub kvm_path: PathBuf,
    pub startup_timeout: Duration,
}

impl Default for FirecrackerConfig {
    fn default() -> Self {
        Self {
            binary_path: PathBuf::from("firecracker"),
            jailer_path: PathBuf::from("jailer"),
            jailer_base_dir: PathBuf::from("ops/jailer"),
            jailer_uid: 65534,
            jailer_gid: 65534,
            cgroup_parent: "fio".to_string(),
            kvm_path: PathBuf::from("/dev/kvm"),
            startup_timeout: Duration::from_secs(3),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkPolicy {
    Disabled,
}

#[derive(Debug, Clone)]
pub struct MicroVmSpec {
    pub workspace_id: Uuid,
    pub operation_id: Uuid,
    pub kernel_image: PathBuf,
    pub rootfs_image: PathBuf,
    pub vcpu_count: u8,
    pub memory_mib: u32,
    pub disk_mib: u32,
    pub process_limit: u32,
    pub max_runtime: Duration,
    pub inactivity_timeout: Option<Duration>,
    pub network: NetworkPolicy,
    pub init_path: Option<String>,
    pub vsock_port: Option<u32>,
    pub rootfs_read_only: bool,
}

impl MicroVmSpec {
    pub fn validate(&self) -> Result<()> {
        if self.vcpu_count == 0 {
            return Err(FirecrackerError::InvalidSpec(
                "CPU precisa ser maior que zero".into(),
            ));
        }
        if !(64..=131072).contains(&self.memory_mib) {
            return Err(FirecrackerError::InvalidSpec(
                "memória precisa ficar entre 64 MiB e 128 GiB".into(),
            ));
        }
        if !(32..=102400).contains(&self.disk_mib) {
            return Err(FirecrackerError::InvalidSpec(
                "disco precisa ficar entre 32 MiB e 100 GiB".into(),
            ));
        }
        if self.process_limit == 0 {
            return Err(FirecrackerError::InvalidSpec(
                "limite de processos precisa ser maior que zero".into(),
            ));
        }
        if self.max_runtime.is_zero() || self.max_runtime > Duration::from_secs(24 * 60 * 60) {
            return Err(FirecrackerError::InvalidSpec(
                "tempo máximo precisa ficar entre zero e 24 horas".into(),
            ));
        }
        if self
            .inactivity_timeout
            .is_some_and(|timeout| timeout.is_zero())
        {
            return Err(FirecrackerError::InvalidSpec(
                "inatividade máxima precisa ser maior que zero".into(),
            ));
        }
        if self
            .init_path
            .as_deref()
            .is_some_and(|path| !path.starts_with('/') || path.len() > 128 || path.contains(".."))
        {
            return Err(FirecrackerError::InvalidSpec(
                "init do convidado precisa ser um caminho absoluto curto e seguro".into(),
            ));
        }
        if self
            .vsock_port
            .is_some_and(|port| !(3..=1_073_741_823).contains(&port))
        {
            return Err(FirecrackerError::InvalidSpec(
                "porta vsock fora do intervalo permitido".into(),
            ));
        }
        if !self.kernel_image.is_file() {
            return Err(FirecrackerError::InvalidSpec(format!(
                "kernel ausente em {}",
                self.kernel_image.display()
            )));
        }
        if !self.rootfs_image.is_file() {
            return Err(FirecrackerError::InvalidSpec(format!(
                "rootfs ausente em {}",
                self.rootfs_image.display()
            )));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DestroyReceipt {
    pub microvm_id: Uuid,
    pub destroyed_at_epoch_seconds: u64,
}

pub struct MicroVm {
    id: Uuid,
    instancedir: PathBuf,
    jail_root: PathBuf,
    cgroup_path: PathBuf,
    pid: Option<u32>,
    child: Arc<tokio::sync::Mutex<Child>>,
    last_activity: Arc<tokio::sync::Mutex<std::time::Instant>>,
}

impl MicroVm {
    pub fn id(&self) -> Uuid {
        self.id
    }

    pub fn workdir(&self) -> &Path {
        &self.instancedir
    }

    pub fn jail_root(&self) -> &Path {
        &self.jail_root
    }

    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    pub fn cgroup_path(&self) -> &Path {
        &self.cgroup_path
    }

    pub async fn touch_activity(&self) {
        *self.last_activity.lock().await = std::time::Instant::now();
    }

    pub async fn destroy(self) -> Result<DestroyReceipt> {
        let _ = self.child.lock().await.kill().await;
        remove_cgroup_dir(&self.cgroup_path).await;
        let _ = tokio::fs::remove_dir_all(&self.instancedir).await;
        Ok(DestroyReceipt {
            microvm_id: self.id,
            destroyed_at_epoch_seconds: epoch_seconds(),
        })
    }
}

#[derive(Clone)]
pub struct FirecrackerOrchestrator {
    config: FirecrackerConfig,
}

impl FirecrackerOrchestrator {
    pub fn new(config: FirecrackerConfig) -> Self {
        Self { config }
    }

    pub fn preflight(&self) -> Result<()> {
        let kvm = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&self.config.kvm_path)
            .map_err(|error| {
                FirecrackerError::KvmUnavailable(format!(
                    "{} ({error})",
                    self.config.kvm_path.display()
                ))
            })?;
        let metadata = kvm.metadata().map_err(|error| {
            FirecrackerError::KvmUnavailable(format!(
                "{} ({error})",
                self.config.kvm_path.display()
            ))
        })?;
        let device = metadata.rdev();
        if libc::major(device) != 10 || libc::minor(device) != 232 {
            return Err(FirecrackerError::KvmUnavailable(format!(
                "{} não é o dispositivo KVM esperado",
                self.config.kvm_path.display()
            )));
        }
        ensure_executable(&self.config.binary_path, "firecracker")?;
        ensure_executable(&self.config.jailer_path, "jailer")?;
        Ok(())
    }

    /// Cria uma microVM exclusiva através do jailer. Não existe caminho alternativo que execute código do cliente no host.
    pub async fn create_microvm(&self, spec: MicroVmSpec) -> Result<MicroVm> {
        self.preflight()?;
        spec.validate()?;

        let id = if spec.operation_id.is_nil() {
            Uuid::new_v4()
        } else {
            spec.operation_id
        };
        let exec_name = self
            .config
            .binary_path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("firecracker")
            .to_string();
        let instancedir = self
            .config
            .jailer_base_dir
            .join(&exec_name)
            .join(id.to_string());
        let jail_root = instancedir.join("root");
        tokio::fs::create_dir_all(&jail_root).await?;

        let kernel_copy = jail_root.join("vmlinux");
        let rootfs_copy = jail_root.join("rootfs.ext4");
        if tokio::fs::hard_link(&spec.kernel_image, &kernel_copy)
            .await
            .is_err()
        {
            tokio::fs::copy(&spec.kernel_image, &kernel_copy).await?;
        }
        let disk_bytes = u64::from(spec.disk_mib) * MIB;
        let mut shared_rootfs = false;
        if spec.rootfs_read_only {
            shared_rootfs = tokio::fs::hard_link(&spec.rootfs_image, &rootfs_copy)
                .await
                .is_ok();
            if !shared_rootfs {
                tokio::fs::copy(&spec.rootfs_image, &rootfs_copy).await?;
            }
        } else {
            tokio::fs::copy(&spec.rootfs_image, &rootfs_copy).await?;
            std::fs::File::options()
                .write(true)
                .open(&rootfs_copy)?
                .set_len(disk_bytes)?;
        }
        chown_if_possible(&kernel_copy, self.config.jailer_uid, self.config.jailer_gid)?;
        if !shared_rootfs {
            chown_if_possible(&rootfs_copy, self.config.jailer_uid, self.config.jailer_gid)?;
        }
        if spec.rootfs_read_only {
            let workdisk = jail_root.join("workdisk.ext4");
            {
                let file = std::fs::File::create(&workdisk)?;
                file.set_len(disk_bytes)?;
            }
            let format = Command::new("mkfs.ext4")
                .arg("-q")
                .arg("-F")
                .arg(&workdisk)
                .status()
                .await
                .map_err(|error| {
                    FirecrackerError::FirecrackerUnavailable(format!(
                        "não iniciou mkfs.ext4 para disco efêmero: {error}"
                    ))
                })?;
            if !format.success() {
                return Err(FirecrackerError::FirecrackerUnavailable(format!(
                    "mkfs.ext4 falhou para disco efêmero: {format}"
                )));
            }
            chown_if_possible(&workdisk, self.config.jailer_uid, self.config.jailer_gid)?;
        }

        let api_socket = jail_root.join("firecracker.sock");
        let log_path = jail_root.join("firecracker.log");
        let log_file = std::fs::File::create(&log_path)?;
        chown_if_possible(&log_path, self.config.jailer_uid, self.config.jailer_gid)?;
        let error_file = log_file.try_clone()?;

        let memory_bytes = u64::from(spec.memory_mib) * MIB;
        let cpu_quota = u32::from(spec.vcpu_count) * 100_000;
        let mut command = Command::new(&self.config.jailer_path);
        command
            .arg("--id")
            .arg(id.to_string())
            .arg("--exec-file")
            .arg(&self.config.binary_path)
            .arg("--uid")
            .arg(self.config.jailer_uid.to_string())
            .arg("--gid")
            .arg(self.config.jailer_gid.to_string())
            .arg("--chroot-base-dir")
            .arg(&self.config.jailer_base_dir)
            .arg("--cgroup-version")
            .arg("2")
            .arg("--parent-cgroup")
            .arg(&self.config.cgroup_parent)
            .arg("--cgroup")
            .arg(format!("memory.max={memory_bytes}"))
            .arg("--cgroup")
            .arg(format!("pids.max={}", spec.process_limit))
            .arg("--cgroup")
            .arg(format!("cpu.max={cpu_quota} 100000"))
            .arg("--resource-limit")
            .arg(format!("fsize={disk_bytes}"))
            .arg("--resource-limit")
            .arg("no-file=1024")
            .arg("--")
            .arg("--api-sock")
            .arg("/firecracker.sock")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::from(log_file))
            .stderr(std::process::Stdio::from(error_file));

        let mut child = command.spawn().map_err(|error| {
            FirecrackerError::FirecrackerUnavailable(format!(
                "não iniciou jailer {} ({error}); execute o orquestrador com as capacidades exigidas, sem fallback ao host",
                self.config.jailer_path.display()
            ))
        })?;

        let result = async {
            wait_for_socket(&api_socket, self.config.startup_timeout).await?;
            configure_microvm(&api_socket, &spec).await?;
            api_put(
                &api_socket,
                "/actions",
                &serde_json::json!({ "action_type": "InstanceStart" }),
            )
            .await?;
            Ok::<(), FirecrackerError>(())
        }
        .await;

        if let Err(error) = result {
            let log_tail = tail_text(&log_path, 2000).await;
            let _ = child.kill().await;
            let _ = tokio::fs::remove_dir_all(&instancedir).await;
            if log_tail.is_empty() {
                return Err(error);
            }
            return Err(FirecrackerError::FirecrackerUnavailable(format!(
                "{error}; log do Firecracker: {log_tail}"
            )));
        }

        tracing::info!(%id, workspace_id=%spec.workspace_id, operation_id=%spec.operation_id, "microVM Firecracker iniciada");
        let cgroup_path = PathBuf::from("/sys/fs/cgroup")
            .join(&self.config.cgroup_parent)
            .join(id.to_string());
        let pid = child.id();
        let child = Arc::new(tokio::sync::Mutex::new(child));
        let last_activity = Arc::new(tokio::sync::Mutex::new(std::time::Instant::now()));
        tokio::spawn(enforce_lifecycle(
            id,
            spec.max_runtime,
            spec.inactivity_timeout,
            child.clone(),
            last_activity.clone(),
            instancedir.clone(),
            cgroup_path.clone(),
        ));
        Ok(MicroVm {
            id,
            instancedir,
            jail_root,
            cgroup_path,
            pid,
            child,
            last_activity,
        })
    }

    /// Remove uma instância específica depois que a operação foi considerada terminal/incerta.
    /// O encerramento só é feito após validar que o pid pertence ao Firecracker com o mesmo ID.
    pub async fn cleanup_instance(&self, id: Uuid) -> Result<bool> {
        let exec_name = self
            .config
            .binary_path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("firecracker")
            .to_string();
        let instancedir = self
            .config
            .jailer_base_dir
            .join(&exec_name)
            .join(id.to_string());
        if tokio::fs::metadata(&instancedir).await.is_err() {
            return Ok(false);
        }
        let jail_root = instancedir.join("root");
        let pid_file = jail_root.join("firecracker.pid");
        if let Ok(pid_text) = tokio::fs::read_to_string(&pid_file).await {
            if let Ok(pid) = pid_text.trim().parse::<i32>() {
                if process_is_firecracker_for(pid, &id.to_string(), &self.config.cgroup_parent) {
                    unsafe { libc::kill(pid, libc::SIGKILL) };
                    for _ in 0..20 {
                        if !process_exists(pid) {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(25)).await;
                    }
                }
                if process_exists(pid) {
                    return Ok(false);
                }
            }
        }
        let cgroup_path = PathBuf::from("/sys/fs/cgroup")
            .join(&self.config.cgroup_parent)
            .join(id.to_string());
        remove_cgroup_dir(&cgroup_path).await;
        tokio::fs::remove_dir_all(&instancedir).await?;
        Ok(true)
    }

    /// Remove artefatos e processos Firecracker remanescentes do diretório controlado.
    pub async fn reconcile_orphans(&self) -> Result<usize> {
        let mut recovered = 0;
        let exec_name = self
            .config
            .binary_path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("firecracker")
            .to_string();
        let base = self.config.jailer_base_dir.join(exec_name);
        let mut entries = match tokio::fs::read_dir(&base).await {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
            Err(error) => return Err(error.into()),
        };

        while let Some(entry) = entries.next_entry().await? {
            let instancedir = entry.path();
            let jail_root = instancedir.join("root");
            let pid_file = jail_root.join("firecracker.pid");
            let Ok(pid_text) = tokio::fs::read_to_string(&pid_file).await else {
                continue;
            };
            let Ok(pid) = pid_text.trim().parse::<i32>() else {
                continue;
            };
            let vm_id = entry.file_name().to_string_lossy().to_string();
            if process_is_firecracker_for(pid, &vm_id, &self.config.cgroup_parent) {
                // Segurança: o pid só é encerrado depois de confirmar que o cmdline pertence
                // ao Firecracker com o ID exclusivo e que o cgroup corresponde à mesma microVM.
                unsafe { libc::kill(pid, libc::SIGKILL) };
                for _ in 0..20 {
                    if !process_exists(pid) {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
            }
            if !process_exists(pid) {
                let cgroup_path = PathBuf::from("/sys/fs/cgroup")
                    .join(&self.config.cgroup_parent)
                    .join(entry.file_name());
                remove_cgroup_dir(&cgroup_path).await;
                let _ = tokio::fs::remove_dir_all(&instancedir).await;
                recovered += 1;
            }
        }
        Ok(recovered)
    }
}

fn ensure_executable(path: &Path, name: &str) -> Result<()> {
    let output = std::process::Command::new(path)
        .arg("--version")
        .output()
        .map_err(|error| {
            FirecrackerError::FirecrackerUnavailable(format!(
                "{name} em {} ({error})",
                path.display()
            ))
        })?;
    if !output.status.success() {
        return Err(FirecrackerError::FirecrackerUnavailable(format!(
            "{name} em {} retornou {}",
            path.display(),
            output.status
        )));
    }
    Ok(())
}

/// Conecta no canal vsock host-initiated exposto pela microVM. O canal é por operação e não usa rede.
pub async fn connect_control_channel(
    jail_root: &Path,
    port: u32,
    timeout: Duration,
) -> Result<tokio::net::UnixStream> {
    async fn handshake(stream: &mut tokio::net::UnixStream, port: u32) -> Result<()> {
        stream
            .write_all(format!("CONNECT {port}\n").as_bytes())
            .await?;
        let mut acknowledgement = Vec::with_capacity(32);
        let mut byte = [0_u8; 1];
        loop {
            let read = stream.read(&mut byte).await?;
            if read == 0 {
                return Err(FirecrackerError::InvalidApiResponse(
                    "canal vsock fechou antes do reconhecimento".into(),
                ));
            }
            if byte[0] == b'\n' {
                break;
            }
            acknowledgement.push(byte[0]);
            if acknowledgement.len() > 64 {
                return Err(FirecrackerError::InvalidApiResponse(
                    "reconhecimento vsock excedeu o limite".into(),
                ));
            }
        }
        let acknowledgement = String::from_utf8_lossy(&acknowledgement);
        if acknowledgement.starts_with("OK ") {
            Ok(())
        } else {
            Err(FirecrackerError::InvalidApiResponse(format!(
                "reconhecimento vsock inesperado: {acknowledgement}"
            )))
        }
    }

    let socket_path = jail_root.join("control.sock");
    let started = std::time::Instant::now();
    let mut last_error = FirecrackerError::InvalidApiResponse(
        "canal vsock não ficou pronto antes do tempo limite".into(),
    );
    while started.elapsed() < timeout {
        match tokio::net::UnixStream::connect(&socket_path).await {
            Ok(mut stream) => {
                let remaining = timeout.saturating_sub(started.elapsed());
                match tokio::time::timeout(remaining, handshake(&mut stream, port)).await {
                    Ok(Ok(())) => return Ok(stream),
                    Ok(Err(error)) => last_error = error,
                    Err(_) => {
                        last_error = FirecrackerError::InvalidApiResponse(
                            "tempo esgotado no reconhecimento vsock".into(),
                        );
                        break;
                    }
                }
            }
            Err(error) => {
                last_error = error.into();
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    Err(last_error)
}

async fn configure_microvm(socket: &Path, spec: &MicroVmSpec) -> Result<()> {
    let root_mode = if spec.rootfs_read_only { "ro" } else { "rw" };
    let boot_args = match &spec.init_path {
        Some(init) => {
            format!("console=ttyS0 reboot=k panic=1 pci=off root=/dev/vda {root_mode} init={init}")
        }
        None => {
            format!("console=ttyS0 reboot=k panic=1 pci=off root=/dev/vda {root_mode}")
        }
    };
    api_put(
        socket,
        "/boot-source",
        &serde_json::json!({
            "kernel_image_path": "/vmlinux",
            "boot_args": boot_args,
        }),
    )
    .await?;
    api_put(
        socket,
        "/drives/rootfs",
        &serde_json::json!({
            "drive_id": "rootfs",
            "path_on_host": "/rootfs.ext4",
            "is_root_device": true,
            "is_read_only": spec.rootfs_read_only
        }),
    )
    .await?;
    if spec.rootfs_read_only {
        api_put(
            socket,
            "/drives/workdisk",
            &serde_json::json!({
                "drive_id": "workdisk",
                "path_on_host": "/workdisk.ext4",
                "is_root_device": false,
                "is_read_only": false
            }),
        )
        .await?;
    }
    if spec.vsock_port.is_some() {
        let guest_cid = 3
            + (u32::from_le_bytes(
                spec.operation_id.as_bytes()[..4]
                    .try_into()
                    .map_err(|_| FirecrackerError::InvalidSpec("operation_id inválido".into()))?,
            ) % 1_000_000);
        api_put(
            socket,
            "/vsock",
            &serde_json::json!({
                "guest_cid": guest_cid,
                "uds_path": "/control.sock"
            }),
        )
        .await?;
    }
    api_put(
        socket,
        "/machine-config",
        &serde_json::json!({
            "vcpu_count": spec.vcpu_count,
            "mem_size_mib": spec.memory_mib,
            "smt": false
        }),
    )
    .await?;
    Ok(())
}

async fn wait_for_socket(path: &Path, timeout: Duration) -> Result<()> {
    let started = std::time::Instant::now();
    while started.elapsed() < timeout {
        if path.exists() {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    Err(FirecrackerError::FirecrackerUnavailable(format!(
        "socket {} não apareceu em {:?}",
        path.display(),
        timeout
    )))
}

async fn api_put<T: Serialize>(socket: &Path, path: &str, body: &T) -> Result<()> {
    let body = serde_json::to_string(body).map_err(|error| {
        FirecrackerError::InvalidApiResponse(format!("não serializou pedido: {error}"))
    })?;
    let mut stream = tokio::net::UnixStream::connect(socket).await?;
    let request = format!(
        "PUT {path} HTTP/1.1\r\nHost: firecracker\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).await?;
    let response_bytes =
        tokio::time::timeout(Duration::from_secs(2), read_http_response(&mut stream))
            .await
            .map_err(|_| {
                FirecrackerError::InvalidApiResponse(format!(
                    "tempo esgotado aguardando resposta de {path}"
                ))
            })??;
    let response = String::from_utf8_lossy(&response_bytes).to_string();
    let status = response
        .split_whitespace()
        .nth(1)
        .and_then(|value| value.parse::<u16>().ok())
        .ok_or_else(|| FirecrackerError::InvalidApiResponse(response.clone()))?;
    if (200..300).contains(&status) {
        Ok(())
    } else {
        Err(FirecrackerError::Api {
            path: path.to_string(),
            status,
            body: response,
        })
    }
}

async fn read_http_response(stream: &mut tokio::net::UnixStream) -> Result<Vec<u8>> {
    let mut response = Vec::with_capacity(1024);
    let mut chunk = [0_u8; 1024];
    loop {
        let read = stream.read(&mut chunk).await?;
        if read == 0 {
            break;
        }
        response.extend_from_slice(&chunk[..read]);
        if let Some(headers_end) = find_subslice(&response, b"\r\n\r\n") {
            let headers = String::from_utf8_lossy(&response[..headers_end]).to_lowercase();
            let content_length = headers
                .lines()
                .find_map(|line| line.strip_prefix("content-length:"))
                .and_then(|value| value.trim().parse::<usize>().ok())
                .unwrap_or(0);
            let expected = headers_end + 4 + content_length;
            if response.len() >= expected {
                response.truncate(expected);
                break;
            }
        }
        if response.len() > 1024 * 1024 {
            return Err(FirecrackerError::InvalidApiResponse(
                "resposta excedeu 1 MiB".into(),
            ));
        }
    }
    Ok(response)
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn process_exists(pid: i32) -> bool {
    Path::new("/proc").join(pid.to_string()).exists()
}

fn process_is_firecracker_for(pid: i32, vm_id: &str, cgroup_parent: &str) -> bool {
    let Ok(cmdline) = std::fs::read_to_string(format!("/proc/{pid}/cmdline")) else {
        return false;
    };
    let Ok(cgroup) = std::fs::read_to_string(format!("/proc/{pid}/cgroup")) else {
        return false;
    };
    cmdline.contains("firecracker")
        && cmdline.contains(&format!("--id\0{vm_id}\0"))
        && cgroup.contains(&format!("/{cgroup_parent}/{vm_id}"))
}

fn chown_if_possible(path: &Path, uid: u32, gid: u32) -> Result<()> {
    let path_c = CString::new(path.as_os_str().as_bytes()).map_err(|_| {
        FirecrackerError::InvalidSpec(format!("caminho inválido {}", path.display()))
    })?;
    // Segurança: o ponteiro CString permanece vivo durante a chamada e não altera o arquivo.
    let result = unsafe { libc::chown(path_c.as_ptr(), uid, gid) };
    if result == 0 || unsafe { libc::geteuid() } != 0 {
        return Ok(());
    }
    Err(std::io::Error::last_os_error().into())
}

async fn enforce_lifecycle(
    id: Uuid,
    max_runtime: Duration,
    inactivity_timeout: Option<Duration>,
    child: Arc<tokio::sync::Mutex<Child>>,
    last_activity: Arc<tokio::sync::Mutex<std::time::Instant>>,
    instancedir: PathBuf,
    cgroup_path: PathBuf,
) {
    let started = std::time::Instant::now();
    loop {
        let inactive_for = last_activity.lock().await.elapsed();
        if started.elapsed() >= max_runtime {
            tracing::warn!(%id, "microVM encerrada por tempo máximo de execução");
            break;
        }
        if inactivity_timeout.is_some_and(|timeout| inactive_for >= timeout) {
            tracing::info!(%id, "microVM encerrada por inatividade");
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let _ = child.lock().await.kill().await;
    remove_cgroup_dir(&cgroup_path).await;
    let _ = tokio::fs::remove_dir_all(&instancedir).await;
}

async fn remove_cgroup_dir(path: &Path) {
    for _ in 0..20 {
        match tokio::fs::remove_dir(path).await {
            Ok(()) => return,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
            Err(_) => tokio::time::sleep(Duration::from_millis(25)).await,
        }
    }
}

async fn tail_text(path: &Path, max_bytes: usize) -> String {
    let Ok(bytes) = tokio::fs::read(path).await else {
        return String::new();
    };
    let start = bytes.len().saturating_sub(max_bytes);
    String::from_utf8_lossy(&bytes[start..]).trim().to_string()
}

fn epoch_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn especificacao_rejeita_limites_invalidos() {
        let spec = MicroVmSpec {
            workspace_id: Uuid::new_v4(),
            operation_id: Uuid::new_v4(),
            kernel_image: PathBuf::from("/kernel-ausente"),
            rootfs_image: PathBuf::from("/rootfs-ausente"),
            vcpu_count: 0,
            memory_mib: 16,
            disk_mib: 8,
            process_limit: 0,
            max_runtime: Duration::ZERO,
            inactivity_timeout: None,
            network: NetworkPolicy::Disabled,
            init_path: None,
            vsock_port: None,
            rootfs_read_only: false,
        };
        assert!(spec.validate().is_err());
    }

    #[test]
    fn binario_ausente_fecha_preflight() {
        let resultado =
            ensure_executable(Path::new("/binario-firecracker-inexistente"), "firecracker");
        assert!(matches!(
            resultado,
            Err(FirecrackerError::FirecrackerUnavailable(_))
        ));
    }

    #[test]
    fn resposta_http_sem_corpo_e_com_status() {
        assert_eq!(
            find_subslice(b"HTTP/1.1 204\r\n\r\n", b"\r\n\r\n"),
            Some(12)
        );
    }
}
