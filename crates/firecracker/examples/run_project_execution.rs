use fio_firecracker::contract::{
    CommandSpec, NetworkPolicy, OutputPolicy, ResourceLimits, WorkKind, WorkRequest,
    microvm_spec_from_work, now_unix, sha256_file_hex,
};
use fio_firecracker::project::{ProjectRunInput, run_project_once};
use fio_firecracker::{FirecrackerConfig, FirecrackerOrchestrator};
use fio_guest_protocol::ProjectPackageFormat;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::Duration;
use uuid::Uuid;

fn digest_text(value: &str) -> String {
    hex::encode(Sha256::digest(value.as_bytes()))
}

fn orchestrator() -> FirecrackerOrchestrator {
    FirecrackerOrchestrator::new(FirecrackerConfig {
        binary_path: PathBuf::from(
            std::env::var("FIO_FIRECRACKER_BIN")
                .unwrap_or_else(|_| "ops/firecracker/firecracker".into()),
        ),
        jailer_path: PathBuf::from(
            std::env::var("FIO_JAILER_BIN").unwrap_or_else(|_| "ops/firecracker/jailer".into()),
        ),
        jailer_base_dir: PathBuf::from(
            std::env::var("FIO_FC_WORKDIR").unwrap_or_else(|_| "ops/jailer-project".into()),
        ),
        kvm_path: PathBuf::from(
            std::env::var("FIO_KVM_PATH").unwrap_or_else(|_| "/dev/kvm".into()),
        ),
        startup_timeout: Duration::from_secs(5),
        ..FirecrackerConfig::default()
    })
}

fn paths() -> (PathBuf, PathBuf) {
    (
        PathBuf::from(
            std::env::var("FIO_FC_KERNEL")
                .unwrap_or_else(|_| "ops/firecracker/vmlinux-6.18.65".into()),
        ),
        PathBuf::from(
            std::env::var("FIO_FC_AGENT_ROOTFS")
                .unwrap_or_else(|_| "ops/firecracker/agent-runtime.ext4".into()),
        ),
    )
}

fn work_request(
    workspace_id: Uuid,
    operation_key: &str,
    kernel: &Path,
    rootfs: &Path,
    payload_digest: String,
    entry_name: &str,
    command_args: Vec<String>,
) -> Result<WorkRequest, Box<dyn std::error::Error>> {
    let now = now_unix();
    Ok(WorkRequest {
        contract_version: fio_firecracker::contract::EXECUTOR_CONTRACT_VERSION,
        operation_id: Uuid::new_v4(),
        operation_key: operation_key.into(),
        workspace_opaque: digest_text(&workspace_id.to_string()),
        work_kind: WorkKind::ProjectCode,
        revision_set_digest: digest_text("project-proof-revision-v1"),
        input_package_digest: payload_digest,
        kernel_digest: sha256_file_hex(kernel)?,
        rootfs_digest: sha256_file_hex(rootfs)?,
        commands: vec![CommandSpec {
            program: entry_name.to_string(),
            args: command_args,
            working_dir: "/work".into(),
            allowed_env_keys: vec![],
        }],
        limits: ResourceLimits {
            vcpu_count: 1,
            memory_mib: 96,
            disk_mib: 32,
            process_limit: 32,
            max_runtime_ms: 10_000,
            inactivity_timeout_ms: 5_000,
            max_output_bytes: 192 * 1024,
        },
        network: NetworkPolicy {
            default_deny: true,
            allowed_control_channels: vec!["vsock:1053".into()],
        },
        output: OutputPolicy {
            allowed_artifact_kinds: vec![
                "stdout".into(),
                "stderr".into(),
                "exit".into(),
                "file".into(),
            ],
            max_artifacts: 8,
            max_total_bytes: 192 * 1024,
        },
        context: None,
        issued_at_unix: now,
        expires_at_unix: now + 120,
    })
}

async fn run_probe(
    orchestrator: &FirecrackerOrchestrator,
    probe: &str,
    wall_timeout: Duration,
    cpu_seconds: u64,
    operation_key: String,
    digest_override: Option<String>,
) -> Result<fio_firecracker::project::ProjectRunOutput, Box<dyn std::error::Error>> {
    let (kernel, rootfs) = paths();
    let package = probe.starts_with("package");
    let payload = std::fs::read(format!(
        "ops/probes/{probe}.{}",
        if package { "tar" } else { "bin" }
    ))?;
    let payload_digest = hex::encode(Sha256::digest(&payload));
    let workspace_id = Uuid::new_v4();
    let entry_name = if package {
        "package_success.bin".to_string()
    } else {
        "probe".to_string()
    };
    let command_args = if probe == "args_echo" {
        vec!["alpha".to_string(), "beta".to_string()]
    } else {
        vec![]
    };
    let mut work = work_request(
        workspace_id,
        &operation_key,
        &kernel,
        &rootfs,
        digest_override.unwrap_or(payload_digest),
        &entry_name,
        command_args,
    )?;
    if probe == "artifact_denied" {
        work.output
            .allowed_artifact_kinds
            .retain(|kind| kind != "file");
    }
    Ok(run_project_once(
        orchestrator,
        ProjectRunInput {
            workspace_id,
            work,
            control_secret: b"project-runtime-proof-secret".to_vec(),
            payload,
            entry_name,
            package_format: if package {
                ProjectPackageFormat::TarStatic
            } else {
                ProjectPackageFormat::Executable
            },
            wall_timeout,
            cpu_seconds,
            max_processes: 16,
            memory_bytes: 24 * 1024 * 1024,
            output_bytes: 4 * 1024,
            kernel_image: kernel,
            rootfs_image: rootfs,
        },
    )
    .await?)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mode = std::env::args().nth(1).unwrap_or_else(|| "success".into());
    let orchestrator = orchestrator();
    match mode.as_str() {
        "success" | "large" | "args" | "package" | "package-bad" | "package-link"
        | "package-checksum" | "artifact" | "artifact-link" | "artifact-denied" | "timeout"
        | "cpu" | "memory" | "disk" | "network" | "fork" => {
            let (probe, wall, cpu_seconds) = match mode.as_str() {
                "large" => ("large_success", Duration::from_secs(2), 5),
                "args" => ("args_echo", Duration::from_secs(2), 5),
                "package" => ("package", Duration::from_secs(2), 5),
                "package-bad" => ("package_bad", Duration::from_secs(2), 5),
                "package-link" => ("package_link", Duration::from_secs(2), 5),
                "package-checksum" => ("package_checksum", Duration::from_secs(2), 5),
                "artifact" => ("artifact_success", Duration::from_secs(2), 5),
                "artifact-link" => ("artifact_link", Duration::from_secs(2), 5),
                "artifact-denied" => ("artifact_denied", Duration::from_secs(2), 5),
                "timeout" => ("loop", Duration::from_millis(500), 5),
                "cpu" => ("loop", Duration::from_secs(5), 1),
                "fork" => ("fork_saturation", Duration::from_millis(700), 5),
                "disk" => ("disk", Duration::from_secs(5), 5),
                "network" => ("network", Duration::from_secs(2), 5),
                "memory" => ("memory", Duration::from_secs(2), 5),
                _ => ("success", Duration::from_secs(2), 5),
            };
            let output = run_probe(
                &orchestrator,
                probe,
                wall,
                cpu_seconds,
                format!("project-{mode}"),
                None,
            )
            .await?;
            println!("{}", serde_json::to_string_pretty(&output)?);
        }
        "sequence" => {
            let first = run_probe(
                &orchestrator,
                "success",
                Duration::from_secs(2),
                5,
                "project-sequence".into(),
                None,
            )
            .await?;
            let second = run_probe(
                &orchestrator,
                "success",
                Duration::from_secs(2),
                5,
                "project-sequence".into(),
                None,
            )
            .await?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "first": first,
                    "second": second,
                    "distinct_microvms": first.microvm_id != second.microvm_id,
                }))?
            );
        }
        "tamper" => {
            let output = run_probe(
                &orchestrator,
                "success",
                Duration::from_secs(2),
                5,
                "project-tamper".into(),
                Some(hex::encode(Sha256::digest(b"payload-diferente"))),
            )
            .await;
            match output {
                Ok(_) => return Err("payload adulterado foi aceito".into()),
                Err(error) => println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "rejected": true,
                        "reason": error.to_string(),
                    }))?
                ),
            }
        }
        "orphan-leave" => {
            let (kernel, rootfs) = paths();
            let payload = std::fs::read("ops/probes/success.bin")?;
            let payload_digest = hex::encode(Sha256::digest(&payload));
            let workspace_id = Uuid::new_v4();
            let work = work_request(
                workspace_id,
                "project-orphan",
                &kernel,
                &rootfs,
                payload_digest,
                "probe",
                vec![],
            )?;
            let mut spec = microvm_spec_from_work(&work, workspace_id, kernel, rootfs)?;
            spec.init_path = Some("/fio-project".into());
            spec.vsock_port = Some(fio_guest_protocol::PROJECT_VSOCK_PORT);
            spec.validate()?;
            let vm = orchestrator.create_microvm(spec).await?;
            let workdir = vm.jail_root().to_path_buf();
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "microvm_id": vm.id(),
                    "workdir": workdir,
                    "left_without_destroy": true,
                }))?
            );
        }
        "reconcile" => {
            let recovered = orchestrator.reconcile_orphans().await?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "recovered_orphans": recovered,
                }))?
            );
        }
        other => return Err(format!("modo desconhecido: {other}").into()),
    }
    Ok(())
}
