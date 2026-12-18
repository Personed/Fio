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
    let runtime_script = probe.starts_with("runtime_") || probe == "v29_offline";
    let (kernel, default_rootfs) = paths();
    let rootfs = if runtime_script {
        PathBuf::from(
            std::env::var("FIO_FC_PROJECT_RUNTIME_ROOTFS")
                .unwrap_or_else(|_| "ops/firecracker/project-runtime.ext4".into()),
        )
    } else {
        default_rootfs
    };
    let tar_package = probe.starts_with("package") || runtime_script;
    let payload = std::fs::read(format!(
        "ops/probes/{probe}.{}",
        if tar_package { "tar" } else { "bin" }
    ))?;
    let payload_digest = hex::encode(Sha256::digest(&payload));
    let workspace_id = Uuid::new_v4();
    let entry_name = if runtime_script {
        "test.js".to_string()
    } else if probe.starts_with("package") {
        "package_success.bin".to_string()
    } else {
        "probe".to_string()
    };
    let command_args = if probe == "args_echo" {
        vec!["alpha".to_string(), "beta".to_string()]
    } else if probe == "runtime_success" {
        vec!["runtime-arg".to_string()]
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
    if runtime_script {
        work.commands[0].program = "runtime:node22".into();
        work.limits.vcpu_count = 2;
        work.limits.memory_mib = 768;
        work.limits.disk_mib = 128;
        work.limits.process_limit = 128;
        work.limits.max_runtime_ms = 25_000;
        work.limits.inactivity_timeout_ms = 20_000;
        work.limits.max_output_bytes = 4 * 1024 * 1024;
        work.output.max_artifacts = if probe == "v29_offline" { 20 } else { 12 };
        work.output.max_total_bytes = 4 * 1024 * 1024;
    }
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
            package_format: if runtime_script {
                ProjectPackageFormat::Node22Script
            } else if probe.starts_with("package") {
                ProjectPackageFormat::TarStatic
            } else {
                ProjectPackageFormat::Executable
            },
            wall_timeout,
            cpu_seconds,
            max_processes: if runtime_script { 96 } else { 16 },
            memory_bytes: if runtime_script {
                256 * 1024 * 1024
            } else {
                24 * 1024 * 1024
            },
            output_bytes: 4 * 1024,
            read_only_rootfs: runtime_script,
            kernel_image: kernel,
            rootfs_image: rootfs,
        },
    )
    .await?)
}

fn export_artifacts(
    output: &fio_firecracker::project::ProjectRunOutput,
) -> Result<(), Box<dyn std::error::Error>> {
    let Some(directory) = std::env::var_os("FIO_ARTIFACT_EXPORT_DIR") else {
        return Ok(());
    };
    let directory = PathBuf::from(directory);
    for file in &output.artifact_files {
        let target = directory.join(&file.path);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(target, &file.bytes)?;
    }
    Ok(())
}

fn validate_runtime_output(
    probe: &str,
    output: &fio_firecracker::project::ProjectRunOutput,
) -> Result<(), Box<dyn std::error::Error>> {
    if probe == "runtime_success" {
        let artifact = output
            .artifact_files
            .iter()
            .find(|file| file.path == "runtime.txt")
            .ok_or("artefato runtime.txt ausente")?;
        if artifact.bytes != b"v22.12.0\nruntime-arg\nroot-ro=true\ntmp-rw=true\nresidue=false\n" {
            return Err("conteúdo do artefato de runtime diverge".into());
        }
    }
    if probe == "runtime_browser" {
        let assertions = output
            .artifact_files
            .iter()
            .find(|file| file.path == "assertions.json")
            .ok_or("assertions.json ausente")?;
        let assertions: serde_json::Value = serde_json::from_slice(&assertions.bytes)?;
        for key in [
            "synthetic_offline_interaction",
            "network_blocked",
            "screenshot_png",
            "one_video",
        ] {
            if assertions.get(key).and_then(serde_json::Value::as_bool) != Some(true) {
                return Err(format!("asserção de navegador falsa: {key}").into());
            }
        }
        let screenshot = output
            .artifact_files
            .iter()
            .find(|file| file.path == "tela.png")
            .ok_or("screenshot ausente")?;
        if !screenshot.bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err("screenshot não é PNG válido".into());
        }
        let video = output
            .artifact_files
            .iter()
            .find(|file| file.path == "video.webm")
            .ok_or("vídeo webm ausente")?;
        if !video.bytes.starts_with(b"\x1a\x45\xdf\xa3") || video.bytes.len() < 1000 {
            return Err("vídeo não é WebM válido".into());
        }
    }
    if probe == "v29_offline" {
        if output.result.exit_code != Some(51) || output.result.stdout != "v29-ok\n" {
            return Err("sonda V29 não concluiu com o código/saída contratados".into());
        }
        let assertions_file = output
            .artifact_files
            .iter()
            .find(|file| file.path == "assertions.json")
            .ok_or("assertions V29 ausentes")?;
        let assertions: serde_json::Value = serde_json::from_slice(&assertions_file.bytes)?;
        if assertions
            .get("classification")
            .and_then(serde_json::Value::as_str)
            != Some("functional_pass")
            || assertions
                .get("state_reset_between_base_candidate")
                .and_then(serde_json::Value::as_bool)
                != Some(true)
            || assertions
                .get("video_validation")
                .and_then(|validation| validation.get("invalid_video_evidence"))
                .and_then(serde_json::Value::as_bool)
                != Some(false)
        {
            return Err("classificação funcional ou restauração inicial V29 não passou".into());
        }
        for key in ["C1", "C2", "C3", "C4"] {
            let criterion = assertions
                .get("criteria")
                .and_then(|criteria| criteria.get(key))
                .ok_or_else(|| format!("critério V29 ausente: {key}"))?;
            if criterion
                .get("candidate_passed")
                .and_then(serde_json::Value::as_bool)
                != Some(true)
                || criterion
                    .get("negative_detected")
                    .and_then(serde_json::Value::as_bool)
                    != Some(true)
                || criterion
                    .get("proof_status")
                    .and_then(serde_json::Value::as_str)
                    != Some("proof_present")
                || criterion
                    .get("negative_result")
                    .and_then(serde_json::Value::as_str)
                    != Some("functional_failure_detected")
            {
                return Err(format!("critério V29 sem prova positiva/negativa: {key}").into());
            }
        }
        for key in ["base", "candidate"] {
            let digest = assertions
                .get("manifests")
                .and_then(|manifests| manifests.get(key))
                .and_then(|manifest| manifest.get("manifest_digest"))
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| format!("manifesto V29 ausente: {key}"))?;
            if digest.len() != 64 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return Err(format!("digest do manifesto V29 inválido: {key}").into());
            }
        }
        let videos = output
            .artifact_files
            .iter()
            .filter(|file| file.path.ends_with(".webm"))
            .collect::<Vec<_>>();
        if videos.len() < 2
            || videos
                .iter()
                .any(|file| !file.bytes.starts_with(b"\x1a\x45\xdf\xa3") || file.bytes.len() < 1000)
        {
            return Err("vídeos V29 ausentes ou inválidos".into());
        }
        let screenshots = output
            .artifact_files
            .iter()
            .filter(|file| file.path.ends_with(".png"))
            .collect::<Vec<_>>();
        if screenshots.len() < 8
            || screenshots
                .iter()
                .any(|file| !file.bytes.starts_with(b"\x89PNG\r\n\x1a\n"))
        {
            return Err("screenshots V29 ausentes ou inválidos".into());
        }
    }
    Ok(())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mode = std::env::args().nth(1).unwrap_or_else(|| "success".into());
    let orchestrator = orchestrator();
    match mode.as_str() {
        "success" | "large" | "args" | "package" | "package-bad" | "package-link"
        | "package-checksum" | "artifact" | "artifact-link" | "artifact-denied" | "runtime"
        | "runtime-browser" | "v29" | "timeout" | "cpu" | "memory" | "disk" | "network"
        | "fork" => {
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
                "runtime" => ("runtime_success", Duration::from_secs(5), 10),
                "runtime-browser" => ("runtime_browser", Duration::from_secs(15), 20),
                "v29" => ("v29_offline", Duration::from_secs(25), 20),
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
            export_artifacts(&output)?;
            println!("{}", serde_json::to_string_pretty(&output)?);
            validate_runtime_output(probe, &output)?;
        }
        "runtime-sequence" => {
            let first = run_probe(
                &orchestrator,
                "runtime_success",
                Duration::from_secs(5),
                10,
                "project-runtime-sequence".into(),
                None,
            )
            .await?;
            let second = run_probe(
                &orchestrator,
                "runtime_success",
                Duration::from_secs(5),
                10,
                "project-runtime-sequence".into(),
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
