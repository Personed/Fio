use serde_json::Value as JsonValue;
use sqlx::{Postgres, Row, Transaction};
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct PlanAccess {
    pub plan_key: String,
    pub catalog_version: i32,
    pub access_state: String,
    pub currency: String,
    pub period_start: chrono::NaiveDate,
    pub provider_subscription_id: String,
    pub period_end: chrono::NaiveDate,
    pub active_projects: i32,
    pub concurrent_operations: i32,
    pub included_units: i64,
    pub execution_minutes: i32,
    pub media_retention_days: i32,
    pub message_units: i32,
    pub integration_units: i32,
    pub included_tools: Vec<String>,
    pub contract: JsonValue,
    pub contract_digest: String,
}

impl PlanAccess {
    pub fn includes_tool(&self, tool: &str) -> bool {
        self.included_tools.iter().any(|item| item == tool)
    }

    /// Ferramentas sensíveis podem ser contratadas apenas para o ambiente de
    /// teste usando o sufixo `.test` no catálogo. A chave operacional real do
    /// registro permanece sem sufixo.
    pub fn includes_test_tool(&self, tool: &str) -> bool {
        self.includes_tool(tool) || self.includes_tool(&format!("{tool}.test"))
    }
}

pub async fn current_plan_access(
    tx: &mut Transaction<'_, Postgres>,
    workspace_id: Uuid,
) -> Result<Option<PlanAccess>, sqlx::Error> {
    let row = sqlx::query(
        "SELECT up.plan_key, up.catalog_version, up.access_state, catalog.currency,
                up.period_start, up.provider_subscription_id, up.period_end, catalog.active_projects, catalog.concurrent_operations, catalog.included_units,
                catalog.execution_minutes, catalog.media_retention_days, catalog.message_units,
                catalog.integration_units, catalog.included_tools, up.contract, up.contract_digest
         FROM usage_periods up
         JOIN plan_catalog_versions catalog
           ON catalog.plan_key = up.plan_key AND catalog.version = up.catalog_version
         WHERE up.workspace_id = $1
           AND up.period_start <= fio_commercial_date()
           AND up.period_end > fio_commercial_date()
           AND up.access_state <> 'cancelled'
           AND NOT fio_billing_closure_active(up.workspace_id, up.provider_subscription_id)
         ORDER BY up.period_start DESC
         LIMIT 1
         FOR UPDATE OF up",
    )
    .bind(workspace_id)
    .fetch_optional(&mut **tx)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let included_tools = row
        .get::<JsonValue, _>("included_tools")
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    Ok(Some(PlanAccess {
        plan_key: row.get("plan_key"),
        catalog_version: row.get("catalog_version"),
        access_state: row.get("access_state"),
        currency: row.get("currency"),
        period_start: row.get("period_start"),
        provider_subscription_id: row.get("provider_subscription_id"),
        period_end: row.get("period_end"),
        active_projects: row.get("active_projects"),
        concurrent_operations: row.get("concurrent_operations"),
        included_units: row.get("included_units"),
        execution_minutes: row.get("execution_minutes"),
        media_retention_days: row.get("media_retention_days"),
        message_units: row.get("message_units"),
        integration_units: row.get("integration_units"),
        included_tools,
        contract: row.get("contract"),
        contract_digest: row.get("contract_digest"),
    }))
}

/// Limite de projetos utilizáveis para trabalho novo. Um espaço sem qualquer
/// período recebe a hipótese trial como teto restritivo inicial; um espaço que
/// já teve período, mas não tem período vigente, não admite projeto novo como incluído.
pub async fn scheduled_plan_change_caps(
    tx: &mut Transaction<'_, Postgres>,
    workspace_id: Uuid,
) -> Result<Option<(i32, i32)>, sqlx::Error> {
    sqlx::query_as::<_, (i32, i32)>(
        "SELECT catalog.active_projects, catalog.integration_units
         FROM billing_subscription_plan_changes change
         JOIN plan_catalog_versions catalog
           ON catalog.plan_key = change.to_plan_key
          AND catalog.version = change.to_catalog_version
         WHERE change.workspace_id = $1 AND change.status = 'scheduled'
         ORDER BY change.created_at DESC LIMIT 1",
    )
    .bind(workspace_id)
    .fetch_optional(&mut **tx)
    .await
}

pub async fn active_project_limit(
    tx: &mut Transaction<'_, Postgres>,
    workspace_id: Uuid,
) -> Result<i32, sqlx::Error> {
    if let Some(access) = current_plan_access(tx, workspace_id).await? {
        if matches!(access.access_state.as_str(), "trialing" | "active") {
            let scheduled_cap = scheduled_plan_change_caps(tx, workspace_id)
                .await?
                .map(|(projects, _)| projects);
            return Ok(scheduled_cap
                .map(|cap| access.active_projects.min(cap))
                .unwrap_or(access.active_projects));
        }
        return Ok(0);
    }
    let has_period = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM usage_periods WHERE workspace_id = $1)",
    )
    .bind(workspace_id)
    .fetch_one(&mut **tx)
    .await?;
    if has_period {
        return Ok(0);
    }
    sqlx::query_scalar::<_, i32>(
        "SELECT active_projects FROM plan_catalog_versions
         WHERE plan_key = 'trial' AND lifecycle_status = 'active'
         ORDER BY version DESC LIMIT 1",
    )
    .fetch_optional(&mut **tx)
    .await
    .map(|value| value.unwrap_or(0))
}

pub async fn check_plan_execution_state(
    tx: &mut Transaction<'_, Postgres>,
    workspace_id: Uuid,
) -> Result<Result<PlanAccess, String>, sqlx::Error> {
    let Some(access) = current_plan_access(tx, workspace_id).await? else {
        return Ok(Err(
            "período de assinatura ativo ausente ou vencido".to_string()
        ));
    };
    if !matches!(access.access_state.as_str(), "trialing" | "active") {
        return Ok(Err(format!(
            "assinatura em estado {} permite leitura, não nova execução",
            access.access_state
        )));
    }
    Ok(Ok(access))
}

pub async fn check_model_plan_access(
    tx: &mut Transaction<'_, Postgres>,
    workspace_id: Uuid,
    exclude_invocation_id: Option<Uuid>,
) -> Result<Result<PlanAccess, String>, sqlx::Error> {
    let access = match check_plan_execution_state(tx, workspace_id).await? {
        Ok(access) => access,
        Err(reason) => return Ok(Err(reason)),
    };
    if !access.includes_tool("model.inference") {
        return Ok(Err(format!(
            "plano {} v{} não inclui inferência de modelo",
            access.plan_key, access.catalog_version
        )));
    }
    let active_operations = sqlx::query_scalar::<_, i64>(
        "SELECT count(*) FROM model_invocations
         WHERE workspace_id = $1
           AND status = 'running'
           AND ($2::uuid IS NULL OR id <> $2)",
    )
    .bind(workspace_id)
    .bind(exclude_invocation_id)
    .fetch_one(&mut **tx)
    .await?;
    if active_operations >= i64::from(access.concurrent_operations) {
        return Ok(Err(format!(
            "plan_concurrency_limit: plano permite {} operação(ões) simultânea(s) e já há {} ativa(s)",
            access.concurrent_operations, active_operations
        )));
    }
    Ok(Ok(access))
}

fn positive_conversion_rate(contract: &JsonValue) -> Option<i64> {
    let conversion = contract.get("conversion")?;
    let schema = conversion.get("schema")?.as_str()?;
    if !matches!(schema, "fio-plan-conversion-v1" | "fio-plan-conversion-v2") {
        return None;
    }
    if conversion.get("rounding")?.as_str()? != "per_operation_ceiling" {
        return None;
    }
    let rate = conversion.get("credits_per_execution_minute")?.as_i64()?;
    if !(1..=1000).contains(&rate) {
        return None;
    }
    Some(rate)
}

pub fn execution_metering_from_contract(
    contract: &JsonValue,
    max_runtime_ms: i64,
) -> Option<JsonValue> {
    if max_runtime_ms <= 0 {
        return None;
    }
    let rate = positive_conversion_rate(contract)?;
    let worst_case_ms = max_runtime_ms;
    let worst_case = (worst_case_ms.checked_add(59_999)? / 60_000).checked_mul(rate)?;
    Some(serde_json::json!({
        "schema": "fio-execution-metering-v1",
        "source_conversion_schema": contract.get("conversion").and_then(|value| value.get("schema")).and_then(|value| value.as_str()),
        "credits_per_execution_minute": rate,
        "rounding": "per_operation_ceiling",
        "max_runtime_ms": max_runtime_ms,
        "worst_case_execution_credits": worst_case,
        "external_costs": "visible_never_double_debited",
    }))
}

pub fn execution_credits_from_metering(metering: &JsonValue, execution_ms: i64) -> Option<i64> {
    if execution_ms < 0 {
        return None;
    }
    if metering.get("schema")?.as_str()? != "fio-execution-metering-v1"
        || metering.get("rounding")?.as_str()? != "per_operation_ceiling"
    {
        return None;
    }
    let rate = metering.get("credits_per_execution_minute")?.as_i64()?;
    if !(1..=1000).contains(&rate) {
        return None;
    }
    if execution_ms == 0 {
        return Some(0);
    }
    (execution_ms.checked_add(59_999)? / 60_000).checked_mul(rate)
}

pub fn execution_metering_worst_case(metering: &JsonValue) -> Option<i64> {
    let worst = metering.get("worst_case_execution_credits")?.as_i64()?;
    if worst < 0 {
        return None;
    }
    Some(worst)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversao_de_execucao_usa_teto_por_operacao() {
        let contract = serde_json::json!({
            "conversion": {
                "schema": "fio-plan-conversion-v1",
                "credits_per_execution_minute": 2,
                "rounding": "per_operation_ceiling"
            }
        });
        let metering = execution_metering_from_contract(&contract, 30_000).unwrap();
        assert_eq!(execution_metering_worst_case(&metering), Some(2));
        assert_eq!(execution_credits_from_metering(&metering, 0), Some(0));
        assert_eq!(execution_credits_from_metering(&metering, 1), Some(2));
        assert_eq!(execution_credits_from_metering(&metering, 59_999), Some(2));
        assert_eq!(execution_credits_from_metering(&metering, 60_000), Some(2));
        assert_eq!(execution_credits_from_metering(&metering, 60_001), Some(4));
    }

    #[test]
    fn conversao_desconhecida_nao_permite_execucao() {
        let contract = serde_json::json!({
            "conversion": {
                "schema": "fio-plan-conversion-experimental",
                "credits_per_execution_minute": 1,
                "rounding": "per_operation_ceiling"
            }
        });
        assert_eq!(execution_metering_from_contract(&contract, 30_000), None);
    }
}
