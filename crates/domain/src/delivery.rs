use crate::GoalState;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt::Write as _;

pub type Revision = u32;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Money {
    pub amount_minor_units: u64,
    pub currency: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoalSpec {
    pub title: String,
    pub scope: String,
    pub criteria: Vec<String>,
    pub deadline_unix: Option<u64>,
    pub priority: i32,
    pub budget: Money,
    pub permissions: Vec<String>,
}

impl GoalSpec {
    pub fn validate(&self) -> Result<(), DomainError> {
        if self.title.trim().is_empty() {
            return Err(DomainError::InvalidSpec("título vazio"));
        }
        if self.scope.trim().is_empty() {
            return Err(DomainError::InvalidSpec("escopo vazio"));
        }
        if self.criteria.is_empty() {
            return Err(DomainError::InvalidSpec("objetivo sem critérios"));
        }
        if self
            .criteria
            .iter()
            .any(|criterion| criterion.trim().is_empty())
        {
            return Err(DomainError::InvalidSpec("critério vazio"));
        }
        if self.currency_is_empty() {
            return Err(DomainError::InvalidSpec("moeda vazia"));
        }
        Ok(())
    }

    fn currency_is_empty(&self) -> bool {
        self.budget.currency.trim().is_empty()
    }

    /// Digest canônico estável do contrato lógico do objetivo.
    /// Não é um segredo nem uma garantia criptográfica de integridade externa.
    pub fn digest(&self) -> String {
        let canonical = format!(
            "{}|{}|{}|{}|{}|{}|{}|{}",
            self.title,
            self.scope,
            self.criteria.join("\u{1f}"),
            self.deadline_unix
                .map(|deadline| deadline.to_string())
                .unwrap_or_default(),
            self.priority,
            self.budget.amount_minor_units,
            self.budget.currency,
            self.permissions.join("\u{1f}")
        );
        fnv1a64(canonical.as_bytes())
    }
}

fn fnv1a64(bytes: &[u8]) -> String {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WaitCondition {
    Event {
        selector: String,
        review_at_unix: u64,
    },
    Decision {
        decision_id: String,
        expires_at_unix: Option<u64>,
    },
}

impl WaitCondition {
    fn validate(&self) -> Result<(), DomainError> {
        match self {
            Self::Event { selector, .. } if selector.trim().is_empty() => {
                Err(DomainError::MissingWaitCondition)
            }
            Self::Decision { decision_id, .. } if decision_id.trim().is_empty() => {
                Err(DomainError::MissingWaitCondition)
            }
            _ => Ok(()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvidencePackage {
    pub goal_revision: Revision,
    pub spec_digest: String,
    pub criterion_ids: Vec<String>,
    pub artifact_digest: String,
    pub origin: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DemonstrationState {
    Draft,
    Eligible,
    Authorized,
    Sent,
    Expired,
    Revoked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientResponseState {
    NotRequested,
    Waiting,
    Accepted,
    ChangesRequested,
    Superseded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeploymentState {
    Unknown,
    Observed,
    Partial,
    Confirmed,
    Reverted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewStateBySource {
    Unknown,
    Pending,
    Skipped,
    Running,
    Unconfirmed,
    Failed,
    Completed,
    Obsolete,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientResponse {
    pub state: ClientResponseState,
    pub invitation_revision: Revision,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "payload", rename_all = "snake_case")]
pub enum GoalEventPayload {
    Created {
        spec: GoalSpec,
    },
    Transitioned {
        expected_revision: Revision,
        from: GoalState,
        to: GoalState,
        reason: String,
        wait: Option<WaitCondition>,
    },
    ScopeChanged {
        expected_revision: Revision,
        spec: GoalSpec,
        reason: String,
    },
    EvidenceAccepted {
        evidence: EvidencePackage,
    },
    ReviewRecorded {
        source: String,
        sha: String,
        state: ReviewStateBySource,
        reason: String,
    },
    DemonstrationChanged {
        state: DemonstrationState,
        revision: Revision,
        reason: String,
    },
    ClientResponseRecorded {
        response: ClientResponse,
    },
    DeploymentRecorded {
        environment: String,
        revision: Revision,
        state: DeploymentState,
    },
    ReopenedWithChanges {
        receipt_id: String,
        invitation_revision: Revision,
        reason: String,
        new_spec: GoalSpec,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoalEvent {
    pub sequence: u64,
    pub event_id: Option<String>,
    pub revision_before: Revision,
    pub revision_after: Revision,
    pub payload: GoalEventPayload,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventEnvelope {
    pub event_id: String,
    pub payload: GoalEventPayload,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyOutcome {
    Applied,
    DuplicateIgnored,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DomainError {
    InvalidSpec(&'static str),
    EventIdEmpty,
    RevisionConflict {
        expected: Revision,
        actual: Revision,
    },
    IllegalTransition {
        from: GoalState,
        to: GoalState,
    },
    MissingWaitCondition,
    WrongWaitCondition,
    MissingEvidence,
    IncompatibleEvidence,
    IncompleteEvidence,
    TerminalGoal,
    InvitationRevisionConflict,
    DuplicateReopenReceipt,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoalAggregate {
    pub goal_id: String,
    pub revision: Revision,
    pub state: GoalState,
    pub spec: GoalSpec,
    pub wait: Option<WaitCondition>,
    pub specification_revisions: Vec<GoalSpec>,
    pub accepted_evidence: Vec<EvidencePackage>,
    pub review_by_source_and_sha: BTreeMap<String, ReviewStateBySource>,
    pub demonstration_state: DemonstrationState,
    pub demonstration_revision: Revision,
    pub client_response: Option<ClientResponse>,
    pub client_response_history: Vec<ClientResponse>,
    pub deployments: BTreeMap<String, (Revision, DeploymentState)>,
    pub reopen_receipts: Vec<String>,
    pub history: Vec<GoalEvent>,
    processed_event_ids: Vec<String>,
}

impl GoalAggregate {
    pub fn create(goal_id: String, spec: GoalSpec) -> Result<Self, DomainError> {
        spec.validate()?;
        let mut aggregate = Self {
            goal_id,
            revision: 1,
            state: GoalState::Draft,
            specification_revisions: vec![spec.clone()],
            spec,
            wait: None,
            accepted_evidence: Vec::new(),
            review_by_source_and_sha: BTreeMap::new(),
            demonstration_state: DemonstrationState::Draft,
            demonstration_revision: 0,
            client_response: None,
            client_response_history: Vec::new(),
            deployments: BTreeMap::new(),
            reopen_receipts: Vec::new(),
            history: Vec::new(),
            processed_event_ids: Vec::new(),
        };
        let payload = GoalEventPayload::Created {
            spec: aggregate.spec.clone(),
        };
        aggregate.push_history(payload);
        Ok(aggregate)
    }

    pub fn replay(goal_id: String, events: &[GoalEvent]) -> Result<Option<Self>, DomainError> {
        let Some(first) = events.first() else {
            return Ok(None);
        };
        let GoalEventPayload::Created { spec } = &first.payload else {
            return Err(DomainError::MissingEvidence);
        };
        let mut aggregate = Self::create(goal_id, spec.clone())?;
        aggregate.history.clear();
        for event in events {
            if let Some(event_id) = &event.event_id {
                aggregate.processed_event_ids.push(event_id.clone());
            }
            aggregate.replay_one(event)?;
        }
        Ok(Some(aggregate))
    }

    pub fn apply(&mut self, envelope: EventEnvelope) -> Result<ApplyOutcome, DomainError> {
        if envelope.event_id.trim().is_empty() {
            return Err(DomainError::EventIdEmpty);
        }
        if self
            .processed_event_ids
            .iter()
            .any(|event_id| event_id == &envelope.event_id)
        {
            return Ok(ApplyOutcome::DuplicateIgnored);
        }
        let history_start = self.history.len();
        self.apply_payload(envelope.payload)?;
        for event in &mut self.history[history_start..] {
            if event.event_id.is_none() {
                event.event_id = Some(envelope.event_id.clone());
            }
        }
        self.processed_event_ids.push(envelope.event_id);
        Ok(ApplyOutcome::Applied)
    }

    fn apply_payload(&mut self, payload: GoalEventPayload) -> Result<(), DomainError> {
        match payload {
            GoalEventPayload::Created { .. } => Err(DomainError::IllegalTransition {
                from: self.state,
                to: GoalState::Draft,
            }),
            GoalEventPayload::Transitioned {
                expected_revision,
                from,
                to,
                reason,
                wait,
            } => {
                if from != self.state {
                    return Err(DomainError::IllegalTransition {
                        from: self.state,
                        to,
                    });
                }
                self.transition(expected_revision, to, reason, wait)
            }
            GoalEventPayload::ScopeChanged {
                expected_revision,
                spec,
                reason,
            } => self.change_scope(expected_revision, spec, reason),
            GoalEventPayload::EvidenceAccepted { evidence } => self.accept_evidence(evidence),
            GoalEventPayload::ReviewRecorded {
                source,
                sha,
                state,
                reason,
            } => {
                self.review_by_source_and_sha
                    .insert(format!("{source}@{sha}"), state);
                self.push_history(GoalEventPayload::ReviewRecorded {
                    source,
                    sha,
                    state,
                    reason,
                });
                Ok(())
            }
            GoalEventPayload::DemonstrationChanged {
                state,
                revision,
                reason,
            } => {
                self.demonstration_state = state;
                self.demonstration_revision = revision;
                self.push_history(GoalEventPayload::DemonstrationChanged {
                    state,
                    revision,
                    reason,
                });
                Ok(())
            }
            GoalEventPayload::ClientResponseRecorded { response } => {
                self.record_client_response(response)
            }
            GoalEventPayload::DeploymentRecorded {
                environment,
                revision,
                state,
            } => {
                self.deployments
                    .insert(environment.clone(), (revision, state));
                self.push_history(GoalEventPayload::DeploymentRecorded {
                    environment,
                    revision,
                    state,
                });
                Ok(())
            }
            GoalEventPayload::ReopenedWithChanges {
                receipt_id,
                invitation_revision,
                reason,
                new_spec,
            } => self.reopen_with_changes(receipt_id, invitation_revision, reason, new_spec),
        }
    }

    pub fn transition(
        &mut self,
        expected_revision: Revision,
        to: GoalState,
        reason: String,
        wait: Option<WaitCondition>,
    ) -> Result<(), DomainError> {
        self.expect_revision(expected_revision)?;
        if self.state.is_terminal() {
            return Err(DomainError::TerminalGoal);
        }
        if !self.state.can_transition_to(to) {
            return Err(DomainError::IllegalTransition {
                from: self.state,
                to,
            });
        }
        match (to, wait.as_ref()) {
            (GoalState::WaitingEvent, Some(WaitCondition::Event { .. }))
            | (GoalState::WaitingDecision, Some(WaitCondition::Decision { .. })) => {}
            (GoalState::WaitingEvent | GoalState::WaitingDecision, _) => {
                return Err(DomainError::MissingWaitCondition);
            }
            (_, Some(_)) => return Err(DomainError::WrongWaitCondition),
            (_, None) => {}
        }
        if let Some(condition) = &wait {
            condition.validate()?;
        }

        let from = self.state;
        self.state = to;
        self.wait = wait.clone();
        let revision_before = self.revision;
        self.revision += 1;
        self.push_history_between(
            GoalEventPayload::Transitioned {
                expected_revision,
                from,
                to,
                reason,
                wait,
            },
            revision_before,
            self.revision,
        );
        Ok(())
    }

    pub fn change_scope(
        &mut self,
        expected_revision: Revision,
        spec: GoalSpec,
        reason: String,
    ) -> Result<(), DomainError> {
        spec.validate()?;
        self.expect_revision(expected_revision)?;
        if self.state.is_terminal() {
            return Err(DomainError::TerminalGoal);
        }
        self.specification_revisions.push(spec.clone());
        self.spec = spec.clone();
        self.state = GoalState::Draft;
        self.wait = None;
        let revision_before = self.revision;
        self.revision += 1;
        self.push_history_between(
            GoalEventPayload::ScopeChanged {
                expected_revision,
                spec,
                reason,
            },
            revision_before,
            self.revision,
        );
        Ok(())
    }

    pub fn accept_evidence(&mut self, evidence: EvidencePackage) -> Result<(), DomainError> {
        if evidence.goal_revision != self.revision || evidence.spec_digest != self.spec.digest() {
            return Err(DomainError::IncompatibleEvidence);
        }
        if evidence.artifact_digest.trim().is_empty() || evidence.origin.trim().is_empty() {
            return Err(DomainError::MissingEvidence);
        }
        self.accepted_evidence.push(evidence.clone());
        self.push_history(GoalEventPayload::EvidenceAccepted { evidence });
        Ok(())
    }

    pub fn succeed_with_evidence(
        &mut self,
        expected_revision: Revision,
        evidence: EvidencePackage,
        reason: String,
    ) -> Result<(), DomainError> {
        if self.state != GoalState::Verifying {
            return Err(DomainError::IllegalTransition {
                from: self.state,
                to: GoalState::Succeeded,
            });
        }
        if evidence.criterion_ids.len() != self.spec.criteria.len()
            || !self
                .spec
                .criteria
                .iter()
                .all(|criterion| evidence.criterion_ids.contains(criterion))
        {
            return Err(DomainError::IncompleteEvidence);
        }
        self.accept_evidence(evidence)?;
        self.transition(expected_revision, GoalState::Succeeded, reason, None)
    }

    pub fn record_client_response(&mut self, response: ClientResponse) -> Result<(), DomainError> {
        if response.invitation_revision != self.demonstration_revision {
            return Err(DomainError::InvitationRevisionConflict);
        }
        if let Some(current) = self.client_response.take() {
            self.client_response_history.push(current);
        }
        self.client_response = Some(response.clone());
        self.push_history(GoalEventPayload::ClientResponseRecorded { response });
        Ok(())
    }

    pub fn reopen_with_changes(
        &mut self,
        receipt_id: String,
        invitation_revision: Revision,
        reason: String,
        new_spec: GoalSpec,
    ) -> Result<(), DomainError> {
        new_spec.validate()?;
        if receipt_id.trim().is_empty() {
            return Err(DomainError::EventIdEmpty);
        }
        if self
            .reopen_receipts
            .iter()
            .any(|known| known == &receipt_id)
        {
            return Err(DomainError::DuplicateReopenReceipt);
        }
        if invitation_revision != self.demonstration_revision {
            return Err(DomainError::InvitationRevisionConflict);
        }
        self.reopen_receipts.push(receipt_id.clone());
        self.demonstration_state = DemonstrationState::Revoked;
        if let Some(response) = self.client_response.take() {
            self.client_response_history.push(response);
        }
        self.client_response = Some(ClientResponse {
            state: ClientResponseState::ChangesRequested,
            invitation_revision,
            body: reason.clone(),
        });
        self.specification_revisions.push(new_spec.clone());
        self.spec = new_spec.clone();
        self.state = GoalState::Draft;
        self.wait = None;
        let revision_before = self.revision;
        self.revision += 1;
        self.push_history_between(
            GoalEventPayload::ReopenedWithChanges {
                receipt_id,
                invitation_revision,
                reason,
                new_spec,
            },
            revision_before,
            self.revision,
        );
        Ok(())
    }

    fn expect_revision(&self, expected: Revision) -> Result<(), DomainError> {
        if expected != self.revision {
            return Err(DomainError::RevisionConflict {
                expected,
                actual: self.revision,
            });
        }
        Ok(())
    }

    fn push_history(&mut self, payload: GoalEventPayload) {
        self.push_history_between(payload, self.revision, self.revision);
    }

    fn push_history_between(
        &mut self,
        payload: GoalEventPayload,
        revision_before: Revision,
        revision_after: Revision,
    ) {
        self.history.push(GoalEvent {
            sequence: self.history.len() as u64 + 1,
            event_id: None,
            revision_before,
            revision_after,
            payload,
        });
    }

    fn replay_one(&mut self, event: &GoalEvent) -> Result<(), DomainError> {
        self.history.push(event.clone());
        match &event.payload {
            GoalEventPayload::Created { spec } => {
                self.spec = spec.clone();
                self.revision = event.revision_after;
                self.state = GoalState::Draft;
            }
            GoalEventPayload::Transitioned { to, wait, .. } => {
                self.state = *to;
                self.wait = wait.clone();
                self.revision = event.revision_after;
            }
            GoalEventPayload::ScopeChanged { spec, .. } => {
                self.specification_revisions.push(spec.clone());
                self.spec = spec.clone();
                self.state = GoalState::Draft;
                self.wait = None;
                self.revision = event.revision_after;
            }
            GoalEventPayload::EvidenceAccepted { evidence } => {
                self.accepted_evidence.push(evidence.clone());
            }
            GoalEventPayload::ReviewRecorded {
                source, sha, state, ..
            } => {
                self.review_by_source_and_sha
                    .insert(format!("{source}@{sha}"), *state);
            }
            GoalEventPayload::DemonstrationChanged {
                state, revision, ..
            } => {
                self.demonstration_state = *state;
                self.demonstration_revision = *revision;
            }
            GoalEventPayload::ClientResponseRecorded { response } => {
                if let Some(current) = self.client_response.take() {
                    self.client_response_history.push(current);
                }
                self.client_response = Some(response.clone());
            }
            GoalEventPayload::DeploymentRecorded {
                environment,
                revision,
                state,
            } => {
                self.deployments
                    .insert(environment.clone(), (*revision, *state));
            }
            GoalEventPayload::ReopenedWithChanges {
                receipt_id,
                invitation_revision,
                reason,
                new_spec,
            } => {
                self.reopen_receipts.push(receipt_id.clone());
                self.demonstration_state = DemonstrationState::Revoked;
                if let Some(response) = self.client_response.take() {
                    self.client_response_history.push(response);
                }
                self.client_response = Some(ClientResponse {
                    state: ClientResponseState::ChangesRequested,
                    invitation_revision: *invitation_revision,
                    body: reason.clone(),
                });
                self.specification_revisions.push(new_spec.clone());
                self.spec = new_spec.clone();
                self.state = GoalState::Draft;
                self.wait = None;
                self.revision = event.revision_after;
            }
        }
        Ok(())
    }
}

pub fn format_state_reason(state: GoalState, reason: &str) -> String {
    let mut text = format!("{state:?}");
    if !reason.is_empty() {
        let _ = write!(text, ": {reason}");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::GoalState;

    fn spec(title: &str) -> GoalSpec {
        GoalSpec {
            title: title.into(),
            scope: "editar orçamento offline".into(),
            criteria: vec!["C1".into(), "C2".into()],
            deadline_unix: Some(1_800_000_000),
            priority: 100,
            budget: Money {
                amount_minor_units: 500,
                currency: "USD".into(),
            },
            permissions: vec!["repo:read".into()],
        }
    }

    fn aggregate() -> GoalAggregate {
        GoalAggregate::create("goal-1".into(), spec("objetivo")).unwrap()
    }

    fn evidence(goal: &GoalAggregate) -> EvidencePackage {
        EvidencePackage {
            goal_revision: goal.revision,
            spec_digest: goal.spec.digest(),
            criterion_ids: goal.spec.criteria.clone(),
            artifact_digest: "sha256:evidence".into(),
            origin: "teste-controlado".into(),
        }
    }

    fn envelope(id: &str, payload: GoalEventPayload) -> EventEnvelope {
        EventEnvelope {
            event_id: id.into(),
            payload,
        }
    }

    #[test]
    fn objetivo_contem_criterios_escopo_prazo_prioridade_orcamento_e_permissoes() {
        let goal = aggregate();
        assert_eq!(goal.spec.criteria.len(), 2);
        assert!(!goal.spec.scope.is_empty());
        assert!(goal.spec.deadline_unix.is_some());
        assert_eq!(goal.spec.priority, 100);
        assert_eq!(goal.spec.budget.currency, "USD");
        assert_eq!(goal.spec.permissions, vec!["repo:read"]);
    }

    #[test]
    fn exaustivamente_rejeita_transicoes_de_estado_nao_documentadas() {
        let states = [
            GoalState::Draft,
            GoalState::Ready,
            GoalState::Running,
            GoalState::WaitingEvent,
            GoalState::WaitingDecision,
            GoalState::Paused,
            GoalState::Verifying,
            GoalState::Succeeded,
            GoalState::Failed,
            GoalState::Cancelled,
        ];
        for from in states {
            for to in states {
                let wait = match to {
                    GoalState::WaitingEvent => Some(WaitCondition::Event {
                        selector: "check:build@sha".into(),
                        review_at_unix: 1,
                    }),
                    GoalState::WaitingDecision => Some(WaitCondition::Decision {
                        decision_id: "decisao".into(),
                        expires_at_unix: Some(1),
                    }),
                    _ => None,
                };
                let mut goal = aggregate();
                goal.state = from;
                let result = goal.transition(goal.revision, to, "teste".into(), wait);
                if from.can_transition_to(to) && !from.is_terminal() {
                    assert!(result.is_ok(), "transição documentada {from:?}->{to:?}");
                } else {
                    assert!(result.is_err(), "transição inválida {from:?}->{to:?}");
                }
            }
        }
    }

    #[test]
    fn espera_exige_condicao_de_retomada_e_transicao_valida_revisao() {
        let mut goal = aggregate();
        goal.transition(1, GoalState::Ready, "aprovado".into(), None)
            .unwrap();
        goal.transition(2, GoalState::Running, "iniciar".into(), None)
            .unwrap();
        assert_eq!(
            goal.transition(3, GoalState::WaitingEvent, "aguardar".into(), None),
            Err(DomainError::MissingWaitCondition)
        );
        assert_eq!(
            goal.transition(
                99,
                GoalState::WaitingEvent,
                "aguardar".into(),
                Some(WaitCondition::Event {
                    selector: "check".into(),
                    review_at_unix: 10,
                }),
            ),
            Err(DomainError::RevisionConflict {
                expected: 99,
                actual: 3
            })
        );
        goal.transition(
            3,
            GoalState::WaitingEvent,
            "aguardar".into(),
            Some(WaitCondition::Event {
                selector: "check:build@sha".into(),
                review_at_unix: 10,
            }),
        )
        .unwrap();
        assert!(matches!(goal.wait, Some(WaitCondition::Event { .. })));
    }

    #[test]
    fn conclusao_exige_evidencia_compativel_e_completa() {
        let mut goal = aggregate();
        goal.transition(1, GoalState::Ready, "aprovado".into(), None)
            .unwrap();
        goal.transition(2, GoalState::Running, "iniciar".into(), None)
            .unwrap();
        goal.transition(3, GoalState::Verifying, "verificar".into(), None)
            .unwrap();

        let mut wrong = evidence(&goal);
        wrong.goal_revision += 1;
        assert!(matches!(
            goal.succeed_with_evidence(4, wrong, "concluir".into()),
            Err(DomainError::IncompatibleEvidence)
        ));

        let mut incomplete = evidence(&goal);
        incomplete.criterion_ids.pop();
        assert!(matches!(
            goal.succeed_with_evidence(4, incomplete, "concluir".into()),
            Err(DomainError::IncompleteEvidence)
        ));

        goal.succeed_with_evidence(4, evidence(&goal), "concluir".into())
            .unwrap();
        assert_eq!(goal.state, GoalState::Succeeded);
    }

    #[test]
    fn pausa_cancelamento_e_escopo_preservam_fatos_anteriores() {
        let mut goal = aggregate();
        goal.transition(1, GoalState::Ready, "aprovado".into(), None)
            .unwrap();
        goal.transition(2, GoalState::Paused, "pausa humana".into(), None)
            .unwrap();
        assert!(goal.history.iter().any(|event| matches!(
            event.payload,
            GoalEventPayload::Transitioned {
                to: GoalState::Paused,
                ..
            }
        )));

        goal.transition(3, GoalState::Ready, "retomar".into(), None)
            .unwrap();
        let new_spec = spec("objetivo com escopo alterado");
        let history_before = goal.history.len();
        goal.change_scope(4, new_spec, "novo combinado".into())
            .unwrap();
        assert_eq!(goal.state, GoalState::Draft);
        assert_eq!(goal.specification_revisions.len(), 2);
        assert!(goal.history.len() > history_before);
    }

    #[test]
    fn dimensoes_sao_independentes_e_reabertura_preserva_historico() {
        let mut goal = aggregate();
        goal.apply(envelope(
            "evt-demo",
            GoalEventPayload::DemonstrationChanged {
                state: DemonstrationState::Sent,
                revision: 7,
                reason: "enviada".into(),
            },
        ))
        .unwrap();
        goal.apply(envelope(
            "evt-aceite",
            GoalEventPayload::ClientResponseRecorded {
                response: ClientResponse {
                    state: ClientResponseState::Accepted,
                    invitation_revision: 7,
                    body: "aceito".into(),
                },
            },
        ))
        .unwrap();
        goal.apply(envelope(
            "evt-deploy",
            GoalEventPayload::DeploymentRecorded {
                environment: "producao".into(),
                revision: 7,
                state: DeploymentState::Confirmed,
            },
        ))
        .unwrap();

        assert!(matches!(
            goal.record_client_response(ClientResponse {
                state: ClientResponseState::ChangesRequested,
                invitation_revision: 6,
                body: "versão errada".into(),
            }),
            Err(DomainError::InvitationRevisionConflict)
        ));

        goal.reopen_with_changes(
            "receipt-1".into(),
            7,
            "cliente relatou persistência".into(),
            spec("nova revisão da entrega"),
        )
        .unwrap();
        assert_eq!(goal.state, GoalState::Draft);
        assert_eq!(goal.demonstration_state, DemonstrationState::Revoked);
        assert_eq!(
            goal.deployments.get("producao"),
            Some(&(7, DeploymentState::Confirmed))
        );
        assert!(
            goal.client_response_history
                .iter()
                .any(|response| response.state == ClientResponseState::Accepted)
        );
        assert!(matches!(
            goal.reopen_with_changes("receipt-1".into(), 7, "duplicado".into(), spec("duplicado"),),
            Err(DomainError::DuplicateReopenReceipt)
        ));
    }

    #[test]
    fn replay_reconstroi_dimensoes_apos_reabertura() {
        let mut goal = aggregate();
        goal.apply(envelope(
            "evt-demo",
            GoalEventPayload::DemonstrationChanged {
                state: DemonstrationState::Sent,
                revision: 7,
                reason: "enviada".into(),
            },
        ))
        .unwrap();
        goal.apply(envelope(
            "evt-aceite",
            GoalEventPayload::ClientResponseRecorded {
                response: ClientResponse {
                    state: ClientResponseState::Accepted,
                    invitation_revision: 7,
                    body: "aceito".into(),
                },
            },
        ))
        .unwrap();
        goal.apply(envelope(
            "evt-reabertura",
            GoalEventPayload::ReopenedWithChanges {
                receipt_id: "receipt-1".into(),
                invitation_revision: 7,
                reason: "problema persiste".into(),
                new_spec: spec("nova revisão"),
            },
        ))
        .unwrap();

        let replayed = GoalAggregate::replay("goal-1".into(), &goal.history)
            .unwrap()
            .unwrap();
        assert_eq!(replayed.client_response, goal.client_response);
        assert_eq!(
            replayed.client_response_history,
            goal.client_response_history
        );
        assert_eq!(replayed.demonstration_state, goal.demonstration_state);
        assert_eq!(replayed.spec, goal.spec);
        assert_eq!(replayed.revision, goal.revision);
        assert_eq!(replayed.history, goal.history);
    }

    #[test]
    fn aplicacao_idempotente_e_replay_deterministico() {
        let mut goal = aggregate();
        let transition = envelope(
            "evt-ready",
            GoalEventPayload::Transitioned {
                expected_revision: 1,
                from: GoalState::Draft,
                to: GoalState::Ready,
                reason: "pronto".into(),
                wait: None,
            },
        );
        assert_eq!(
            goal.apply(transition.clone()).unwrap(),
            ApplyOutcome::Applied
        );
        assert_eq!(
            goal.apply(transition).unwrap(),
            ApplyOutcome::DuplicateIgnored
        );

        let replayed = GoalAggregate::replay("goal-1".into(), &goal.history)
            .unwrap()
            .unwrap();
        assert_eq!(replayed.state, goal.state);
        assert_eq!(replayed.revision, goal.revision);
        assert_eq!(replayed.spec, goal.spec);
        assert_eq!(replayed.history, goal.history);
        let mut replayed = replayed;
        assert_eq!(
            replayed
                .apply(envelope(
                    "evt-ready",
                    GoalEventPayload::Transitioned {
                        expected_revision: 1,
                        from: GoalState::Draft,
                        to: GoalState::Ready,
                        reason: "pronto".into(),
                        wait: None,
                    },
                ))
                .unwrap(),
            ApplyOutcome::DuplicateIgnored
        );
    }
}
