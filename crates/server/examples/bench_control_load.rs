use fio_adapters::queue::{EventJobInput, claim_jobs, complete_job, enqueue_event_with_job};
use serde::Serialize;
use serde_json::json;
use sqlx::postgres::PgPoolOptions;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

#[derive(Default, Clone)]
struct WorkerStats {
    operations: u64,
    errors: u64,
    latency_micros_total: u128,
    latency_micros_max: u128,
    latencies_micros: Vec<u128>,
}

#[derive(Serialize)]
struct PhaseReport {
    phase: String,
    duration_ms: u128,
    http_operations: u64,
    http_errors: u64,
    http_p50_us: u128,
    http_p95_us: u128,
    http_p99_us: u128,
    http_max_us: u128,
    queue_operations: u64,
    queue_errors: u64,
    queue_p50_us: u128,
    queue_p95_us: u128,
    queue_p99_us: u128,
    queue_max_us: u128,
    noisy_workspace_operations: u64,
    noisy_workspace_p95_us: u128,
    small_workspace_operations: u64,
    small_workspace_p95_us: u128,
    operations_per_second: f64,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let phase = std::env::var("BENCH_PHASE").unwrap_or_else(|_| "load".into());
    let seconds = std::env::var("BENCH_SECONDS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(10);
    let http_workers = std::env::var("BENCH_HTTP_WORKERS")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    let queue_workers = std::env::var("BENCH_QUEUE_WORKERS")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    let http_rps = std::env::var("BENCH_HTTP_RPS")
        .ok()
        .and_then(|value| value.parse::<f64>().ok())
        .unwrap_or(0.0);
    let queue_rps = std::env::var("BENCH_QUEUE_RPS")
        .ok()
        .and_then(|value| value.parse::<f64>().ok())
        .unwrap_or(0.0);
    let base_url =
        std::env::var("BENCH_API_BASE").unwrap_or_else(|_| "http://127.0.0.1:4100".into());
    let database_url = std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| "postgres://ubuntu@127.0.0.1:5432/fio_bench".into());

    let started = Instant::now();
    let deadline = started + Duration::from_secs(seconds);
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(3))
        .build()?;
    let pool = PgPoolOptions::new()
        .max_connections(8)
        .connect(&database_url)
        .await?;

    let mut tasks = tokio::task::JoinSet::new();
    for _ in 0..http_workers {
        let client = client.clone();
        let url = format!("{base_url}/health/ready");
        let interval = worker_interval(http_rps, http_workers);
        tasks.spawn(async move { (0u8, http_worker(client, url, deadline, interval).await) });
    }
    for queue_index in 0..queue_workers {
        let pool = pool.clone();
        let interval = worker_interval(queue_rps, queue_workers);
        let workspace_override = (queue_index == 0).then(|| Uuid::from_u128(1));
        tasks.spawn(async move {
            let kind = if workspace_override.is_some() {
                2u8
            } else {
                1u8
            };
            (
                kind,
                queue_worker(pool, deadline, interval, workspace_override).await,
            )
        });
    }

    let mut http = WorkerStats::default();
    let mut queue = WorkerStats::default();
    let mut noisy = WorkerStats::default();
    let mut small = WorkerStats::default();
    while let Some(result) = tasks.join_next().await {
        let (kind, stats) = result?;
        match kind {
            0 => merge(&mut http, stats),
            2 => {
                merge(&mut noisy, stats.clone());
                merge(&mut queue, stats);
            }
            _ => {
                merge(&mut small, stats.clone());
                merge(&mut queue, stats);
            }
        }
    }

    let report = PhaseReport {
        phase,
        duration_ms: started.elapsed().as_millis(),
        http_operations: http.operations,
        http_errors: http.errors,
        http_p50_us: percentile(&mut http.latencies_micros, 50),
        http_p95_us: percentile(&mut http.latencies_micros, 95),
        http_p99_us: percentile(&mut http.latencies_micros, 99),
        http_max_us: http.latency_micros_max,
        queue_operations: queue.operations,
        queue_errors: queue.errors,
        queue_p50_us: percentile(&mut queue.latencies_micros, 50),
        queue_p95_us: percentile(&mut queue.latencies_micros, 95),
        queue_p99_us: percentile(&mut queue.latencies_micros, 99),
        queue_max_us: queue.latency_micros_max,
        noisy_workspace_operations: noisy.operations,
        noisy_workspace_p95_us: percentile(&mut noisy.latencies_micros, 95),
        small_workspace_operations: small.operations,
        small_workspace_p95_us: percentile(&mut small.latencies_micros, 95),
        operations_per_second: (http.operations + queue.operations) as f64
            / started.elapsed().as_secs_f64(),
    };
    println!("{}", serde_json::to_string(&report)?);
    Ok(())
}

async fn http_worker(
    client: reqwest::Client,
    url: String,
    deadline: Instant,
    interval: Option<Duration>,
) -> WorkerStats {
    let mut stats = WorkerStats::default();
    while Instant::now() < deadline {
        let started = Instant::now();
        let result = client.get(&url).send().await;
        let latency = started.elapsed().as_micros();
        stats.operations += 1;
        stats.latency_micros_total += latency;
        stats.latency_micros_max = stats.latency_micros_max.max(latency);
        stats.latencies_micros.push(latency);
        match result {
            Ok(response) if response.status().is_success() => {}
            _ => stats.errors += 1,
        }
        if let Some(interval) = interval {
            tokio::time::sleep(interval).await;
        }
    }
    stats
}

async fn queue_worker(
    pool: sqlx::PgPool,
    deadline: Instant,
    interval: Option<Duration>,
    workspace_override: Option<Uuid>,
) -> WorkerStats {
    let workspace_id = workspace_override.unwrap_or_else(Uuid::new_v4);
    let mut stats = WorkerStats::default();
    while Instant::now() < deadline {
        let started = Instant::now();
        let mut failed = false;
        let effect = Uuid::new_v4().to_string();
        let input = EventJobInput {
            workspace_id,
            event_id: Uuid::new_v4(),
            source: "benchmark",
            source_delivery_id: effect.clone(),
            event_type: "synthetic_capacity",
            event_payload: json!({"synthetic": true}),
            job_id: Uuid::new_v4(),
            job_kind: "benchmark_cycle",
            job_dedupe_key: effect,
            job_payload: json!({"synthetic": true}),
            priority: 100,
            run_at_unix: 0,
            max_attempts: 1,
        };
        if enqueue_event_with_job(&pool, input).await.is_err() {
            failed = true;
        }
        if !failed {
            match claim_jobs(&pool, "bench", 1, now_unix(), 10).await {
                Ok(claims) if !claims.is_empty() => {
                    if complete_job(&pool, "bench", &claims[0], None)
                        .await
                        .is_err()
                    {
                        failed = true;
                    }
                }
                Ok(_) => failed = true,
                Err(_) => failed = true,
            }
        }
        let latency = started.elapsed().as_micros();
        stats.operations += 1;
        stats.latency_micros_total += latency;
        stats.latency_micros_max = stats.latency_micros_max.max(latency);
        stats.latencies_micros.push(latency);
        if failed {
            stats.errors += 1;
        }
        if let Some(interval) = interval {
            tokio::time::sleep(interval).await;
        }
    }
    stats
}

fn merge(target: &mut WorkerStats, source: WorkerStats) {
    target.operations += source.operations;
    target.errors += source.errors;
    target.latency_micros_total += source.latency_micros_total;
    target.latency_micros_max = target.latency_micros_max.max(source.latency_micros_max);
    target.latencies_micros.extend(source.latencies_micros);
}

fn percentile(values: &mut [u128], percentile: usize) -> u128 {
    if values.is_empty() {
        return 0;
    }
    values.sort_unstable();
    let index = ((values.len() - 1) * percentile) / 100;
    values[index]
}

fn worker_interval(total_rps: f64, workers: usize) -> Option<Duration> {
    if total_rps <= 0.0 || workers == 0 {
        return None;
    }
    Some(Duration::from_secs_f64(workers as f64 / total_rps))
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}
