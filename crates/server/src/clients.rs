use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use uuid::Uuid;

use crate::AppState;
use crate::auth::{authenticate, set_context, sha256_hex, valid_csrf};

#[derive(Debug, Deserialize, Serialize)]
pub struct CreateClientRequest {
    pub idempotency_key: Option<String>,
    pub external_ref: String,
    pub display_name: String,
    pub contact_name: Option<String>,
    pub contact_email: Option<String>,
}

fn valid_create(request: &CreateClientRequest) -> Result<(), String> {
    if request.external_ref.trim().is_empty()
        || request.external_ref.len() > 120
        || request.display_name.trim().is_empty()
        || request.display_name.len() > 160
    {
        return Err("cliente precisa de referência e nome limitados".into());
    }
    match (&request.contact_name, &request.contact_email) {
        (None, None) => Ok(()),
        (Some(name), Some(email))
            if !name.trim().is_empty()
                && name.len() <= 160
                && email.len() <= 254
                && email.contains('@') =>
        {
            Ok(())
        }
        _ => Err("contato precisa informar nome e email válidos ou ser omitido".into()),
    }
}

async fn load_idempotent_response(
    state: &AppState,
    workspace_id: Uuid,
    user_id: Uuid,
    key: &str,
    canonical: &[u8],
) -> Result<Option<(bool, serde_json::Value)>, sqlx::Error> {
    let mut tx = state.db.pool().begin().await?;
    set_context(&mut tx, workspace_id, user_id).await?;
    let row = sqlx::query(
        "SELECT request_hash, response FROM goal_idempotency_keys
         WHERE workspace_id = $1 AND operation = 'client_create' AND idempotency_key = $2",
    )
    .bind(workspace_id)
    .bind(key)
    .fetch_optional(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(row.map(|row| {
        let expected = row.get::<Vec<u8>, _>("request_hash");
        if expected == sha256_hex(&hex::encode(canonical)) {
            (true, row.get::<serde_json::Value, _>("response"))
        } else {
            (
                false,
                serde_json::json!({"error":"idempotency_key reutilizada com payload diferente"}),
            )
        }
    }))
}

pub async fn create_client(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<CreateClientRequest>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(idempotency_key) = request
        .idempotency_key
        .clone()
        .filter(|value| !value.trim().is_empty())
    else {
        return (StatusCode::BAD_REQUEST, "idempotency_key obrigatória").into_response();
    };
    if let Err(error) = valid_create(&request) {
        return (StatusCode::BAD_REQUEST, error).into_response();
    }
    let canonical = serde_json::to_vec(&request).unwrap_or_default();
    match load_idempotent_response(
        &state,
        auth.workspace_id,
        auth.user_id,
        &idempotency_key,
        &canonical,
    )
    .await
    {
        Ok(Some((true, response))) => return Json(response).into_response(),
        Ok(Some((false, response))) => {
            return (StatusCode::CONFLICT, Json(response)).into_response();
        }
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        Ok(None) => {}
    }

    let client_id = Uuid::new_v4();
    let recipient_id = request.contact_email.as_ref().map(|_| Uuid::new_v4());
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
    let inserted = sqlx::query(
        "INSERT INTO clients (workspace_id, id, external_ref, display_name, responsible_user_id)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(auth.workspace_id)
    .bind(client_id)
    .bind(&request.external_ref)
    .bind(&request.display_name)
    .bind(auth.user_id)
    .execute(&mut *tx)
    .await;
    if let Err(error) = inserted {
        let duplicate = error
            .as_database_error()
            .and_then(|database| database.code().map(|code| code == "23505"))
            .unwrap_or(false);
        if duplicate {
            return (
                StatusCode::CONFLICT,
                "referência de cliente já existe no espaço",
            )
                .into_response();
        }
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if let (Some(recipient_id), Some(name), Some(email)) = (
        recipient_id,
        request.contact_name.clone(),
        request.contact_email.clone(),
    ) {
        if sqlx::query(
            "INSERT INTO recipients (workspace_id, id, client_id, display_name, email, channel)
             VALUES ($1, $2, $3, $4, $5, 'email')",
        )
        .bind(auth.workspace_id)
        .bind(recipient_id)
        .bind(client_id)
        .bind(name)
        .bind(email)
        .execute(&mut *tx)
        .await
        .is_err()
        {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
    }
    let response = serde_json::json!({
        "id": client_id,
        "external_ref": request.external_ref,
        "display_name": request.display_name,
        "contact": recipient_id.map(|id| serde_json::json!({
            "id": id,
            "display_name": request.contact_name,
            "email": request.contact_email,
            "channel": "email",
        })),
    });
    if sqlx::query(
        "INSERT INTO goal_idempotency_keys (workspace_id, id, operation, idempotency_key, request_hash, response)
         VALUES ($1, $2, 'client_create', $3, $4, $5)",
    )
    .bind(auth.workspace_id)
    .bind(Uuid::new_v4())
    .bind(&idempotency_key)
    .bind(sha256_hex(&hex::encode(&canonical)))
    .bind(&response)
    .execute(&mut *tx)
    .await
    .is_err()
        || tx.commit().await.is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    (StatusCode::CREATED, Json(response)).into_response()
}

pub async fn list_clients(State(state): State<AppState>, headers: HeaderMap) -> Response {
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
        "SELECT client.id, client.external_ref, client.display_name,
                recipient.id AS recipient_id, recipient.display_name AS recipient_name,
                recipient.email, recipient.channel
         FROM clients client
         LEFT JOIN recipients recipient
           ON recipient.workspace_id = client.workspace_id
          AND recipient.client_id = client.id
         WHERE client.workspace_id = $1
         ORDER BY client.display_name, recipient.display_name",
    )
    .bind(auth.workspace_id)
    .fetch_all(&mut *tx)
    .await;
    let Ok(rows) = rows else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let _ = tx.commit().await;
    let mut clients: std::collections::BTreeMap<Uuid, serde_json::Value> =
        std::collections::BTreeMap::new();
    for row in rows {
        let id = row.get::<Uuid, _>("id");
        let entry = clients.entry(id).or_insert_with(|| {
            serde_json::json!({
                "id": id,
                "external_ref": row.get::<String, _>("external_ref"),
                "display_name": row.get::<String, _>("display_name"),
                "contacts": [],
            })
        });
        if let Some(recipient_id) = row.get::<Option<Uuid>, _>("recipient_id") {
            if let Some(contacts) = entry["contacts"].as_array_mut() {
                contacts.push(serde_json::json!({
                    "id": recipient_id,
                    "display_name": row.get::<String, _>("recipient_name"),
                    "email": row.get::<String, _>("email"),
                    "channel": row.get::<String, _>("channel"),
                }));
            }
        }
    }
    Json(clients.into_values().collect::<Vec<_>>()).into_response()
}
