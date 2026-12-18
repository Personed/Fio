use sha2::{Digest, Sha256};
use sqlx::Row;
use uuid::Uuid;

fn usage() -> &'static str {
    "uso: fio-admin issue-trial-invite [--id UUID] [--expires-in-hours 24] --operator TEXTO --reason TEXTO\n\
     requer MIGRATION_DATABASE_URL ou --database-url; o token aparece uma única vez no JSON de saída"
}

fn option_value(args: &[String], name: &str) -> Result<Option<String>, String> {
    let Some(position) = args.iter().position(|item| item == name) else {
        return Ok(None);
    };
    args.get(position + 1)
        .filter(|value| !value.starts_with("--"))
        .cloned()
        .ok_or_else(|| format!("valor ausente para {name}"))
        .map(Some)
}

fn clean(value: &str, max_chars: usize) -> String {
    value
        .chars()
        .filter(|ch| !ch.is_control())
        .take(max_chars)
        .collect::<String>()
        .trim()
        .to_string()
}

#[tokio::main]
async fn main() {
    if let Err(error) = run().await {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), String> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if args.first().map(String::as_str) != Some("issue-trial-invite") {
        return Err(usage().to_string());
    }
    let mut index = 1;
    while index < args.len() {
        match args[index].as_str() {
            "--id" | "--period-days" | "--expires-in-hours" | "--operator" | "--reason"
            | "--database-url" => {
                index += 2;
            }
            unexpected => {
                return Err(format!(
                    "argumento não reconhecido: {unexpected}\n{}",
                    usage()
                ));
            }
        }
    }
    let database_url = option_value(&args, "--database-url")?
        .or_else(|| std::env::var("MIGRATION_DATABASE_URL").ok())
        .ok_or_else(usage)?;
    let invite_id = match option_value(&args, "--id")? {
        Some(value) => Uuid::parse_str(&value).map_err(|_| "id deve ser UUID".to_string())?,
        None => Uuid::new_v4(),
    };
    let period_days = option_value(&args, "--period-days")?
        .as_deref()
        .unwrap_or("7")
        .parse::<i32>()
        .map_err(|_| "period-days inválido".to_string())?;
    let expires_in_hours = option_value(&args, "--expires-in-hours")?
        .as_deref()
        .unwrap_or("24")
        .parse::<i64>()
        .map_err(|_| "expires-in-hours inválido".to_string())?;
    let operator = clean(&option_value(&args, "--operator")?.ok_or_else(usage)?, 120);
    let reason = clean(&option_value(&args, "--reason")?.ok_or_else(usage)?, 300);
    if period_days != 7 {
        return Err("a avaliação trial atual é fixa em 7 dias".to_string());
    }
    if !(1..=720).contains(&expires_in_hours) {
        return Err("expires-in-hours deve ficar entre 1 e 720".to_string());
    }
    if operator.is_empty() || reason.is_empty() {
        return Err("operator e reason são obrigatórios e não podem ficar vazios".to_string());
    }

    let pool = sqlx::PgPool::connect(&database_url)
        .await
        .map_err(|_| "falha ao conectar ao banco administrativo".to_string())?;
    let catalog = sqlx::query(
        "SELECT version FROM plan_catalog_versions
         WHERE plan_key = 'trial' AND lifecycle_status = 'active'
         ORDER BY version DESC LIMIT 1",
    )
    .fetch_optional(&pool)
    .await
    .map_err(|error| format!("falha ao consultar catálogo trial: {error}"))?;
    let Some(catalog) = catalog else {
        return Err("não há versão ativa do catálogo trial".to_string());
    };
    let catalog_version = catalog.get::<i32, _>("version");

    let mut token_bytes = [0_u8; 32];
    rand::Rng::fill(&mut rand::rng(), &mut token_bytes[..]);
    let token = hex::encode(token_bytes);
    let token_hash = Sha256::digest(token.as_bytes()).to_vec();
    let expires_at_unix = chrono::Utc::now().timestamp() + expires_in_hours * 3600;
    sqlx::query(
        "INSERT INTO plan_activation_invites (
           id, token_hash, plan_key, catalog_version, period_days, expires_at_unix, created_by, issuance_reason
         ) VALUES ($1,$2,'trial',$3,$4,$5,$6,$7)",
    )
    .bind(invite_id)
    .bind(token_hash)
    .bind(catalog_version)
    .bind(period_days)
    .bind(expires_at_unix)
    .bind(&operator)
    .bind(&reason)
    .execute(&pool)
    .await
    .map_err(|error| format!("falha ao emitir convite trial: {error}"))?;

    println!(
        "{}",
        serde_json::json!({
            "schema": "fio-trial-invite-issuance-v1",
            "invite_id": invite_id,
            "plan_key": "trial",
            "catalog_version": catalog_version,
            "period_days": period_days,
            "expires_at_unix": expires_at_unix,
            "token": token,
        })
    );
    Ok(())
}
