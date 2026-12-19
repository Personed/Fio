use fio_firecracker::agent::{AgentRunInput, run_agent_once};
use fio_firecracker::contract::{
    CommandSpec, ContextRestore, NetworkPolicy, OutputPolicy, ResourceLimits, WorkKind,
    WorkRequest, microvm_spec_from_work, now_unix, sha256_file_hex,
};
use fio_firecracker::{
    FirecrackerConfig, FirecrackerOrchestrator, NetworkPolicy as VmNetworkPolicy,
};
use fio_model::{DeterministicAdapter, DeterministicBehavior, PriceBook};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::Duration;
use uuid::Uuid;

fn digest_text(value: &str) -> String {
    hex::encode(Sha256::digest(value.as_bytes()))
}

fn work_request(
    workspace_id: Uuid,
    operation_key: &str,
    kernel: &std::path::Path,
    rootfs: &std::path::Path,
    package: &std::path::Path,
    logical_state_digest: Option<String>,
) -> Result<WorkRequest, Box<dyn std::error::Error>> {
    let now = now_unix();
    Ok(WorkRequest {
        contract_version: fio_firecracker::contract::EXECUTOR_CONTRACT_VERSION,
        operation_id: Uuid::new_v4(),
        operation_key: operation_key.into(),
        workspace_opaque: digest_text(&workspace_id.to_string()),
        work_kind: WorkKind::AgentRuntime,
        revision_set_digest: digest_text("agent-runtime-proof-v1"),
        input_package_digest: sha256_file_hex(package)?,
        kernel_digest: sha256_file_hex(kernel)?,
        rootfs_digest: sha256_file_hex(rootfs)?,
        commands: vec![CommandSpec {
            program: "fio-agent".into(),
            args: vec![],
            working_dir: "/".into(),
            package_entry: None,
            allowed_env_keys: vec![],
        }],
        limits: ResourceLimits {
            vcpu_count: 1,
            memory_mib: 128,
            disk_mib: 32,
            process_limit: 64,
            max_runtime_ms: 30_000,
            inactivity_timeout_ms: 8_000,
            max_output_bytes: 64 * 1024,
        },
        network: NetworkPolicy {
            default_deny: true,
            allowed_control_channels: vec!["vsock:1052".into()],
        },
        output: OutputPolicy {
            allowed_artifact_kinds: vec!["proposal".into()],
            max_artifacts: 1,
            max_total_bytes: 64 * 1024,
        },
        context: logical_state_digest.map(|digest| ContextRestore {
            logical_state_digest: digest,
            previous_operation_id: None,
        }),
        issued_at_unix: now,
        expires_at_unix: now + 120,
    })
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
            std::env::var("FIO_FC_WORKDIR").unwrap_or_else(|_| "ops/jailer".into()),
        ),
        kvm_path: PathBuf::from(
            std::env::var("FIO_KVM_PATH").unwrap_or_else(|_| "/dev/kvm".into()),
        ),
        startup_timeout: Duration::from_secs(5),
        ..FirecrackerConfig::default()
    })
}

fn paths() -> (PathBuf, PathBuf, PathBuf) {
    (
        PathBuf::from(
            std::env::var("FIO_FC_KERNEL")
                .unwrap_or_else(|_| "ops/firecracker/vmlinux-6.18.65".into()),
        ),
        PathBuf::from(
            std::env::var("FIO_FC_AGENT_ROOTFS")
                .unwrap_or_else(|_| "ops/firecracker/agent-runtime.ext4".into()),
        ),
        PathBuf::from(
            std::env::var("FIO_FC_EMPTY_PACKAGE")
                .unwrap_or_else(|_| "ops/firecracker/empty-package.bin".into()),
        ),
    )
}

fn spec_for(
    workspace_id: Uuid,
    operation_key: &str,
    logical_state_digest: Option<String>,
) -> Result<(fio_firecracker::MicroVmSpec, WorkRequest), Box<dyn std::error::Error>> {
    let (kernel, rootfs, package) = paths();
    let work = work_request(
        workspace_id,
        operation_key,
        &kernel,
        &rootfs,
        &package,
        logical_state_digest,
    )?;
    let mut spec = microvm_spec_from_work(&work, workspace_id, kernel, rootfs)?;
    spec.init_path = Some("/fio-agent".into());
    spec.vsock_port = Some(fio_guest_protocol::CONTROL_VSOCK_PORT);
    spec.network = VmNetworkPolicy::Disabled;
    spec.validate()?;
    Ok((spec, work))
}

async fn run_one(
    orchestrator: &FirecrackerOrchestrator,
    workspace_id: Uuid,
    operation_key: String,
    logical_state_digest: Option<String>,
) -> Result<fio_firecracker::agent::AgentRunOutput, Box<dyn std::error::Error>> {
    let (kernel, rootfs, package) = paths();
    let work = work_request(
        workspace_id,
        &operation_key,
        &kernel,
        &rootfs,
        &package,
        logical_state_digest,
    )?;
    let behavior = match std::env::var("FIO_TEST_MODEL_BEHAVIOR")
        .unwrap_or_else(|_| "valid".into())
        .as_str()
    {
        "valid" => DeterministicBehavior::ValidPlan,
        "invalid_json" => DeterministicBehavior::InvalidJson,
        "truncated" => DeterministicBehavior::Truncated,
        "wrong_model" => DeterministicBehavior::WrongModel,
        "unavailable" => DeterministicBehavior::Unavailable,
        other => return Err(format!("comportamento de modelo desconhecido: {other}").into()),
    };
    let adapter = DeterministicAdapter { behavior };
    Ok(run_agent_once(
        orchestrator,
        AgentRunInput {
            workspace_id,
            work,
            objective_summary: "retomar objetivo sintético sem executar código externo".into(),
            control_secret: b"agent-runtime-proof-secret".to_vec(),
            selected_model: "modelo-teste-v1".into(),
            price_book: PriceBook {
                version: "precos-teste-2026-12-16".into(),
                currency: "USD".into(),
                usage_unit: "token".into(),
                input_micro_minor_per_million: 100_000_000,
                output_micro_minor_per_million: 300_000_000,
            },
            known_tools: BTreeSet::from(["project.read".to_string()]),
            kernel_image: kernel,
            rootfs_image: rootfs,
        },
        &adapter,
    )
    .await?)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mode = std::env::args().nth(1).unwrap_or_else(|| "single".into());
    let orchestrator = orchestrator();
    match mode.as_str() {
        "single" => {
            let output =
                run_one(&orchestrator, Uuid::new_v4(), "agent-single".into(), None).await?;
            println!("{}", serde_json::to_string_pretty(&output)?);
        }
        "sequence" => {
            let workspace = Uuid::new_v4();
            let first = run_one(&orchestrator, workspace, "agent-sequence-1".into(), None).await?;
            let second = run_one(
                &orchestrator,
                workspace,
                "agent-sequence-2".into(),
                Some(first.proposal.output_digest.clone()),
            )
            .await?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "first": first,
                    "second": second,
                    "second_restored": second.proposal.restored_from_digest,
                    "distinct_microvms": first.microvm_id != second.microvm_id,
                }))?
            );
        }
        "concurrent" => {
            let left_workspace = Uuid::new_v4();
            let right_workspace = Uuid::new_v4();
            let left = run_one(&orchestrator, left_workspace, "agent-left".into(), None);
            let right = run_one(&orchestrator, right_workspace, "agent-right".into(), None);
            let (left, right) = tokio::join!(left, right);
            let left = left?;
            let right = right?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "left": left,
                    "right": right,
                    "distinct_microvms": left.microvm_id != right.microvm_id,
                    "distinct_workspaces": left_workspace != right_workspace,
                }))?
            );
        }
        "cancel-start" => {
            let workspace = Uuid::new_v4();
            let (spec, _) = spec_for(workspace, "agent-cancel-start", None)?;
            let started = std::time::Instant::now();
            let vm = orchestrator.create_microvm(spec).await?;
            let microvm_id = vm.id();
            let receipt = vm.destroy().await?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "microvm_id": microvm_id,
                    "cancelled_immediately_after_start": true,
                    "destroyed_at_epoch_seconds": receipt.destroyed_at_epoch_seconds,
                    "total_ms": started.elapsed().as_millis(),
                }))?
            );
        }
        "orphan-leave" => {
            let workspace = Uuid::new_v4();
            let (spec, _) = spec_for(workspace, "agent-orphan", None)?;
            let vm = orchestrator.create_microvm(spec).await?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "microvm_id": vm.id(),
                    "pid": vm.pid(),
                    "workdir": vm.workdir(),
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
        "idle" => {
            let workspace = Uuid::new_v4();
            let (spec, _) = spec_for(workspace, "agent-idle", None)?;
            let vm = orchestrator.create_microvm(spec).await?;
            let microvm_id = vm.id();
            let workdir = vm.workdir().to_path_buf();
            tokio::time::sleep(Duration::from_secs(10)).await;
            let removed_by_inactivity = !workdir.exists();
            let receipt = vm.destroy().await?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "microvm_id": microvm_id,
                    "removed_by_inactivity": removed_by_inactivity,
                    "destroyed_at_epoch_seconds": receipt.destroyed_at_epoch_seconds,
                }))?
            );
            if !removed_by_inactivity {
                return Err("microVM ociosa não foi removida pelo limite de inatividade".into());
            }
        }
        other => {
            return Err(format!("modo desconhecido: {other}").into());
        }
    }
    Ok(())
}
