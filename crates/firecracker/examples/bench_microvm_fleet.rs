use fio_firecracker::{FirecrackerConfig, FirecrackerOrchestrator, MicroVmSpec, NetworkPolicy};
use serde::Serialize;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use uuid::Uuid;

#[derive(Serialize)]
struct VmMeasurement {
    microvm_id: Uuid,
    boot_config_ms: u128,
    memory_current_bytes: u64,
    memory_limit_bytes: u64,
    uid_primary: u32,
    gid_primary: u32,
    destroy_ms: u128,
    lifetime_ms: u128,
    serial_boot_evidence: bool,
}

#[derive(Serialize)]
struct FleetReport {
    concurrency: usize,
    succeeded: usize,
    boot_p50_ms: u128,
    boot_p95_ms: u128,
    boot_max_ms: u128,
    memory_min_mib: u64,
    memory_p95_mib: u64,
    memory_max_mib: u64,
    memory_total_mib: u64,
    destroy_p95_ms: u128,
    all_destroyed: bool,
    isolation_uid_gid: bool,
    memory_limits_correct: bool,
    serial_boot_evidence_count: usize,
    measurements: Vec<VmMeasurement>,
    cancellation: CancellationMeasurement,
    inactivity: CancellationMeasurement,
}

#[derive(Serialize)]
struct CancellationMeasurement {
    observed_after_ms: u128,
    process_gone: bool,
    workdir_removed: bool,
    cgroup_removed: bool,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let concurrency = std::env::var("FIO_BENCH_VM_CONCURRENCY")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(3);
    let orchestrator = FirecrackerOrchestrator::new(FirecrackerConfig {
        binary_path: PathBuf::from(
            std::env::var("FIO_FIRECRACKER_BIN").unwrap_or_else(|_| "firecracker".into()),
        ),
        jailer_path: PathBuf::from(
            std::env::var("FIO_JAILER_BIN").unwrap_or_else(|_| "jailer".into()),
        ),
        jailer_base_dir: std::env::var("FIO_FC_WORKDIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("ops/jailer-fleet")),
        ..FirecrackerConfig::default()
    });
    let kernel = std::env::var("FIO_FC_KERNEL").map(PathBuf::from)?;
    let rootfs = std::env::var("FIO_FC_ROOTFS").map(PathBuf::from)?;

    let mut tasks = tokio::task::JoinSet::new();
    for index in 0..concurrency {
        let orchestrator = orchestrator.clone();
        let kernel = kernel.clone();
        let rootfs = rootfs.clone();
        tasks.spawn(async move { measure_vm(orchestrator, kernel, rootfs, index).await });
    }
    let mut measurements = Vec::new();
    while let Some(result) = tasks.join_next().await {
        measurements.push(result??);
    }
    measurements.sort_by_key(|measurement| measurement.boot_config_ms);

    let cancellation = measure_cancellation(
        orchestrator.clone(),
        kernel.clone(),
        rootfs.clone(),
        Duration::from_secs(2),
        None,
    )
    .await?;
    let inactivity = measure_cancellation(
        orchestrator,
        kernel,
        rootfs,
        Duration::from_secs(30),
        Some(Duration::from_secs(2)),
    )
    .await?;
    let boot_values = measurements
        .iter()
        .map(|measurement| measurement.boot_config_ms)
        .collect::<Vec<_>>();
    let memory_values = measurements
        .iter()
        .map(|measurement| measurement.memory_current_bytes / 1024 / 1024)
        .collect::<Vec<_>>();
    let destroy_values = measurements
        .iter()
        .map(|measurement| measurement.destroy_ms)
        .collect::<Vec<_>>();
    let report = FleetReport {
        concurrency,
        succeeded: measurements.len(),
        boot_p50_ms: percentile(boot_values.clone(), 50),
        boot_p95_ms: percentile(boot_values.clone(), 95),
        boot_max_ms: boot_values.iter().copied().max().unwrap_or(0),
        memory_min_mib: memory_values.iter().copied().min().unwrap_or(0),
        memory_p95_mib: percentile_u64(memory_values.clone(), 95),
        memory_max_mib: memory_values.iter().copied().max().unwrap_or(0),
        memory_total_mib: memory_values.iter().sum(),
        destroy_p95_ms: percentile(destroy_values, 95),
        all_destroyed: true,
        isolation_uid_gid: measurements.iter().all(|measurement| {
            measurement.uid_primary == 65534 && measurement.gid_primary == 65534
        }),
        memory_limits_correct: measurements
            .iter()
            .all(|measurement| measurement.memory_limit_bytes == 128 * 1024 * 1024),
        serial_boot_evidence_count: measurements
            .iter()
            .filter(|measurement| measurement.serial_boot_evidence)
            .count(),
        measurements,
        cancellation,
        inactivity,
    };
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}

async fn measure_vm(
    orchestrator: FirecrackerOrchestrator,
    kernel: PathBuf,
    rootfs: PathBuf,
    index: usize,
) -> Result<VmMeasurement, Box<dyn std::error::Error + Send + Sync>> {
    let spec = MicroVmSpec {
        workspace_id: Uuid::from_u128(index as u128 + 1),
        operation_id: Uuid::new_v4(),
        kernel_image: kernel,
        rootfs_image: rootfs,
        vcpu_count: 1,
        memory_mib: 128,
        disk_mib: 768,
        process_limit: 128,
        max_runtime: Duration::from_secs(30),
        inactivity_timeout: None,
        network: NetworkPolicy::Disabled,
        init_path: None,
        vsock_port: None,
        rootfs_read_only: false,
    };
    let lifetime_started = Instant::now();
    let started = Instant::now();
    let vm = orchestrator.create_microvm(spec).await?;
    let boot_ms = started.elapsed().as_millis();
    tokio::time::sleep(Duration::from_secs(1)).await;
    let memory_current = tokio::fs::read_to_string(vm.cgroup_path().join("memory.current"))
        .await
        .ok()
        .and_then(|value| value.trim().parse::<u64>().ok())
        .unwrap_or(0);
    let memory_limit = tokio::fs::read_to_string(vm.cgroup_path().join("memory.max"))
        .await
        .ok()
        .and_then(|value| value.trim().parse::<u64>().ok())
        .unwrap_or(0);
    let (uid, gid) = if let Some(pid) = vm.pid() {
        let status = tokio::fs::read_to_string(format!("/proc/{pid}/status"))
            .await
            .unwrap_or_default();
        (parse_id(&status, "Uid:"), parse_id(&status, "Gid:"))
    } else {
        (0, 0)
    };
    let log = tokio::fs::read_to_string(vm.jail_root().join("firecracker.log"))
        .await
        .unwrap_or_default();
    let serial_boot_evidence = log.contains("Linux version") || log.contains("Reached target");
    let id = vm.id();
    let destroy_started = Instant::now();
    vm.destroy().await?;
    Ok(VmMeasurement {
        microvm_id: id,
        boot_config_ms: boot_ms,
        memory_current_bytes: memory_current,
        memory_limit_bytes: memory_limit,
        uid_primary: uid,
        gid_primary: gid,
        destroy_ms: destroy_started.elapsed().as_millis(),
        lifetime_ms: lifetime_started.elapsed().as_millis(),
        serial_boot_evidence,
    })
}

async fn measure_cancellation(
    orchestrator: FirecrackerOrchestrator,
    kernel: PathBuf,
    rootfs: PathBuf,
    max_runtime: Duration,
    inactivity_timeout: Option<Duration>,
) -> Result<CancellationMeasurement, Box<dyn std::error::Error + Send + Sync>> {
    let spec = MicroVmSpec {
        workspace_id: Uuid::from_u128(999),
        operation_id: Uuid::new_v4(),
        kernel_image: kernel,
        rootfs_image: rootfs,
        vcpu_count: 1,
        memory_mib: 128,
        disk_mib: 768,
        process_limit: 128,
        max_runtime,
        inactivity_timeout,
        network: NetworkPolicy::Disabled,
        init_path: None,
        vsock_port: None,
        rootfs_read_only: false,
    };
    let vm = orchestrator.create_microvm(spec).await?;
    let pid = vm.pid().unwrap_or(0);
    let workdir = vm.workdir().to_path_buf();
    let cgroup = vm.cgroup_path().to_path_buf();
    std::mem::forget(vm);
    let started = Instant::now();
    tokio::time::sleep(Duration::from_secs(4)).await;
    Ok(CancellationMeasurement {
        observed_after_ms: started.elapsed().as_millis(),
        process_gone: pid == 0 || !PathBuf::from(format!("/proc/{pid}")).exists(),
        workdir_removed: !workdir.exists(),
        cgroup_removed: !cgroup.exists(),
    })
}

fn parse_id(status: &str, key: &str) -> u32 {
    status
        .lines()
        .find(|line| line.starts_with(key))
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|value| value.parse().ok())
        .unwrap_or(0)
}

fn percentile(mut values: Vec<u128>, percentile: usize) -> u128 {
    if values.is_empty() {
        return 0;
    }
    values.sort_unstable();
    values[((values.len() - 1) * percentile) / 100]
}

fn percentile_u64(mut values: Vec<u64>, percentile: usize) -> u64 {
    if values.is_empty() {
        return 0;
    }
    values.sort_unstable();
    values[((values.len() - 1) * percentile) / 100]
}
