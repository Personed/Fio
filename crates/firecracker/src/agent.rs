use crate::contract::{WorkRequest, issue_credential, microvm_spec_from_work, now_unix};
use crate::{DestroyReceipt, FirecrackerError, FirecrackerOrchestrator, MicroVm, Result};
use fio_guest_protocol::{
    AgentProposal, AgentWorkContext, CONTROL_VSOCK_PORT, compute_proposal_auth, encode_frame,
    frame_payload_length,
};
use serde::Serialize;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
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
    pub kernel_image: PathBuf,
    pub rootfs_image: PathBuf,
}

#[derive(Debug, Serialize)]
pub struct AgentRunOutput {
    pub operation_id: Uuid,
    pub microvm_id: Uuid,
    pub proposal: AgentProposal,
    pub boot_config_ms: u128,
    pub channel_ms: u128,
    pub total_ms: u128,
    pub destroyed_at_epoch_seconds: u64,
}

async fn read_proposal(stream: &mut tokio::net::UnixStream) -> Result<AgentProposal> {
    let mut prefix = [0_u8; 4];
    stream.read_exact(&mut prefix).await?;
    let length = frame_payload_length(&prefix)
        .map_err(|error| FirecrackerError::InvalidApiResponse(error.into()))?;
    let mut payload = vec![0_u8; length];
    stream.read_exact(&mut payload).await?;
    serde_json::from_slice(&payload).map_err(|error| {
        FirecrackerError::InvalidApiResponse(format!("proposta inválida do convidado: {error}"))
    })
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

async fn exchange_with_agent(
    vm: &MicroVm,
    context: &AgentWorkContext,
) -> Result<(AgentProposal, u128)> {
    let started = Instant::now();
    let mut stream =
        crate::connect_control_channel(vm.jail_root(), CONTROL_VSOCK_PORT, Duration::from_secs(15))
            .await?;
    vm.touch_activity().await;
    let frame = encode_frame(context).map_err(|error| {
        FirecrackerError::InvalidApiResponse(format!("não serializou contexto: {error}"))
    })?;
    tokio::time::timeout(Duration::from_secs(5), stream.write_all(&frame))
        .await
        .map_err(|_| {
            FirecrackerError::InvalidApiResponse("tempo esgotado ao enviar contexto".into())
        })??;
    let proposal = tokio::time::timeout(Duration::from_secs(10), read_proposal(&mut stream))
        .await
        .map_err(|_| {
            FirecrackerError::InvalidApiResponse("tempo esgotado aguardando proposta".into())
        })??;
    vm.touch_activity().await;
    Ok((proposal, started.elapsed().as_millis()))
}

/// Executa uma microVM de agente ativo e sempre a destrói antes de retornar.
/// A proposta é somente a resposta estruturada do convidado; autorização e efeitos continuam no controle.
pub async fn run_agent_once(
    orchestrator: &FirecrackerOrchestrator,
    input: AgentRunInput,
) -> Result<AgentRunOutput> {
    if input.objective_summary.trim().is_empty() || input.objective_summary.len() > 2048 {
        return Err(FirecrackerError::InvalidSpec(
            "resumo do objetivo ausente ou acima do limite".into(),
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
    let exchange = exchange_with_agent(&vm, &context).await;
    let log_tail = crate::tail_text(&vm.jail_root().join("firecracker.log"), 12000).await;
    let microvm_id = vm.id();
    let receipt: DestroyReceipt = vm.destroy().await?;
    let (proposal, channel_ms) = exchange.map_err(|error| {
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
