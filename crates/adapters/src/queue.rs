use serde_json::Value as JsonValue;
use sqlx::{PgPool, Postgres, Row, Transaction};
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct EventJobInput {
    pub workspace_id: Uuid,
    pub event_id: Uuid,
    pub source: &'static str,
    pub source_delivery_id: String,
    pub event_type: &'static str,
    pub event_payload: JsonValue,
    pub job_id: Uuid,
    pub job_kind: &'static str,
    pub job_dedupe_key: String,
    pub job_payload: JsonValue,
    pub priority: i32,
    pub run_at_unix: i64,
    pub max_attempts: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnqueueOutcome {
    Inserted { event_id: Uuid, job_id: Uuid },
    DuplicateEvent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobClaim {
    pub workspace_id: Uuid,
    pub job_id: Uuid,
    pub lease_generation: i32,
}

#[derive(Debug, Clone)]
pub struct OutboxInput {
    pub workspace_id: Uuid,
    pub outbox_id: Uuid,
    pub channel: &'static str,
    pub destination: String,
    pub transport_dedupe_key: String,
    pub business_effect_key: Option<String>,
    pub payload: JsonValue,
    pub run_at_unix: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboxClaim {
    pub workspace_id: Uuid,
    pub outbox_id: Uuid,
    pub lease_generation: i32,
}

pub async fn enqueue_event_with_job(
    pool: &PgPool,
    input: EventJobInput,
) -> Result<EnqueueOutcome, sqlx::Error> {
    let mut tx = pool.begin().await?;
    set_workspace_context(&mut tx, input.workspace_id).await?;

    let event_row = sqlx::query(
        "INSERT INTO inbox_events (workspace_id, id, source, source_delivery_id, event_type, payload)
         VALUES ($1, $2, $3, $4, $5, $6)
         ON CONFLICT (workspace_id, source, source_delivery_id) DO NOTHING
         RETURNING id",
    )
    .bind(input.workspace_id)
    .bind(input.event_id)
    .bind(input.source)
    .bind(&input.source_delivery_id)
    .bind(input.event_type)
    .bind(&input.event_payload)
    .fetch_optional(&mut *tx)
    .await?;

    let Some(event_row) = event_row else {
        tx.commit().await?;
        return Ok(EnqueueOutcome::DuplicateEvent);
    };
    let persisted_event_id = event_row.get::<Uuid, _>("id");

    let job_row = sqlx::query(
        "INSERT INTO jobs (workspace_id, id, kind, dedupe_key, payload)
         VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (workspace_id, kind, dedupe_key) DO NOTHING
         RETURNING id",
    )
    .bind(input.workspace_id)
    .bind(input.job_id)
    .bind(input.job_kind)
    .bind(&input.job_dedupe_key)
    .bind(&input.job_payload)
    .fetch_optional(&mut *tx)
    .await?;

    let persisted_job_id = if let Some(row) = job_row {
        let job_id = row.get::<Uuid, _>("id");
        sqlx::query(
            "INSERT INTO job_queue_index
             (workspace_id, id, kind, state, priority, run_at_unix, max_attempts)
             VALUES ($1, $2, $6, 'pending', $3, $4, $5)",
        )
        .bind(input.workspace_id)
        .bind(job_id)
        .bind(input.priority)
        .bind(input.run_at_unix)
        .bind(input.max_attempts)
        .bind(input.job_kind)
        .execute(&mut *tx)
        .await?;
        job_id
    } else {
        sqlx::query_scalar::<_, Uuid>(
            "SELECT id FROM jobs WHERE workspace_id = $1 AND kind = $2 AND dedupe_key = $3",
        )
        .bind(input.workspace_id)
        .bind(input.job_kind)
        .bind(&input.job_dedupe_key)
        .fetch_one(&mut *tx)
        .await?
    };

    insert_transition(
        &mut tx,
        input.workspace_id,
        Some(persisted_event_id),
        persisted_job_id,
        None,
        "pending",
        "evento persistido com intenção de trabalho",
    )
    .await?;
    tx.commit().await?;

    Ok(EnqueueOutcome::Inserted {
        event_id: persisted_event_id,
        job_id: persisted_job_id,
    })
}

pub async fn claim_jobs(
    pool: &PgPool,
    worker: &str,
    batch_size: i64,
    now_unix: i64,
    lease_seconds: i64,
) -> Result<Vec<JobClaim>, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let rows = sqlx::query(
        "WITH eligible AS (
           SELECT workspace_id, id,
                  row_number() OVER (
                    PARTITION BY workspace_id
                    ORDER BY priority - least(($1 - run_at_unix) / 60, 20), run_at_unix
                  ) AS workspace_rank
           FROM job_queue_index
           WHERE (state = 'pending' AND run_at_unix <= $1)
              OR (state = 'running' AND lease_expires_at_unix < $1)
         )
         SELECT queue.workspace_id, queue.id
         FROM job_queue_index queue
         JOIN eligible ON eligible.workspace_id = queue.workspace_id
                      AND eligible.id = queue.id
         WHERE eligible.workspace_rank <= 2
         ORDER BY
           (SELECT count(*) FROM job_queue_index running
             WHERE running.workspace_id = queue.workspace_id
               AND running.state = 'running'),
           COALESCE((
             SELECT max(recent.last_claimed_at_unix)
             FROM job_queue_index recent
             WHERE recent.workspace_id = queue.workspace_id
               AND recent.last_claimed_at_unix IS NOT NULL
           ), 0),
           queue.priority - least(($1 - queue.run_at_unix) / 60, 20),
           queue.run_at_unix
         LIMIT $2
         FOR UPDATE OF queue SKIP LOCKED",
    )
    .bind(now_unix)
    .bind(batch_size)
    .fetch_all(&mut *tx)
    .await?;

    let mut claims = Vec::new();
    for row in rows {
        let workspace_id = row.get::<Uuid, _>("workspace_id");
        let job_id = row.get::<Uuid, _>("id");
        let generation = sqlx::query_scalar::<_, i32>(
            "UPDATE job_queue_index
             SET state = 'running', lease_owner = $3,
                 lease_generation = lease_generation + 1,
                 lease_expires_at_unix = $4,
                 attempts = attempts + 1,
                 last_claimed_at_unix = $5,
                 updated_at = now()
             WHERE workspace_id = $1 AND id = $2
               AND ((state = 'pending' AND run_at_unix <= $6)
                 OR (state = 'running' AND lease_expires_at_unix < $6))
             RETURNING lease_generation",
        )
        .bind(workspace_id)
        .bind(job_id)
        .bind(worker)
        .bind(now_unix + lease_seconds)
        .bind(now_unix)
        .bind(now_unix)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(generation) = generation {
            claims.push(JobClaim {
                workspace_id,
                job_id,
                lease_generation: generation,
            });
        }
    }
    tx.commit().await?;
    Ok(claims)
}

pub async fn claim_jobs_for_kinds(
    pool: &PgPool,
    worker: &str,
    batch_size: i64,
    now_unix: i64,
    lease_seconds: i64,
    kinds: &[String],
) -> Result<Vec<JobClaim>, sqlx::Error> {
    if kinds.is_empty() {
        return claim_jobs(pool, worker, batch_size, now_unix, lease_seconds).await;
    }
    let mut tx = pool.begin().await?;
    let rows = sqlx::query(
        "WITH eligible AS (
           SELECT queue.workspace_id, queue.id,
                  row_number() OVER (
                    PARTITION BY queue.workspace_id
                    ORDER BY queue.priority - least(($1 - queue.run_at_unix) / 60, 20), queue.run_at_unix
                  ) AS workspace_rank
           FROM job_queue_index queue
           WHERE ((queue.state = 'pending' AND queue.run_at_unix <= $1)
              OR (queue.state = 'running' AND queue.lease_expires_at_unix < $1))
             AND queue.kind = ANY($3)
         )
         SELECT queue.workspace_id, queue.id
         FROM job_queue_index queue
         JOIN eligible ON eligible.workspace_id = queue.workspace_id
                      AND eligible.id = queue.id
         WHERE eligible.workspace_rank <= 2
         ORDER BY
           (SELECT count(*) FROM job_queue_index running
             WHERE running.workspace_id = queue.workspace_id
               AND running.state = 'running'),
           COALESCE((
             SELECT max(recent.last_claimed_at_unix)
             FROM job_queue_index recent
             WHERE recent.workspace_id = queue.workspace_id
               AND recent.last_claimed_at_unix IS NOT NULL
           ), 0),
           queue.priority - least(($1 - queue.run_at_unix) / 60, 20),
           queue.run_at_unix
         LIMIT $2
         FOR UPDATE OF queue SKIP LOCKED",
    )
    .bind(now_unix)
    .bind(batch_size)
    .bind(kinds)
    .fetch_all(&mut *tx)
    .await?;

    let mut claims = Vec::new();
    for row in rows {
        let workspace_id = row.get::<Uuid, _>("workspace_id");
        let job_id = row.get::<Uuid, _>("id");
        let generation = sqlx::query_scalar::<_, i32>(
            "UPDATE job_queue_index
             SET state = 'running', lease_owner = $3,
                 lease_generation = lease_generation + 1,
                 lease_expires_at_unix = $4,
                 attempts = attempts + 1,
                 last_claimed_at_unix = $5,
                 updated_at = now()
             WHERE workspace_id = $1 AND id = $2
               AND ((state = 'pending' AND run_at_unix <= $6)
                 OR (state = 'running' AND lease_expires_at_unix < $6))
             RETURNING lease_generation",
        )
        .bind(workspace_id)
        .bind(job_id)
        .bind(worker)
        .bind(now_unix + lease_seconds)
        .bind(now_unix)
        .bind(now_unix)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(generation) = generation {
            claims.push(JobClaim {
                workspace_id,
                job_id,
                lease_generation: generation,
            });
        }
    }
    tx.commit().await?;
    Ok(claims)
}

pub async fn load_job_payload(
    pool: &PgPool,
    workspace_id: Uuid,
    job_id: Uuid,
) -> Result<Option<JsonValue>, sqlx::Error> {
    let mut tx = pool.begin().await?;
    set_workspace_context(&mut tx, workspace_id).await?;
    let payload = sqlx::query_scalar::<_, JsonValue>(
        "SELECT payload FROM jobs WHERE workspace_id = $1 AND id = $2",
    )
    .bind(workspace_id)
    .bind(job_id)
    .fetch_optional(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(payload)
}

pub async fn complete_job(
    pool: &PgPool,
    worker: &str,
    claim: &JobClaim,
    outbox: Option<OutboxInput>,
) -> Result<bool, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let updated = sqlx::query(
        "UPDATE job_queue_index
         SET state = 'done', lease_owner = NULL, lease_expires_at_unix = NULL, updated_at = now()
         WHERE workspace_id = $1 AND id = $2
           AND state = 'running' AND lease_owner = $3 AND lease_generation = $4",
    )
    .bind(claim.workspace_id)
    .bind(claim.job_id)
    .bind(worker)
    .bind(claim.lease_generation)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if updated == 0 {
        tx.rollback().await?;
        return Ok(false);
    }

    set_workspace_context(&mut tx, claim.workspace_id).await?;
    insert_transition(
        &mut tx,
        claim.workspace_id,
        None,
        claim.job_id,
        Some("running"),
        "done",
        "resultado aceito na geração vigente",
    )
    .await?;
    if let Some(outbox) = outbox {
        insert_outbox_in_tx(&mut tx, outbox).await?;
    }
    tx.commit().await?;
    Ok(true)
}

pub async fn fail_job(
    pool: &PgPool,
    worker: &str,
    claim: &JobClaim,
    now_unix: i64,
) -> Result<bool, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let row = sqlx::query(
        "UPDATE job_queue_index
         SET state = CASE WHEN attempts >= max_attempts THEN 'dead' ELSE 'pending' END,
             run_at_unix = CASE WHEN attempts >= max_attempts THEN run_at_unix ELSE $5 END,
             lease_owner = NULL,
             lease_expires_at_unix = NULL,
             updated_at = now()
         WHERE workspace_id = $1 AND id = $2
           AND state = 'running' AND lease_owner = $3 AND lease_generation = $4
         RETURNING state, attempts, max_attempts",
    )
    .bind(claim.workspace_id)
    .bind(claim.job_id)
    .bind(worker)
    .bind(claim.lease_generation)
    .bind(now_unix + 5)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(row) = row else {
        tx.rollback().await?;
        return Ok(false);
    };
    set_workspace_context(&mut tx, claim.workspace_id).await?;
    insert_transition(
        &mut tx,
        claim.workspace_id,
        None,
        claim.job_id,
        Some("running"),
        row.get("state"),
        "falha registrada na geração vigente",
    )
    .await?;
    tx.commit().await?;
    Ok(true)
}

pub async fn cancel_job(
    pool: &PgPool,
    workspace_id: Uuid,
    job_id: Uuid,
) -> Result<bool, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let updated = sqlx::query(
        "UPDATE job_queue_index
         SET state = 'cancelled', lease_owner = NULL, lease_expires_at_unix = NULL, updated_at = now()
         WHERE workspace_id = $1 AND id = $2 AND state IN ('pending', 'running')",
    )
    .bind(workspace_id)
    .bind(job_id)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if updated == 0 {
        tx.rollback().await?;
        return Ok(false);
    }
    set_workspace_context(&mut tx, workspace_id).await?;
    insert_transition(
        &mut tx,
        workspace_id,
        None,
        job_id,
        None,
        "cancelled",
        "cancelamento solicitado",
    )
    .await?;
    tx.commit().await?;
    Ok(true)
}

pub async fn enqueue_outbox(pool: &PgPool, input: OutboxInput) -> Result<bool, sqlx::Error> {
    let mut tx = pool.begin().await?;
    set_workspace_context(&mut tx, input.workspace_id).await?;
    let inserted = insert_outbox_in_tx(&mut tx, input).await?;
    tx.commit().await?;
    Ok(inserted)
}

pub async fn claim_outbox(
    pool: &PgPool,
    worker: &str,
    batch_size: i64,
    now_unix: i64,
    lease_seconds: i64,
) -> Result<Vec<OutboxClaim>, sqlx::Error> {
    let mut tx = pool.begin().await?;
    sqlx::query(
        "UPDATE outbox_queue_index
         SET state = 'uncertain', lease_owner = NULL, lease_expires_at_unix = NULL, updated_at = now()
         WHERE state = 'running' AND lease_expires_at_unix < $1",
    )
    .bind(now_unix)
    .execute(&mut *tx)
    .await?;
    let rows = sqlx::query(
        "SELECT workspace_id, id
         FROM outbox_queue_index
         WHERE state = 'pending' AND run_at_unix <= $1
         ORDER BY run_at_unix
         LIMIT $2
         FOR UPDATE SKIP LOCKED",
    )
    .bind(now_unix)
    .bind(batch_size)
    .fetch_all(&mut *tx)
    .await?;
    let mut claims = Vec::new();
    for row in rows {
        let workspace_id = row.get::<Uuid, _>("workspace_id");
        let outbox_id = row.get::<Uuid, _>("id");
        let generation = sqlx::query_scalar::<_, i32>(
            "UPDATE outbox_queue_index
             SET state = 'running', lease_owner = $3,
                 lease_generation = lease_generation + 1,
                 lease_expires_at_unix = $4,
                 attempts = attempts + 1,
                 updated_at = now()
             WHERE workspace_id = $1 AND id = $2
               AND state = 'pending' AND run_at_unix <= $5
             RETURNING lease_generation",
        )
        .bind(workspace_id)
        .bind(outbox_id)
        .bind(worker)
        .bind(now_unix + lease_seconds)
        .bind(now_unix)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(generation) = generation {
            claims.push(OutboxClaim {
                workspace_id,
                outbox_id,
                lease_generation: generation,
            });
        }
    }
    tx.commit().await?;
    Ok(claims)
}

pub async fn load_outbox_payload(
    pool: &PgPool,
    workspace_id: Uuid,
    outbox_id: Uuid,
) -> Result<Option<(String, String, JsonValue)>, sqlx::Error> {
    let mut tx = pool.begin().await?;
    set_workspace_context(&mut tx, workspace_id).await?;
    let row = sqlx::query(
        "SELECT channel, destination, payload
         FROM outbox_messages WHERE workspace_id = $1 AND id = $2",
    )
    .bind(workspace_id)
    .bind(outbox_id)
    .fetch_optional(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(row.map(|row| {
        (
            row.get::<String, _>("channel"),
            row.get::<String, _>("destination"),
            row.get::<JsonValue, _>("payload"),
        )
    }))
}

pub async fn fail_outbox(
    pool: &PgPool,
    worker: &str,
    claim: &OutboxClaim,
    now_unix: i64,
) -> Result<bool, sqlx::Error> {
    let updated = sqlx::query(
        "UPDATE outbox_queue_index
         SET state = CASE WHEN attempts >= max_attempts THEN 'failed' ELSE 'pending' END,
             run_at_unix = CASE WHEN attempts >= max_attempts THEN run_at_unix ELSE $5 END,
             lease_owner = NULL,
             lease_expires_at_unix = NULL,
             updated_at = now()
         WHERE workspace_id = $1 AND id = $2
           AND state = 'running' AND lease_owner = $3 AND lease_generation = $4",
    )
    .bind(claim.workspace_id)
    .bind(claim.outbox_id)
    .bind(worker)
    .bind(claim.lease_generation)
    .bind(now_unix + 5)
    .execute(pool)
    .await?
    .rows_affected();
    Ok(updated == 1)
}

pub async fn mark_outbox_sent(
    pool: &PgPool,
    worker: &str,
    claim: &OutboxClaim,
    remote_id: &str,
) -> Result<bool, sqlx::Error> {
    finish_outbox_send(pool, worker, claim, "sent", Some(remote_id)).await
}

pub async fn mark_outbox_uncertain(
    pool: &PgPool,
    worker: &str,
    claim: &OutboxClaim,
    remote_id: Option<&str>,
) -> Result<bool, sqlx::Error> {
    finish_outbox_send(pool, worker, claim, "uncertain", remote_id).await
}

async fn finish_outbox_send(
    pool: &PgPool,
    worker: &str,
    claim: &OutboxClaim,
    state: &'static str,
    remote_id: Option<&str>,
) -> Result<bool, sqlx::Error> {
    let updated = sqlx::query(
        "UPDATE outbox_queue_index
         SET state = $5, remote_id = COALESCE($6, remote_id),
             lease_owner = NULL, lease_expires_at_unix = NULL, updated_at = now()
         WHERE workspace_id = $1 AND id = $2
           AND state = 'running' AND lease_owner = $3 AND lease_generation = $4",
    )
    .bind(claim.workspace_id)
    .bind(claim.outbox_id)
    .bind(worker)
    .bind(claim.lease_generation)
    .bind(state)
    .bind(remote_id)
    .execute(pool)
    .await?
    .rows_affected();
    Ok(updated == 1)
}

pub async fn record_outbox_receipt(
    pool: &PgPool,
    workspace_id: Uuid,
    outbox_id: Uuid,
    provider: &str,
    provider_receipt_id: &str,
    status: &str,
    payload: JsonValue,
) -> Result<bool, sqlx::Error> {
    let mut tx = pool.begin().await?;
    set_workspace_context(&mut tx, workspace_id).await?;
    let inserted = sqlx::query(
        "INSERT INTO outbox_receipts
         (workspace_id, id, outbox_id, provider, provider_receipt_id, status, payload)
         VALUES ($1, $2, $3, $4, $5, $6, $7)
         ON CONFLICT (provider, provider_receipt_id) DO NOTHING
         RETURNING id",
    )
    .bind(workspace_id)
    .bind(Uuid::new_v4())
    .bind(outbox_id)
    .bind(provider)
    .bind(provider_receipt_id)
    .bind(status)
    .bind(payload)
    .fetch_optional(&mut *tx)
    .await?;
    if inserted.is_none() {
        tx.commit().await?;
        return Ok(false);
    }

    let terminal_state = match status {
        "sent" | "delivered" | "read" => Some("sent"),
        "failed" => Some("failed"),
        _ => None,
    };
    if let Some(terminal_state) = terminal_state {
        sqlx::query(
            "UPDATE outbox_queue_index
             SET state = $3, lease_owner = NULL, lease_expires_at_unix = NULL, updated_at = now()
             WHERE workspace_id = $1 AND id = $2 AND state IN ('running', 'uncertain')",
        )
        .bind(workspace_id)
        .bind(outbox_id)
        .bind(terminal_state)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(true)
}

async fn insert_outbox_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    input: OutboxInput,
) -> Result<bool, sqlx::Error> {
    let inserted = sqlx::query(
        "INSERT INTO outbox_messages
         (workspace_id, id, channel, destination, transport_dedupe_key, business_effect_key, payload)
         VALUES ($1, $2, $3, $4, $5, $6, $7)
         ON CONFLICT (workspace_id, channel, transport_dedupe_key) DO NOTHING
         RETURNING id",
    )
    .bind(input.workspace_id)
    .bind(input.outbox_id)
    .bind(input.channel)
    .bind(input.destination)
    .bind(input.transport_dedupe_key)
    .bind(input.business_effect_key)
    .bind(input.payload)
    .fetch_optional(&mut **tx)
    .await?;
    let Some(row) = inserted else {
        return Ok(false);
    };
    let outbox_id = row.get::<Uuid, _>("id");
    sqlx::query(
        "INSERT INTO outbox_queue_index (workspace_id, id, state, run_at_unix)
         VALUES ($1, $2, 'pending', $3)",
    )
    .bind(input.workspace_id)
    .bind(outbox_id)
    .bind(input.run_at_unix)
    .execute(&mut **tx)
    .await?;
    Ok(true)
}

async fn insert_transition(
    tx: &mut Transaction<'_, Postgres>,
    workspace_id: Uuid,
    inbox_event_id: Option<Uuid>,
    job_id: Uuid,
    from_state: Option<&str>,
    to_state: &str,
    reason: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO work_transitions
         (workspace_id, id, inbox_event_id, job_id, from_state, to_state, reason)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(workspace_id)
    .bind(Uuid::new_v4())
    .bind(inbox_event_id)
    .bind(job_id)
    .bind(from_state)
    .bind(to_state)
    .bind(reason)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn set_workspace_context(
    tx: &mut Transaction<'_, Postgres>,
    workspace_id: Uuid,
) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace_id.to_string())
        .execute(&mut **tx)
        .await?;
    Ok(())
}
