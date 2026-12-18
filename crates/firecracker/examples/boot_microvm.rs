use fio_firecracker::{FirecrackerConfig, FirecrackerOrchestrator, MicroVmSpec, NetworkPolicy};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use uuid::Uuid;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let binary = std::env::var("FIO_FIRECRACKER_BIN").unwrap_or_else(|_| "firecracker".into());
    let jailer = std::env::var("FIO_JAILER_BIN").unwrap_or_else(|_| "jailer".into());
    let kernel = std::env::var("FIO_FC_KERNEL")
        .map(PathBuf::from)
        .expect("defina FIO_FC_KERNEL");
    let rootfs = std::env::var("FIO_FC_ROOTFS")
        .map(PathBuf::from)
        .expect("defina FIO_FC_ROOTFS");
    let jailer_base = std::env::var("FIO_FC_WORKDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("ops/jailer"));

    let orchestrator = FirecrackerOrchestrator::new(FirecrackerConfig {
        binary_path: PathBuf::from(binary),
        jailer_path: PathBuf::from(jailer),
        jailer_base_dir: jailer_base,
        ..FirecrackerConfig::default()
    });
    let spec = MicroVmSpec {
        workspace_id: Uuid::nil(),
        operation_id: Uuid::nil(),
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

    let started = Instant::now();
    let vm = orchestrator.create_microvm(spec).await?;
    let boot_ms = started.elapsed().as_millis();
    println!("microvm={} boot_config_ms={boot_ms}", vm.id());
    tokio::time::sleep(Duration::from_secs(1)).await;
    if let Some(pid) = vm.pid() {
        let status = tokio::fs::read_to_string(format!("/proc/{pid}/status"))
            .await
            .unwrap_or_default();
        if let Some(rss) = status.lines().find(|line| line.starts_with("VmRSS:")) {
            let normalized = rss.split_whitespace().collect::<Vec<_>>().join("_");
            println!("firecracker_{normalized}");
        }
        if let Some(uid) = status.lines().find(|line| line.starts_with("Uid:")) {
            let normalized = uid.split_whitespace().collect::<Vec<_>>().join("_");
            println!("firecracker_{normalized}");
        }
    }
    let cgroup = format!("/sys/fs/cgroup/fio/{}/memory.max", vm.id());
    if let Ok(limit) = tokio::fs::read_to_string(cgroup).await {
        println!("cgroup_memory_max={}", limit.trim());
    }
    let log = tokio::fs::read_to_string(vm.jail_root().join("firecracker.log"))
        .await
        .unwrap_or_default();
    let serial_lines = log
        .lines()
        .filter(|line| {
            line.contains("Linux version")
                || line.contains("login:")
                || line.contains("Reached target")
        })
        .take(5)
        .collect::<Vec<_>>();
    println!("serial_evidence={serial_lines:?}");
    let receipt = vm.destroy().await?;
    println!(
        "destroyed={} at={} total_ms={}",
        receipt.microvm_id,
        receipt.destroyed_at_epoch_seconds,
        started.elapsed().as_millis()
    );
    Ok(())
}
