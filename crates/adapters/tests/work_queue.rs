use fio_adapters::queue::{
    EnqueueOutcome, EventJobInput, OutboxInput, cancel_job, claim_jobs, claim_jobs_for_kinds,
    claim_outbox, complete_job, enqueue_event_with_job, enqueue_outbox, fail_job, load_job_payload,
    mark_outbox_sent, mark_outbox_uncertain, record_outbox_receipt,
};
use serde_json::json;
use sqlx::postgres::PgPoolOptions;
use sqlx::{PgPool, Row};
use std::collections::BTreeSet;
use uuid::Uuid;

fn input(workspace_id: Uuid, delivery: &str, dedupe: &str) -> EventJobInput {
    EventJobInput {
        workspace_id,
        event_id: Uuid::new_v4(),
        source: "github",
        source_delivery_id: delivery.into(),
        event_type: "pull_request",
        event_payload: json!({"delivery": delivery}),
        job_id: Uuid::new_v4(),
        job_kind: "processar_evento",
        job_dedupe_key: dedupe.into(),
        job_payload: json!({"effect": dedupe}),
        priority: 100,
        run_at_unix: 1_000,
        max_attempts: 3,
    }
}

fn outbox(workspace_id: Uuid, suffix: &str, effect: Option<&str>) -> OutboxInput {
    OutboxInput {
        workspace_id,
        outbox_id: Uuid::new_v4(),
        channel: "whatsapp",
        destination: "+5500000000000".into(),
        transport_dedupe_key: format!("transport-{suffix}"),
        business_effect_key: effect.map(str::to_string),
        payload: json!({"text": "mensagem sintética"}),
        run_at_unix: 1_000,
    }
}

async fn set_context(pool: &PgPool, workspace_id: Uuid) -> sqlx::Transaction<'_, sqlx::Postgres> {
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace_id.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    tx
}

async fn count_table(pool: &PgPool, workspace_id: Uuid, table: &str) -> i64 {
    let mut tx = set_context(pool, workspace_id).await;
    let sql = format!("SELECT count(*) FROM {table}");
    let count = sqlx::query_scalar::<_, i64>(&sql)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    count
}

async fn index_state(pool: &PgPool, table: &str, workspace_id: Uuid, id: Uuid) -> String {
    let sql = format!("SELECT state FROM {table} WHERE workspace_id = $1 AND id = $2");
    sqlx::query_scalar::<_, String>(&sql)
        .bind(workspace_id)
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn fila_duravel_dedup_recovers_leases_and_separates_transport_from_effect() {
    let Ok(database_url) = std::env::var("FIO_TEST_DATABASE_URL") else {
        eprintln!("pulando: defina FIO_TEST_DATABASE_URL");
        return;
    };
    let pool = PgPoolOptions::new()
        .max_connections(4)
        .connect(&database_url)
        .await
        .unwrap();
    let workspace_id = Uuid::new_v4();
    let now = 1_000;

    let first = enqueue_event_with_job(&pool, input(workspace_id, "delivery-1", "commit-effect-1"))
        .await
        .unwrap();
    let EnqueueOutcome::Inserted { job_id, .. } = first else {
        panic!("primeiro evento deveria criar trabalho");
    };

    assert_eq!(
        enqueue_event_with_job(&pool, input(workspace_id, "delivery-1", "commit-effect-1"))
            .await
            .unwrap(),
        EnqueueOutcome::DuplicateEvent
    );
    let same_effect =
        enqueue_event_with_job(&pool, input(workspace_id, "delivery-2", "commit-effect-1"))
            .await
            .unwrap();
    assert!(matches!(
        same_effect,
        EnqueueOutcome::Inserted { job_id: existing, .. } if existing == job_id
    ));
    assert_eq!(count_table(&pool, workspace_id, "inbox_events").await, 2);
    assert_eq!(count_table(&pool, workspace_id, "jobs").await, 1);
    assert_eq!(
        count_table(&pool, workspace_id, "work_transitions").await,
        2
    );

    let (first_claim, competing_claim) = tokio::join!(
        claim_jobs(&pool, "worker-a", 1, now, 30),
        claim_jobs(&pool, "worker-b", 1, now, 30)
    );
    let total_claimed = first_claim.unwrap().len() + competing_claim.unwrap().len();
    assert_eq!(
        total_claimed, 1,
        "dois consumidores não podem vencer o mesmo trabalho"
    );

    let recovered = claim_jobs(&pool, "worker-b", 1, now + 31, 30)
        .await
        .unwrap();
    assert_eq!(recovered.len(), 1, "lease expirado precisa ser recuperado");
    assert_eq!(recovered[0].lease_generation, 2);
    assert!(
        load_job_payload(&pool, workspace_id, job_id)
            .await
            .unwrap()
            .is_some()
    );

    let stale_claim = fio_adapters::queue::JobClaim {
        workspace_id,
        job_id,
        lease_generation: 1,
    };
    assert!(
        !complete_job(&pool, "worker-a", &stale_claim, None)
            .await
            .unwrap()
    );

    let accepted = complete_job(
        &pool,
        "worker-b",
        &recovered[0],
        Some(outbox(workspace_id, "one", Some("business-effect-1"))),
    )
    .await
    .unwrap();
    assert!(accepted);
    assert_eq!(
        index_state(&pool, "job_queue_index", workspace_id, job_id).await,
        "done"
    );
    assert_eq!(count_table(&pool, workspace_id, "outbox_messages").await, 1);

    assert!(
        !enqueue_outbox(
            &pool,
            outbox(workspace_id, "one", Some("business-effect-1"))
        )
        .await
        .unwrap()
    );
    let duplicate_effect = enqueue_outbox(
        &pool,
        outbox(workspace_id, "two", Some("business-effect-1")),
    )
    .await;
    assert!(
        duplicate_effect.is_err(),
        "efeito de negócio repetido precisa ser rejeitado"
    );
    assert_eq!(count_table(&pool, workspace_id, "outbox_messages").await, 1);

    let outbox_rows = {
        let mut tx = set_context(&pool, workspace_id).await;
        let rows = sqlx::query("SELECT id FROM outbox_messages WHERE workspace_id = $1")
            .bind(workspace_id)
            .fetch_all(&mut *tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        rows
    };
    let outbox_id = outbox_rows[0].get::<Uuid, _>("id");
    let (send_a, send_b) = tokio::join!(
        claim_outbox(&pool, "sender-a", 1, now, 30),
        claim_outbox(&pool, "sender-b", 1, now, 30)
    );
    let send_claims: Vec<_> = send_a.unwrap().into_iter().chain(send_b.unwrap()).collect();
    assert_eq!(send_claims.len(), 1);
    assert!(
        mark_outbox_sent(&pool, "sender-a", &send_claims[0], "remote-1")
            .await
            .unwrap()
            || mark_outbox_sent(&pool, "sender-b", &send_claims[0], "remote-1")
                .await
                .unwrap()
    );

    assert!(
        record_outbox_receipt(
            &pool,
            workspace_id,
            outbox_id,
            "provider-test",
            "receipt-1",
            "delivered",
            json!({"synthetic": true}),
        )
        .await
        .unwrap()
    );
    assert!(
        !record_outbox_receipt(
            &pool,
            workspace_id,
            outbox_id,
            "provider-test",
            "receipt-1",
            "delivered",
            json!({"synthetic": true}),
        )
        .await
        .unwrap()
    );
    assert_eq!(count_table(&pool, workspace_id, "outbox_receipts").await, 1);

    assert!(
        enqueue_outbox(
            &pool,
            outbox(workspace_id, "uncertain", Some("business-effect-2"))
        )
        .await
        .unwrap()
    );
    let uncertain_claim = claim_outbox(&pool, "sender-a", 1, now, 30).await.unwrap();
    assert_eq!(uncertain_claim.len(), 1);
    assert!(
        mark_outbox_uncertain(&pool, "sender-a", &uncertain_claim[0], Some("remote-2"))
            .await
            .unwrap()
    );
    assert!(
        claim_outbox(&pool, "sender-a", 1, now + 60, 30)
            .await
            .unwrap()
            .is_empty(),
        "resultado externo incerto não pode ser reenviado antes da reconciliação"
    );
    assert!(
        record_outbox_receipt(
            &pool,
            workspace_id,
            uncertain_claim[0].outbox_id,
            "provider-test",
            "receipt-2",
            "delivered",
            json!({"synthetic": true}),
        )
        .await
        .unwrap()
    );
    assert_eq!(
        index_state(
            &pool,
            "outbox_queue_index",
            workspace_id,
            uncertain_claim[0].outbox_id
        )
        .await,
        "sent"
    );

    assert!(
        enqueue_outbox(
            &pool,
            outbox(workspace_id, "lease", Some("business-effect-3"))
        )
        .await
        .unwrap()
    );
    let lease_claims = claim_outbox(&pool, "sender-lease", 10, now, 30)
        .await
        .unwrap();
    assert_eq!(lease_claims.len(), 1);
    assert!(
        claim_outbox(&pool, "sender-lease", 10, now + 31, 30)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        index_state(
            &pool,
            "outbox_queue_index",
            workspace_id,
            lease_claims[0].outbox_id
        )
        .await,
        "uncertain",
        "lease de envio vencido precisa virar incerteza reconciliável, não reenvio automático"
    );

    let mut retry_input = input(workspace_id, "delivery-retry", "retry-effect");
    retry_input.max_attempts = 1;
    let retry = enqueue_event_with_job(&pool, retry_input).await.unwrap();
    let EnqueueOutcome::Inserted {
        job_id: retry_job, ..
    } = retry
    else {
        panic!("trabalho de retry deveria existir");
    };
    let retry_claim = claim_jobs(&pool, "worker-a", 1, now, 30).await.unwrap();
    assert_eq!(retry_claim.len(), 1);
    assert!(
        fail_job(&pool, "worker-a", &retry_claim[0], now)
            .await
            .unwrap()
    );
    assert_eq!(
        index_state(&pool, "job_queue_index", workspace_id, retry_job).await,
        "dead"
    );

    let cancel = enqueue_event_with_job(
        &pool,
        input(workspace_id, "delivery-cancel", "cancel-effect"),
    )
    .await
    .unwrap();
    let EnqueueOutcome::Inserted {
        job_id: cancel_job_id,
        ..
    } = cancel
    else {
        panic!("trabalho de cancelamento deveria existir");
    };
    assert!(
        cancel_job(&pool, workspace_id, cancel_job_id)
            .await
            .unwrap()
    );
    assert!(
        claim_jobs(&pool, "worker-a", 10, now + 60, 30)
            .await
            .unwrap()
            .is_empty()
    );

    let other_workspace = Uuid::new_v4();
    enqueue_event_with_job(&pool, input(workspace_id, "delivery-fair-a", "fair-a"))
        .await
        .unwrap();
    enqueue_event_with_job(&pool, input(other_workspace, "delivery-fair-b", "fair-b"))
        .await
        .unwrap();
    let fair_claims = claim_jobs(&pool, "worker-fair", 2, now, 30).await.unwrap();
    let workspaces: BTreeSet<_> = fair_claims.iter().map(|claim| claim.workspace_id).collect();
    assert_eq!(
        workspaces.len(),
        2,
        "arbitragem deve distribuir trabalho entre espaços"
    );

    let busy_workspace = Uuid::new_v4();
    let small_workspace = Uuid::new_v4();
    let mut fairness_probe_jobs = Vec::new();
    for index in 0..4 {
        let mut probe = input(
            busy_workspace,
            &format!("delivery-starvation-busy-{index}"),
            &format!("starvation-busy-{index}"),
        );
        probe.job_kind = "f21_fairness_probe";
        let outcome = enqueue_event_with_job(&pool, probe).await.unwrap();
        let EnqueueOutcome::Inserted { job_id, .. } = outcome else {
            panic!("sonda de justiça deveria criar trabalho");
        };
        fairness_probe_jobs.push((busy_workspace, job_id));
    }
    for index in 0..2 {
        let mut probe = input(
            small_workspace,
            &format!("delivery-starvation-small-{index}"),
            &format!("starvation-small-{index}"),
        );
        probe.job_kind = "f21_fairness_probe";
        let outcome = enqueue_event_with_job(&pool, probe).await.unwrap();
        let EnqueueOutcome::Inserted { job_id, .. } = outcome else {
            panic!("sonda de justiça deveria criar trabalho");
        };
        fairness_probe_jobs.push((small_workspace, job_id));
    }
    let kinds = vec!["f21_fairness_probe".to_string()];
    let first_serial = claim_jobs_for_kinds(&pool, "worker-fairness", 1, now, 30, &kinds)
        .await
        .unwrap();
    assert_eq!(first_serial.len(), 1);
    assert!(
        complete_job(&pool, "worker-fairness", &first_serial[0], None)
            .await
            .unwrap()
    );
    let second_serial = claim_jobs_for_kinds(&pool, "worker-fairness", 1, now + 1, 30, &kinds)
        .await
        .unwrap();
    assert_eq!(second_serial.len(), 1);
    assert_ne!(
        first_serial[0].workspace_id, second_serial[0].workspace_id,
        "após concluir trabalho de um espaço, o próximo trabalho elegível deve vir de outro espaço ainda não servido"
    );
    assert!(
        complete_job(&pool, "worker-fairness", &second_serial[0], None)
            .await
            .unwrap()
    );
    let batch_claims = claim_jobs_for_kinds(&pool, "worker-fairness", 4, now + 2, 30, &kinds)
        .await
        .unwrap();
    let busy_in_batch = batch_claims
        .iter()
        .filter(|claim| claim.workspace_id == busy_workspace)
        .count();
    assert!(
        busy_in_batch <= 2,
        "um espaço com muitos jobs não deve ocupar mais que dois lugares elegíveis do lote"
    );
    for claim in &batch_claims {
        assert!(
            complete_job(&pool, "worker-fairness", claim, None)
                .await
                .unwrap()
        );
    }
    for (probe_workspace, probe_job) in fairness_probe_jobs {
        let _ = cancel_job(&pool, probe_workspace, probe_job).await.unwrap();
    }

    let mut scheduled_input = input(workspace_id, "delivery-scheduled", "scheduled-effect");
    scheduled_input.run_at_unix = 2_000;
    let scheduled = enqueue_event_with_job(&pool, scheduled_input)
        .await
        .unwrap();
    let EnqueueOutcome::Inserted {
        job_id: scheduled_job,
        ..
    } = scheduled
    else {
        panic!("trabalho agendado deveria existir");
    };
    assert!(
        claim_jobs(&pool, "worker-a", 1, 1_000, 30)
            .await
            .unwrap()
            .is_empty()
    );
    let due = claim_jobs(&pool, "worker-a", 10, 2_000, 30).await.unwrap();
    assert!(
        due.iter().any(|claim| claim.job_id == scheduled_job),
        "agenda só pode liberar trabalho no horário devido"
    );

    let before_crash = count_table(&pool, workspace_id, "inbox_events").await;
    {
        let mut tx = set_context(&pool, workspace_id).await;
        sqlx::query(
            "INSERT INTO inbox_events (workspace_id, id, source, source_delivery_id, event_type, payload)
             VALUES ($1, $2, 'github', 'delivery-crash', 'pull_request', '{}'::jsonb)",
        )
        .bind(workspace_id)
        .bind(Uuid::new_v4())
        .execute(&mut *tx)
        .await
        .unwrap();
        tx.rollback().await.unwrap();
    }
    assert_eq!(
        count_table(&pool, workspace_id, "inbox_events").await,
        before_crash,
        "falha antes do commit não pode persistir metade da intenção"
    );
}

struct RecordingJobHandler {
    workspace_id: Uuid,
    calls: std::sync::Mutex<Vec<Uuid>>,
}

impl fio_adapters::scheduler::JobHandler for RecordingJobHandler {
    fn handle<'a>(
        &'a self,
        _workspace_id: Uuid,
        job_id: Uuid,
        _payload: serde_json::Value,
    ) -> fio_adapters::scheduler::BoxedFuture<'a, fio_adapters::scheduler::JobOutcome> {
        Box::pin(async move {
            self.calls.lock().unwrap().push(job_id);
            fio_adapters::scheduler::JobOutcome::Complete {
                outbox: Some(outbox(
                    self.workspace_id,
                    "scheduler",
                    Some("scheduler-effect"),
                )),
            }
        })
    }
}

struct RecordingSender {
    calls: std::sync::Mutex<Vec<Uuid>>,
}

impl fio_adapters::scheduler::OutboxSender for RecordingSender {
    fn send<'a>(
        &'a self,
        _workspace_id: Uuid,
        outbox_id: Uuid,
        _channel: String,
        _destination: String,
        _payload: serde_json::Value,
    ) -> fio_adapters::scheduler::BoxedFuture<'a, fio_adapters::scheduler::SendOutcome> {
        Box::pin(async move {
            self.calls.lock().unwrap().push(outbox_id);
            fio_adapters::scheduler::SendOutcome::Sent {
                remote_id: "scheduler-remote-1".into(),
            }
        })
    }
}

#[tokio::test]
async fn agendadores_processam_trabalho_e_outbox_com_cancelamento_controlado() {
    let Ok(database_url) = std::env::var("FIO_TEST_DATABASE_URL") else {
        eprintln!("pulando: defina FIO_TEST_DATABASE_URL");
        return;
    };
    let pool = PgPoolOptions::new()
        .max_connections(4)
        .connect(&database_url)
        .await
        .unwrap();
    let workspace_id = Uuid::new_v4();

    let enqueued = enqueue_event_with_job(
        &pool,
        input(workspace_id, "scheduler-delivery", "scheduler-job-effect"),
    )
    .await
    .unwrap();
    let EnqueueOutcome::Inserted { job_id, .. } = enqueued else {
        panic!("trabalho do agendador deveria existir");
    };

    let job_handler = std::sync::Arc::new(RecordingJobHandler {
        workspace_id,
        calls: std::sync::Mutex::new(Vec::new()),
    });
    let sender = std::sync::Arc::new(RecordingSender {
        calls: std::sync::Mutex::new(Vec::new()),
    });
    let job_worker = fio_adapters::scheduler::spawn_job_worker(
        pool.clone(),
        fio_adapters::scheduler::SchedulerConfig::test("scheduler-job-test"),
        job_handler.clone(),
    );
    let outbox_worker = fio_adapters::scheduler::spawn_outbox_worker(
        pool.clone(),
        fio_adapters::scheduler::SchedulerConfig::test("scheduler-outbox-test"),
        sender.clone(),
    );

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    loop {
        let job_done = index_state(&pool, "job_queue_index", workspace_id, job_id).await == "done";
        let sent_count = sender.calls.lock().unwrap().len();
        if job_done && sent_count == 1 {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "agendador não concluiu trabalho/outbox"
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }

    job_worker.shutdown().await;
    outbox_worker.shutdown().await;
    assert_eq!(job_handler.calls.lock().unwrap().as_slice(), &[job_id]);
    assert_eq!(sender.calls.lock().unwrap().len(), 1);
}
