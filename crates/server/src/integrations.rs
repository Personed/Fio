use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use fio_adapters::plan_entitlements::{
    active_project_limit, current_plan_access, scheduled_plan_change_caps,
};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use sqlx::Row;
use uuid::Uuid;

use crate::AppState;
use crate::auth::{
    authenticate, now_unix, random_hex, set_context, sha256_hex, valid_csrf, valid_return_to,
};

const SETUP_TTL_SECONDS: i64 = 10 * 60;
const REQUIRED_PERMISSIONS: [&str; 6] = [
    "metadata",
    "contents",
    "issues",
    "pull_requests",
    "checks",
    "deployments",
];

#[derive(Clone)]
pub struct GithubIntegrationConfig {
    pub app_slug: Option<String>,
    pub app_id: Option<String>,
    pub app_private_key: Option<String>,
    pub webhook_secret: Option<String>,
    pub test_mode: bool,
    pub web_origin: String,
    pub api_base: String,
}

impl GithubIntegrationConfig {
    pub fn from_env() -> Self {
        Self {
            app_slug: std::env::var("GITHUB_APP_SLUG").ok(),
            app_id: std::env::var("GITHUB_APP_ID").ok(),
            app_private_key: std::env::var("GITHUB_APP_PRIVATE_KEY").ok(),
            webhook_secret: std::env::var("GITHUB_WEBHOOK_SECRET").ok(),
            test_mode: std::env::var("FIO_GITHUB_TEST_MODE")
                .map(|value| value == "true")
                .unwrap_or_else(|_| {
                    std::env::var("FIO_AUTH_TEST_MODE")
                        .map(|value| value == "true")
                        .unwrap_or(false)
                }),
            web_origin: std::env::var("FIO_WEB_ORIGIN")
                .unwrap_or_else(|_| "http://127.0.0.1:4300".into()),
            api_base: std::env::var("GITHUB_API_BASE")
                .unwrap_or_else(|_| "https://api.github.com".into()),
        }
    }

    #[cfg(test)]
    pub fn test() -> Self {
        Self {
            app_slug: Some("fio-test-app".into()),
            app_id: Some("123".into()),
            app_private_key: None,
            webhook_secret: Some("test-webhook-secret".into()),
            test_mode: true,
            web_origin: "http://127.0.0.1:4300".into(),
            api_base: "https://api.github.com".into(),
        }
    }
}

#[derive(Debug)]
pub(crate) enum ProviderError {
    Unavailable,
    Revoked,
    InvalidResponse,
}

#[derive(Debug, Clone)]
struct InstallationGrant {
    external_id: String,
    account_login: String,
    permissions: serde_json::Value,
    repositories: Vec<RepositoryGrant>,
}

#[derive(Debug, Clone)]
struct RepositoryGrant {
    external_id: String,
    owner_login: String,
    name: String,
    full_name: String,
    default_branch: String,
    permissions: serde_json::Value,
    metadata: serde_json::Value,
}

fn github_app_jwt(config: &GithubIntegrationConfig) -> Result<String, ProviderError> {
    let (Some(app_id), Some(private_key)) = (&config.app_id, &config.app_private_key) else {
        return Err(ProviderError::Unavailable);
    };
    let now = now_unix();
    let claims = serde_json::json!({
        "iat": now - 30,
        "exp": now + 9 * 60,
        "iss": app_id,
    });
    let key = jsonwebtoken::EncodingKey::from_rsa_pem(private_key.as_bytes())
        .map_err(|_| ProviderError::Unavailable)?;
    jsonwebtoken::encode(
        &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::RS256),
        &claims,
        &key,
    )
    .map_err(|_| ProviderError::Unavailable)
}

async fn create_installation_access_token_with_permissions(
    config: &GithubIntegrationConfig,
    installation_external_id: &str,
    permissions: serde_json::Value,
) -> Result<String, ProviderError> {
    let bearer = if config.test_mode {
        "fio-github-test-mode-app".to_string()
    } else {
        github_app_jwt(config)?
    };
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|_| ProviderError::Unavailable)?;
    let token = client
        .post(format!(
            "{}/app/installations/{installation_external_id}/access_tokens",
            config.api_base
        ))
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .header(reqwest::header::USER_AGENT, "fio-installation")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .bearer_auth(bearer)
        .json(&serde_json::json!({"permissions": permissions}))
        .send()
        .await
        .map_err(|_| ProviderError::Unavailable)?;
    if token.status() == reqwest::StatusCode::NOT_FOUND
        || token.status() == reqwest::StatusCode::GONE
    {
        return Err(ProviderError::Revoked);
    }
    let token = token
        .error_for_status()
        .map_err(|_| ProviderError::InvalidResponse)?
        .json::<InstallationTokenResponse>()
        .await
        .map_err(|_| ProviderError::InvalidResponse)?;
    Ok(token.token)
}

pub(crate) async fn create_installation_access_token(
    config: &GithubIntegrationConfig,
    installation_external_id: &str,
) -> Result<String, ProviderError> {
    create_installation_access_token_with_permissions(
        config,
        installation_external_id,
        requested_permissions(),
    )
    .await
}

pub(crate) async fn create_repository_archive_access_token(
    config: &GithubIntegrationConfig,
    installation_external_id: &str,
) -> Result<String, ProviderError> {
    create_installation_access_token_with_permissions(
        config,
        installation_external_id,
        serde_json::json!({"contents": "read"}),
    )
    .await
}

async fn fetch_installation_grant(
    config: &GithubIntegrationConfig,
    installation_external_id: &str,
) -> Result<InstallationGrant, ProviderError> {
    if config.test_mode {
        return test_installation_grant(installation_external_id);
    }

    let jwt = github_app_jwt(config)?;
    let client = reqwest::Client::new();
    let installation_token =
        create_installation_access_token(config, installation_external_id).await?;

    let installation = client
        .get(format!(
            "{}/app/installations/{installation_external_id}",
            config.api_base
        ))
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .header(reqwest::header::USER_AGENT, "fio-installation")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .bearer_auth(&jwt)
        .send()
        .await
        .map_err(|_| ProviderError::Unavailable)?;
    if installation.status() == reqwest::StatusCode::NOT_FOUND
        || installation.status() == reqwest::StatusCode::GONE
    {
        return Err(ProviderError::Revoked);
    }
    let installation = installation
        .error_for_status()
        .map_err(|_| ProviderError::InvalidResponse)?
        .json::<GithubInstallationResponse>()
        .await
        .map_err(|_| ProviderError::InvalidResponse)?;

    let mut repositories = Vec::new();
    for page in 1..=5 {
        let repositories_response = client
            .get(format!(
                "{}/installation/repositories?per_page=100&page={page}",
                config.api_base
            ))
            .header(reqwest::header::ACCEPT, "application/vnd.github+json")
            .header(reqwest::header::USER_AGENT, "fio-installation")
            .header("X-GitHub-Api-Version", "2022-11-28")
            .bearer_auth(&installation_token)
            .send()
            .await
            .map_err(|_| ProviderError::Unavailable)?;
        if repositories_response.status() == reqwest::StatusCode::NOT_FOUND
            || repositories_response.status() == reqwest::StatusCode::GONE
        {
            return Err(ProviderError::Revoked);
        }
        let page_repositories = repositories_response
            .error_for_status()
            .map_err(|_| ProviderError::InvalidResponse)?
            .json::<GithubRepositoriesResponse>()
            .await
            .map_err(|_| ProviderError::InvalidResponse)?
            .repositories;
        let page_len = page_repositories.len();
        repositories.extend(page_repositories.into_iter().map(repository_grant));
        if page_len < 100 {
            break;
        }
    }

    Ok(InstallationGrant {
        external_id: installation_external_id.to_string(),
        account_login: installation.account.login,
        permissions: installation.permissions,
        repositories,
    })
}

fn requested_permissions() -> serde_json::Value {
    serde_json::json!({
        "metadata": "read",
        "contents": "read",
        "issues": "read",
        "pull_requests": "read",
        "checks": "read",
        "deployments": "read"
    })
}

fn test_installation_grant(external_id: &str) -> Result<InstallationGrant, ProviderError> {
    match external_id {
        "987001" => Ok(InstallationGrant {
            external_id: external_id.into(),
            account_login: "octo-org".into(),
            permissions: requested_permissions(),
            repositories: vec![RepositoryGrant {
                external_id: "11".into(),
                owner_login: "octo-org".into(),
                name: "alpha".into(),
                full_name: "octo-org/alpha".into(),
                default_branch: "main".into(),
                permissions: requested_permissions(),
                metadata: serde_json::json!({"private": false, "test_catalog": ["octo-org/alpha", "octo-org/beta"]}),
            }],
        }),
        "987002" => Ok(InstallationGrant {
            external_id: external_id.into(),
            account_login: "octo-org".into(),
            permissions: requested_permissions(),
            repositories: vec![
                RepositoryGrant {
                    external_id: "21".into(),
                    owner_login: "octo-org".into(),
                    name: "alpha".into(),
                    full_name: "octo-org/alpha".into(),
                    default_branch: "main".into(),
                    permissions: requested_permissions(),
                    metadata: serde_json::json!({"private": false, "test_catalog": "plan-projects"}),
                },
                RepositoryGrant {
                    external_id: "22".into(),
                    owner_login: "octo-org".into(),
                    name: "beta".into(),
                    full_name: "octo-org/beta".into(),
                    default_branch: "main".into(),
                    permissions: requested_permissions(),
                    metadata: serde_json::json!({"private": false, "test_catalog": "plan-projects"}),
                },
            ],
        }),
        "987003" => Ok(InstallationGrant {
            external_id: external_id.into(),
            account_login: "octo-org".into(),
            permissions: requested_permissions(),
            repositories: vec![RepositoryGrant {
                external_id: "31".into(),
                owner_login: "octo-org".into(),
                name: "gamma".into(),
                full_name: "octo-org/gamma".into(),
                default_branch: "main".into(),
                permissions: requested_permissions(),
                metadata: serde_json::json!({"private": false, "test_catalog": "expired-plan-projects"}),
            }],
        }),
        "987004" => Ok(InstallationGrant {
            external_id: external_id.into(),
            account_login: "octo-org".into(),
            permissions: requested_permissions(),
            repositories: vec![RepositoryGrant {
                external_id: "41".into(),
                owner_login: "octo-org".into(),
                name: "delta".into(),
                full_name: "octo-org/delta".into(),
                default_branch: "main".into(),
                permissions: requested_permissions(),
                metadata: serde_json::json!({"private": false, "test_catalog": "integration-race"}),
            }],
        }),
        "test-installation-empty" => Ok(InstallationGrant {
            external_id: external_id.into(),
            account_login: "octo-org".into(),
            permissions: serde_json::json!({"metadata":"read"}),
            repositories: vec![],
        }),
        "test-installation-revoked" => Err(ProviderError::Revoked),
        _ => Err(ProviderError::InvalidResponse),
    }
}

#[derive(Deserialize)]
struct InstallationTokenResponse {
    token: String,
}

#[derive(Deserialize)]
struct GithubInstallationResponse {
    account: GithubAccountResponse,
    permissions: serde_json::Value,
}

#[derive(Deserialize)]
struct GithubAccountResponse {
    login: String,
}

#[derive(Deserialize)]
struct GithubRepositoriesResponse {
    repositories: Vec<GithubRepositoryResponse>,
}

#[derive(Deserialize)]
struct GithubRepositoryResponse {
    id: u64,
    name: String,
    full_name: String,
    default_branch: Option<String>,
    owner: GithubAccountResponse,
    private: bool,
    permissions: Option<serde_json::Value>,
}

fn repository_grant(repository: GithubRepositoryResponse) -> RepositoryGrant {
    RepositoryGrant {
        external_id: repository.id.to_string(),
        owner_login: repository.owner.login,
        name: repository.name,
        full_name: repository.full_name,
        default_branch: repository
            .default_branch
            .filter(|branch| !branch.trim().is_empty())
            .unwrap_or_else(|| "main".into()),
        permissions: repository
            .permissions
            .unwrap_or_else(|| serde_json::json!({})),
        metadata: serde_json::json!({"private": repository.private}),
    }
}

#[derive(Debug, Deserialize)]
pub struct StartInstallParams {
    return_to: Option<String>,
    test_installation_id: Option<String>,
}

pub async fn start_install(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(params): Query<StartInstallParams>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    let Some(slug) = state.integrations.app_slug.clone() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            "GitHub App não configurada",
        )
            .into_response();
    };
    let return_to = params
        .return_to
        .as_deref()
        .filter(|value| valid_return_to(value, &state.integrations.web_origin))
        .unwrap_or("/")
        .to_string();
    let nonce = random_hex(32);
    let now = now_unix();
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
        "INSERT INTO installation_setup_states (workspace_id, id, installer_user_id, nonce_hash, return_to, expires_at_unix)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(auth.workspace_id)
    .bind(Uuid::new_v4())
    .bind(auth.user_id)
    .bind(sha256_hex(&nonce))
    .bind(return_to)
    .bind(now + SETUP_TTL_SECONDS)
    .execute(&mut *tx)
    .await;
    if let Err(error) = inserted {
        tracing::warn!(%error, "falha ao registrar estado de instalação GitHub");
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if let Err(error) = tx.commit().await {
        tracing::warn!(%error, "falha ao confirmar estado de instalação GitHub");
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }

    if state.integrations.test_mode {
        let installation_id = params.test_installation_id.as_deref().unwrap_or("987001");
        return Redirect::to(&format!(
            "/v1/integrations/github/callback?state={nonce}&installation_id={installation_id}"
        ))
        .into_response();
    }

    let mut url =
        match reqwest::Url::parse(&format!("https://github.com/apps/{slug}/installations/new")) {
            Ok(url) => url,
            Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        };
    url.query_pairs_mut().append_pair("state", &nonce);
    Redirect::to(url.as_str()).into_response()
}

#[derive(Debug, Deserialize)]
pub struct InstallCallbackParams {
    state: Option<String>,
    installation_id: Option<String>,
    setup_action: Option<String>,
}

pub async fn callback_install(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(params): Query<InstallCallbackParams>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    let (Some(nonce), Some(installation_external_id)) = (params.state, params.installation_id)
    else {
        return (StatusCode::BAD_REQUEST, "retorno de instalação incompleto").into_response();
    };
    if params.setup_action.as_deref() == Some("update") {
        return (StatusCode::BAD_REQUEST, "atualização não cria novo vínculo").into_response();
    }
    let now = now_unix();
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
    let consumed = sqlx::query(
        "UPDATE installation_setup_states
         SET consumed_at_unix = $4
         WHERE workspace_id = $1 AND installer_user_id = $2 AND nonce_hash = $3
           AND consumed_at_unix IS NULL AND expires_at_unix >= $4
         RETURNING return_to",
    )
    .bind(auth.workspace_id)
    .bind(auth.user_id)
    .bind(sha256_hex(&nonce))
    .bind(now)
    .fetch_optional(&mut *tx)
    .await;
    let return_to = match consumed {
        Ok(Some(row)) => row.get::<String, _>("return_to"),
        Ok(None) => {
            return (StatusCode::UNAUTHORIZED, "estado expirado ou já utilizado").into_response();
        }
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }

    let grant = match fetch_installation_grant(&state.integrations, &installation_external_id).await
    {
        Ok(grant) => grant,
        Err(ProviderError::Unavailable) => {
            return (StatusCode::SERVICE_UNAVAILABLE, "GitHub App indisponível").into_response();
        }
        Err(ProviderError::Revoked) => {
            return (StatusCode::CONFLICT, "instalação revogada ou removida").into_response();
        }
        Err(ProviderError::InvalidResponse) => {
            return (StatusCode::BAD_GATEWAY, "resposta de instalação inválida").into_response();
        }
    };

    match persist_installation_grant(&state, auth.workspace_id, auth.user_id, &grant).await {
        Ok(_) => Redirect::to(&return_to).into_response(),
        Err(error) => {
            tracing::warn!(%error, "falha ao persistir instalação GitHub");
            StatusCode::SERVICE_UNAVAILABLE.into_response()
        }
    }
}

async fn persist_installation_grant(
    state: &AppState,
    workspace_id: Uuid,
    user_id: Uuid,
    grant: &InstallationGrant,
) -> Result<Uuid, sqlx::Error> {
    let installation_id = Uuid::new_v4();
    let mut tx = state.db.pool().begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1))")
        .bind(format!("github-installation:{}", grant.external_id))
        .execute(&mut *tx)
        .await?;
    set_context(&mut tx, workspace_id, user_id).await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1), hashtext('integration-plan'))")
        .bind(workspace_id.to_string())
        .execute(&mut *tx)
        .await?;
    let existing = sqlx::query(
        "SELECT workspace_id, installation_id FROM installation_provider_index WHERE provider = 'github' AND external_id = $1",
    )
    .bind(&grant.external_id)
    .fetch_optional(&mut *tx)
    .await?;
    let installation_id = if let Some(row) = existing {
        let existing_workspace = row.get::<Uuid, _>("workspace_id");
        if existing_workspace != workspace_id {
            return Err(sqlx::Error::RowNotFound);
        }
        let id = row.get::<Uuid, _>("installation_id");
        sqlx::query(
            "UPDATE installations
             SET account_login = $3, permissions = $4, updated_at = now()
             WHERE workspace_id = $1 AND id = $2",
        )
        .bind(workspace_id)
        .bind(id)
        .bind(&grant.account_login)
        .bind(&grant.permissions)
        .execute(&mut *tx)
        .await?;
        id
    } else {
        let integration_limit = integration_plan_limit(&mut tx, workspace_id).await?;
        let included_integrations = sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM installations
             WHERE workspace_id = $1 AND status = 'active' AND plan_state = 'included'",
        )
        .bind(workspace_id)
        .fetch_one(&mut *tx)
        .await?;
        let plan_state = if included_integrations < i64::from(integration_limit) {
            "included"
        } else {
            "plan_limited"
        };
        sqlx::query(
            "INSERT INTO installations (workspace_id, id, provider, external_id, status, account_login, permissions, plan_state)
             VALUES ($1, $2, 'github', $3, 'active', $4, $5, $6)",
        )
        .bind(workspace_id)
        .bind(installation_id)
        .bind(&grant.external_id)
        .bind(&grant.account_login)
        .bind(&grant.permissions)
        .bind(plan_state)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO installation_provider_index (provider, external_id, workspace_id, installation_id)
             VALUES ('github', $1, $2, $3)",
        )
        .bind(&grant.external_id)
        .bind(workspace_id)
        .bind(installation_id)
        .execute(&mut *tx)
        .await?;
        installation_id
    };
    let _ =
        upsert_repositories(&mut tx, workspace_id, installation_id, &grant.repositories).await?;
    tx.commit().await?;
    Ok(installation_id)
}

async fn upsert_repositories(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    installation_id: Uuid,
    repositories: &[RepositoryGrant],
) -> Result<i64, sqlx::Error> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1), hashtext('project-plan'))")
        .bind(workspace_id.to_string())
        .execute(&mut **tx)
        .await?;
    let project_limit = active_project_limit(tx, workspace_id).await?;
    let installation_plan_state = sqlx::query_scalar::<_, String>(
        "SELECT plan_state FROM installations WHERE workspace_id = $1 AND id = $2",
    )
    .bind(workspace_id)
    .bind(installation_id)
    .fetch_one(&mut **tx)
    .await?;
    let mut included_count = sqlx::query_scalar::<_, i64>(
        "SELECT count(*) FROM projects
         WHERE workspace_id = $1 AND status = 'active' AND plan_state = 'included'",
    )
    .bind(workspace_id)
    .fetch_one(&mut **tx)
    .await?;
    let existing_rows = sqlx::query(
        "SELECT external_id FROM installation_repositories
         WHERE workspace_id = $1 AND installation_id = $2 AND access_state <> 'removed'",
    )
    .bind(workspace_id)
    .bind(installation_id)
    .fetch_all(&mut **tx)
    .await?;
    for row in existing_rows {
        let external_id = row.get::<String, _>("external_id");
        if !repositories
            .iter()
            .any(|repository| repository.external_id == external_id)
        {
            sqlx::query(
                "UPDATE installation_repositories SET access_state = 'removed', updated_at = now()
                 WHERE workspace_id = $1 AND installation_id = $2 AND external_id = $3",
            )
            .bind(workspace_id)
            .bind(installation_id)
            .bind(&external_id)
            .execute(&mut **tx)
            .await?;
        }
    }

    for repository in repositories {
        sqlx::query(
            "INSERT INTO installation_repositories
             (workspace_id, installation_id, external_id, owner_login, name, full_name, default_branch, access_state, permissions, metadata)
             VALUES ($1, $2, $3, $4, $5, $6, $7, 'active', $8, $9)
             ON CONFLICT (workspace_id, installation_id, external_id) DO UPDATE SET
               owner_login = EXCLUDED.owner_login,
               name = EXCLUDED.name,
               full_name = EXCLUDED.full_name,
               default_branch = EXCLUDED.default_branch,
               access_state = 'active',
               permissions = EXCLUDED.permissions,
               metadata = EXCLUDED.metadata,
               updated_at = now()",
        )
        .bind(workspace_id)
        .bind(installation_id)
        .bind(&repository.external_id)
        .bind(&repository.owner_login)
        .bind(&repository.name)
        .bind(&repository.full_name)
        .bind(&repository.default_branch)
        .bind(&repository.permissions)
        .bind(&repository.metadata)
        .execute(&mut **tx)
        .await?;

        let project = sqlx::query_scalar::<_, Uuid>(
            "SELECT id FROM projects
             WHERE workspace_id = $1 AND installation_id = $2 AND external_id = $3 AND status = 'active'",
        )
        .bind(workspace_id)
        .bind(installation_id)
        .bind(&repository.external_id)
        .fetch_optional(&mut **tx)
        .await?;
        if let Some(project_id) = project {
            sqlx::query(
                "UPDATE projects
                 SET name = $4, default_branch = $5, updated_at = now()
                 WHERE workspace_id = $1 AND installation_id = $2 AND id = $3",
            )
            .bind(workspace_id)
            .bind(installation_id)
            .bind(project_id)
            .bind(&repository.full_name)
            .bind(&repository.default_branch)
            .execute(&mut **tx)
            .await?;
            continue;
        }

        let plan_state =
            if installation_plan_state == "included" && included_count < i64::from(project_limit) {
                included_count += 1;
                "included"
            } else {
                "plan_limited"
            };
        sqlx::query(
            "INSERT INTO projects (workspace_id, id, installation_id, external_id, name, default_branch, sync_state, status, plan_state)
             VALUES ($1, $2, $3, $4, $5, $6, 'pending', 'active', $7)",
        )
        .bind(workspace_id)
        .bind(Uuid::new_v4())
        .bind(installation_id)
        .bind(&repository.external_id)
        .bind(&repository.full_name)
        .bind(&repository.default_branch)
        .bind(plan_state)
        .execute(&mut **tx)
        .await?;
    }
    sqlx::query_scalar::<_, i64>(
        "SELECT count(*) FROM projects
         WHERE workspace_id = $1 AND installation_id = $2 AND status = 'active' AND plan_state = 'plan_limited'",
    )
    .bind(workspace_id)
    .bind(installation_id)
    .fetch_one(&mut **tx)
    .await
}

#[derive(Debug, Deserialize)]
pub struct IntegrationPlanSelectionRequest {
    pub include: bool,
    pub idempotency_key: String,
    #[serde(default)]
    pub reason: String,
}

async fn integration_plan_limit(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
) -> Result<i32, sqlx::Error> {
    if let Some(plan) = current_plan_access(tx, workspace_id).await? {
        if matches!(plan.access_state.as_str(), "trialing" | "active") {
            let scheduled_cap = scheduled_plan_change_caps(tx, workspace_id)
                .await?
                .map(|(_, integrations)| integrations);
            return Ok(scheduled_cap
                .map(|cap| plan.integration_units.min(cap))
                .unwrap_or(plan.integration_units));
        }
        return Ok(0);
    }
    let had_period = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM usage_periods WHERE workspace_id = $1)",
    )
    .bind(workspace_id)
    .fetch_one(&mut **tx)
    .await?;
    if had_period {
        return Ok(0);
    }
    sqlx::query_scalar::<_, i32>(
        "SELECT integration_units FROM plan_catalog_versions
         WHERE plan_key = 'trial' AND lifecycle_status = 'active'
         ORDER BY version DESC LIMIT 1",
    )
    .fetch_optional(&mut **tx)
    .await
    .map(|value| value.unwrap_or(0))
}

pub async fn select_integration_plan(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(installation_id): Path<Uuid>,
    Json(request): Json<IntegrationPlanSelectionRequest>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let key = request.idempotency_key.trim();
    if key.is_empty() || key.len() > 120 || request.reason.len() > 500 {
        return (StatusCode::BAD_REQUEST, "escolha de integração inválida").into_response();
    }
    let action = if request.include {
        "include"
    } else {
        "exclude"
    };
    let target = if request.include {
        "included"
    } else {
        "plan_limited"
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
    if sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1), hashtext('integration-plan'))")
        .bind(auth.workspace_id.to_string())
        .execute(&mut *tx)
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let existing = sqlx::query(
        "SELECT installation_id, action FROM integration_plan_selection_events WHERE workspace_id=$1 AND idempotency_key=$2",
    )
    .bind(auth.workspace_id)
    .bind(key)
    .fetch_optional(&mut *tx)
    .await;
    let existing = match existing {
        Ok(existing) => existing,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if let Some(row) = existing {
        if row.get::<Uuid, _>("installation_id") != installation_id
            || row.get::<String, _>("action") != action
        {
            return (StatusCode::CONFLICT, "idempotency_key_conflict").into_response();
        }
        let state = sqlx::query_scalar::<_, String>(
            "SELECT plan_state FROM installations WHERE workspace_id=$1 AND id=$2",
        )
        .bind(auth.workspace_id)
        .bind(installation_id)
        .fetch_one(&mut *tx)
        .await;
        let state = match state {
            Ok(state) => state,
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
        if tx.commit().await.is_err() {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        return Json(serde_json::json!({"schema":"fio-integration-plan-selection-v1","installation_id":installation_id,"plan_state":state,"idempotent_replay":true})).into_response();
    }
    let row = sqlx::query(
        "SELECT status, plan_state FROM installations WHERE workspace_id=$1 AND id=$2 FOR UPDATE",
    )
    .bind(auth.workspace_id)
    .bind(installation_id)
    .fetch_optional(&mut *tx)
    .await;
    let row = match row {
        Ok(row) => row,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let Some(row) = row else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if row.get::<String, _>("status") != "active" {
        return (StatusCode::CONFLICT, "integration_not_active").into_response();
    }
    let from = row.get::<String, _>("plan_state");
    let mut limit = 0;
    let mut included_count = 0_i64;
    if request.include && from != "included" {
        limit = match integration_plan_limit(&mut tx, auth.workspace_id).await {
            Ok(value) => value,
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
        included_count = match sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM installations WHERE workspace_id=$1 AND status='active' AND plan_state='included'",
        )
        .bind(auth.workspace_id)
        .fetch_one(&mut *tx)
        .await
        {
            Ok(count) => count,
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
        if included_count >= i64::from(limit) {
            return (
                StatusCode::CONFLICT,
                Json(serde_json::json!({"error":"integration_plan_capacity","integration_limit":limit,"included_integrations":included_count})),
            )
                .into_response();
        }
    }
    if from != target
        && sqlx::query("UPDATE installations SET plan_state=$3, updated_at=now() WHERE workspace_id=$1 AND id=$2")
            .bind(auth.workspace_id)
            .bind(installation_id)
            .bind(target)
            .execute(&mut *tx)
            .await
            .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if !request.include
        && sqlx::query(
            "UPDATE projects SET plan_state='plan_limited', updated_at=now()
             WHERE workspace_id=$1 AND installation_id=$2 AND plan_state='included'",
        )
        .bind(auth.workspace_id)
        .bind(installation_id)
        .execute(&mut *tx)
        .await
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if sqlx::query(
        "INSERT INTO integration_plan_selection_events
         (workspace_id,id,installation_id,idempotency_key,action,from_state,to_state,reason,actor_user_id)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)",
    )
    .bind(auth.workspace_id)
    .bind(Uuid::new_v4())
    .bind(installation_id)
    .bind(key)
    .bind(action)
    .bind(&from)
    .bind(target)
    .bind(&request.reason)
    .bind(auth.user_id)
    .execute(&mut *tx)
    .await
    .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if tx.commit().await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    Json(serde_json::json!({"schema":"fio-integration-plan-selection-v1","installation_id":installation_id,"plan_state":target,"integration_limit":limit,"included_integrations":included_count,"idempotent_replay":false})).into_response()
}

#[derive(Debug, Serialize)]
pub struct InstallationSummary {
    pub id: Uuid,
    pub external_id: String,
    pub account_login: Option<String>,
    pub access_state: String,
    pub plan_state: String,
    pub permissions: serde_json::Value,
    pub missing_permissions: Vec<&'static str>,
    pub repositories: usize,
}

pub async fn list_installations(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<InstallationSummary>>, StatusCode> {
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
    let rows = sqlx::query(
        "SELECT i.id, i.external_id, i.account_login, i.access_state, i.plan_state, i.permissions,
                count(r.external_id)::int AS repositories
         FROM installations i
         LEFT JOIN installation_repositories r
           ON r.workspace_id = i.workspace_id AND r.installation_id = i.id AND r.access_state = 'active'
         WHERE i.provider = 'github'
         GROUP BY i.workspace_id, i.id, i.external_id, i.account_login, i.access_state, i.permissions
         ORDER BY i.created_at",
    )
    .fetch_all(&mut *tx)
    .await
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    tx.commit()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    Ok(Json(
        rows.into_iter()
            .map(|row| {
                let permissions = row.get::<serde_json::Value, _>("permissions");
                InstallationSummary {
                    id: row.get("id"),
                    external_id: row.get("external_id"),
                    account_login: row.get("account_login"),
                    access_state: row.get("access_state"),
                    plan_state: row.get("plan_state"),
                    missing_permissions: missing_permissions(&permissions),
                    permissions,
                    repositories: row.get::<i32, _>("repositories") as usize,
                }
            })
            .collect(),
    ))
}

fn missing_permissions(permissions: &serde_json::Value) -> Vec<&'static str> {
    REQUIRED_PERMISSIONS
        .into_iter()
        .filter(|permission| permissions.get(*permission).and_then(|v| v.as_str()) != Some("read"))
        .collect()
}

#[derive(Debug, Serialize)]
pub struct InstallationRepositoryResponse {
    pub installation_id: Uuid,
    pub external_id: String,
    pub owner_login: String,
    pub name: String,
    pub full_name: String,
    pub default_branch: String,
    pub access_state: String,
    pub plan_state: String,
    pub permissions: serde_json::Value,
    pub missing_permissions: Vec<&'static str>,
}

pub async fn list_repositories(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(installation_id): Path<Uuid>,
) -> Result<Json<Vec<InstallationRepositoryResponse>>, StatusCode> {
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
    let installation_exists = sqlx::query(
        "SELECT 1 AS found FROM installations WHERE workspace_id = $1 AND id = $2 AND provider = 'github'",
    )
    .bind(auth.workspace_id)
    .bind(installation_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    if installation_exists.is_none() {
        return Err(StatusCode::NOT_FOUND);
    }
    let rows = sqlx::query(
        "SELECT r.external_id, r.owner_login, r.name, r.full_name, r.default_branch, r.access_state,
                r.permissions, COALESCE(p.plan_state, 'included') AS plan_state
         FROM installation_repositories r
         LEFT JOIN projects p
           ON p.workspace_id = r.workspace_id
          AND p.installation_id = r.installation_id
          AND p.external_id = r.external_id
          AND p.status = 'active'
         WHERE r.workspace_id = $1 AND r.installation_id = $2
         ORDER BY r.full_name",
    )
    .bind(auth.workspace_id)
    .bind(installation_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    tx.commit()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    Ok(Json(
        rows.into_iter()
            .map(|row| {
                let permissions = row.get::<serde_json::Value, _>("permissions");
                InstallationRepositoryResponse {
                    installation_id,
                    external_id: row.get("external_id"),
                    owner_login: row.get("owner_login"),
                    name: row.get("name"),
                    full_name: row.get("full_name"),
                    default_branch: row.get("default_branch"),
                    access_state: row.get("access_state"),
                    plan_state: row.get("plan_state"),
                    missing_permissions: missing_permissions(&permissions),
                    permissions,
                }
            })
            .collect(),
    ))
}

#[derive(Debug, Serialize)]
pub struct SyncResponse {
    pub installation_id: Uuid,
    pub synchronized_repositories: usize,
    pub plan_limited_repositories: usize,
    pub access_state: String,
}

async fn count_plan_limited_projects(
    state: &AppState,
    workspace_id: Uuid,
    user_id: Uuid,
    installation_id: Uuid,
) -> Result<i64, sqlx::Error> {
    let mut tx = state.db.pool().begin().await?;
    set_context(&mut tx, workspace_id, user_id).await?;
    let count = sqlx::query_scalar::<_, i64>(
        "SELECT count(*) FROM projects
         WHERE workspace_id = $1 AND installation_id = $2 AND status = 'active' AND plan_state = 'plan_limited'",
    )
    .bind(workspace_id)
    .bind(installation_id)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(count)
}

pub async fn sync_installation(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(installation_id): Path<Uuid>,
) -> Response {
    let auth = match authenticate(&state, &headers).await {
        Ok(auth) => auth,
        Err(status) => return status.into_response(),
    };
    if !valid_csrf(&headers, &auth) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let installation =
        match load_installation(&state, auth.workspace_id, auth.user_id, installation_id).await {
            Ok(Some(installation)) => installation,
            Ok(None) => return StatusCode::NOT_FOUND.into_response(),
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
    if installation.access_state != "active" {
        return (
            StatusCode::CONFLICT,
            format!("instalação {}", installation.access_state),
        )
            .into_response();
    }
    match reconciliation_slot(&state, auth.workspace_id, installation_id).await {
        Ok(true) => {}
        Ok(false) => {
            return (
                StatusCode::TOO_MANY_REQUESTS,
                "limite de reconciliação atingido; aguarde o recuo",
            )
                .into_response();
        }
        Err(error) => {
            tracing::warn!(%error, "falha ao reservar reconciliação GitHub");
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
    }
    let grant = match fetch_installation_grant(&state.integrations, &installation.external_id).await
    {
        Ok(grant) => grant,
        Err(ProviderError::Revoked) => {
            let _ = mark_installation_access(
                &state,
                auth.workspace_id,
                installation_id,
                "revoked",
                Some("revogada ou removida no provedor"),
            )
            .await;
            return (StatusCode::CONFLICT, "instalação revogada").into_response();
        }
        Err(ProviderError::Unavailable) => {
            return (StatusCode::SERVICE_UNAVAILABLE, "GitHub indisponível").into_response();
        }
        Err(ProviderError::InvalidResponse) => {
            return (StatusCode::BAD_GATEWAY, "resposta do GitHub inválida").into_response();
        }
    };
    match persist_installation_grant(&state, auth.workspace_id, auth.user_id, &grant).await {
        Ok(_) => {
            let _ = record_reconciliation_success(&state, auth.workspace_id, installation_id).await;
            let plan_limited_repositories = match count_plan_limited_projects(
                &state,
                auth.workspace_id,
                auth.user_id,
                installation_id,
            )
            .await
            {
                Ok(count) => count as usize,
                Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
            };
            Json(SyncResponse {
                installation_id,
                synchronized_repositories: grant.repositories.len(),
                plan_limited_repositories,
                access_state: "active".into(),
            })
            .into_response()
        }
        Err(_) => StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
}

struct StoredInstallation {
    external_id: String,
    access_state: String,
}

async fn load_installation(
    state: &AppState,
    workspace_id: Uuid,
    user_id: Uuid,
    installation_id: Uuid,
) -> Result<Option<StoredInstallation>, sqlx::Error> {
    let mut tx = state.db.pool().begin().await?;
    set_context(&mut tx, workspace_id, user_id).await?;
    let row = sqlx::query(
        "SELECT external_id, access_state FROM installations
         WHERE workspace_id = $1 AND id = $2 AND provider = 'github'",
    )
    .bind(workspace_id)
    .bind(installation_id)
    .fetch_optional(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(row.map(|row| StoredInstallation {
        external_id: row.get("external_id"),
        access_state: row.get("access_state"),
    }))
}

async fn mark_installation_access(
    state: &AppState,
    workspace_id: Uuid,
    installation_id: Uuid,
    access_state: &str,
    reason: Option<&str>,
) -> Result<(), sqlx::Error> {
    let mut tx = state.db.pool().begin().await?;
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace_id.to_string())
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE installations SET access_state = $3, access_state_reason = $4, updated_at = now(),
         status = CASE WHEN $3 = 'revoked' THEN 'removed' WHEN $3 = 'suspended' THEN 'suspended' ELSE 'active' END
         WHERE workspace_id = $1 AND id = $2",
    )
    .bind(workspace_id)
    .bind(installation_id)
    .bind(access_state)
    .bind(reason)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE goals SET state = 'paused', updated_at = now()
         WHERE workspace_id = $1 AND state IN ('ready', 'running', 'waiting_event', 'waiting_decision', 'verifying')
           AND EXISTS (
             SELECT 1
             FROM goal_projects gp
             JOIN projects p
               ON p.workspace_id = gp.workspace_id AND p.id = gp.project_id
             WHERE gp.workspace_id = goals.workspace_id
               AND gp.goal_id = goals.id
               AND p.installation_id = $2
           )",
    )
    .bind(workspace_id)
    .bind(installation_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await
}

async fn reconciliation_slot(
    state: &AppState,
    workspace_id: Uuid,
    installation_id: Uuid,
) -> Result<bool, sqlx::Error> {
    const MAX_CALLS_PER_MINUTE: i32 = 5;
    let now = now_unix();
    let mut tx = state.db.pool().begin().await?;
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace_id.to_string())
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO integration_cursors
         (workspace_id, installation_id, resource, cursor, page, calls_in_window, window_started_at_unix)
         VALUES ($1, $2, 'repositories', '', 1, 0, $3)
         ON CONFLICT (workspace_id, installation_id, resource) DO NOTHING",
    )
    .bind(workspace_id)
    .bind(installation_id)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    let row = sqlx::query(
        "SELECT calls_in_window, window_started_at_unix, backoff_until_unix
         FROM integration_cursors
         WHERE workspace_id = $1 AND installation_id = $2 AND resource = 'repositories'
         FOR UPDATE",
    )
    .bind(workspace_id)
    .bind(installation_id)
    .fetch_one(&mut *tx)
    .await?;
    let mut calls = row.get::<i32, _>("calls_in_window");
    let mut window_started = row.get::<i64, _>("window_started_at_unix");
    let backoff_until = row.get::<i64, _>("backoff_until_unix");
    if backoff_until > now {
        tx.commit().await?;
        return Ok(false);
    }
    if now - window_started >= 60 {
        calls = 0;
        window_started = now;
    }
    if calls >= MAX_CALLS_PER_MINUTE {
        sqlx::query(
            "UPDATE integration_cursors
             SET backoff_until_unix = $3, updated_at = now()
             WHERE workspace_id = $1 AND installation_id = $2 AND resource = 'repositories'",
        )
        .bind(workspace_id)
        .bind(installation_id)
        .bind(now + 10)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        return Ok(false);
    }
    sqlx::query(
        "UPDATE integration_cursors
         SET calls_in_window = $3, window_started_at_unix = $4, updated_at = now()
         WHERE workspace_id = $1 AND installation_id = $2 AND resource = 'repositories'",
    )
    .bind(workspace_id)
    .bind(installation_id)
    .bind(calls + 1)
    .bind(window_started)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(true)
}

async fn record_reconciliation_success(
    state: &AppState,
    workspace_id: Uuid,
    installation_id: Uuid,
) -> Result<(), sqlx::Error> {
    let mut tx = state.db.pool().begin().await?;
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace_id.to_string())
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE integration_cursors
         SET cursor = 'repositories:v1', page = 1, last_error = NULL, updated_at = now()
         WHERE workspace_id = $1 AND installation_id = $2 AND resource = 'repositories'",
    )
    .bind(workspace_id)
    .bind(installation_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await
}

pub async fn webhook(State(state): State<AppState>, headers: HeaderMap, body: String) -> Response {
    const MAX_WEBHOOK_BYTES: usize = 1024 * 1024;
    if body.len() > MAX_WEBHOOK_BYTES {
        return StatusCode::PAYLOAD_TOO_LARGE.into_response();
    }
    if !valid_webhook_signature(&state.integrations, &headers, body.as_bytes()) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let Some(delivery_id) = header_text(&headers, "x-github-delivery") else {
        return (StatusCode::BAD_REQUEST, "entrega sem x-github-delivery").into_response();
    };
    let Some(github_event) = header_text(&headers, "x-github-event") else {
        return (StatusCode::BAD_REQUEST, "entrega sem x-github-event").into_response();
    };
    if delivery_id.len() > 128 || github_event.len() > 64 {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let payload_value: serde_json::Value = match serde_json::from_str(&body) {
        Ok(payload) => payload,
        Err(_) => return StatusCode::BAD_REQUEST.into_response(),
    };
    let payload: GithubWebhookPayload = match serde_json::from_value(payload_value.clone()) {
        Ok(payload) => payload,
        Err(_) => return StatusCode::BAD_REQUEST.into_response(),
    };
    let Some(ref installation) = payload.installation else {
        return StatusCode::ACCEPTED.into_response();
    };
    let external_id = installation.id.to_string();
    let route = match sqlx::query(
        "SELECT workspace_id, installation_id FROM installation_provider_index WHERE provider = 'github' AND external_id = $1",
    )
    .bind(&external_id)
    .fetch_optional(state.db.pool())
    .await
    {
        Ok(Some(row)) => (
            row.get::<Uuid, _>("workspace_id"),
            row.get::<Uuid, _>("installation_id"),
        ),
        Ok(None) => return StatusCode::ACCEPTED.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let (workspace_id, installation_id) = route;

    if let Some(repository) = payload.repository.as_ref() {
        let mut tx = match state.db.pool().begin().await {
            Ok(tx) => tx,
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
        if sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
            .bind(workspace_id.to_string())
            .execute(&mut *tx)
            .await
            .is_err()
        {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        let bound = sqlx::query(
            "SELECT 1 AS found FROM installation_repositories
             WHERE workspace_id = $1 AND installation_id = $2 AND external_id = $3",
        )
        .bind(workspace_id)
        .bind(installation_id)
        .bind(repository.id.to_string())
        .fetch_optional(&mut *tx)
        .await;
        let _ = tx.commit().await;
        match bound {
            Ok(Some(_)) => {}
            Ok(None) => return StatusCode::ACCEPTED.into_response(),
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        }
    }

    let job_payload = serde_json::json!({
        "delivery_id": delivery_id,
        "github_event": github_event,
        "action": payload.action,
        "installation_external_id": external_id,
        "installation_id": installation_id,
        "repository_external_id": payload.repository.as_ref().map(|repository| repository.id.to_string()),
        "payload": payload_value,
    });
    let input = fio_adapters::queue::EventJobInput {
        workspace_id,
        event_id: Uuid::new_v4(),
        source: "github",
        source_delivery_id: delivery_id.clone(),
        event_type: "github_webhook",
        event_payload: job_payload.clone(),
        job_id: Uuid::new_v4(),
        job_kind: "process_github_webhook",
        job_dedupe_key: format!("github:{delivery_id}"),
        job_payload,
        priority: 100,
        run_at_unix: now_unix(),
        max_attempts: 5,
    };
    match fio_adapters::queue::enqueue_event_with_job(state.db.pool(), input).await {
        Ok(fio_adapters::queue::EnqueueOutcome::Inserted { .. })
        | Ok(fio_adapters::queue::EnqueueOutcome::DuplicateEvent) => {
            StatusCode::ACCEPTED.into_response()
        }
        Err(error) => {
            tracing::warn!(%error, "falha ao persistir webhook GitHub");
            StatusCode::SERVICE_UNAVAILABLE.into_response()
        }
    }
}

fn header_text(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string)
        .filter(|value| !value.trim().is_empty())
}

fn valid_webhook_signature(
    config: &GithubIntegrationConfig,
    headers: &HeaderMap,
    body: &[u8],
) -> bool {
    if config.test_mode {
        return true;
    }
    let Some(secret) = &config.webhook_secret else {
        return false;
    };
    let Some(signature) = headers
        .get("x-hub-signature-256")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("sha256="))
        .and_then(|value| hex::decode(value).ok())
    else {
        return false;
    };
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(secret.as_bytes()) else {
        return false;
    };
    mac.update(body);
    mac.verify_slice(&signature).is_ok()
}

#[derive(Debug, Deserialize)]
struct GithubWebhookPayload {
    action: Option<String>,
    installation: Option<WebhookInstallation>,
    repository: Option<WebhookRepository>,
    repositories_removed: Option<Vec<WebhookRepository>>,
}

#[derive(Debug, Deserialize)]
struct WebhookInstallation {
    id: u64,
}

#[derive(Debug, Deserialize, Clone)]
struct WebhookRepository {
    id: u64,
    name: String,
    full_name: String,
    default_branch: Option<String>,
}

async fn mark_repositories_removed(
    state: &AppState,
    workspace_id: Uuid,
    installation_id: Uuid,
    payload: &GithubWebhookPayload,
) -> Result<(), sqlx::Error> {
    let mut tx = state.db.pool().begin().await?;
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace_id.to_string())
        .execute(&mut *tx)
        .await?;
    for repository in payload.repositories_removed.clone().unwrap_or_default() {
        sqlx::query(
            "UPDATE installation_repositories SET access_state = 'removed', updated_at = now()
             WHERE workspace_id = $1 AND installation_id = $2 AND external_id = $3",
        )
        .bind(workspace_id)
        .bind(installation_id)
        .bind(repository.id.to_string())
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await
}

async fn mark_repository_renamed(
    state: &AppState,
    workspace_id: Uuid,
    installation_id: Uuid,
    payload: &GithubWebhookPayload,
) -> Result<(), sqlx::Error> {
    let Some(repository) = &payload.repository else {
        return Ok(());
    };
    let mut tx = state.db.pool().begin().await?;
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace_id.to_string())
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE installation_repositories
         SET name = $4, full_name = $5, default_branch = COALESCE($6, default_branch), access_state = 'renamed', updated_at = now()
         WHERE workspace_id = $1 AND installation_id = $2 AND external_id = $3",
    )
    .bind(workspace_id)
    .bind(installation_id)
    .bind(repository.id.to_string())
    .bind(&repository.name)
    .bind(&repository.full_name)
    .bind(&repository.default_branch)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE projects SET name = $4, default_branch = COALESCE($5, default_branch)
         WHERE workspace_id = $1 AND installation_id = $2 AND external_id = $3",
    )
    .bind(workspace_id)
    .bind(installation_id)
    .bind(repository.id.to_string())
    .bind(&repository.full_name)
    .bind(&repository.default_branch)
    .execute(&mut *tx)
    .await?;
    tx.commit().await
}

pub struct GithubWebhookJobHandler {
    state: AppState,
}

impl GithubWebhookJobHandler {
    pub fn new(state: AppState) -> Self {
        Self { state }
    }
}

impl fio_adapters::scheduler::JobHandler for GithubWebhookJobHandler {
    fn handle<'a>(
        &'a self,
        workspace_id: Uuid,
        _job_id: Uuid,
        payload: serde_json::Value,
    ) -> fio_adapters::scheduler::BoxedFuture<'a, fio_adapters::scheduler::JobOutcome> {
        Box::pin(async move {
            match process_github_webhook(&self.state, workspace_id, payload).await {
                Ok(()) => fio_adapters::scheduler::JobOutcome::Complete { outbox: None },
                Err(error) => {
                    tracing::warn!(%error, "falha ao processar webhook GitHub durável");
                    fio_adapters::scheduler::JobOutcome::RetryableFailure
                }
            }
        })
    }
}

async fn process_github_webhook(
    state: &AppState,
    workspace_id: Uuid,
    job_payload: serde_json::Value,
) -> Result<(), sqlx::Error> {
    let delivery_id = job_payload
        .get("delivery_id")
        .and_then(|value| value.as_str())
        .unwrap_or("")
        .to_string();
    let github_event = job_payload
        .get("github_event")
        .and_then(|value| value.as_str())
        .unwrap_or("")
        .to_string();
    let action = job_payload
        .get("action")
        .and_then(|value| value.as_str())
        .map(str::to_string);
    let installation_id = job_payload
        .get("installation_id")
        .and_then(|value| value.as_str())
        .and_then(|value| Uuid::parse_str(value).ok())
        .ok_or(sqlx::Error::RowNotFound)?;
    let raw_payload = job_payload
        .get("payload")
        .cloned()
        .unwrap_or_else(|| serde_json::json!({}));
    let payload: GithubWebhookPayload =
        serde_json::from_value(raw_payload.clone()).map_err(|_| sqlx::Error::RowNotFound)?;

    match (github_event.as_str(), action.as_deref()) {
        ("installation", Some("deleted")) => {
            mark_installation_access(
                state,
                workspace_id,
                installation_id,
                "revoked",
                Some("desinstalada"),
            )
            .await?
        }
        ("installation", Some("suspend")) => {
            mark_installation_access(
                state,
                workspace_id,
                installation_id,
                "suspended",
                Some("suspensa no GitHub"),
            )
            .await?
        }
        ("installation", Some("unsuspend")) => {
            mark_installation_access(state, workspace_id, installation_id, "active", None).await?
        }
        ("installation_repositories", Some("removed")) => {
            mark_repositories_removed(state, workspace_id, installation_id, &payload).await?
        }
        ("repository", Some("renamed")) => {
            mark_repository_renamed(state, workspace_id, installation_id, &payload).await?
        }
        _ => {}
    }

    persist_normalized_github_event(
        state,
        workspace_id,
        installation_id,
        &delivery_id,
        &github_event,
        action.as_deref(),
        &raw_payload,
    )
    .await?;
    Ok(())
}

async fn persist_normalized_github_event(
    state: &AppState,
    workspace_id: Uuid,
    installation_id: Uuid,
    delivery_id: &str,
    github_event: &str,
    action: Option<&str>,
    raw_payload: &serde_json::Value,
) -> Result<(), sqlx::Error> {
    if delivery_id.is_empty() {
        return Err(sqlx::Error::RowNotFound);
    }
    let normalized = normalize_github_payload(github_event, action, raw_payload);
    let entity_key = normalized
        .get("entity_key")
        .and_then(|value| value.as_str())
        .unwrap_or("github:unknown")
        .to_string();
    let event_time_unix = normalized
        .get("event_time_unix")
        .and_then(|value| value.as_i64())
        .unwrap_or_else(now_unix);
    let sha = normalized
        .get("sha")
        .and_then(|value| value.as_str())
        .map(str::to_string);
    let repository_external_id = raw_payload
        .get("repository")
        .and_then(|repository| repository.get("id"))
        .or_else(|| {
            raw_payload
                .get("repositories_removed")
                .and_then(|repositories| repositories.as_array())
                .and_then(|repositories| repositories.first())
                .and_then(|repository| repository.get("id"))
        })
        .and_then(|id| {
            id.as_u64()
                .map(|value| value.to_string())
                .or_else(|| id.as_str().map(str::to_string))
        });

    let inbox_event_id = Uuid::new_v4();
    let event_id = Uuid::new_v4();
    let mut tx = state.db.pool().begin().await?;
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace_id.to_string())
        .execute(&mut *tx)
        .await?;
    let repository_id = if let Some(external_id) = repository_external_id {
        sqlx::query(
            "SELECT p.id FROM projects p
             WHERE p.workspace_id = $1 AND p.installation_id = $2 AND p.external_id = $3",
        )
        .bind(workspace_id)
        .bind(installation_id)
        .bind(external_id)
        .fetch_optional(&mut *tx)
        .await?
        .map(|row| row.get::<Uuid, _>("id"))
    } else {
        None
    };
    let inbox_id = sqlx::query(
        "SELECT id FROM inbox_events
         WHERE workspace_id = $1 AND source = 'github' AND source_delivery_id = $2",
    )
    .bind(workspace_id)
    .bind(delivery_id)
    .fetch_optional(&mut *tx)
    .await?
    .map(|row| row.get::<Uuid, _>("id"))
    .unwrap_or(inbox_event_id);
    if sqlx::query(
        "SELECT 1 AS found FROM github_events WHERE workspace_id = $1 AND delivery_id = $2",
    )
    .bind(workspace_id)
    .bind(delivery_id)
    .fetch_optional(&mut *tx)
    .await?
    .is_some()
    {
        tx.commit().await?;
        return Ok(());
    }

    let newer_exists = sqlx::query(
        "SELECT 1 AS found FROM github_events
         WHERE workspace_id = $1 AND entity_key = $2 AND event_time_unix > $3 LIMIT 1",
    )
    .bind(workspace_id)
    .bind(&entity_key)
    .bind(event_time_unix)
    .fetch_optional(&mut *tx)
    .await?
    .is_some();
    sqlx::query(
        "INSERT INTO github_events
         (workspace_id, id, inbox_event_id, installation_id, repository_id, delivery_id, event_type, action,
          entity_key, event_time_unix, sha, payload, normalized, obsolete)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14)",
    )
    .bind(workspace_id)
    .bind(event_id)
    .bind(inbox_id)
    .bind(installation_id)
    .bind(repository_id)
    .bind(delivery_id)
    .bind(github_event)
    .bind(action)
    .bind(&entity_key)
    .bind(event_time_unix)
    .bind(sha)
    .bind(raw_payload)
    .bind(&normalized)
    .bind(newer_exists)
    .execute(&mut *tx)
    .await?;
    if !newer_exists {
        sqlx::query(
            "UPDATE github_events SET obsolete = true
             WHERE workspace_id = $1 AND entity_key = $2 AND event_time_unix < $3 AND id <> $4",
        )
        .bind(workspace_id)
        .bind(&entity_key)
        .bind(event_time_unix)
        .bind(event_id)
        .execute(&mut *tx)
        .await?;
    }
    if let Some(project_id) = repository_id {
        crate::project_facts::upsert_fact_in_tx(
            &mut tx,
            workspace_id,
            crate::project_facts::ProjectFactInput {
                project_id,
                github_event,
                action,
                payload: raw_payload,
                normalized: &normalized,
                source_event_id: event_id,
            },
        )
        .await?;
        if github_event == "check_run" {
            if let (Some(check_name), Some(sha)) = (
                raw_payload
                    .get("check_run")
                    .and_then(|value| value.get("name"))
                    .and_then(|value| value.as_str()),
                raw_payload
                    .get("check_run")
                    .and_then(|value| value.get("head_sha"))
                    .and_then(|value| value.as_str()),
            ) {
                let conclusion = raw_payload
                    .get("check_run")
                    .and_then(|value| value.get("conclusion"))
                    .and_then(|value| value.as_str())
                    .or_else(|| {
                        raw_payload
                            .get("check_run")
                            .and_then(|value| value.get("status"))
                            .and_then(|value| value.as_str())
                    })
                    .unwrap_or("unknown");
                let url = raw_payload
                    .get("check_run")
                    .and_then(|value| value.get("html_url").or_else(|| value.get("details_url")))
                    .and_then(|value| value.as_str());
                crate::goal_signals::apply_check_signal_in_tx(
                    &mut tx,
                    workspace_id,
                    crate::goal_signals::CheckSignalInput {
                        project_id,
                        check_name,
                        sha,
                        conclusion,
                        url,
                        source_event_id: event_id,
                    },
                )
                .await?;
            }
        }
        if github_event == "push" {
            if let (Some(reference), Some(sha)) = (
                raw_payload.get("ref").and_then(|value| value.as_str()),
                raw_payload.get("after").and_then(|value| value.as_str()),
            ) {
                let branch = reference.strip_prefix("refs/heads/").unwrap_or(reference);
                crate::goal_signals::apply_push_signal_in_tx(
                    &mut tx,
                    workspace_id,
                    crate::goal_signals::PushSignalInput {
                        project_id,
                        branch,
                        sha,
                        source_event_id: event_id,
                    },
                )
                .await?;
            }
        }
    }
    match (github_event, action) {
        ("installation", Some("deleted" | "suspend")) => {
            crate::project_facts::revoke_project_facts_in_tx(
                &mut tx,
                workspace_id,
                None,
                installation_id,
            )
            .await?;
            crate::goal_dependencies::remove_dependencies_for_project_access_tx(
                &mut tx,
                workspace_id,
                installation_id,
                None,
            )
            .await?;
        }
        ("installation_repositories", Some("removed")) => {
            let removed_repositories = raw_payload
                .get("repositories_removed")
                .and_then(|value| value.as_array())
                .cloned()
                .unwrap_or_default();
            for repository in removed_repositories {
                let Some(external_id) = repository.get("id").and_then(|id| {
                    id.as_u64()
                        .map(|value| value.to_string())
                        .or_else(|| id.as_str().map(str::to_string))
                }) else {
                    continue;
                };
                let removed_project_id = sqlx::query(
                    "SELECT p.id FROM projects p
                     WHERE p.workspace_id = $1 AND p.installation_id = $2 AND p.external_id = $3",
                )
                .bind(workspace_id)
                .bind(installation_id)
                .bind(external_id)
                .fetch_optional(&mut *tx)
                .await?
                .map(|row| row.get::<Uuid, _>("id"));
                crate::project_facts::revoke_project_facts_in_tx(
                    &mut tx,
                    workspace_id,
                    removed_project_id,
                    installation_id,
                )
                .await?;
                crate::goal_dependencies::remove_dependencies_for_project_access_tx(
                    &mut tx,
                    workspace_id,
                    installation_id,
                    removed_project_id,
                )
                .await?;
            }
        }
        ("repository", Some("removed" | "privatized" | "private")) => {
            crate::project_facts::revoke_project_facts_in_tx(
                &mut tx,
                workspace_id,
                repository_id,
                installation_id,
            )
            .await?;
            crate::goal_dependencies::remove_dependencies_for_project_access_tx(
                &mut tx,
                workspace_id,
                installation_id,
                repository_id,
            )
            .await?;
        }
        _ => {}
    }
    tx.commit().await?;
    Ok(())
}

fn normalize_github_payload(
    github_event: &str,
    action: Option<&str>,
    payload: &serde_json::Value,
) -> serde_json::Value {
    let repository = payload.get("repository");
    let repository_id = repository
        .and_then(|repo| repo.get("id"))
        .and_then(|value| value.as_u64())
        .map(|value| value.to_string());
    let repository_name = repository
        .and_then(|repo| repo.get("full_name"))
        .and_then(|value| value.as_str())
        .unwrap_or("");
    let mut entity_key = format!(
        "github:{github_event}:repository:{}",
        repository_id.clone().unwrap_or_else(|| "none".into())
    );
    let mut sha = None;
    let mut details = serde_json::json!({});
    match github_event {
        "push" => {
            sha = payload
                .get("after")
                .and_then(|value| value.as_str())
                .map(str::to_string);
            details = serde_json::json!({
                "ref": payload.get("ref"),
                "before": payload.get("before"),
                "after": payload.get("after"),
            });
        }
        "pull_request" => {
            if let Some(number) = payload.get("number").and_then(|value| value.as_u64()) {
                entity_key = format!(
                    "github:pull_request:{}:{number}",
                    repository_id.clone().unwrap_or_else(|| "none".into())
                );
            }
            let pr = payload.get("pull_request");
            sha = pr
                .and_then(|value| value.get("head"))
                .and_then(|value| value.get("sha"))
                .and_then(|value| value.as_str())
                .map(str::to_string);
            details = serde_json::json!({
                "number": payload.get("number"),
                "state": pr.and_then(|value| value.get("state")),
                "base_sha": pr.and_then(|value| value.get("base")).and_then(|value| value.get("sha")),
                "base_ref": pr.and_then(|value| value.get("base")).and_then(|value| value.get("ref")),
                "head_sha": sha,
                "base_changed": payload.get("changes").and_then(|value| value.get("base")).is_some(),
                "reopened": action == Some("reopened"),
                "url": pr.and_then(|value| value.get("html_url")),
            });
        }
        "pull_request_review" | "pull_request_review_comment" | "issue_comment" | "issues" => {
            let number = payload
                .get("issue")
                .and_then(|value| value.get("number"))
                .and_then(|value| value.as_u64())
                .or_else(|| payload.get("number").and_then(|value| value.as_u64()));
            if let Some(number) = number {
                entity_key = format!(
                    "github:{github_event}:{}:{number}",
                    repository_id.clone().unwrap_or_else(|| "none".into())
                );
            }
            details = serde_json::json!({
                "number": number,
                "review_state": payload.get("review").and_then(|value| value.get("state")),
                "comment_id": payload.get("comment").and_then(|value| value.get("id")),
                "url": payload.get("issue").and_then(|value| value.get("html_url"))
                    .or_else(|| payload.get("review").and_then(|value| value.get("html_url")))
                    .or_else(|| payload.get("comment").and_then(|value| value.get("html_url"))),
            });
        }
        "check_run" | "check_suite" => {
            let object = payload
                .get(github_event)
                .cloned()
                .unwrap_or_else(|| serde_json::json!({}));
            sha = object
                .get("head_sha")
                .and_then(|value| value.as_str())
                .map(str::to_string);
            entity_key = format!(
                "github:{github_event}:{}:{}",
                repository_id.clone().unwrap_or_else(|| "none".into()),
                sha.clone().unwrap_or_else(|| "unknown".into())
            );
            details = serde_json::json!({
                "status": object.get("status"),
                "conclusion": object.get("conclusion"),
                "name": object.get("name"),
                "head_sha": sha,
                "url": object.get("html_url").or_else(|| object.get("details_url")),
            });
        }
        "deployment_status" => {
            sha = payload
                .get("deployment")
                .and_then(|value| value.get("sha"))
                .and_then(|value| value.as_str())
                .map(str::to_string);
            entity_key = format!(
                "github:deployment:{}:{}",
                repository_id.clone().unwrap_or_else(|| "none".into()),
                sha.clone().unwrap_or_else(|| "unknown".into())
            );
            details = serde_json::json!({
                "state": payload.get("deployment_status").and_then(|value| value.get("state")),
                "environment": payload.get("deployment").and_then(|value| value.get("environment")),
                "sha": sha,
                "url": payload.get("deployment_status").and_then(|value| value.get("target_url"))
                    .or_else(|| payload.get("deployment").and_then(|value| value.get("url"))),
            });
        }
        "installation" | "installation_repositories" => {
            entity_key = format!(
                "github:{github_event}:installation:{}",
                payload
                    .get("installation")
                    .and_then(|value| value.get("id"))
                    .and_then(|value| value.as_u64())
                    .map(|value| value.to_string())
                    .unwrap_or_else(|| "unknown".into())
            );
            details = serde_json::json!({
                "repositories_removed": payload.get("repositories_removed"),
            });
        }
        "repository" => {
            details = serde_json::json!({
                "full_name": repository_name,
                "renamed": action == Some("renamed"),
            });
        }
        _ => {}
    }
    let event_time_unix = payload
        .get(github_event)
        .and_then(|value| value.get("updated_at"))
        .and_then(|value| value.as_str())
        .and_then(parse_rfc3339_unix)
        .or_else(|| {
            payload
                .get("repository")
                .and_then(|value| value.get("updated_at"))
                .and_then(|value| value.as_str())
                .and_then(parse_rfc3339_unix)
        })
        .or_else(|| {
            payload
                .get("head_commit")
                .and_then(|value| value.get("timestamp"))
                .and_then(|value| value.as_str())
                .and_then(parse_rfc3339_unix)
        })
        .unwrap_or_else(now_unix);
    serde_json::json!({
        "entity_key": entity_key,
        "event_time_unix": event_time_unix,
        "sha": sha,
        "repository": repository_name,
        "details": details,
    })
}

fn parse_rfc3339_unix(value: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|value| value.timestamp())
}
#[cfg(test)]
mod tests {
    use super::{GithubIntegrationConfig, valid_webhook_signature};
    use axum::http::HeaderMap;
    use hmac::{Hmac, Mac};
    use sha2::Sha256;

    #[test]
    fn webhook_exige_assinatura_hmac_valida_fora_do_modo_teste() {
        let mut config = GithubIntegrationConfig::test();
        config.test_mode = false;
        let body = br#"{"action":"suspend"}"#;
        let mut mac = Hmac::<Sha256>::new_from_slice(b"test-webhook-secret").unwrap();
        mac.update(body);
        let signature = hex::encode(mac.finalize().into_bytes());
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-hub-signature-256",
            format!("sha256={signature}").parse().unwrap(),
        );
        assert!(valid_webhook_signature(&config, &headers, body));
        headers.insert("x-hub-signature-256", "sha256=00".parse().unwrap());
        assert!(!valid_webhook_signature(&config, &headers, body));
    }
}
