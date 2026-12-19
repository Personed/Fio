use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Duration, NaiveDate, NaiveTime, TimeZone, Utc};
use chrono_tz::Tz;
use serde::Deserialize;
use sqlx::Row;
use std::collections::{BTreeMap, VecDeque};
use uuid::Uuid;

use crate::AppState;
use crate::auth::{authenticate, set_context, valid_csrf};

fn error(status: StatusCode, code: &str, message: &str) -> Response {
    (
        status,
        Json(serde_json::json!({"error": code, "message": message})),
    )
        .into_response()
}

fn safe_key(value: &str) -> bool {
    !value.trim().is_empty()
        && value.len() <= 120
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b':'))
}

fn parse_hhmm(value: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(value, "%H:%M").ok()
}

fn parse_timezone(value: &str) -> Option<Tz> {
    value.parse::<Tz>().ok()
}

fn local_datetime(date: NaiveDate, time: NaiveTime, timezone: Tz) -> DateTime<Tz> {
    let naive = date.and_time(time);
    match timezone.from_local_datetime(&naive) {
        chrono::LocalResult::Single(value) => value,
        chrono::LocalResult::Ambiguous(first, _) => first,
        chrono::LocalResult::None => {
            let shifted = naive + Duration::hours(1);
            match timezone.from_local_datetime(&shifted) {
                chrono::LocalResult::Single(value) => value,
                chrono::LocalResult::Ambiguous(first, _) => first,
                chrono::LocalResult::None => timezone
                    .from_local_datetime(&(shifted + Duration::hours(1)))
                    .earliest()
                    .unwrap_or_else(|| timezone.from_utc_datetime(&naive)),
            }
        }
    }
}

fn next_local_run(now: DateTime<Utc>, timezone: Tz, time: NaiveTime) -> DateTime<Utc> {
    let local_now = now.with_timezone(&timezone);
    for offset in 0..3 {
        let date = local_now.date_naive() + Duration::days(offset);
        let candidate = local_datetime(date, time, timezone).with_timezone(&Utc);
        if candidate > now + Duration::seconds(2) {
            return candidate;
        }
    }
    now + Duration::days(1)
}

fn quiet_end_after(
    now: DateTime<Utc>,
    timezone: Tz,
    quiet_start: Option<&str>,
    quiet_end: Option<&str>,
) -> Option<DateTime<Utc>> {
    let (start, end) = (quiet_start?, quiet_end?);
    if start == end {
        return None;
    }
    let (start, end) = (parse_hhmm(start)?, parse_hhmm(end)?);
    let local = now.with_timezone(&timezone);
    let current = local.time();
    let overnight = start > end;
    let in_quiet = if overnight {
        current >= start || current < end
    } else {
        current >= start && current < end
    };
    if !in_quiet {
        return None;
    }
    let mut date = local.date_naive();
    if overnight && current >= start {
        date += Duration::days(1);
    }
    Some(local_datetime(date, end, timezone).with_timezone(&Utc))
}

fn time_valid(value: &str) -> bool {
    parse_hhmm(value).is_some()
}

fn valid_event_key(value: &str) -> bool {
    matches!(
        value,
        "goal_changed" | "goal_waiting" | "decision_requested" | "dependency_released"
    )
}

#[derive(Clone)]
struct Preferences {
    timezone: String,
    quiet_start_local: Option<String>,
    quiet_end_local: Option<String>,
    summary_local_time: String,
    pause_all: bool,
}

fn preferences_json(row: &sqlx::postgres::PgRow) -> serde_json::Value {
    serde_json::json!({
        "workspace_id": row.get::<Uuid, _>("workspace_id"),
        "timezone": row.get::<String, _>("timezone"),
        "quiet_start_local": row.get::<Option<String>, _>("quiet_start_local"),
        "quiet_end_local": row.get::<Option<String>, _>("quiet_end_local"),
        "summary_local_time": row.get::<String, _>("summary_local_time"),
        "simultaneous_limit": row.get::<i32, _>("simultaneous_limit"),
        "pause_all": row.get::<bool, _>("pause_all"),
        "created_at": row.get::<DateTime<Utc>, _>("created_at").to_rfc3339(),
        "updated_at": row.get::<DateTime<Utc>, _>("updated_at").to_rfc3339(),
    })
}

fn preferences_from_row(row: &sqlx::postgres::PgRow) -> Preferences {
    Preferences {
        timezone: row.get("timezone"),
        quiet_start_local: row.get("quiet_start_local"),
        quiet_end_local: row.get("quiet_end_local"),
        summary_local_time: row.get("summary_local_time"),
        pause_all: row.get("pause_all"),
    }
}

async fn ensure_preferences_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
) -> Result<sqlx::postgres::PgRow, sqlx::Error> {
    sqlx::query(
        "INSERT INTO workspace_notification_preferences (workspace_id)
         VALUES ($1) ON CONFLICT (workspace_id) DO NOTHING",
    )
    .bind(workspace_id)
    .execute(&mut **tx)
    .await?;
    sqlx::query(
        "SELECT * FROM workspace_notification_preferences WHERE workspace_id = $1 FOR UPDATE",
    )
    .bind(workspace_id)
    .fetch_one(&mut **tx)
    .await
}

fn routine_matches(
    row: &sqlx::postgres::PgRow,
    kind: &str,
    schedule_kind: &str,
    event_key: &Option<String>,
    local_time: &Option<String>,
    timezone: &str,
) -> bool {
    row.get::<String, _>("kind") == kind
        && row.get::<String, _>("schedule_kind") == schedule_kind
        && row.get::<Option<String>, _>("event_key") == *event_key
        && row.get::<Option<String>, _>("local_time") == *local_time
        && row.get::<String, _>("timezone") == timezone
}

fn routine_json(row: &sqlx::postgres::PgRow) -> serde_json::Value {
    serde_json::json!({
        "id": row.get::<Uuid, _>("id"),
        "routine_key": row.get::<String, _>("routine_key"),
        "kind": row.get::<String, _>("kind"),
        "schedule_kind": row.get::<String, _>("schedule_kind"),
        "event_key": row.get::<Option<String>, _>("event_key"),
        "local_time": row.get::<Option<String>, _>("local_time"),
        "timezone": row.get::<String, _>("timezone"),
        "paused": row.get::<bool, _>("paused"),
        "silent_until": row.get::<Option<DateTime<Utc>>, _>("silent_until").map(|value| value.to_rfc3339()),
        "next_run_at": row.get::<Option<DateTime<Utc>>, _>("next_run_at").map(|value| value.to_rfc3339()),
        "current_job_id": row.get::<Option<Uuid>, _>("current_job_id"),
        "cursor": row.get::<serde_json::Value, _>("cursor"),
        "version": row.get::<i32, _>("version"),
        "created_at": row.get::<DateTime<Utc>, _>("created_at").to_rfc3339(),
        "updated_at": row.get::<DateTime<Utc>, _>("updated_at").to_rfc3339(),
    })
}

async fn schedule_routine_job_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    routine_id: Uuid,
    actor_user_id: Uuid,
    version: i32,
    run_at: DateTime<Utc>,
    reason: &str,
) -> Result<Uuid, sqlx::Error> {
    schedule_routine_job_inner_tx(
        tx,
        workspace_id,
        routine_id,
        actor_user_id,
        version,
        run_at,
        reason,
        None,
        None,
        None,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn schedule_routine_job_inner_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    routine_id: Uuid,
    actor_user_id: Uuid,
    version: i32,
    run_at: DateTime<Utc>,
    reason: &str,
    event_key: Option<&str>,
    trigger_key: Option<&str>,
    event_payload: Option<serde_json::Value>,
) -> Result<Uuid, sqlx::Error> {
    let trigger_part = trigger_key
        .map(|value| format!(":{value}"))
        .unwrap_or_default();
    let dedupe_key = format!(
        "agent-routine:{routine_id}:v{version}:{}{trigger_part}",
        run_at.timestamp()
    );
    let mut payload = serde_json::json!({
        "routine_id": routine_id,
        "routine_version": version,
        "created_by_user_id": actor_user_id,
    });
    if let (Some(event_key), Some(trigger_key)) = (event_key, trigger_key) {
        payload["event_key"] = serde_json::json!(event_key);
        payload["trigger_key"] = serde_json::json!(trigger_key);
        payload["event"] = event_payload.unwrap_or_else(|| serde_json::json!({}));
    }
    sqlx::query(
        "INSERT INTO jobs (workspace_id, id, kind, dedupe_key, payload)
         VALUES ($1,$2,'agent_routine',$3,$4)
         ON CONFLICT (workspace_id, kind, dedupe_key) DO NOTHING",
    )
    .bind(workspace_id)
    .bind(Uuid::new_v4())
    .bind(&dedupe_key)
    .bind(payload)
    .execute(&mut **tx)
    .await?;
    let job_id = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM jobs WHERE workspace_id = $1 AND kind = 'agent_routine' AND dedupe_key = $2",
    )
    .bind(workspace_id)
    .bind(&dedupe_key)
    .fetch_one(&mut **tx)
    .await?;
    sqlx::query(
        "INSERT INTO job_queue_index (workspace_id, id, kind, state, priority, run_at_unix, max_attempts)
         VALUES ($1,$2,'agent_routine','pending',70,$3,2)
         ON CONFLICT (workspace_id, id) DO NOTHING",
    )
    .bind(workspace_id)
    .bind(job_id)
    .bind(run_at.timestamp())
    .execute(&mut **tx)
    .await?;
    sqlx::query(
        "INSERT INTO work_transitions (workspace_id, id, job_id, to_state, reason)
         VALUES ($1,$2,$3,'pending',$4)
         ON CONFLICT DO NOTHING",
    )
    .bind(workspace_id)
    .bind(Uuid::new_v4())
    .bind(job_id)
    .bind(reason)
    .execute(&mut **tx)
    .await?;
    sqlx::query(
        "UPDATE agent_routines
         SET current_job_id = $3, next_run_at = $4, version = $5, updated_at = now()
         WHERE workspace_id = $1 AND id = $2",
    )
    .bind(workspace_id)
    .bind(routine_id)
    .bind(job_id)
    .bind(run_at)
    .bind(version)
    .execute(&mut **tx)
    .await?;
    Ok(job_id)
}

pub(crate) async fn enqueue_agent_event_routines_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    event_key: &str,
    trigger_key: &str,
    payload: serde_json::Value,
) -> Result<usize, sqlx::Error> {
    if trigger_key.trim().is_empty() || trigger_key.len() > 120 {
        return Ok(0);
    }
    let routines = sqlx::query(
        "SELECT * FROM agent_routines
         WHERE workspace_id=$1 AND schedule_kind='event' AND event_key=$2 AND paused=false
         ORDER BY created_at LIMIT 100
         FOR UPDATE",
    )
    .bind(workspace_id)
    .bind(event_key)
    .fetch_all(&mut **tx)
    .await?;
    let mut scheduled = 0usize;
    for routine in routines {
        let version = routine.get::<i32, _>("version") + 1;
        let routine_id = routine.get::<Uuid, _>("id");
        let actor_user_id = routine.get::<Uuid, _>("created_by_user_id");
        schedule_routine_job_inner_tx(
            tx,
            workspace_id,
            routine_id,
            actor_user_id,
            version,
            Utc::now(),
            "rotina disparada por evento persistido",
            Some(event_key),
            Some(trigger_key),
            Some(payload.clone()),
        )
        .await?;
        scheduled += 1;
    }
    Ok(scheduled)
}

async fn cancel_routine_job_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    routine_id: Uuid,
    job_id: Uuid,
    reason: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE job_queue_index
         SET state = 'cancelled', lease_owner = NULL, lease_expires_at_unix = NULL, updated_at = now()
         WHERE workspace_id = $1 AND id = $2 AND state = 'pending'",
    )
    .bind(workspace_id)
    .bind(job_id)
    .execute(&mut **tx)
    .await?;
    sqlx::query(
        "INSERT INTO work_transitions (workspace_id, id, job_id, to_state, reason)
         VALUES ($1,$2,$3,'cancelled',$4)",
    )
    .bind(workspace_id)
    .bind(Uuid::new_v4())
    .bind(job_id)
    .bind(reason)
    .execute(&mut **tx)
    .await?;
    sqlx::query(
        "UPDATE agent_routines SET current_job_id = NULL, updated_at = now()
         WHERE workspace_id = $1 AND id = $2",
    )
    .bind(workspace_id)
    .bind(routine_id)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

#[derive(Deserialize)]
pub struct PreferencesRequest {
    timezone: String,
    quiet_start_local: Option<String>,
    quiet_end_local: Option<String>,
    summary_local_time: String,
    simultaneous_limit: i32,
    pause_all: bool,
}

fn valid_preferences(request: &PreferencesRequest) -> Result<(), Response> {
    if parse_timezone(&request.timezone).is_none() {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_timezone",
            "fuso IANA inválido",
        ));
    }
    if !time_valid(&request.summary_local_time) {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_local_time",
            "horário local precisa estar em HH:MM",
        ));
    }
    match (&request.quiet_start_local, &request.quiet_end_local) {
        (Some(start), Some(end)) if time_valid(start) && time_valid(end) && start != end => {}
        (None, None) => {}
        _ => {
            return Err(error(
                StatusCode::BAD_REQUEST,
                "invalid_quiet_period",
                "silêncio exige início e fim distintos em HH:MM",
            ));
        }
    }
    if !(1..=20).contains(&request.simultaneous_limit) {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_simultaneous_limit",
            "limite simultâneo precisa ficar entre 1 e 20",
        ));
    }
    Ok(())
}

pub async fn get_notification_preferences(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    let mut tx = match state.db.pool().begin().await {
        Ok(tx) => tx,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if set_context(&mut tx, auth.workspace_id, auth.user_id)
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let row = match ensure_preferences_tx(&mut tx, auth.workspace_id).await {
        Ok(row) => row,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let body = preferences_json(&row);
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    Json(body).into_response()
}

pub async fn put_notification_preferences(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<PreferencesRequest>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if let Err(response) = valid_preferences(&request) {
        return response;
    }
    let mut tx = match state.db.pool().begin().await {
        Ok(tx) => tx,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if set_context(&mut tx, auth.workspace_id, auth.user_id)
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if ensure_preferences_tx(&mut tx, auth.workspace_id)
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let updated = sqlx::query(
        "UPDATE workspace_notification_preferences
         SET timezone=$2, quiet_start_local=$3, quiet_end_local=$4, summary_local_time=$5,
             simultaneous_limit=$6, pause_all=$7, updated_at=now()
         WHERE workspace_id=$1",
    )
    .bind(auth.workspace_id)
    .bind(&request.timezone)
    .bind(&request.quiet_start_local)
    .bind(&request.quiet_end_local)
    .bind(&request.summary_local_time)
    .bind(request.simultaneous_limit)
    .bind(request.pause_all)
    .execute(&mut *tx)
    .await;
    if updated.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if request.pause_all {
        let rows = sqlx::query(
            "SELECT id, current_job_id FROM agent_routines WHERE workspace_id=$1 AND current_job_id IS NOT NULL",
        )
        .bind(auth.workspace_id)
        .fetch_all(&mut *tx)
        .await;
        let Ok(rows) = rows else {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        };
        for row in rows {
            if let Some(job_id) = row.get::<Option<Uuid>, _>("current_job_id") {
                if cancel_routine_job_tx(
                    &mut tx,
                    auth.workspace_id,
                    row.get("id"),
                    job_id,
                    "pausa total de notificações",
                )
                .await
                .is_err()
                {
                    return StatusCode::SERVICE_UNAVAILABLE.into_response();
                }
            }
        }
    }
    if !request.pause_all {
        let routines = sqlx::query(
            "SELECT id, version, timezone, local_time FROM agent_routines
             WHERE workspace_id=$1 AND paused=false AND current_job_id IS NULL
               AND schedule_kind='local_time'
             LIMIT 100",
        )
        .bind(auth.workspace_id)
        .fetch_all(&mut *tx)
        .await;
        let Ok(routines) = routines else {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        };
        for routine in routines {
            let timezone_name = routine.get::<String, _>("timezone");
            let local_time = routine
                .get::<Option<String>, _>("local_time")
                .unwrap_or_else(|| request.summary_local_time.clone());
            let (Some(timezone), Some(time)) =
                (parse_timezone(&timezone_name), parse_hhmm(&local_time))
            else {
                continue;
            };
            let version = routine.get::<i32, _>("version") + 1;
            let run_at = next_local_run(Utc::now(), timezone, time);
            if schedule_routine_job_tx(
                &mut tx,
                auth.workspace_id,
                routine.get("id"),
                auth.user_id,
                version,
                run_at,
                "rotina retomada após pausa total",
            )
            .await
            .is_err()
            {
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            }
        }
    }
    let row = match ensure_preferences_tx(&mut tx, auth.workspace_id).await {
        Ok(row) => row,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let body = preferences_json(&row);
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    Json(body).into_response()
}

#[derive(Deserialize)]
pub struct CreateRoutineRequest {
    routine_key: String,
    kind: String,
    schedule_kind: String,
    local_time: Option<String>,
    timezone: Option<String>,
    event_key: Option<String>,
}

pub async fn create_agent_routine(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<CreateRoutineRequest>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if !safe_key(&request.routine_key) {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_routine_key",
            "chave de rotina curta e segura é obrigatória",
        );
    }
    if !matches!(
        request.kind.as_str(),
        "project_summary" | "pending_third_party" | "client_followup"
    ) || !matches!(request.schedule_kind.as_str(), "local_time" | "event")
    {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_routine_kind",
            "rotina precisa ser de tipo suportado com horário local ou evento conhecido",
        );
    }
    let is_event = request.schedule_kind == "event";
    if is_event && !request.event_key.as_deref().is_some_and(valid_event_key) {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_event_key",
            "evento precisa ser goal_changed, goal_waiting, decision_requested ou dependency_released",
        );
    }
    let event_key = if is_event {
        request.event_key.clone()
    } else {
        None
    };
    let mut tx = match state.db.pool().begin().await {
        Ok(tx) => tx,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if set_context(&mut tx, auth.workspace_id, auth.user_id)
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let preferences = match ensure_preferences_tx(&mut tx, auth.workspace_id).await {
        Ok(row) => preferences_from_row(&row),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let timezone_name = request
        .timezone
        .clone()
        .unwrap_or_else(|| preferences.timezone.clone());
    let local_time = if is_event {
        None
    } else {
        Some(
            request
                .local_time
                .clone()
                .unwrap_or_else(|| preferences.summary_local_time.clone()),
        )
    };
    if parse_timezone(&timezone_name).is_none() {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_timezone",
            "fuso IANA inválido",
        );
    }
    if let Some(local_time) = local_time.as_deref() {
        if parse_hhmm(local_time).is_none() {
            return error(
                StatusCode::BAD_REQUEST,
                "invalid_local_time",
                "horário local precisa estar em HH:MM",
            );
        }
    }
    let existing =
        sqlx::query("SELECT * FROM agent_routines WHERE workspace_id=$1 AND routine_key=$2")
            .bind(auth.workspace_id)
            .bind(&request.routine_key)
            .fetch_optional(&mut *tx)
            .await;
    match existing {
        Ok(Some(row)) => {
            let same = routine_matches(
                &row,
                &request.kind,
                &request.schedule_kind,
                &event_key,
                &local_time,
                &timezone_name,
            );
            if !same {
                return error(
                    StatusCode::CONFLICT,
                    "routine_conflict",
                    "a chave já foi usada com outra rotina",
                );
            }
            let body = routine_json(&row);
            let _ = tx.commit().await;
            return (StatusCode::OK, Json(body)).into_response();
        }
        Ok(None) => {}
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
    let routine_id = Uuid::new_v4();
    let now = Utc::now();
    let next_run = if is_event {
        None
    } else {
        let time = parse_hhmm(local_time.as_deref().unwrap_or("09:00"))
            .unwrap_or_else(|| NaiveTime::from_hms_opt(9, 0, 0).expect("horário fixo válido"));
        let timezone = parse_timezone(&timezone_name).unwrap_or(chrono_tz::UTC);
        Some(next_local_run(now, timezone, time))
    };
    let inserted = sqlx::query(
        "INSERT INTO agent_routines (
           workspace_id,id,routine_key,kind,schedule_kind,event_key,local_time,timezone,next_run_at,created_by_user_id
         ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)
         ON CONFLICT (workspace_id, routine_key) DO NOTHING
         RETURNING *",
    )
    .bind(auth.workspace_id)
    .bind(routine_id)
    .bind(&request.routine_key)
    .bind(&request.kind)
    .bind(&request.schedule_kind)
    .bind(&event_key)
    .bind(&local_time)
    .bind(&timezone_name)
    .bind(next_run)
    .bind(auth.user_id)
    .fetch_optional(&mut *tx)
    .await;
    let _row = match inserted {
        Ok(Some(row)) => row,
        Ok(None) => {
            let existing = sqlx::query(
                "SELECT * FROM agent_routines WHERE workspace_id=$1 AND routine_key=$2",
            )
            .bind(auth.workspace_id)
            .bind(&request.routine_key)
            .fetch_optional(&mut *tx)
            .await;
            match existing {
                Ok(Some(row))
                    if routine_matches(
                        &row,
                        &request.kind,
                        &request.schedule_kind,
                        &event_key,
                        &local_time,
                        &timezone_name,
                    ) =>
                {
                    let body = routine_json(&row);
                    if tx.commit().await.is_err() {
                        return StatusCode::SERVICE_UNAVAILABLE.into_response();
                    }
                    return (StatusCode::OK, Json(body)).into_response();
                }
                Ok(Some(_)) => {
                    return error(
                        StatusCode::CONFLICT,
                        "routine_conflict",
                        "a chave já foi usada com outra rotina",
                    );
                }
                Ok(None) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
                Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
            }
        }
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if !is_event {
        let Some(next_run) = next_run else {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        };
        if schedule_routine_job_tx(
            &mut tx,
            auth.workspace_id,
            routine_id,
            auth.user_id,
            1,
            next_run,
            "rotina local inicial agendada",
        )
        .await
        .is_err()
        {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
    }
    let row = match sqlx::query("SELECT * FROM agent_routines WHERE workspace_id=$1 AND id=$2")
        .bind(auth.workspace_id)
        .bind(routine_id)
        .fetch_one(&mut *tx)
        .await
    {
        Ok(row) => row,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let body = routine_json(&row);
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (StatusCode::CREATED, Json(body)).into_response()
}

pub async fn list_agent_routines(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    let mut tx = match state.db.pool().begin().await {
        Ok(tx) => tx,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if set_context(&mut tx, auth.workspace_id, auth.user_id)
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let rows = sqlx::query(
        "SELECT * FROM agent_routines WHERE workspace_id=$1 ORDER BY created_at DESC LIMIT 100",
    )
    .bind(auth.workspace_id)
    .fetch_all(&mut *tx)
    .await;
    let Ok(rows) = rows else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let body = rows.iter().map(routine_json).collect::<Vec<_>>();
    let _ = tx.commit().await;
    Json(serde_json::json!({"routines": body})).into_response()
}

#[derive(Deserialize)]
pub struct PatchRoutineRequest {
    expected_version: i32,
    action: String,
    silent_until: Option<DateTime<Utc>>,
    timezone: Option<String>,
    local_time: Option<String>,
    event_key: Option<String>,
}

pub async fn patch_agent_routine(
    State(state): State<AppState>,
    Path(routine_id): Path<Uuid>,
    headers: HeaderMap,
    Json(request): Json<PatchRoutineRequest>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut tx = match state.db.pool().begin().await {
        Ok(tx) => tx,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if set_context(&mut tx, auth.workspace_id, auth.user_id)
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let row =
        sqlx::query("SELECT * FROM agent_routines WHERE workspace_id=$1 AND id=$2 FOR UPDATE")
            .bind(auth.workspace_id)
            .bind(routine_id)
            .fetch_optional(&mut *tx)
            .await;
    let row = match row {
        Ok(Some(row)) => row,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if row.get::<i32, _>("version") != request.expected_version {
        return error(
            StatusCode::CONFLICT,
            "routine_revision_conflict",
            "a rotina mudou; revise antes de alterar",
        );
    }
    let version = request.expected_version + 1;
    match request.action.as_str() {
        "pause" => {
            if sqlx::query(
                "UPDATE agent_routines SET paused=true, version=$3, updated_at=now()
                 WHERE workspace_id=$1 AND id=$2",
            )
            .bind(auth.workspace_id)
            .bind(routine_id)
            .bind(version)
            .execute(&mut *tx)
            .await
            .is_err()
            {
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            }
            if let Some(job_id) = row.get::<Option<Uuid>, _>("current_job_id") {
                if cancel_routine_job_tx(
                    &mut tx,
                    auth.workspace_id,
                    routine_id,
                    job_id,
                    "rotina pausada",
                )
                .await
                .is_err()
                {
                    return StatusCode::SERVICE_UNAVAILABLE.into_response();
                }
            }
        }
        "resume" | "reschedule" | "silence" => {
            let schedule_kind = row.get::<String, _>("schedule_kind");
            let is_event = schedule_kind == "event";
            let timezone_name = request
                .timezone
                .clone()
                .unwrap_or_else(|| row.get::<String, _>("timezone"));
            let event_key = if is_event {
                request
                    .event_key
                    .clone()
                    .or_else(|| row.get::<Option<String>, _>("event_key"))
            } else {
                None
            };
            if is_event && !event_key.as_deref().is_some_and(valid_event_key) {
                return error(
                    StatusCode::BAD_REQUEST,
                    "invalid_event_key",
                    "evento precisa ser goal_changed, goal_waiting, decision_requested ou dependency_released",
                );
            }
            let local_time = if is_event {
                None
            } else {
                Some(
                    request
                        .local_time
                        .clone()
                        .or_else(|| row.get::<Option<String>, _>("local_time"))
                        .unwrap_or_else(|| "09:00".into()),
                )
            };
            if parse_timezone(&timezone_name).is_none() {
                return error(
                    StatusCode::BAD_REQUEST,
                    "invalid_timezone",
                    "fuso IANA inválido",
                );
            }
            if let Some(value) = local_time.as_deref() {
                if parse_hhmm(value).is_none() {
                    return error(
                        StatusCode::BAD_REQUEST,
                        "invalid_local_time",
                        "horário local precisa estar em HH:MM",
                    );
                }
            }
            if !is_event && local_time.is_none() {
                return error(
                    StatusCode::BAD_REQUEST,
                    "invalid_local_time",
                    "horário local precisa estar em HH:MM",
                );
            }
            let silent_until = if request.action == "silence" {
                let Some(value) = request.silent_until else {
                    return error(
                        StatusCode::BAD_REQUEST,
                        "invalid_silence",
                        "silêncio exige instante futuro",
                    );
                };
                if value <= Utc::now() {
                    return error(
                        StatusCode::BAD_REQUEST,
                        "invalid_silence",
                        "silêncio exige instante futuro",
                    );
                }
                Some(value)
            } else if request.action == "resume" {
                None
            } else {
                row.get::<Option<DateTime<Utc>>, _>("silent_until")
            };
            if let Some(job_id) = row.get::<Option<Uuid>, _>("current_job_id") {
                if cancel_routine_job_tx(
                    &mut tx,
                    auth.workspace_id,
                    routine_id,
                    job_id,
                    "rotina reagendada",
                )
                .await
                .is_err()
                {
                    return StatusCode::SERVICE_UNAVAILABLE.into_response();
                }
            }
            if sqlx::query(
                "UPDATE agent_routines
                 SET paused=false, silent_until=$3, timezone=$4, local_time=$5, event_key=$6, version=$7, updated_at=now()
                 WHERE workspace_id=$1 AND id=$2",
            )
            .bind(auth.workspace_id)
            .bind(routine_id)
            .bind(silent_until)
            .bind(&timezone_name)
            .bind(&local_time)
            .bind(&event_key)
            .bind(version)
            .execute(&mut *tx)
            .await
            .is_err()
            {
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            }
            if !is_event {
                let time =
                    parse_hhmm(local_time.as_deref().unwrap_or("09:00")).unwrap_or_else(|| {
                        NaiveTime::from_hms_opt(9, 0, 0).expect("horário fixo válido")
                    });
                let timezone = parse_timezone(&timezone_name).unwrap_or(chrono_tz::UTC);
                let mut run_at = next_local_run(Utc::now(), timezone, time);
                if let Some(silent) = silent_until {
                    if silent > run_at {
                        run_at = silent;
                    }
                }
                if schedule_routine_job_tx(
                    &mut tx,
                    auth.workspace_id,
                    routine_id,
                    auth.user_id,
                    version,
                    run_at,
                    "rotina reagendada",
                )
                .await
                .is_err()
                {
                    return StatusCode::SERVICE_UNAVAILABLE.into_response();
                }
            }
        }
        _ => {
            return error(
                StatusCode::BAD_REQUEST,
                "invalid_routine_action",
                "ação precisa ser pause, resume, reschedule ou silence",
            );
        }
    }
    let updated = sqlx::query("SELECT * FROM agent_routines WHERE workspace_id=$1 AND id=$2")
        .bind(auth.workspace_id)
        .bind(routine_id)
        .fetch_one(&mut *tx)
        .await;
    let Ok(updated) = updated else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let body = routine_json(&updated);
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    Json(body).into_response()
}

#[allow(clippy::too_many_arguments)]
async fn insert_notification_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    routine_id: Uuid,
    cause_key: &str,
    revision_key: &str,
    kind: &str,
    title: &str,
    body: &str,
    payload: serde_json::Value,
) -> Result<bool, sqlx::Error> {
    let inserted = sqlx::query(
        "INSERT INTO agent_notifications (
           workspace_id,id,routine_id,cause_key,revision_key,kind,title,body,payload,state,published_at
         ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,'published',now())
         ON CONFLICT (workspace_id,cause_key,revision_key) DO NOTHING",
    )
    .bind(workspace_id)
    .bind(Uuid::new_v4())
    .bind(routine_id)
    .bind(cause_key)
    .bind(revision_key)
    .bind(kind)
    .bind(title)
    .bind(body)
    .bind(payload)
    .execute(&mut **tx)
    .await?;
    Ok(inserted.rows_affected() == 1)
}

async fn generate_routine_notifications_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    routine_id: Uuid,
    kind: &str,
    now: DateTime<Utc>,
    timezone: Tz,
) -> Result<usize, sqlx::Error> {
    let mut inserted_count = 0;
    if kind == "project_summary" {
        let rows = sqlx::query(
            "SELECT g.id, g.title, g.state, g.version, g.priority, g.due_at, g.created_at,
                    p.id AS project_id, p.name AS project_name
             FROM goals g
             LEFT JOIN LATERAL (
               SELECT gp.project_id
               FROM goal_projects gp
               JOIN LATERAL (
                 SELECT max(r.revision) AS revision FROM goal_revisions r
                 WHERE r.workspace_id=gp.workspace_id AND r.goal_id=gp.goal_id
               ) current ON current.revision = gp.revision
               WHERE gp.workspace_id=g.workspace_id AND gp.goal_id=g.id AND gp.role='target'
               LIMIT 1
             ) link ON true
             LEFT JOIN projects p ON p.workspace_id=g.workspace_id AND p.id=link.project_id
             WHERE g.workspace_id=$1 AND g.state NOT IN ('succeeded','failed','cancelled')
             ORDER BY p.name NULLS LAST, g.priority DESC, g.due_at NULLS LAST, g.created_at",
        )
        .bind(workspace_id)
        .fetch_all(&mut **tx)
        .await?;
        if rows.is_empty() {
            return Ok(0);
        }
        let waiting = rows
            .iter()
            .filter(|row| row.get::<String, _>("state") == "waiting_event")
            .count();
        let decisions = rows
            .iter()
            .filter(|row| row.get::<String, _>("state") == "waiting_decision")
            .count();
        let overdue = rows
            .iter()
            .filter(|row| {
                row.get::<Option<DateTime<Utc>>, _>("due_at")
                    .is_some_and(|due| due < now)
            })
            .count();
        let projects = rows
            .iter()
            .filter_map(|row| row.get::<Option<String>, _>("project_name"))
            .collect::<std::collections::BTreeSet<_>>()
            .len();
        let max_version = rows
            .iter()
            .map(|row| row.get::<i32, _>("version"))
            .max()
            .unwrap_or(0);
        let local_date = now.with_timezone(&timezone).date_naive();
        let body = format!(
            "{} objetivos ativos em {} projetos: {} aguardando evento, {} aguardando decisão, {} com prazo vencido. Sem chamada de modelo.",
            rows.len(),
            projects,
            waiting,
            decisions,
            overdue
        );
        if insert_notification_tx(
            tx,
            workspace_id,
            routine_id,
            &format!("project-summary:{local_date}"),
            &format!(
                "goals:{}:v{}:w{}:d{}:o{}",
                rows.len(),
                max_version,
                waiting,
                decisions,
                overdue
            ),
            "project_summary",
            "Resumo determinístico de projetos",
            &body,
            serde_json::json!({
                "active_goals": rows.len(),
                "projects": projects,
                "waiting_event": waiting,
                "waiting_decision": decisions,
                "overdue": overdue,
                "model_invocations": 0,
                "deterministic": true,
            }),
        )
        .await?
        {
            inserted_count += 1;
        }
    }
    if matches!(kind, "project_summary" | "pending_third_party") {
        let rows = sqlx::query(
            "SELECT id,title,state,version,due_at,created_at FROM goals
             WHERE workspace_id=$1 AND state IN ('waiting_event','waiting_decision','ready','running','verifying')
               AND state NOT IN ('succeeded','failed','cancelled')",
        )
        .bind(workspace_id)
        .fetch_all(&mut **tx)
        .await?;
        for row in rows {
            let goal_id = row.get::<Uuid, _>("id");
            let title = row.get::<String, _>("title");
            let version = row.get::<i32, _>("version");
            let state_name = row.get::<String, _>("state");
            if let Some(due) = row.get::<Option<DateTime<Utc>>, _>("due_at") {
                if due < now + Duration::hours(24) {
                    let overdue = due < now;
                    if insert_notification_tx(
                        tx,
                        workspace_id,
                        routine_id,
                        &format!("deadline-risk:{goal_id}"),
                        &format!("v{version}:{}", due.timestamp()),
                        "deadline_risk",
                        if overdue { "Prazo vencido" } else { "Risco de prazo" },
                        &format!(
                            "Objetivo \"{}\" {} no estado {}. Revise prioridade ou decisão sem nova inferência.",
                            title,
                            if overdue { "está vencido" } else { "vence em até 24 horas" },
                            state_name
                        ),
                        serde_json::json!({"goal_id": goal_id, "due_at": due.to_rfc3339(), "state": state_name, "model_invocations": 0}),
                    )
                    .await?
                    {
                        inserted_count += 1;
                    }
                }
            }
            let stale_wait = kind == "pending_third_party"
                && state_name == "waiting_event"
                && row.get::<DateTime<Utc>, _>("created_at") < now - Duration::hours(12);
            if stale_wait {
                let inserted = insert_notification_tx(
                    tx,
                    workspace_id,
                    routine_id,
                    &format!("third-party-wait:{goal_id}"),
                    &format!("v{version}"),
                    "stale_source",
                    "Espera externa sem progresso",
                    &format!("Objetivo \"{}\" permanece aguardando evento há mais de 12 horas; fonte pode estar desatualizada.", title),
                    serde_json::json!({"goal_id": goal_id, "state": state_name, "model_invocations": 0}),
                )
                .await?;
                if inserted {
                    inserted_count += 1;
                }
            }
        }
    }
    if kind == "project_summary" {
        let decisions = sqlx::query(
            "SELECT id,title,version,valid_until FROM human_decisions
             WHERE workspace_id=$1 AND status='pending' AND valid_until > $2
             ORDER BY valid_until LIMIT 20",
        )
        .bind(workspace_id)
        .bind(now)
        .fetch_all(&mut **tx)
        .await?;
        for decision in decisions {
            if insert_notification_tx(
                tx,
                workspace_id,
                routine_id,
                &format!("decision-request:{}", decision.get::<Uuid, _>("id")),
                &format!("v{}", decision.get::<i32, _>("version")),
                "decision_request",
                "Decisão humana pendente",
                &format!("A decisão \"{}\" aguarda resposta dentro da validade.", decision.get::<String, _>("title")),
                serde_json::json!({"decision_id": decision.get::<Uuid, _>("id"), "valid_until": decision.get::<DateTime<Utc>, _>("valid_until").to_rfc3339(), "model_invocations": 0}),
            )
            .await?
            {
                inserted_count += 1;
            }
        }
    }
    if kind == "client_followup" {
        let rows = sqlx::query(
            "SELECT g.id AS goal_id,g.title,g.state,g.version,c.id AS client_id,c.display_name
             FROM goal_clients gc
             JOIN goals g ON g.workspace_id=gc.workspace_id AND g.id=gc.goal_id
             JOIN clients c ON c.workspace_id=gc.workspace_id AND c.id=gc.client_id
             JOIN LATERAL (
               SELECT max(r.revision) AS revision FROM goal_revisions r
               WHERE r.workspace_id=g.workspace_id AND r.goal_id=g.id
             ) current ON current.revision=gc.revision
             WHERE g.workspace_id=$1 AND g.state IN ('verifying','waiting_decision','waiting_event')",
        )
        .bind(workspace_id)
        .fetch_all(&mut **tx)
        .await?;
        for row in rows {
            let goal_id = row.get::<Uuid, _>("goal_id");
            let client_id = row.get::<Uuid, _>("client_id");
            let version = row.get::<i32, _>("version");
            if insert_notification_tx(
                tx,
                workspace_id,
                routine_id,
                &format!("client-followup:{client_id}:{goal_id}"),
                &format!("v{version}"),
                "client_followup",
                "Retorno devido a cliente",
                &format!("Cliente {} possui entrega \"{}\" em {} que pode exigir retorno.", row.get::<String, _>("display_name"), row.get::<String, _>("title"), row.get::<String, _>("state")),
                serde_json::json!({"client_id": client_id, "goal_id": goal_id, "model_invocations": 0}),
            )
            .await?
            {
                inserted_count += 1;
            }
        }
    }
    Ok(inserted_count)
}

pub struct AgentRoutineJobHandler {
    state: AppState,
}

impl AgentRoutineJobHandler {
    pub fn new(state: AppState) -> Self {
        Self { state }
    }
}

impl fio_adapters::scheduler::JobHandler for AgentRoutineJobHandler {
    fn handle<'a>(
        &'a self,
        workspace_id: Uuid,
        job_id: Uuid,
        payload: serde_json::Value,
    ) -> fio_adapters::scheduler::BoxedFuture<'a, fio_adapters::scheduler::JobOutcome> {
        Box::pin(async move {
            match process_agent_routine_job(&self.state, workspace_id, job_id, payload).await {
                Ok(()) => fio_adapters::scheduler::JobOutcome::Complete { outbox: None },
                Err(error) => {
                    tracing::warn!(%error, "falha ao processar rotina determinística");
                    fio_adapters::scheduler::JobOutcome::RetryableFailure
                }
            }
        })
    }
}

async fn process_agent_routine_job(
    state: &AppState,
    workspace_id: Uuid,
    job_id: Uuid,
    payload: serde_json::Value,
) -> Result<(), sqlx::Error> {
    let routine_id = payload
        .get("routine_id")
        .and_then(|value| value.as_str())
        .and_then(|value| Uuid::parse_str(value).ok())
        .ok_or(sqlx::Error::RowNotFound)?;
    let routine_version = payload
        .get("routine_version")
        .and_then(|value| value.as_i64())
        .and_then(|value| i32::try_from(value).ok())
        .ok_or(sqlx::Error::RowNotFound)?;
    let actor_user_id = payload
        .get("created_by_user_id")
        .and_then(|value| value.as_str())
        .and_then(|value| Uuid::parse_str(value).ok())
        .ok_or(sqlx::Error::RowNotFound)?;
    let event_key = payload
        .get("event_key")
        .and_then(|value| value.as_str())
        .map(str::to_owned);
    let trigger_key = payload
        .get("trigger_key")
        .and_then(|value| value.as_str())
        .map(str::to_owned);
    let mut tx = state.db.pool().begin().await?;
    set_context(&mut tx, workspace_id, actor_user_id).await?;
    let routine =
        sqlx::query("SELECT * FROM agent_routines WHERE workspace_id=$1 AND id=$2 FOR UPDATE")
            .bind(workspace_id)
            .bind(routine_id)
            .fetch_optional(&mut *tx)
            .await?;
    let Some(routine) = routine else {
        tx.commit().await?;
        return Ok(());
    };
    if routine.get::<i32, _>("version") != routine_version
        || routine.get::<Option<Uuid>, _>("current_job_id") != Some(job_id)
    {
        tx.commit().await?;
        return Ok(());
    }
    let preferences_row = ensure_preferences_tx(&mut tx, workspace_id).await?;
    let preferences = preferences_from_row(&preferences_row);
    let timezone_name = routine.get::<String, _>("timezone");
    let timezone = parse_timezone(&timezone_name).unwrap_or(chrono_tz::UTC);
    let local_time = routine
        .get::<Option<String>, _>("local_time")
        .and_then(|value| parse_hhmm(&value))
        .unwrap_or_else(|| NaiveTime::from_hms_opt(9, 0, 0).expect("horário fixo válido"));
    let now = Utc::now();
    let quiet_end = quiet_end_after(
        now,
        timezone,
        preferences.quiet_start_local.as_deref(),
        preferences.quiet_end_local.as_deref(),
    );
    let silent_until = routine.get::<Option<DateTime<Utc>>, _>("silent_until");
    let paused = routine.get::<bool, _>("paused") || preferences.pause_all;
    let is_event = routine.get::<String, _>("schedule_kind") == "event";
    let should_defer = silent_until.is_some_and(|value| value > now) || quiet_end.is_some();
    let next_version = routine_version + 1;
    if paused {
        sqlx::query(
            "UPDATE agent_routines
             SET current_job_id=NULL, version=$3, updated_at=now()
             WHERE workspace_id=$1 AND id=$2",
        )
        .bind(workspace_id)
        .bind(routine_id)
        .bind(next_version)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        return Ok(());
    }
    if should_defer {
        let mut next_run = if is_event {
            now + Duration::minutes(1)
        } else {
            next_local_run(now, timezone, local_time)
        };
        if let Some(silent) = silent_until {
            if silent > next_run {
                next_run = silent;
            }
        }
        if let Some(quiet) = quiet_end {
            if quiet > next_run {
                next_run = quiet;
            }
        }
        schedule_routine_job_inner_tx(
            &mut tx,
            workspace_id,
            routine_id,
            actor_user_id,
            next_version,
            next_run,
            "rotina adiada por pausa, silêncio ou período de quietude",
            event_key.as_deref(),
            trigger_key.as_deref(),
            payload.get("event").cloned(),
        )
        .await?;
        tx.commit().await?;
        return Ok(());
    }
    let inserted = generate_routine_notifications_tx(
        &mut tx,
        workspace_id,
        routine_id,
        &routine.get::<String, _>("kind"),
        now,
        timezone,
    )
    .await?;
    let next_run = next_local_run(now, timezone, local_time);
    sqlx::query(
        "UPDATE agent_routines
         SET cursor = jsonb_set(COALESCE(cursor,'{}'::jsonb), '{last_run}', $3::jsonb, true), updated_at=now()
         WHERE workspace_id=$1 AND id=$2",
    )
    .bind(workspace_id)
    .bind(routine_id)
    .bind(serde_json::json!({
        "at": now.to_rfc3339(),
        "inserted_notifications": inserted,
        "model_invocations": 0,
        "event_key": event_key,
        "trigger_key": trigger_key,
    }).to_string())
    .execute(&mut *tx)
    .await?;
    if is_event {
        sqlx::query(
            "UPDATE agent_routines
             SET current_job_id=NULL, next_run_at=NULL, version=$3, updated_at=now()
             WHERE workspace_id=$1 AND id=$2",
        )
        .bind(workspace_id)
        .bind(routine_id)
        .bind(next_version)
        .execute(&mut *tx)
        .await?;
    } else {
        schedule_routine_job_tx(
            &mut tx,
            workspace_id,
            routine_id,
            actor_user_id,
            next_version,
            next_run,
            "próxima rotina local agendada",
        )
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

#[derive(Deserialize)]
pub struct NotificationsQuery {
    limit: Option<i64>,
}

pub async fn list_agent_notifications(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<NotificationsQuery>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    let limit = query.limit.unwrap_or(50).clamp(1, 200);
    let mut tx = match state.db.pool().begin().await {
        Ok(tx) => tx,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if set_context(&mut tx, auth.workspace_id, auth.user_id)
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let rows = sqlx::query(
        "SELECT * FROM agent_notifications WHERE workspace_id=$1 ORDER BY created_at DESC LIMIT $2",
    )
    .bind(auth.workspace_id)
    .bind(limit)
    .fetch_all(&mut *tx)
    .await;
    let Ok(rows) = rows else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let _ = tx.commit().await;
    Json(serde_json::json!({
        "notifications": rows.iter().map(|row| serde_json::json!({
            "id": row.get::<Uuid, _>("id"),
            "routine_id": row.get::<Option<Uuid>, _>("routine_id"),
            "cause_key": row.get::<String, _>("cause_key"),
            "revision_key": row.get::<String, _>("revision_key"),
            "kind": row.get::<String, _>("kind"),
            "title": row.get::<String, _>("title"),
            "body": row.get::<String, _>("body"),
            "payload": row.get::<serde_json::Value, _>("payload"),
            "state": row.get::<String, _>("state"),
            "created_at": row.get::<DateTime<Utc>, _>("created_at").to_rfc3339(),
            "published_at": row.get::<Option<DateTime<Utc>>, _>("published_at").map(|value| value.to_rfc3339()),
        })).collect::<Vec<_>>()
    }))
    .into_response()
}

#[derive(Clone)]
struct PriorityGoal {
    goal_id: Uuid,
    project_id: Option<Uuid>,
    title: String,
    state: String,
    version: i32,
    priority: i32,
    due_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
    dependency_blocked: bool,
}

fn interleave_projects(rows: Vec<PriorityGoal>) -> Vec<PriorityGoal> {
    let mut groups: BTreeMap<String, VecDeque<PriorityGoal>> = BTreeMap::new();
    let mut group_order = Vec::new();
    for row in rows {
        let key = row
            .project_id
            .map(|value| value.to_string())
            .unwrap_or_else(|| "sem-projeto".into());
        if !groups.contains_key(&key) {
            group_order.push(key.clone());
        }
        groups.entry(key).or_default().push_back(row);
    }
    let mut output = Vec::new();
    loop {
        let mut progressed = false;
        for key in &group_order {
            if let Some(group) = groups.get_mut(key) {
                if let Some(row) = group.pop_front() {
                    output.push(row);
                    progressed = true;
                }
            }
        }
        if !progressed {
            break;
        }
    }
    output
}

pub async fn list_prioritized_goals(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    let mut tx = match state.db.pool().begin().await {
        Ok(tx) => tx,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if set_context(&mut tx, auth.workspace_id, auth.user_id)
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let rows = sqlx::query(
        "SELECT g.id,g.title,g.state,g.version,g.priority,g.due_at,g.created_at,
                p.id AS project_id,
                EXISTS (
                  SELECT 1 FROM dependencies d
                  WHERE d.workspace_id=g.workspace_id AND d.dependent_goal_id=g.id
                    AND d.status='active' AND d.release_mode='wait_fix'
                    AND NOT EXISTS (
                      SELECT 1 FROM dependency_events de
                      WHERE de.workspace_id=d.workspace_id AND de.predecessor_goal_id=d.predecessor_goal_id
                        AND de.dependent_goal_id=d.dependent_goal_id AND de.criterion_key=d.criterion_key
                        AND de.event_type='released'
                    )
                ) AS dependency_blocked
         FROM goals g
         LEFT JOIN LATERAL (
           SELECT gp.project_id
           FROM goal_projects gp
           JOIN LATERAL (
             SELECT max(r.revision) AS revision FROM goal_revisions r
             WHERE r.workspace_id=gp.workspace_id AND r.goal_id=gp.goal_id
           ) current ON current.revision=gp.revision
           WHERE gp.workspace_id=g.workspace_id AND gp.goal_id=g.id AND gp.role='target'
           LIMIT 1
         ) link ON true
         LEFT JOIN projects p ON p.workspace_id=g.workspace_id AND p.id=link.project_id
         WHERE g.workspace_id=$1 AND g.state NOT IN ('draft','paused','succeeded','failed','cancelled')
         ORDER BY dependency_blocked ASC, g.priority DESC, g.due_at NULLS LAST, g.created_at ASC, g.id",
    )
    .bind(auth.workspace_id)
    .fetch_all(&mut *tx)
    .await;
    let Ok(rows) = rows else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let goals = rows
        .iter()
        .map(|row| PriorityGoal {
            goal_id: row.get("id"),
            project_id: row.get("project_id"),
            title: row.get("title"),
            state: row.get("state"),
            version: row.get("version"),
            priority: row.get("priority"),
            due_at: row.get("due_at"),
            created_at: row.get("created_at"),
            dependency_blocked: row.get("dependency_blocked"),
        })
        .collect::<Vec<_>>();
    let ordered = interleave_projects(goals);
    let preferences = sqlx::query(
        "SELECT simultaneous_limit FROM workspace_notification_preferences WHERE workspace_id=$1",
    )
    .bind(auth.workspace_id)
    .fetch_optional(&mut *tx)
    .await;
    let simultaneous_limit = preferences
        .ok()
        .flatten()
        .map(|row| row.get::<i32, _>("simultaneous_limit"))
        .unwrap_or(2);
    let active_plans = sqlx::query_scalar::<_, i64>(
        "SELECT count(DISTINCT goal_id) FROM goal_plans WHERE workspace_id=$1 AND status='active'",
    )
    .bind(auth.workspace_id)
    .fetch_one(&mut *tx)
    .await
    .unwrap_or(0);
    let available_slots = (simultaneous_limit as i64 - active_plans).max(0) as usize;
    let _ = tx.commit().await;
    let mut eligible_seen = 0usize;
    Json(serde_json::json!({
        "simultaneous_limit": simultaneous_limit,
        "active_plans": active_plans,
        "available_slots": available_slots,
        "ordering": "dependency_blocked, priority, due_at, age; interleaving by project against starvation",
        "goals": ordered.iter().enumerate().map(|(index, goal)| {
            let eligible = !goal.dependency_blocked && matches!(goal.state.as_str(), "ready" | "running" | "verifying");
            if eligible { eligible_seen += 1; }
            serde_json::json!({
                "goal_id": goal.goal_id,
                "project_id": goal.project_id,
                "title": goal.title,
                "state": goal.state,
                "version": goal.version,
                "priority": goal.priority,
                "due_at": goal.due_at.map(|value| value.to_rfc3339()),
                "age_seconds": (Utc::now() - goal.created_at).num_seconds().max(0),
                "dependency_blocked": goal.dependency_blocked,
                "order": index + 1,
                "eligible": eligible,
                "within_simultaneous_limit": eligible && eligible_seen <= available_slots,
                "reasons": [
                    if goal.dependency_blocked { "dependency_blocked" } else { "unblocked" },
                    "declared_priority",
                    if goal.due_at.is_some() { "deadline" } else { "no_deadline" },
                    "age",
                    "project_fairness",
                ],
            })
        }).collect::<Vec<_>>()
    }))
    .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_run_respects_local_timezone() {
        let now = DateTime::parse_from_rfc3339("2026-01-05T11:30:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let run = next_local_run(
            now,
            chrono_tz::America::Sao_Paulo,
            NaiveTime::from_hms_opt(9, 0, 0).unwrap(),
        );
        assert_eq!(run.to_rfc3339(), "2026-01-05T12:00:00+00:00");
    }

    #[test]
    fn overnight_quiet_defers_until_end() {
        let now = DateTime::parse_from_rfc3339("2026-01-05T01:30:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let end = quiet_end_after(now, chrono_tz::UTC, Some("22:00"), Some("06:00")).unwrap();
        assert_eq!(end.to_rfc3339(), "2026-01-05T06:00:00+00:00");
    }

    #[test]
    fn daytime_quiet_defers_until_same_day_end() {
        let now = DateTime::parse_from_rfc3339("2026-01-05T12:30:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let end = quiet_end_after(now, chrono_tz::UTC, Some("11:00"), Some("13:00")).unwrap();
        assert_eq!(end.to_rfc3339(), "2026-01-05T13:00:00+00:00");
    }

    #[test]
    fn project_interleaving_prevents_single_project_starvation() {
        let base = Utc::now();
        let project_a = Uuid::new_v4();
        let project_b = Uuid::new_v4();
        let make = |project: Uuid, index: usize| PriorityGoal {
            goal_id: Uuid::new_v4(),
            project_id: Some(project),
            title: format!("g{index}"),
            state: "ready".into(),
            version: 1,
            priority: 10,
            due_at: None,
            created_at: base,
            dependency_blocked: false,
        };
        let ordered = interleave_projects(vec![
            make(project_a, 1),
            make(project_a, 2),
            make(project_b, 3),
        ]);
        assert_eq!(ordered[0].project_id, Some(project_a));
        assert_eq!(ordered[1].project_id, Some(project_b));
        assert_eq!(ordered[2].project_id, Some(project_a));
    }
}
