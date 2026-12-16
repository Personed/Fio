pub mod delivery;
pub mod scenario;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GoalState {
    Draft,
    Ready,
    Running,
    WaitingEvent,
    WaitingDecision,
    Paused,
    Verifying,
    Succeeded,
    Failed,
    Cancelled,
}

impl GoalState {
    pub fn can_transition_to(self, next: Self) -> bool {
        use GoalState::*;
        match self {
            Draft => matches!(next, Ready | Cancelled),
            Ready => matches!(next, Running | Paused | Cancelled),
            Running => matches!(
                next,
                WaitingEvent | WaitingDecision | Paused | Verifying | Failed | Cancelled
            ),
            WaitingEvent => matches!(next, Ready | WaitingDecision | Paused | Cancelled),
            WaitingDecision => matches!(next, Ready | Paused | Cancelled),
            Paused => matches!(next, Ready | Cancelled),
            Verifying => matches!(
                next,
                Succeeded | Ready | WaitingDecision | Paused | Failed | Cancelled
            ),
            Succeeded | Failed | Cancelled => false,
        }
    }

    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Succeeded | Self::Failed | Self::Cancelled)
    }
}

#[cfg(test)]
mod tests {
    use super::GoalState;

    #[test]
    fn permite_fluxo_minimo_de_observacao() {
        assert!(GoalState::Draft.can_transition_to(GoalState::Ready));
        assert!(GoalState::Ready.can_transition_to(GoalState::Running));
        assert!(GoalState::Running.can_transition_to(GoalState::WaitingEvent));
        assert!(GoalState::WaitingEvent.can_transition_to(GoalState::Ready));
    }

    #[test]
    fn nao_permite_sair_de_estado_terminal() {
        assert!(!GoalState::Succeeded.can_transition_to(GoalState::Ready));
        assert!(!GoalState::Failed.can_transition_to(GoalState::Running));
        assert!(!GoalState::Cancelled.can_transition_to(GoalState::Paused));
    }
}
