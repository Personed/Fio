use crate::queue::{
    OutboxInput, claim_jobs_for_kinds, claim_outbox, complete_job, fail_job, fail_outbox,
    load_job_payload, load_outbox_payload, mark_outbox_sent, mark_outbox_uncertain,
};
use serde_json::Value as JsonValue;
use sqlx::PgPool;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::task::JoinHandle;
use uuid::Uuid;

pub type BoxedFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub enum JobOutcome {
    Complete { outbox: Option<OutboxInput> },
    RetryableFailure,
}

pub trait JobHandler: Send + Sync {
    fn handle<'a>(
        &'a self,
        workspace_id: Uuid,
        job_id: Uuid,
        payload: JsonValue,
    ) -> BoxedFuture<'a, JobOutcome>;
}

pub enum SendOutcome {
    Sent { remote_id: String },
    Uncertain { remote_id: Option<String> },
    RetryableFailure,
}

pub trait OutboxSender: Send + Sync {
    fn send<'a>(
        &'a self,
        workspace_id: Uuid,
        outbox_id: Uuid,
        channel: String,
        destination: String,
        payload: JsonValue,
    ) -> BoxedFuture<'a, SendOutcome>;
}

#[derive(Clone)]
pub struct SchedulerConfig {
    pub worker_id: String,
    pub batch_size: i64,
    pub lease_seconds: i64,
    pub poll_interval: Duration,
    pub kinds: Vec<String>,
}

impl SchedulerConfig {
    pub fn test(worker_id: &str) -> Self {
        Self {
            worker_id: worker_id.into(),
            batch_size: 4,
            lease_seconds: 30,
            poll_interval: Duration::from_millis(20),
            kinds: vec![],
        }
    }
}

pub struct SchedulerHandle {
    cancel: Arc<AtomicBool>,
    task: JoinHandle<()>,
}

impl SchedulerHandle {
    pub async fn shutdown(self) {
        self.cancel.store(true, Ordering::SeqCst);
        let _ = self.task.await;
    }
}

pub fn spawn_job_worker<H>(
    pool: PgPool,
    config: SchedulerConfig,
    handler: Arc<H>,
) -> SchedulerHandle
where
    H: JobHandler + 'static,
{
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = cancel.clone();
    let task = tokio::spawn(async move {
        while !worker_cancel.load(Ordering::SeqCst) {
            let now = now_unix();
            let claims = match claim_jobs_for_kinds(
                &pool,
                &config.worker_id,
                config.batch_size,
                now,
                config.lease_seconds,
                &config.kinds,
            )
            .await
            {
                Ok(claims) => claims,
                Err(error) => {
                    tracing::warn!(%error, worker = %config.worker_id, "falha ao reivindicar trabalhos");
                    tokio::time::sleep(config.poll_interval).await;
                    continue;
                }
            };
            if claims.is_empty() {
                tokio::time::sleep(config.poll_interval).await;
                continue;
            }
            for claim in claims {
                if worker_cancel.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(Some(payload)) =
                    load_job_payload(&pool, claim.workspace_id, claim.job_id).await
                else {
                    let _ = fail_job(&pool, &config.worker_id, &claim, now_unix()).await;
                    continue;
                };
                match handler
                    .handle(claim.workspace_id, claim.job_id, payload)
                    .await
                {
                    JobOutcome::Complete { outbox } => {
                        let _ = complete_job(&pool, &config.worker_id, &claim, outbox).await;
                    }
                    JobOutcome::RetryableFailure => {
                        let _ = fail_job(&pool, &config.worker_id, &claim, now_unix()).await;
                    }
                }
            }
        }
    });
    SchedulerHandle { cancel, task }
}

pub fn spawn_outbox_worker<S>(
    pool: PgPool,
    config: SchedulerConfig,
    sender: Arc<S>,
) -> SchedulerHandle
where
    S: OutboxSender + 'static,
{
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = cancel.clone();
    let task = tokio::spawn(async move {
        while !worker_cancel.load(Ordering::SeqCst) {
            let now = now_unix();
            let claims = match claim_outbox(
                &pool,
                &config.worker_id,
                config.batch_size,
                now,
                config.lease_seconds,
            )
            .await
            {
                Ok(claims) => claims,
                Err(_) => {
                    tokio::time::sleep(config.poll_interval).await;
                    continue;
                }
            };
            if claims.is_empty() {
                tokio::time::sleep(config.poll_interval).await;
                continue;
            }
            for claim in claims {
                if worker_cancel.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(Some((channel, destination, payload))) =
                    load_outbox_payload(&pool, claim.workspace_id, claim.outbox_id).await
                else {
                    let _ = fail_outbox(&pool, &config.worker_id, &claim, now_unix()).await;
                    continue;
                };
                match sender
                    .send(
                        claim.workspace_id,
                        claim.outbox_id,
                        channel,
                        destination,
                        payload,
                    )
                    .await
                {
                    SendOutcome::Sent { remote_id } => {
                        let _ =
                            mark_outbox_sent(&pool, &config.worker_id, &claim, &remote_id).await;
                    }
                    SendOutcome::Uncertain { remote_id } => {
                        let _ = mark_outbox_uncertain(
                            &pool,
                            &config.worker_id,
                            &claim,
                            remote_id.as_deref(),
                        )
                        .await;
                    }
                    SendOutcome::RetryableFailure => {
                        let _ = fail_outbox(&pool, &config.worker_id, &claim, now_unix()).await;
                    }
                }
            }
        }
    });
    SchedulerHandle { cancel, task }
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}
