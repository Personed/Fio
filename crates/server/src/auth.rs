use axum::Json;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::Row;
use uuid::Uuid;

use crate::AppState;

pub const SESSION_COOKIE: &str = "fio_session";
pub const CSRF_COOKIE: &str = "fio_csrf";
const STATE_COOKIE: &str = "fio_auth_state";
const SESSION_TTL_SECONDS: i64 = 7 * 24 * 60 * 60;
const STATE_TTL_SECONDS: i64 = 10 * 60;
pub const REAUTHENTICATION_WINDOW_SECONDS: i64 = 5 * 60;

#[derive(Clone)]
pub struct AuthConfig {
    pub github_client_id: Option<String>,
    pub github_client_secret: Option<String>,
    pub github_redirect_uri: String,
    pub secure_cookies: bool,
    pub test_mode: bool,
    pub web_origin: String,
}

impl AuthConfig {
    pub fn from_env() -> Self {
        let test_mode = std::env::var("FIO_AUTH_TEST_MODE")
            .map(|value| value == "true")
            .unwrap_or(false);
        Self {
            github_client_id: std::env::var("GITHUB_CLIENT_ID")
                .ok()
                .or(test_mode.then(|| "test-client".into())),
            github_client_secret: std::env::var("GITHUB_CLIENT_SECRET")
                .ok()
                .or(test_mode.then(|| "test-secret".into())),
            github_redirect_uri: std::env::var("GITHUB_REDIRECT_URI")
                .unwrap_or_else(|_| "http://127.0.0.1:4300/v1/auth/github/callback".into()),
            secure_cookies: std::env::var("FIO_SECURE_COOKIES")
                .map(|value| value == "true")
                .unwrap_or(false),
            test_mode,
            web_origin: std::env::var("FIO_WEB_ORIGIN")
                .unwrap_or_else(|_| "http://127.0.0.1:4300".into()),
        }
    }

    #[cfg(test)]
    pub fn test() -> Self {
        Self {
            github_client_id: Some("test-client".into()),
            github_client_secret: Some("test-secret".into()),
            github_redirect_uri: "http://127.0.0.1:4100/v1/auth/github/callback".into(),
            secure_cookies: false,
            test_mode: true,
            web_origin: "http://127.0.0.1:4300".into(),
        }
    }
}

pub struct GithubIdentity {
    pub external_id: String,
    pub login: String,
    pub display_name: String,
}

#[derive(Debug)]
pub enum AuthError {
    ProviderUnavailable,
    InvalidProviderResponse,
}

pub async fn exchange_github_code(
    config: &AuthConfig,
    code: &str,
) -> Result<GithubIdentity, AuthError> {
    if config.test_mode {
        return match code {
            "test-github-user" => Ok(GithubIdentity {
                external_id: "1001".into(),
                login: "fio-test-user".into(),
                display_name: "Usuário de teste".into(),
            }),
            "test-github-user-other" => Ok(GithubIdentity {
                external_id: "1002".into(),
                login: "fio-other-user".into(),
                display_name: "Outro usuário de teste".into(),
            }),
            "test-github-user-race-a" => Ok(GithubIdentity {
                external_id: "1003".into(),
                login: "fio-race-user-a".into(),
                display_name: "Usuário de disputa A".into(),
            }),
            "test-github-user-race-b" => Ok(GithubIdentity {
                external_id: "1004".into(),
                login: "fio-race-user-b".into(),
                display_name: "Usuário de disputa B".into(),
            }),
            "test-github-user-checkout" => Ok(GithubIdentity {
                external_id: "1005".into(),
                login: "fio-checkout-user".into(),
                display_name: "Usuário de checkout".into(),
            }),
            "test-github-user-portal" => Ok(GithubIdentity {
                external_id: "1006".into(),
                login: "fio-portal-user".into(),
                display_name: "Usuário de portal".into(),
            }),
            _ => Err(AuthError::InvalidProviderResponse),
        };
    }

    let (Some(client_id), Some(client_secret)) = (
        config.github_client_id.as_ref(),
        config.github_client_secret.as_ref(),
    ) else {
        return Err(AuthError::ProviderUnavailable);
    };

    let client = reqwest::Client::new();
    let token_response = client
        .post("https://github.com/login/oauth/access_token")
        .header(reqwest::header::ACCEPT, "application/json")
        .form(&[
            ("client_id", client_id.as_str()),
            ("client_secret", client_secret.as_str()),
            ("code", code),
            ("redirect_uri", config.github_redirect_uri.as_str()),
        ])
        .send()
        .await
        .map_err(|_| AuthError::ProviderUnavailable)?
        .error_for_status()
        .map_err(|_| AuthError::InvalidProviderResponse)?
        .json::<GithubTokenResponse>()
        .await
        .map_err(|_| AuthError::InvalidProviderResponse)?;

    let user = client
        .get("https://api.github.com/user")
        .header(reqwest::header::USER_AGENT, "fio-auth")
        .bearer_auth(token_response.access_token)
        .send()
        .await
        .map_err(|_| AuthError::ProviderUnavailable)?
        .error_for_status()
        .map_err(|_| AuthError::InvalidProviderResponse)?
        .json::<GithubUserResponse>()
        .await
        .map_err(|_| AuthError::InvalidProviderResponse)?;

    Ok(GithubIdentity {
        external_id: user.id.to_string(),
        display_name: user.name.clone().unwrap_or_else(|| user.login.clone()),
        login: user.login,
    })
}

#[derive(Deserialize)]
struct GithubTokenResponse {
    access_token: String,
}

#[derive(Deserialize)]
struct GithubUserResponse {
    id: u64,
    login: String,
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct StartParams {
    return_to: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CallbackParams {
    code: Option<String>,
    state: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct SessionResponse {
    pub user_id: Uuid,
    pub workspace_id: Uuid,
    pub display_name: String,
    pub workspace_name: String,
    pub workspace_slug: String,
    pub expires_at_unix: i64,
    pub reauthentication_required: bool,
}

#[derive(Clone)]
pub struct AuthenticatedSession {
    pub workspace_id: Uuid,
    pub session_id: Uuid,
    pub user_id: Uuid,
    pub csrf_hash: Vec<u8>,
    pub authenticated_at_unix: i64,
    pub expires_at_unix: i64,
}

impl AuthenticatedSession {
    pub fn allows_sensitive_action(&self, now_unix: i64) -> bool {
        now_unix - self.authenticated_at_unix <= REAUTHENTICATION_WINDOW_SECONDS
            && now_unix < self.expires_at_unix
    }
}

pub async fn start_github(
    State(state): State<AppState>,
    Query(params): Query<StartParams>,
) -> Response {
    let return_to = params
        .return_to
        .as_deref()
        .filter(|value| valid_return_to(value, &state.auth.web_origin))
        .unwrap_or("/")
        .to_string();
    let Some(client_id) = state.auth.github_client_id.clone() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            "login GitHub não configurado",
        )
            .into_response();
    };

    let nonce = random_hex(32);
    let now = now_unix();
    if let Err(error) = sqlx::query(
        "INSERT INTO auth_states (nonce_hash, return_to, expires_at_unix) VALUES ($1, $2, $3)",
    )
    .bind(sha256_hex(&nonce))
    .bind(return_to)
    .bind(now + STATE_TTL_SECONDS)
    .execute(state.db.pool())
    .await
    {
        tracing::warn!(%error, "falha ao persistir estado de login");
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }

    let authorization_url = if state.auth.test_mode {
        match reqwest::Url::parse(&state.auth.github_redirect_uri) {
            Ok(mut url) => {
                url.query_pairs_mut()
                    .append_pair("code", "test-github-user")
                    .append_pair("state", &nonce);
                url
            }
            Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        }
    } else {
        let mut url = match reqwest::Url::parse("https://github.com/login/oauth/authorize") {
            Ok(url) => url,
            Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        };
        url.query_pairs_mut()
            .append_pair("client_id", &client_id)
            .append_pair("redirect_uri", &state.auth.github_redirect_uri)
            .append_pair("state", &nonce)
            .append_pair("scope", "read:user");
        url
    };

    let mut response = Redirect::to(authorization_url.as_str()).into_response();
    response.headers_mut().insert(
        header::SET_COOKIE,
        cookie_header(
            STATE_COOKIE,
            &nonce,
            "/v1/auth",
            STATE_TTL_SECONDS,
            state.auth.secure_cookies,
            true,
        ),
    );
    response
}

pub async fn callback_github(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(params): Query<CallbackParams>,
) -> Response {
    let (Some(code), Some(state_value)) = (params.code, params.state) else {
        return (StatusCode::BAD_REQUEST, "callback incompleto").into_response();
    };
    let Some(cookie_state) = cookie_value(&headers, STATE_COOKIE) else {
        return (StatusCode::UNAUTHORIZED, "estado de login ausente").into_response();
    };
    if cookie_state != state_value {
        return (StatusCode::UNAUTHORIZED, "estado de login inválido").into_response();
    }

    let now = now_unix();
    let return_to = match sqlx::query(
        "UPDATE auth_states
         SET consumed_at_unix = $2
         WHERE nonce_hash = $1 AND consumed_at_unix IS NULL AND expires_at_unix >= $2
         RETURNING return_to",
    )
    .bind(sha256_hex(&state_value))
    .bind(now)
    .fetch_optional(state.db.pool())
    .await
    {
        Ok(Some(row)) => row.get::<String, _>("return_to"),
        Ok(None) => {
            return (StatusCode::UNAUTHORIZED, "estado expirado ou já utilizado").into_response();
        }
        Err(error) => {
            tracing::warn!(%error, "falha ao consumir estado de login");
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
    };

    let identity = match exchange_github_code(&state.auth, &code).await {
        Ok(identity) => identity,
        Err(AuthError::ProviderUnavailable) => {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                "provedor de login indisponível",
            )
                .into_response();
        }
        Err(_) => return (StatusCode::UNAUTHORIZED, "código de login inválido").into_response(),
    };

    match complete_login(&state, identity, now).await {
        Ok(session) => {
            let mut response = Redirect::to(&return_to).into_response();
            let headers = response.headers_mut();
            headers.insert(
                header::SET_COOKIE,
                cookie_header(
                    SESSION_COOKIE,
                    &session.token,
                    "/",
                    SESSION_TTL_SECONDS,
                    state.auth.secure_cookies,
                    true,
                ),
            );
            headers.append(
                header::SET_COOKIE,
                cookie_header(
                    CSRF_COOKIE,
                    &session.csrf,
                    "/",
                    SESSION_TTL_SECONDS,
                    state.auth.secure_cookies,
                    false,
                ),
            );
            response
        }
        Err(error) => {
            tracing::warn!(%error, "falha ao concluir login");
            StatusCode::SERVICE_UNAVAILABLE.into_response()
        }
    }
}

struct IssuedSession {
    token: String,
    csrf: String,
}

async fn complete_login(
    state: &AppState,
    identity: GithubIdentity,
    now: i64,
) -> Result<IssuedSession, sqlx::Error> {
    let external_key = identity.external_id.clone();
    let existing = sqlx::query(
        "SELECT user_id, workspace_id FROM auth_identities WHERE provider = 'github' AND external_id = $1",
    )
    .bind(&external_key)
    .fetch_optional(state.db.pool())
    .await?;

    let (user_id, workspace_id) = if let Some(row) = existing {
        (
            row.get::<Uuid, _>("user_id"),
            row.get::<Uuid, _>("workspace_id"),
        )
    } else {
        create_owner_identity(state, &identity, &external_key).await?
    };

    let session_id = Uuid::new_v4();
    let token = random_hex(32);
    let csrf = random_hex(32);
    let expires_at = now + SESSION_TTL_SECONDS;
    let mut tx = state.db.pool().begin().await?;
    set_context(&mut tx, workspace_id, user_id).await?;
    sqlx::query(
        "INSERT INTO auth_sessions (workspace_id, id, user_id, created_at_unix, authenticated_at_unix, expires_at_unix)
         VALUES ($1, $2, $3, $4, $4, $5)",
    )
    .bind(workspace_id)
    .bind(session_id)
    .bind(user_id)
    .bind(now)
    .bind(expires_at)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO auth_session_index (token_hash, workspace_id, session_id, user_id, csrf_hash, expires_at_unix)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(sha256_hex(&token))
    .bind(workspace_id)
    .bind(session_id)
    .bind(user_id)
    .bind(sha256_hex(&csrf))
    .bind(expires_at)
    .execute(&mut *tx)
    .await?;
    insert_security_event(
        &mut tx,
        workspace_id,
        user_id,
        "login_created",
        serde_json::json!({"provider": "github"}),
    )
    .await?;
    tx.commit().await?;
    Ok(IssuedSession { token, csrf })
}

async fn create_owner_identity(
    state: &AppState,
    identity: &GithubIdentity,
    external_key: &str,
) -> Result<(Uuid, Uuid), sqlx::Error> {
    let user_id = Uuid::new_v4();
    let workspace_id = Uuid::new_v4();
    let slug = format!("u-{}", workspace_id.simple().to_string().split_at(12).0);
    let external_id = format!("github:{external_key}");
    let mut tx = state.db.pool().begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1))")
        .bind(format!("github:{external_key}"))
        .execute(&mut *tx)
        .await?;
    if let Some(row) = sqlx::query(
        "SELECT user_id, workspace_id FROM auth_identities WHERE provider = 'github' AND external_id = $1",
    )
    .bind(external_key)
    .fetch_optional(&mut *tx)
    .await?
    {
        let result = (
            row.get::<Uuid, _>("user_id"),
            row.get::<Uuid, _>("workspace_id"),
        );
        tx.commit().await?;
        return Ok(result);
    }
    set_context(&mut tx, workspace_id, user_id).await?;
    sqlx::query("INSERT INTO users (id, external_id, display_name) VALUES ($1, $2, $3)")
        .bind(user_id)
        .bind(external_id)
        .bind(if identity.display_name.trim().is_empty() {
            identity.login.clone()
        } else {
            identity.display_name.clone()
        })
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO workspaces (id, slug, name, owner_user_id) VALUES ($1, $2, $3, $4)")
        .bind(workspace_id)
        .bind(slug)
        .bind(format!("Espaço de {}", identity.login))
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO memberships (workspace_id, user_id, role) VALUES ($1, $2, 'owner')")
        .bind(workspace_id)
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO auth_identities (provider, external_id, user_id, workspace_id)
         VALUES ('github', $1, $2, $3)",
    )
    .bind(external_key)
    .bind(user_id)
    .bind(workspace_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok((user_id, workspace_id))
}

pub async fn authenticate(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<AuthenticatedSession, StatusCode> {
    let token = cookie_value(headers, SESSION_COOKIE).ok_or(StatusCode::UNAUTHORIZED)?;
    let now = now_unix();
    let row = sqlx::query(
        "SELECT workspace_id, session_id, user_id, csrf_hash, expires_at_unix
         FROM auth_session_index
         WHERE token_hash = $1 AND revoked_at_unix IS NULL AND expires_at_unix > $2",
    )
    .bind(sha256_hex(&token))
    .bind(now)
    .fetch_optional(state.db.pool())
    .await
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
    .ok_or(StatusCode::UNAUTHORIZED)?;

    let workspace_id = row.get::<Uuid, _>("workspace_id");
    let user_id = row.get::<Uuid, _>("user_id");
    let session_id = row.get::<Uuid, _>("session_id");
    let mut tx = state
        .db
        .pool()
        .begin()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    set_context(&mut tx, workspace_id, user_id)
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let session_row = sqlx::query(
        "SELECT authenticated_at_unix, expires_at_unix
         FROM auth_sessions
         WHERE workspace_id = $1 AND id = $2 AND user_id = $3 AND revoked_at_unix IS NULL",
    )
    .bind(workspace_id)
    .bind(session_id)
    .bind(user_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
    .ok_or(StatusCode::UNAUTHORIZED)?;
    tx.commit()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;

    Ok(AuthenticatedSession {
        workspace_id,
        session_id,
        user_id,
        csrf_hash: row.get::<Vec<u8>, _>("csrf_hash"),
        authenticated_at_unix: session_row.get("authenticated_at_unix"),
        expires_at_unix: session_row.get("expires_at_unix"),
    })
}

pub async fn session(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<SessionResponse>, StatusCode> {
    let auth = authenticate(&state, &headers).await?;
    let mut tx = state
        .db
        .pool()
        .begin()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    set_context(&mut tx, auth.workspace_id, auth.user_id)
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let row = sqlx::query(
        "SELECT users.display_name, workspaces.name, workspaces.slug
         FROM users, workspaces
         WHERE users.id = $1 AND workspaces.id = $2",
    )
    .bind(auth.user_id)
    .bind(auth.workspace_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| StatusCode::UNAUTHORIZED)?;
    tx.commit()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;

    Ok(Json(SessionResponse {
        user_id: auth.user_id,
        workspace_id: auth.workspace_id,
        display_name: row.get("display_name"),
        workspace_name: row.get("name"),
        workspace_slug: row.get("slug"),
        expires_at_unix: auth.expires_at_unix,
        reauthentication_required: !auth.allows_sensitive_action(now_unix()),
    }))
}

pub async fn logout(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let now = now_unix();
    let mut tx = match state.db.pool().begin().await {
        Ok(tx) => tx,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let index_update = sqlx::query(
        "UPDATE auth_session_index
         SET revoked_at_unix = $2
         WHERE token_hash = $1 AND revoked_at_unix IS NULL",
    )
    .bind(sha256_hex(
        &cookie_value(&headers, SESSION_COOKIE).unwrap_or_default(),
    ))
    .bind(now)
    .execute(&mut *tx)
    .await;
    if index_update.is_err()
        || set_context(&mut tx, auth.workspace_id, auth.user_id)
            .await
            .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let update = sqlx::query(
        "UPDATE auth_sessions
         SET revoked_at_unix = $4, revoke_reason = 'logout'
         WHERE workspace_id = $1 AND id = $2 AND user_id = $3",
    )
    .bind(auth.workspace_id)
    .bind(auth.session_id)
    .bind(auth.user_id)
    .bind(now)
    .execute(&mut *tx)
    .await;
    if update.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if insert_security_event(
        &mut tx,
        auth.workspace_id,
        auth.user_id,
        "logout",
        serde_json::json!({"session_id": auth.session_id}),
    )
    .await
    .is_err()
        || tx.commit().await.is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }

    let mut response = StatusCode::NO_CONTENT.into_response();
    response.headers_mut().insert(
        header::SET_COOKIE,
        expired_cookie_header(SESSION_COOKIE, "/", state.auth.secure_cookies, true),
    );
    response.headers_mut().append(
        header::SET_COOKIE,
        expired_cookie_header(CSRF_COOKIE, "/", state.auth.secure_cookies, false),
    );
    response
}

pub fn valid_csrf(headers: &HeaderMap, auth: &AuthenticatedSession) -> bool {
    let Some(cookie) = cookie_value(headers, CSRF_COOKIE) else {
        return false;
    };
    let Some(header) = headers
        .get("x-fio-csrf")
        .and_then(|value| value.to_str().ok())
    else {
        return false;
    };
    cookie == header && sha256_hex(&cookie) == auth.csrf_hash
}

pub fn valid_return_to(value: &str, web_origin: &str) -> bool {
    if value.contains('\0') {
        return false;
    }
    if value.starts_with('/') && !value.starts_with("//") {
        return true;
    }
    value == web_origin || value.starts_with(&format!("{web_origin}/"))
}

pub(crate) async fn set_context(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    user_id: Uuid,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "SELECT set_config('app.workspace_id', $1, true), set_config('app.user_id', $2, true)",
    )
    .bind(workspace_id.to_string())
    .bind(user_id.to_string())
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn insert_security_event(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    user_id: Uuid,
    event_type: &'static str,
    details: serde_json::Value,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO security_events (workspace_id, id, user_id, event_type, details)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(workspace_id)
    .bind(Uuid::new_v4())
    .bind(user_id)
    .bind(event_type)
    .bind(details)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

pub fn cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
    let cookies = headers.get(header::COOKIE)?.to_str().ok()?;
    cookies.split(';').map(str::trim).find_map(|part| {
        let (key, value) = part.split_once('=')?;
        (key == name).then(|| value.to_string())
    })
}

fn cookie_header(
    name: &str,
    value: &str,
    path: &str,
    max_age: i64,
    secure: bool,
    http_only: bool,
) -> HeaderValue {
    let mut cookie = format!("{name}={value}; Path={path}; Max-Age={max_age}; SameSite=Lax");
    if secure {
        cookie.push_str("; Secure");
    }
    if http_only {
        cookie.push_str("; HttpOnly");
    }
    HeaderValue::from_str(&cookie).expect("cookie hex válido")
}

fn expired_cookie_header(name: &str, path: &str, secure: bool, http_only: bool) -> HeaderValue {
    cookie_header(name, "", path, 0, secure, http_only)
}

pub(crate) fn random_hex(bytes: usize) -> String {
    let mut buffer = vec![0u8; bytes];
    rand::Rng::fill(&mut rand::rng(), &mut buffer[..]);
    hex::encode(buffer)
}

pub(crate) fn sha256_hex(value: &str) -> Vec<u8> {
    Sha256::digest(value.as_bytes()).to_vec()
}

pub(crate) fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::{AuthenticatedSession, REAUTHENTICATION_WINDOW_SECONDS, valid_return_to};
    use uuid::Uuid;

    #[test]
    fn retorno_local_valido_e_externo_rejeitado() {
        let origin = "http://127.0.0.1:4300";
        assert!(valid_return_to("/", origin));
        assert!(valid_return_to("/projetos", origin));
        assert!(valid_return_to("http://127.0.0.1:4300/projetos", origin));
        assert!(!valid_return_to("https://evil.example", origin));
        assert!(!valid_return_to("//evil.example", origin));
    }

    #[test]
    fn acao_sensivel_exige_autenticacao_recente() {
        let session = AuthenticatedSession {
            workspace_id: Uuid::new_v4(),
            session_id: Uuid::new_v4(),
            user_id: Uuid::new_v4(),
            csrf_hash: vec![],
            authenticated_at_unix: 1_000,
            expires_at_unix: 2_000,
        };
        assert!(session.allows_sensitive_action(1_000 + REAUTHENTICATION_WINDOW_SECONDS));
        assert!(!session.allows_sensitive_action(1_001 + REAUTHENTICATION_WINDOW_SECONDS));
    }
}
