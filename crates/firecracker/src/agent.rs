use crate::contract::{WorkRequest, issue_credential, microvm_spec_from_work, now_unix};
use crate::{DestroyReceipt, FirecrackerError, FirecrackerOrchestrator, MicroVm, Result};
use fio_guest_protocol::{
    AgentProposal, AgentWorkContext, CONTROL_VSOCK_PORT, GuestFrame, HostFrame,
    compute_proposal_auth, encode_frame, frame_payload_length,
};
use fio_model::{
    ModelAdapter, ModelPlan, ModelRequest as ProviderModelRequest, PriceBook, invoke_model,
    validate_plan_json,
};
use serde::Serialize;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

fn constant_time_eq(left: &str, right: &str) -> bool {
    let left = left.as_bytes();
    let right = right.as_bytes();
    left.len() == right.len()
        && left
            .iter()
            .zip(right.iter())
            .fold(0_u8, |acc, (left, right)| acc | (left ^ right))
            == 0
}

pub struct AgentRunInput {
    pub workspace_id: Uuid,
    pub work: WorkRequest,
    pub objective_summary: String,
    pub control_secret: Vec<u8>,
    pub selected_model: String,
    pub price_book: PriceBook,
    pub known_tools: BTreeSet<String>,
    pub kernel_image: PathBuf,
    pub rootfs_image: PathBuf,
}

#[derive(Debug, Serialize)]
pub struct AgentRunOutput {
    pub operation_id: Uuid,
    pub microvm_id: Uuid,
    pub proposal: AgentProposal,
    pub model_receipt: Option<serde_json::Value>,
    pub model_plan: Option<ModelPlan>,
    pub boot_config_ms: u128,
    pub channel_ms: u128,
    pub total_ms: u128,
    pub destroyed_at_epoch_seconds: u64,
}

fn validate_proposal(
    proposal: &AgentProposal,
    operation_id: Uuid,
    lease_generation: u32,
    credential_token: &str,
) -> Result<()> {
    if proposal.operation_id != operation_id || proposal.lease_generation != lease_generation {
        return Err(FirecrackerError::InvalidApiResponse(
            "proposta retornou operação ou lease divergente".into(),
        ));
    }
    let expected_auth = compute_proposal_auth(
        credential_token,
        proposal.operation_id,
        proposal.lease_generation,
        &proposal.proposal_kind,
        &proposal.summary,
        proposal.restored_from_digest,
        &proposal.output_digest,
    );
    if !constant_time_eq(&expected_auth, &proposal.response_auth) {
        return Err(FirecrackerError::InvalidApiResponse(
            "autenticação da proposta do convidado diverge".into(),
        ));
    }
    Ok(())
}

async fn read_frame<T: serde::de::DeserializeOwned>(
    stream: &mut tokio::net::UnixStream,
) -> Result<T> {
    let mut prefix = [0_u8; 4];
    stream.read_exact(&mut prefix).await?;
    let length = frame_payload_length(&prefix)
        .map_err(|error| FirecrackerError::InvalidApiResponse(error.into()))?;
    let mut payload = vec![0_u8; length];
    stream.read_exact(&mut payload).await?;
    serde_json::from_slice(&payload).map_err(|error| {
        FirecrackerError::InvalidApiResponse(format!("quadro inválido do convidado: {error}"))
    })
}

async fn write_frame<T: serde::Serialize>(
    stream: &mut tokio::net::UnixStream,
    value: &T,
) -> Result<()> {
    let frame = encode_frame(value).map_err(|error| {
        FirecrackerError::InvalidApiResponse(format!("não serializou quadro: {error}"))
    })?;
    stream.write_all(&frame).await?;
    stream.flush().await?;
    Ok(())
}

async fn exchange_with_agent<A: ModelAdapter + Sync>(
    vm: &MicroVm,
    context: &AgentWorkContext,
    model_adapter: &A,
    price_book: &PriceBook,
    known_tools: &BTreeSet<String>,
) -> Result<(
    AgentProposal,
    u128,
    Option<serde_json::Value>,
    Option<ModelPlan>,
)> {
    let started = Instant::now();
    let mut stream =
        crate::connect_control_channel(vm.jail_root(), CONTROL_VSOCK_PORT, Duration::from_secs(15))
            .await?;
    vm.touch_activity().await;
    write_frame(&mut stream, &HostFrame::WorkContext(context.clone())).await?;

    let mut model_receipt = None;
    let mut model_plan = None;
    let mut answered_requests = BTreeSet::new();
    for _ in 0..6 {
        let frame: GuestFrame = tokio::time::timeout(
            Duration::from_secs(10),
            read_frame::<GuestFrame>(&mut stream),
        )
        .await
        .map_err(|_| {
            FirecrackerError::InvalidApiResponse("tempo esgotado aguardando convidado".into())
        })??;
        vm.touch_activity().await;
        match frame {
            GuestFrame::ModelRequest {
                request_id,
                model,
                prompt,
                max_output_bytes,
            } => {
                if !answered_requests.is_empty() {
                    return Err(FirecrackerError::InvalidApiResponse(
                        "convidado excedeu a cota de inferências do ciclo".into(),
                    ));
                }
                if !answered_requests.insert(request_id) {
                    return Err(FirecrackerError::InvalidApiResponse(
                        "pedido de modelo repetido no convidado".into(),
                    ));
                }
                if model != context.selected_model {
                    return Err(FirecrackerError::InvalidApiResponse(
                        "convidado tentou trocar o modelo selecionado".into(),
                    ));
                }
                if prompt.len() > 8 * 1024 || max_output_bytes == 0 || max_output_bytes > 8 * 1024 {
                    return Err(FirecrackerError::InvalidApiResponse(
                        "pedido de modelo fora dos limites do intermediário".into(),
                    ));
                }
                let invocation = invoke_model(
                    model_adapter,
                    ProviderModelRequest {
                        operation_id: context.operation_id,
                        model,
                        prompt,
                        max_input_bytes: 8 * 1024,
                        max_output_bytes,
                        timeout: Duration::from_secs(5),
                        price_book: price_book.clone(),
                    },
                    CancellationToken::new(),
                )
                .await
                .map_err(|error| {
                    FirecrackerError::InvalidApiResponse(format!(
                        "modelo selecionado indisponível ou inválido: {error}"
                    ))
                })?;
                let plan = validate_plan_json(invocation.content.as_bytes(), known_tools).map_err(
                    |error| {
                        FirecrackerError::InvalidApiResponse(format!(
                            "modelo retornou plano inválido: {error}"
                        ))
                    },
                )?;
                model_plan = Some(plan);
                model_receipt = Some(invocation.sanitized_receipt());
                write_frame(
                    &mut stream,
                    &HostFrame::ModelResult {
                        request_id,
                        content: Some(invocation.content),
                        error: None,
                    },
                )
                .await?;
            }
            GuestFrame::Proposal(proposal) => {
                return Ok((
                    proposal,
                    started.elapsed().as_millis(),
                    model_receipt,
                    model_plan,
                ));
            }
        }
    }
    Err(FirecrackerError::InvalidApiResponse(
        "convidado excedeu o número de quadros permitido".into(),
    ))
}

/// Executa uma microVM de agente ativo e sempre a destrói antes de retornar.
/// A proposta é somente a resposta estruturada do convidado; autorização e efeitos continuam no controle.
pub async fn run_agent_once<A: ModelAdapter + Sync>(
    orchestrator: &FirecrackerOrchestrator,
    input: AgentRunInput,
    model_adapter: &A,
) -> Result<AgentRunOutput> {
    if input.objective_summary.trim().is_empty() || input.objective_summary.len() > 2048 {
        return Err(FirecrackerError::InvalidSpec(
            "resumo do objetivo ausente ou acima do limite".into(),
        ));
    }
    if input.selected_model.trim().is_empty() || input.known_tools.is_empty() {
        return Err(FirecrackerError::InvalidSpec(
            "modelo selecionado e ferramentas conhecidas são obrigatórios".into(),
        ));
    }
    let mut spec = microvm_spec_from_work(
        &input.work,
        input.workspace_id,
        input.kernel_image,
        input.rootfs_image,
    )
    .map_err(|error| FirecrackerError::InvalidSpec(error.to_string()))?;
    spec.init_path = Some("/fio-agent".into());
    spec.vsock_port = Some(CONTROL_VSOCK_PORT);
    spec.validate()?;

    let operation_id = input.work.operation_id;
    let credential = issue_credential(&input.work, &input.control_secret, 1, 60, now_unix())
        .map_err(|error| FirecrackerError::InvalidSpec(error.to_string()))?;
    let context = AgentWorkContext {
        operation_id,
        lease_generation: credential.lease_generation,
        workspace_opaque: input.work.workspace_opaque.clone(),
        credential_token: credential.token,
        credential_expires_at_unix: credential.expires_at_unix,
        selected_model: input.selected_model.clone(),
        logical_state_digest: input
            .work
            .context
            .as_ref()
            .map(|context| context.logical_state_digest.clone()),
        objective_summary: input.objective_summary,
    };

    let started = Instant::now();
    let vm = orchestrator.create_microvm(spec).await?;
    let boot_config_ms = started.elapsed().as_millis();
    let exchange = exchange_with_agent(
        &vm,
        &context,
        model_adapter,
        &input.price_book,
        &input.known_tools,
    )
    .await;
    let log_tail = crate::tail_text(&vm.jail_root().join("firecracker.log"), 12000).await;
    let microvm_id = vm.id();
    let receipt: DestroyReceipt = vm.destroy().await?;
    let (proposal, channel_ms, model_receipt, model_plan) = exchange.map_err(|error| {
        if log_tail.trim().is_empty() {
            error
        } else {
            FirecrackerError::InvalidApiResponse(format!("{error}; log do convidado: {log_tail}"))
        }
    })?;
    validate_proposal(&proposal, operation_id, 1, &context.credential_token)?;
    Ok(AgentRunOutput {
        operation_id,
        microvm_id,
        proposal,
        model_receipt,
        model_plan,
        boot_config_ms,
        channel_ms,
        total_ms: started.elapsed().as_millis(),
        destroyed_at_epoch_seconds: receipt.destroyed_at_epoch_seconds,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::Digest;

    #[test]
    fn proposta_alterada_e_recusada() {
        let operation_id = Uuid::new_v4();
        let token = "token-sintetico";
        let output_digest = hex::encode(sha2::Sha256::digest(b"saida"));
        let auth = compute_proposal_auth(
            token,
            operation_id,
            1,
            "read_first",
            "resumo",
            false,
            &output_digest,
        );
        let mut proposal = AgentProposal {
            operation_id,
            lease_generation: 1,
            proposal_kind: "read_first".into(),
            summary: "resumo".into(),
            restored_from_digest: false,
            output_digest,
            response_auth: auth,
        };
        validate_proposal(&proposal, operation_id, 1, token).unwrap();
        proposal.summary.push('!');
        assert!(validate_proposal(&proposal, operation_id, 1, token).is_err());
    }
}
