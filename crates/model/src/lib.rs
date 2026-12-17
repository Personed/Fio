use reqwest::header::{AUTHORIZATION, CONTENT_TYPE};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fmt;
use std::time::{Duration, Instant};
use thiserror::Error;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub const MODEL_CONTRACT_VERSION: u16 = 1;
pub const MAX_MODEL_INPUT_BYTES: usize = 128 * 1024;
pub const MAX_MODEL_OUTPUT_BYTES: usize = 64 * 1024;
pub const MAX_PLAN_STEPS: usize = 12;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ModelError {
    #[error("entrada do modelo fora do contrato: {0}")]
    InvalidRequest(&'static str),
    #[error("modelo indisponível")]
    Unavailable,
    #[error("tempo esgotado aguardando o modelo")]
    Timeout,
    #[error("invocação cancelada")]
    Cancelled,
    #[error(
        "provedor respondeu com estado {status}; digest do corpo {body_digest} ({body_bytes} bytes)"
    )]
    Provider {
        status: u16,
        body_digest: String,
        body_bytes: usize,
    },
    #[error("resposta do provedor inválida: {0}")]
    InvalidResponse(&'static str),
    #[error("provedor trocou o modelo esperado")]
    ModelMismatch,
    #[error("saída truncada pelo provedor")]
    OutputTruncated,
    #[error("saída excedeu o limite permitido")]
    OutputTooLarge,
    #[error("plano inválido: {0}")]
    InvalidPlan(&'static str),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PriceBook {
    pub version: String,
    pub currency: String,
    pub usage_unit: String,
    pub input_micro_minor_per_million: u64,
    pub output_micro_minor_per_million: u64,
}

impl PriceBook {
    fn validate(&self) -> Result<(), ModelError> {
        let safe_unit = self
            .usage_unit
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
        if self.version.trim().is_empty()
            || self.currency.len() != 3
            || self.usage_unit.is_empty()
            || self.usage_unit.len() > 32
            || !safe_unit
        {
            return Err(ModelError::InvalidRequest(
                "preço versionado, moeda e unidade de uso são obrigatórios",
            ));
        }
        Ok(())
    }

    fn cost_minor_units(&self, input_units: u64, output_units: u64) -> u64 {
        // As tarifas são expressas em micro-unidades mínimas por milhão de unidades de uso.
        // Isso representa preços abaixo de um centavo por milhão sem usar ponto flutuante;
        // somente o valor final agregado é arredondado para cima na unidade monetária mínima.
        let scaled_micro_minor = input_units
            .saturating_mul(self.input_micro_minor_per_million)
            .saturating_add(output_units.saturating_mul(self.output_micro_minor_per_million));
        scaled_micro_minor.saturating_add(999_999_999_999) / 1_000_000_000_000
    }
}

#[derive(Debug, Clone)]
pub struct ModelRequest {
    pub operation_id: Uuid,
    pub model: String,
    pub prompt: String,
    pub max_input_bytes: usize,
    pub max_output_bytes: usize,
    pub timeout: Duration,
    pub price_book: PriceBook,
}

impl ModelRequest {
    pub fn validate(&self) -> Result<(), ModelError> {
        if self.model.trim().is_empty() || self.model.len() > 160 {
            return Err(ModelError::InvalidRequest("modelo explícito é obrigatório"));
        }
        if self.prompt.trim().is_empty() {
            return Err(ModelError::InvalidRequest("entrada vazia"));
        }
        if self.prompt.len() > self.max_input_bytes || self.max_input_bytes > MAX_MODEL_INPUT_BYTES
        {
            return Err(ModelError::InvalidRequest("entrada acima do limite"));
        }
        if self.max_output_bytes == 0 || self.max_output_bytes > MAX_MODEL_OUTPUT_BYTES {
            return Err(ModelError::InvalidRequest("limite de saída inválido"));
        }
        if self.timeout.is_zero() || self.timeout > Duration::from_secs(300) {
            return Err(ModelError::InvalidRequest("tempo limite fora do intervalo"));
        }
        self.price_book.validate()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelUsage {
    pub input_units: u64,
    pub output_units: u64,
    pub unit: String,
}

#[derive(Debug, Clone)]
pub struct ModelResponse {
    pub model: String,
    pub content: String,
    pub usage: ModelUsage,
    pub finish_reason: String,
    pub provider_operation_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ModelInvocation {
    pub operation_id: Uuid,
    pub model: String,
    pub latency_ms: u128,
    pub usage: ModelUsage,
    pub estimated_cost_minor_units: u64,
    pub currency: String,
    pub price_version: String,
    pub input_digest: String,
    pub output_digest: String,
    pub content: String,
    pub provider_operation_id: Option<String>,
}

impl ModelInvocation {
    pub fn sanitized_receipt(&self) -> serde_json::Value {
        serde_json::json!({
            "operation_id": self.operation_id,
            "model": self.model,
            "latency_ms": self.latency_ms,
            "usage": self.usage,
            "estimated_cost_minor_units": self.estimated_cost_minor_units,
            "currency": self.currency,
            "price_version": self.price_version,
            "input_digest": self.input_digest,
            "output_digest": self.output_digest,
            "provider_operation_id": self.provider_operation_id,
        })
    }
}

pub trait ModelAdapter {
    fn complete<'a>(
        &'a self,
        request: &'a ModelRequest,
    ) -> impl std::future::Future<Output = Result<ModelResponse, ModelError>> + Send + 'a;
}

pub async fn invoke_model(
    adapter: &impl ModelAdapter,
    request: ModelRequest,
    cancellation: CancellationToken,
) -> Result<ModelInvocation, ModelError> {
    request.validate()?;
    let started = Instant::now();
    let invocation = async {
        let response = tokio::time::timeout(request.timeout, adapter.complete(&request))
            .await
            .map_err(|_| ModelError::Timeout)??;
        validate_response(&request, &response)?;
        let usage = response.usage.clone();
        Ok::<ModelInvocation, ModelError>(ModelInvocation {
            operation_id: request.operation_id,
            model: response.model,
            latency_ms: started.elapsed().as_millis(),
            estimated_cost_minor_units: request
                .price_book
                .cost_minor_units(usage.input_units, usage.output_units),
            currency: request.price_book.currency.clone(),
            price_version: request.price_book.version.clone(),
            input_digest: hex::encode(Sha256::digest(request.prompt.as_bytes())),
            output_digest: hex::encode(Sha256::digest(response.content.as_bytes())),
            content: response.content,
            usage,
            provider_operation_id: response.provider_operation_id,
        })
    };
    tokio::select! {
        result = invocation => result,
        _ = cancellation.cancelled() => Err(ModelError::Cancelled),
    }
}

fn validate_response(request: &ModelRequest, response: &ModelResponse) -> Result<(), ModelError> {
    if response.model != request.model {
        return Err(ModelError::ModelMismatch);
    }
    if response.content.len() > request.max_output_bytes {
        return Err(ModelError::OutputTooLarge);
    }
    if response.finish_reason == "length" {
        return Err(ModelError::OutputTruncated);
    }
    if response.usage.unit.trim().is_empty() {
        return Err(ModelError::InvalidResponse("unidade de consumo ausente"));
    }
    if response.usage.unit != request.price_book.usage_unit {
        return Err(ModelError::InvalidResponse(
            "unidade de consumo diverge do preço versionado",
        ));
    }
    if response.usage.input_units > request.max_input_bytes as u64
        || response.usage.output_units > request.max_output_bytes as u64
    {
        return Err(ModelError::InvalidResponse(
            "consumo acima do limite do contrato",
        ));
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanAction {
    Observe,
    Propose,
    Validate,
    Act,
    Verify,
    Wait,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanStep {
    pub id: String,
    pub action: PlanAction,
    #[serde(default)]
    pub tool: Option<String>,
    #[serde(default)]
    pub target: Option<String>,
    #[serde(default)]
    pub expected_revision: Option<String>,
    #[serde(default)]
    pub max_units: u64,
    #[serde(default)]
    pub required_evidence: Vec<String>,
    #[serde(default)]
    pub wait_condition: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelPlan {
    pub schema_version: u16,
    pub intent: String,
    pub steps: Vec<PlanStep>,
}

fn normalized_step_text(value: Option<&str>) -> String {
    value
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn repetition_signature(step: &PlanStep) -> String {
    serde_json::json!({
        "action": step.action,
        "tool": normalized_step_text(step.tool.as_deref()),
        "target": normalized_step_text(step.target.as_deref()),
        "expected_revision": normalized_step_text(step.expected_revision.as_deref()),
        "max_units": step.max_units,
        "required_evidence": step
            .required_evidence
            .iter()
            .map(|evidence| normalized_step_text(Some(evidence)))
            .collect::<Vec<_>>(),
        "wait_condition": normalized_step_text(step.wait_condition.as_deref()),
    })
    .to_string()
}

pub fn validate_plan_json(
    bytes: &[u8],
    known_tools: &BTreeSet<String>,
) -> Result<ModelPlan, ModelError> {
    if bytes.is_empty() || bytes.len() > MAX_MODEL_OUTPUT_BYTES {
        return Err(ModelError::InvalidPlan("plano vazio ou acima do limite"));
    }
    let plan: ModelPlan =
        serde_json::from_slice(bytes).map_err(|_| ModelError::InvalidPlan("JSON inválido"))?;
    if plan.schema_version != MODEL_CONTRACT_VERSION {
        return Err(ModelError::InvalidPlan("versão de esquema incompatível"));
    }
    if plan.intent.trim().is_empty() || plan.intent.len() > 240 {
        return Err(ModelError::InvalidPlan("intenção ausente ou longa demais"));
    }
    if plan.steps.is_empty() || plan.steps.len() > MAX_PLAN_STEPS {
        return Err(ModelError::InvalidPlan(
            "quantidade de passos fora do limite",
        ));
    }
    let mut ids = BTreeSet::new();
    let mut repetition_signatures = BTreeSet::new();
    for step in &plan.steps {
        if step.id.trim().is_empty() || step.id.len() > 80 || !ids.insert(step.id.clone()) {
            return Err(ModelError::InvalidPlan("passo sem ID único válido"));
        }
        if let Some(tool) = &step.tool {
            if !known_tools.contains(tool) {
                return Err(ModelError::InvalidPlan("ferramenta desconhecida"));
            }
        }
        if matches!(step.action, PlanAction::Act | PlanAction::Validate) && step.tool.is_none() {
            return Err(ModelError::InvalidPlan("ação sem ferramenta tipada"));
        }
        if step
            .target
            .as_deref()
            .is_some_and(|target| target.len() > 512)
            || step
                .expected_revision
                .as_deref()
                .is_some_and(|revision| revision.len() > 160)
            || step
                .wait_condition
                .as_deref()
                .is_some_and(|condition| condition.len() > 512)
        {
            return Err(ModelError::InvalidPlan("campo de passo acima do limite"));
        }
        if step.max_units > 1_000_000 {
            return Err(ModelError::InvalidPlan(
                "teto de unidades fora do permitido",
            ));
        }
        if matches!(step.action, PlanAction::Act | PlanAction::Verify)
            && step.required_evidence.is_empty()
        {
            return Err(ModelError::InvalidPlan("prova obrigatória ausente"));
        }
        if step.required_evidence.len() > 8
            || step
                .required_evidence
                .iter()
                .any(|evidence| evidence.trim().is_empty() || evidence.len() > 160)
        {
            return Err(ModelError::InvalidPlan("evidência fora do contrato"));
        }
        if matches!(step.action, PlanAction::Wait) != step.wait_condition.is_some() {
            return Err(ModelError::InvalidPlan("condição de espera inconsistente"));
        }
        let signature = repetition_signature(step);
        if repetition_signatures.contains(&signature) {
            return Err(ModelError::InvalidPlan(
                "passos repetidos sem novo alvo, revisão ou prova",
            ));
        }
        if matches!(step.action, PlanAction::Act | PlanAction::Wait) {
            repetition_signatures.clear();
        }
        repetition_signatures.insert(signature);
    }
    Ok(plan)
}

#[derive(Clone)]
pub struct OpenAiCompatibleAdapter {
    client: reqwest::Client,
    base_url: String,
    api_key: String,
}

impl fmt::Debug for OpenAiCompatibleAdapter {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("OpenAiCompatibleAdapter")
            .field("base_url", &self.base_url)
            .field("api_key", &"<redacted>")
            .finish()
    }
}

impl OpenAiCompatibleAdapter {
    pub fn new(base_url: String, api_key: String) -> Result<Self, ModelError> {
        let parsed = reqwest::Url::parse(&base_url)
            .map_err(|_| ModelError::InvalidRequest("URL do provedor real é inválida"))?;
        if parsed.scheme() != "https" || api_key.trim().is_empty() {
            return Err(ModelError::InvalidRequest(
                "provedor real exige HTTPS e credencial configurada",
            ));
        }
        if parsed.host_str().is_none()
            || !parsed.username().is_empty()
            || parsed.password().is_some()
        {
            return Err(ModelError::InvalidRequest(
                "URL do provedor não pode conter credencial ou host vazio",
            ));
        }
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .user_agent("fio-model-adapter/0.1")
            .build()
            .map_err(|_| ModelError::Unavailable)?;
        Ok(Self {
            client,
            base_url: base_url.trim_end_matches('/').to_string(),
            api_key,
        })
    }
}

impl ModelAdapter for OpenAiCompatibleAdapter {
    async fn complete(&self, request: &ModelRequest) -> Result<ModelResponse, ModelError> {
        let max_output_tokens = u32::try_from((request.max_output_bytes / 4).max(1))
            .unwrap_or(4096)
            .min(8192);
        let body = serde_json::json!({
            "model": request.model,
            "messages": [
                {"role": "system", "content": "Responda somente JSON válido conforme o contrato de plano do Fio."},
                {"role": "user", "content": request.prompt},
            ],
            "response_format": {"type": "json_object"},
            "max_tokens": max_output_tokens,
        });
        let response = self
            .client
            .post(format!("{}/chat/completions", self.base_url))
            .header(CONTENT_TYPE, "application/json")
            .header(AUTHORIZATION, format!("Bearer {}", self.api_key))
            .json(&body)
            .send()
            .await
            .map_err(|error| {
                if error.is_timeout() || error.is_connect() {
                    ModelError::Unavailable
                } else {
                    ModelError::InvalidResponse("falha de transporte")
                }
            })?;
        let status = response.status();
        let provider_operation_id = response
            .headers()
            .get("x-request-id")
            .and_then(|value| value.to_str().ok())
            .map(str::to_string);
        let mut response = response;
        let response_limit = request.max_output_bytes.saturating_add(64 * 1024);
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| ModelError::InvalidResponse("corpo ilegível"))?
        {
            if bytes.len().saturating_add(chunk.len()) > response_limit {
                return Err(ModelError::OutputTooLarge);
            }
            bytes.extend_from_slice(&chunk);
        }
        if !status.is_success() {
            return Err(ModelError::Provider {
                status: status.as_u16(),
                body_digest: hex::encode(Sha256::digest(&bytes)),
                body_bytes: bytes.len(),
            });
        }
        let mut parsed = parse_openai_compatible_response(&bytes)?;
        parsed.provider_operation_id = provider_operation_id;
        Ok(parsed)
    }
}

fn parse_openai_compatible_response(bytes: &[u8]) -> Result<ModelResponse, ModelError> {
    let value: serde_json::Value = serde_json::from_slice(bytes)
        .map_err(|_| ModelError::InvalidResponse("JSON de provedor inválido"))?;
    let content = value
        .pointer("/choices/0/message/content")
        .and_then(|content| content.as_str())
        .ok_or(ModelError::InvalidResponse("conteúdo ausente"))?
        .to_string();
    let finish_reason = value
        .pointer("/choices/0/finish_reason")
        .and_then(|reason| reason.as_str())
        .unwrap_or("")
        .to_string();
    let usage = value
        .get("usage")
        .ok_or(ModelError::InvalidResponse("consumo ausente"))?;
    Ok(ModelResponse {
        model: value
            .get("model")
            .and_then(|model| model.as_str())
            .ok_or(ModelError::InvalidResponse("modelo ausente"))?
            .to_string(),
        content,
        usage: ModelUsage {
            input_units: usage
                .get("prompt_tokens")
                .and_then(|units| units.as_u64())
                .ok_or(ModelError::InvalidResponse("tokens de entrada ausentes"))?,
            output_units: usage
                .get("completion_tokens")
                .and_then(|units| units.as_u64())
                .ok_or(ModelError::InvalidResponse("tokens de saída ausentes"))?,
            unit: "token".into(),
        },
        finish_reason,
        provider_operation_id: None,
    })
}

#[derive(Debug, Clone)]
pub enum DeterministicBehavior {
    ValidPlan,
    InvalidJson,
    Truncated,
    WrongModel,
    Unavailable,
    Delayed(Duration),
}

#[derive(Debug, Clone)]
pub struct DeterministicAdapter {
    pub behavior: DeterministicBehavior,
}

pub fn valid_plan_json() -> String {
    valid_plan_json_for_prompt("")
}

fn prompt_context_after(prompt: &str, marker: &str) -> Option<String> {
    let start = prompt.find(marker)? + marker.len();
    let tail = &prompt[start..];
    let end = tail.find('|').unwrap_or(tail.len());
    let value = tail[..end].trim().trim_end_matches(['.', ';', ']']).trim();
    if value.is_empty() {
        None
    } else {
        Some(value.chars().take(160).collect())
    }
}

pub fn valid_plan_json_for_prompt(prompt: &str) -> String {
    let lower = prompt.to_lowercase();
    if lower.contains("memoria_privada_proibida") {
        return "{not-json".to_string();
    }
    if lower.contains("resposta_repetitiva") {
        let repeated_step = |id: &str| {
            serde_json::json!({
                "id": id,
                "action": "validate",
                "tool": "project.read",
                "target": "mesmo alvo sem nova evidência",
                "max_units": 0,
                "required_evidence": ["mesma leitura"]
            })
        };
        return serde_json::json!({
            "schema_version": 1,
            "intent": "resposta repetitiva do modelo para prova de contenção",
            "steps": [
                repeated_step("ler-1"),
                repeated_step("ler-2"),
                {
                    "id": "esperar",
                    "action": "wait",
                    "wait_condition": "decisão humana após contenção"
                }
            ]
        })
        .to_string();
    }
    if lower.contains("observado:") || lower.contains("bug observado:") {
        let mut first_target = "condições do relato e estado autorizado do projeto".to_string();
        if let Some(memory) = prompt_context_after(prompt, "MEMÓRIA_AUTORIZADA:") {
            first_target.push_str("; memória autorizada: ");
            first_target.push_str(&memory);
        }
        if prompt.contains("PR_CONTEXTO") {
            first_target.push_str("; fato autorizado PR_CONTEXTO");
        }
        return serde_json::json!({
            "schema_version": 1,
            "intent": "reproduzir o bug observado e verificar o critério antes de autorizar ação externa",
            "steps": [
                {
                    "id": "ler",
                    "action": "observe",
                    "tool": "project.read",
                    "target": first_target,
                    "max_units": 0,
                    "required_evidence": ["condições do relato preservadas"]
                },
                {
                    "id": "propor",
                    "action": "propose",
                    "target": "separar bug observado de hipótese de causa antes da reprodução",
                    "max_units": 0,
                    "required_evidence": []
                },
                {
                    "id": "validar",
                    "action": "validate",
                    "tool": "project.read",
                    "target": "resultado esperado, critérios e prova exigida",
                    "max_units": 0,
                    "required_evidence": ["critérios ligados ao relato"]
                },
                {
                    "id": "agir",
                    "action": "act",
                    "tool": "project.read",
                    "target": "reprodução controlada somente leitura das condições autorizadas",
                    "max_units": 0,
                    "required_evidence": ["trilha de reprodução sem escrita"]
                },
                {
                    "id": "verificar",
                    "action": "verify",
                    "tool": "project.read",
                    "target": "prova esperada do critério de aceite",
                    "max_units": 0,
                    "required_evidence": ["prova verificável do critério"]
                },
                {
                    "id": "esperar",
                    "action": "wait",
                    "wait_condition": "revisão humana do resultado da reprodução"
                }
            ]
        })
        .to_string();
    }
    serde_json::json!({
        "schema_version": 1,
        "intent": "ler o projeto autorizado antes de propor ação",
        "steps": [
            {
                "id": "ler",
                "action": "validate",
                "tool": "project.read",
                "target": "projeto autorizado",
                "max_units": 0,
                "required_evidence": ["metadados lidos"]
            },
            {
                "id": "esperar",
                "action": "wait",
                "wait_condition": "evento externo nomeado"
            }
        ]
    })
    .to_string()
}

impl ModelAdapter for DeterministicAdapter {
    async fn complete(&self, request: &ModelRequest) -> Result<ModelResponse, ModelError> {
        if let DeterministicBehavior::Delayed(delay) = self.behavior {
            tokio::time::sleep(delay).await;
        }
        let (content, finish_reason) = match &self.behavior {
            DeterministicBehavior::ValidPlan | DeterministicBehavior::Delayed(_) => (
                valid_plan_json_for_prompt(&request.prompt),
                "stop".to_string(),
            ),
            DeterministicBehavior::InvalidJson => ("{not-json".into(), "stop".into()),
            DeterministicBehavior::Truncated => (valid_plan_json(), "length".into()),
            DeterministicBehavior::WrongModel => (valid_plan_json(), "stop".into()),
            DeterministicBehavior::Unavailable => return Err(ModelError::Unavailable),
        };
        Ok(ModelResponse {
            model: if matches!(self.behavior, DeterministicBehavior::WrongModel) {
                "outro-modelo".into()
            } else {
                request.model.clone()
            },
            content,
            usage: ModelUsage {
                input_units: 120,
                output_units: 30,
                unit: "token".into(),
            },
            finish_reason,
            provider_operation_id: Some("deterministic-test".into()),
        })
    }
}

pub fn request_for_test(prompt: &str) -> ModelRequest {
    ModelRequest {
        operation_id: Uuid::new_v4(),
        model: "modelo-teste-v1".into(),
        prompt: prompt.into(),
        max_input_bytes: MAX_MODEL_INPUT_BYTES,
        max_output_bytes: MAX_MODEL_OUTPUT_BYTES,
        timeout: Duration::from_secs(2),
        price_book: PriceBook {
            version: "precos-teste-2026-12-16".into(),
            currency: "USD".into(),
            usage_unit: "token".into(),
            input_micro_minor_per_million: 100_000_000,
            output_micro_minor_per_million: 300_000_000,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tools() -> BTreeSet<String> {
        ["project.read", "project.test_run"]
            .into_iter()
            .map(str::to_string)
            .collect()
    }

    #[tokio::test]
    async fn provedor_deterministico_retorna_plano_valido_e_recibo_sanitizado() {
        let invocation = invoke_model(
            &DeterministicAdapter {
                behavior: DeterministicBehavior::ValidPlan,
            },
            request_for_test("pedido sintético"),
            CancellationToken::new(),
        )
        .await
        .unwrap();
        let plan = validate_plan_json(invocation.content.as_bytes(), &tools()).unwrap();
        assert_eq!(plan.steps.len(), 2);
        assert_eq!(invocation.model, "modelo-teste-v1");
        assert_eq!(invocation.estimated_cost_minor_units, 1);
        let receipt = invocation.sanitized_receipt().to_string();
        assert!(!receipt.contains("pedido sintético"));
        assert!(receipt.contains("input_digest"));
    }

    #[tokio::test]
    async fn relato_observado_gera_ciclo_multietapas_dependente_do_prompt() {
        let invocation = invoke_model(
            &DeterministicAdapter {
                behavior: DeterministicBehavior::ValidPlan,
            },
            request_for_test("Observado: checkout falha às vezes. Hipótese: cache."),
            CancellationToken::new(),
        )
        .await
        .unwrap();
        let plan = validate_plan_json(invocation.content.as_bytes(), &tools()).unwrap();
        let actions = plan
            .steps
            .iter()
            .map(|step| step.action)
            .collect::<Vec<_>>();
        assert_eq!(
            actions,
            [
                PlanAction::Observe,
                PlanAction::Propose,
                PlanAction::Validate,
                PlanAction::Act,
                PlanAction::Verify,
                PlanAction::Wait,
            ]
        );
        assert!(plan.steps[3].required_evidence[0].contains("sem escrita"));
    }

    #[tokio::test]
    async fn contexto_autorizado_aparece_no_plano_e_memoria_privada_nao_vaza() {
        let invocation = invoke_model(
            &DeterministicAdapter {
                behavior: DeterministicBehavior::ValidPlan,
            },
            request_for_test(
                "Observado: checkout falha. [fato:pull_request:PR_CONTEXTO:17|open|sha abc] [memória:memoria-checkout|MEMÓRIA_AUTORIZADA: preservar intermitência|conversation@v1]",
            ),
            CancellationToken::new(),
        )
        .await
        .unwrap();
        let plan = validate_plan_json(invocation.content.as_bytes(), &tools()).unwrap();
        let target = plan.steps[0].target.as_deref().unwrap_or_default();
        assert!(
            target.contains("memória autorizada: preservar intermitência"),
            "{target}"
        );
        assert!(target.contains("PR_CONTEXTO"), "{target}");

        let leaked = invoke_model(
            &DeterministicAdapter {
                behavior: DeterministicBehavior::ValidPlan,
            },
            request_for_test("Observado: checkout falha. MEMORIA_PRIVADA_PROIBIDA"),
            CancellationToken::new(),
        )
        .await
        .unwrap();
        assert!(validate_plan_json(leaked.content.as_bytes(), &tools()).is_err());
    }

    #[tokio::test]
    async fn troca_silenciosa_saida_invalida_e_trucada_sao_recusadas() {
        for (behavior, expected) in [
            (DeterministicBehavior::WrongModel, ModelError::ModelMismatch),
            (
                DeterministicBehavior::Truncated,
                ModelError::OutputTruncated,
            ),
        ] {
            let error = invoke_model(
                &DeterministicAdapter { behavior },
                request_for_test("pedido"),
                CancellationToken::new(),
            )
            .await
            .unwrap_err();
            assert_eq!(error, expected);
        }
        let invocation = invoke_model(
            &DeterministicAdapter {
                behavior: DeterministicBehavior::InvalidJson,
            },
            request_for_test("pedido"),
            CancellationToken::new(),
        )
        .await
        .unwrap();
        assert!(validate_plan_json(invocation.content.as_bytes(), &tools()).is_err());
    }

    #[tokio::test]
    async fn cancelamento_timeout_e_indisponibilidade_tem_erros_tipados() {
        let cancellation = CancellationToken::new();
        cancellation.cancel();
        let error = invoke_model(
            &DeterministicAdapter {
                behavior: DeterministicBehavior::Delayed(Duration::from_secs(5)),
            },
            request_for_test("pedido"),
            cancellation,
        )
        .await
        .unwrap_err();
        assert_eq!(error, ModelError::Cancelled);

        let error = invoke_model(
            &DeterministicAdapter {
                behavior: DeterministicBehavior::Unavailable,
            },
            request_for_test("pedido"),
            CancellationToken::new(),
        )
        .await
        .unwrap_err();
        assert_eq!(error, ModelError::Unavailable);

        let mut request = request_for_test("pedido");
        request.timeout = Duration::from_millis(5);
        let error = invoke_model(
            &DeterministicAdapter {
                behavior: DeterministicBehavior::Delayed(Duration::from_secs(1)),
            },
            request,
            CancellationToken::new(),
        )
        .await
        .unwrap_err();
        assert_eq!(error, ModelError::Timeout);
    }

    #[tokio::test]
    async fn resposta_repetitiva_do_modelo_e_recusada_antes_de_qualquer_acao() {
        let invocation = invoke_model(
            &DeterministicAdapter {
                behavior: DeterministicBehavior::ValidPlan,
            },
            request_for_test("Observado: checkout falha. RESPOSTA_REPETITIVA"),
            CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(
            validate_plan_json(invocation.content.as_bytes(), &tools()),
            Err(ModelError::InvalidPlan(
                "passos repetidos sem novo alvo, revisão ou prova"
            ))
        );
    }

    #[test]
    fn passos_repetidos_com_ids_distintos_nao_passam() {
        let mut plan: serde_json::Value = serde_json::from_str(&valid_plan_json()).unwrap();
        let first = plan["steps"][0].clone();
        plan["steps"][0]["id"] = serde_json::json!("ler-1");
        let mut second = first;
        second["id"] = serde_json::json!("ler-2");
        plan["steps"].as_array_mut().unwrap().insert(1, second);
        assert_eq!(
            validate_plan_json(plan.to_string().as_bytes(), &tools()),
            Err(ModelError::InvalidPlan(
                "passos repetidos sem novo alvo, revisão ou prova"
            ))
        );
    }

    #[test]
    fn reobservar_o_mesmo_alvo_apos_espera_nomeada_e_permitido() {
        let mut plan: serde_json::Value = serde_json::from_str(&valid_plan_json()).unwrap();
        let mut first = plan["steps"][0].clone();
        first["action"] = serde_json::json!("observe");
        let wait = plan["steps"][1].clone();
        let mut again = first.clone();
        again["id"] = serde_json::json!("reobservar");
        plan["steps"] = serde_json::json!([first, wait, again]);
        assert!(validate_plan_json(plan.to_string().as_bytes(), &tools()).is_ok());
    }

    #[test]
    fn ferramenta_desconhecida_e_campos_inconsistentes_nao_passam() {
        let mut plan: serde_json::Value = serde_json::from_str(&valid_plan_json()).unwrap();
        plan["steps"][0]["tool"] = serde_json::json!("repo.merge");
        assert!(matches!(
            validate_plan_json(plan.to_string().as_bytes(), &tools()),
            Err(ModelError::InvalidPlan(_))
        ));

        let mut plan: serde_json::Value = serde_json::from_str(&valid_plan_json()).unwrap();
        plan["steps"][0]["action"] = serde_json::json!("wait");
        assert!(matches!(
            validate_plan_json(plan.to_string().as_bytes(), &tools()),
            Err(ModelError::InvalidPlan(_))
        ));
    }

    #[test]
    fn erro_do_provedor_e_somente_digest() {
        let error = ModelError::Provider {
            status: 500,
            body_digest: hex::encode(Sha256::digest(b"corpo com segredo")),
            body_bytes: 18,
        }
        .to_string();
        assert!(!error.contains("segredo"));
        assert!(error.contains("digest"));
    }

    #[tokio::test]
    async fn limites_de_entrada_e_saida_sao_aplicados() {
        let mut request = request_for_test("pedido");
        request.max_input_bytes = 4;
        assert_eq!(
            invoke_model(
                &DeterministicAdapter {
                    behavior: DeterministicBehavior::ValidPlan,
                },
                request,
                CancellationToken::new(),
            )
            .await
            .unwrap_err(),
            ModelError::InvalidRequest("entrada acima do limite")
        );

        let mut request = request_for_test("pedido");
        request.max_output_bytes = 8;
        assert_eq!(
            invoke_model(
                &DeterministicAdapter {
                    behavior: DeterministicBehavior::ValidPlan,
                },
                request,
                CancellationToken::new(),
            )
            .await
            .unwrap_err(),
            ModelError::OutputTooLarge
        );
    }

    struct UsageOverreportAdapter;

    impl ModelAdapter for UsageOverreportAdapter {
        async fn complete(&self, request: &ModelRequest) -> Result<ModelResponse, ModelError> {
            Ok(ModelResponse {
                model: request.model.clone(),
                content: "{}".into(),
                usage: ModelUsage {
                    input_units: 1,
                    output_units: 999,
                    unit: "token".into(),
                },
                finish_reason: "stop".into(),
                provider_operation_id: None,
            })
        }
    }

    #[tokio::test]
    async fn consumo_reportado_acima_do_contrato_e_recusado() {
        let mut request = request_for_test("pedido");
        request.max_output_bytes = 100;
        let error = invoke_model(&UsageOverreportAdapter, request, CancellationToken::new())
            .await
            .unwrap_err();
        assert_eq!(
            error,
            ModelError::InvalidResponse("consumo acima do limite do contrato")
        );
    }

    struct WrongUnitAdapter;

    impl ModelAdapter for WrongUnitAdapter {
        async fn complete(&self, request: &ModelRequest) -> Result<ModelResponse, ModelError> {
            Ok(ModelResponse {
                model: request.model.clone(),
                content: "{}".into(),
                usage: ModelUsage {
                    input_units: 1,
                    output_units: 1,
                    unit: "second".into(),
                },
                finish_reason: "stop".into(),
                provider_operation_id: None,
            })
        }
    }

    #[tokio::test]
    async fn unidade_de_consumo_divergente_e_recusada() {
        let error = invoke_model(
            &WrongUnitAdapter,
            request_for_test("pedido"),
            CancellationToken::new(),
        )
        .await
        .unwrap_err();
        assert_eq!(
            error,
            ModelError::InvalidResponse("unidade de consumo diverge do preço versionado")
        );
    }

    #[test]
    fn provedor_real_exige_https_e_credencial() {
        assert!(OpenAiCompatibleAdapter::new("http://localhost".into(), "segredo".into()).is_err());
        assert!(OpenAiCompatibleAdapter::new("https://provedor".into(), "".into()).is_err());
        assert!(
            OpenAiCompatibleAdapter::new("https://user:senha@provedor".into(), "segredo".into())
                .is_err()
        );
    }

    #[test]
    fn formato_openai_compativel_exige_modelo_uso_e_conteudo() {
        let valid = serde_json::json!({
            "model": "modelo-teste-v1",
            "choices": [{"finish_reason": "stop", "message": {"content": "{}"}}],
            "usage": {"prompt_tokens": 10, "completion_tokens": 2}
        })
        .to_string();
        let parsed = parse_openai_compatible_response(valid.as_bytes()).unwrap();
        assert_eq!(parsed.model, "modelo-teste-v1");
        assert_eq!(parsed.usage.input_units, 10);
        assert_eq!(parsed.usage.output_units, 2);

        let missing_usage = serde_json::json!({
            "model": "modelo-teste-v1",
            "choices": [{"finish_reason": "stop", "message": {"content": "{}"}}]
        })
        .to_string();
        assert!(parse_openai_compatible_response(missing_usage.as_bytes()).is_err());
    }
}
