use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CriterionState {
    Pending,
    Implemented,
    Validated,
    Regression,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfflineCriterion {
    pub id: &'static str,
    pub description: &'static str,
    pub state: CriterionState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyntheticClient {
    pub external_id: &'static str,
    pub display_name: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewState {
    Pending,
    Skipped,
    Completed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ScenarioEvent {
    PullRequestOpened {
        event_id: &'static str,
        number: u32,
        sha: &'static str,
    },
    ReviewReported {
        event_id: &'static str,
        pr_number: u32,
        sha: &'static str,
        skipped: bool,
    },
    ClientReplyReceived {
        event_id: &'static str,
        client_external_id: &'static str,
        body: &'static str,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventEffect {
    Applied,
    DuplicateIgnored,
    UnknownClientIgnored,
    WrongRevisionIgnored,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfflineEditingScenario {
    pub title: &'static str,
    pub workspace_slug: &'static str,
    pub expected_sha: &'static str,
    pub clients: Vec<SyntheticClient>,
    pub criteria: Vec<OfflineCriterion>,
    pub active_pr: Option<u32>,
    pub review_state: ReviewState,
    pub client_replies: BTreeMap<&'static str, &'static str>,
    pub outbound_messages: Vec<&'static str>,
    processed_events: BTreeSet<&'static str>,
}

impl OfflineEditingScenario {
    pub fn apply(&mut self, event: ScenarioEvent) -> EventEffect {
        let event_id = match &event {
            ScenarioEvent::PullRequestOpened { event_id, .. }
            | ScenarioEvent::ReviewReported { event_id, .. }
            | ScenarioEvent::ClientReplyReceived { event_id, .. } => *event_id,
        };
        if !self.processed_events.insert(event_id) {
            return EventEffect::DuplicateIgnored;
        }

        match event {
            ScenarioEvent::PullRequestOpened { number, sha, .. } => {
                if sha != self.expected_sha {
                    return EventEffect::WrongRevisionIgnored;
                }
                self.active_pr = Some(number);
                EventEffect::Applied
            }
            ScenarioEvent::ReviewReported { sha, skipped, .. } => {
                if sha != self.expected_sha {
                    return EventEffect::WrongRevisionIgnored;
                }
                self.review_state = if skipped {
                    ReviewState::Skipped
                } else {
                    ReviewState::Completed
                };
                EventEffect::Applied
            }
            ScenarioEvent::ClientReplyReceived {
                client_external_id,
                body,
                ..
            } => {
                if !self
                    .clients
                    .iter()
                    .any(|client| client.external_id == client_external_id)
                {
                    return EventEffect::UnknownClientIgnored;
                }
                self.client_replies.insert(client_external_id, body);
                EventEffect::Applied
            }
        }
    }
}

pub fn offline_editing_scenario() -> OfflineEditingScenario {
    OfflineEditingScenario {
        title: "Edição offline de orçamento",
        workspace_slug: "espaco-sintetico",
        expected_sha: "0123456789abcdef0123456789abcdef01234567",
        clients: vec![
            SyntheticClient {
                external_id: "cliente-a-sintetico",
                display_name: "Cliente A sintético",
            },
            SyntheticClient {
                external_id: "cliente-b-sintetico",
                display_name: "Cliente B sintético",
            },
        ],
        criteria: vec![
            OfflineCriterion {
                id: "C1",
                description: "R$ 920 permanece após fechar e reabrir sem rede",
                state: CriterionState::Pending,
            },
            OfflineCriterion {
                id: "C2",
                description: "Repetição da sincronização produz uma única mutação efetiva",
                state: CriterionState::Pending,
            },
            OfflineCriterion {
                id: "C3",
                description: "Edições em campos diferentes convergem",
                state: CriterionState::Pending,
            },
            OfflineCriterion {
                id: "C4",
                description: "Edição do mesmo campo exige escolha explícita",
                state: CriterionState::Pending,
            },
        ],
        active_pr: None,
        review_state: ReviewState::Pending,
        client_replies: BTreeMap::new(),
        outbound_messages: Vec::new(),
        processed_events: BTreeSet::new(),
    }
}

pub fn deterministic_events() -> Vec<ScenarioEvent> {
    vec![
        ScenarioEvent::PullRequestOpened {
            event_id: "evt-pr-40-opened",
            number: 40,
            sha: "0123456789abcdef0123456789abcdef01234567",
        },
        ScenarioEvent::ReviewReported {
            event_id: "evt-review-skipped",
            pr_number: 40,
            sha: "0123456789abcdef0123456789abcdef01234567",
            skipped: true,
        },
        ScenarioEvent::ClientReplyReceived {
            event_id: "evt-client-a-reply",
            client_external_id: "cliente-a-sintetico",
            body: "Ainda acontece ao reabrir sem rede.",
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::{
        CriterionState, EventEffect, ReviewState, ScenarioEvent, deterministic_events,
        offline_editing_scenario,
    };

    #[test]
    fn cenario_tem_quatro_criterios_e_dois_clientes_sinteticos() {
        let scenario = offline_editing_scenario();
        assert_eq!(scenario.criteria.len(), 4);
        assert_eq!(scenario.clients.len(), 2);
        assert_ne!(
            scenario.clients[0].external_id,
            scenario.clients[1].external_id
        );
        assert!(
            scenario
                .criteria
                .iter()
                .all(|criterion| criterion.state == CriterionState::Pending)
        );
    }

    #[test]
    fn eventos_deterministicos_nao_enviam_mensagens_e_dedupe_e_estavel() {
        let mut first = offline_editing_scenario();
        let events = deterministic_events();
        for event in events.iter().cloned() {
            assert_eq!(first.apply(event), EventEffect::Applied);
        }
        for event in events.iter().cloned() {
            assert_eq!(first.apply(event), EventEffect::DuplicateIgnored);
        }

        let mut second = offline_editing_scenario();
        for event in events {
            second.apply(event);
        }
        assert_eq!(first, second);
        assert_eq!(first.active_pr, Some(40));
        assert_eq!(first.review_state, ReviewState::Skipped);
        assert_eq!(first.client_replies.len(), 1);
        assert!(first.outbound_messages.is_empty());
    }

    #[test]
    fn cliente_desconhecido_e_revisao_errada_nao_tem_efeito() {
        let mut scenario = offline_editing_scenario();
        assert_eq!(
            scenario.apply(ScenarioEvent::ClientReplyReceived {
                event_id: "evt-desconhecido",
                client_external_id: "cliente-inexistente",
                body: "retorno",
            }),
            EventEffect::UnknownClientIgnored
        );
        assert_eq!(
            scenario.apply(ScenarioEvent::PullRequestOpened {
                event_id: "evt-sha-errado",
                number: 41,
                sha: "ffffffffffffffffffffffffffffffffffffffff",
            }),
            EventEffect::WrongRevisionIgnored
        );
        assert_eq!(scenario.active_pr, None);
        assert!(scenario.client_replies.is_empty());
    }
}
