use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use sqlx::Row;

use crate::AppState;
use crate::auth::{authenticate, set_context};
use crate::costs::totals_for_period;

fn catalog_json(row: &sqlx::postgres::PgRow) -> serde_json::Value {
    serde_json::json!({
        "plan_key": row.get::<String, _>("plan_key"),
        "version": row.get::<i32, _>("version"),
        "display_name": row.get::<String, _>("display_name"),
        "lifecycle_status": row.get::<String, _>("lifecycle_status"),
        "currency": row.get::<String, _>("currency"),
        "periodicity": row.get::<String, _>("periodicity"),
        "provider_price_id": row.get::<String, _>("provider_price_id"),
        "limits": {
            "active_projects": row.get::<i32, _>("active_projects"),
            "concurrent_operations": row.get::<i32, _>("concurrent_operations"),
            "included_units": row.get::<i64, _>("included_units"),
            "execution_minutes": row.get::<i32, _>("execution_minutes"),
            "media_retention_days": row.get::<i32, _>("media_retention_days"),
            "message_units": row.get::<i32, _>("message_units"),
            "integration_units": row.get::<i32, _>("integration_units"),
        },
        "included_tools": row.get::<serde_json::Value, _>("included_tools"),
        "conversion": row.get::<serde_json::Value, _>("conversion"),
    })
}

fn period_json(
    row: &sqlx::postgres::PgRow,
    used: i64,
    reserved: i64,
    external_reserved: i64,
) -> serde_json::Value {
    let limit = row.get::<i64, _>("limit_amount");
    serde_json::json!({
        "period_start": row.get::<chrono::NaiveDate, _>("period_start").to_string(),
        "period_end": row.get::<chrono::NaiveDate, _>("period_end").to_string(),
        "plan_key": row.get::<String, _>("plan_key"),
        "catalog_version": row.get::<i32, _>("catalog_version"),
        "provider_subscription_id": row.get::<String, _>("provider_subscription_id"),
        "access_state": row.get::<String, _>("access_state"),
        "limit_amount": limit,
        "currency": row.get::<String, _>("currency"),
        "contract": row.get::<serde_json::Value, _>("contract"),
        "contract_digest": row.get::<String, _>("contract_digest"),
        "contracted_at": row.get::<chrono::DateTime<chrono::Utc>, _>("contracted_at").to_rfc3339(),
        "usage": {
            "used": used,
            "reserved": reserved,
            "external_reserved_not_debited": external_reserved,
            "available": (limit - used - reserved).max(0),
        },
    })
}

pub async fn account_plan(State(state): State<AppState>, headers: HeaderMap) -> Response {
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
    let rows = match sqlx::query(
        "SELECT * FROM usage_periods WHERE workspace_id = $1 ORDER BY period_start DESC LIMIT 24",
    )
    .bind(auth.workspace_id)
    .fetch_all(&mut *tx)
    .await
    {
        Ok(rows) => rows,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let mut history = Vec::new();
    let mut current = None;
    let today = chrono::Utc::now().date_naive();
    for row in rows {
        let period_start = row.get::<chrono::NaiveDate, _>("period_start");
        let (used, reserved, external_reserved) =
            match totals_for_period(&mut tx, auth.workspace_id, period_start).await {
                Ok(totals) => totals,
                Err(status) => return status.into_response(),
            };
        let item = period_json(&row, used, reserved, external_reserved);
        let period_end = row.get::<chrono::NaiveDate, _>("period_end");
        if current.is_none() && period_start <= today && period_end > today {
            current = Some(item.clone());
        }
        history.push(item);
    }
    let catalog_rows = match sqlx::query(
        "SELECT * FROM plan_catalog_versions WHERE lifecycle_status <> 'draft' ORDER BY plan_key, version DESC",
    )
    .fetch_all(&mut *tx)
    .await
    {
        Ok(rows) => rows,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let catalog = catalog_rows.iter().map(catalog_json).collect::<Vec<_>>();
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "schema": "fio-account-plan-v1",
            "current": current,
            "history": history,
            "catalog": catalog,
            "support": {
                "read_access_after_cancel": true,
                "export_included": true,
                "history_rows_included": 24,
                "channel": "in_app_test_mode",
            },
            "export": {
                "generated_by": "server",
                "contract_copies_immutable": true,
                "client_plan_parameters_accepted": false,
            },
        })),
    )
        .into_response()
}
