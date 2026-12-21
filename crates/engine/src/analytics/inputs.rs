//! Accepted controls are different from provider starts and check receipts.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Input {
    Plan,
    Automate,
    PrepareRepair,
    Promote,
    PromoteRecovering,
    RecoverVerification,
    Continue,
    Approve,
    Decline,
    Answer,
    Edit,
    Ask,
    Execute,
    Checks,
    Review,
    ReviewAndRepair,
    Repair,
    Resolve,
    Retry,
    Pause,
    Resume,
    Cancel,
    Revoke,
    Publish,
    AutomaticCorrection,
    AutomaticRetry,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Origin {
    Operator,
    Test,
    Engine,
}

/// Scopes of a single grant overlap. Only operator_actions counts distinct
/// operator commands. Interventions are steering after the original request.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Inputs {
    pub operator_actions: u64,
    pub interventions: u64,
    pub policy_approvals: u64,
    pub execution_consents: u64,
    pub review_consents: u64,
    pub correction_consents: u64,
    pub clarification_answers: u64,
    pub plan_edits: u64,
    pub manual_retry_requests: u64,
    pub automatic_retries: u64,
    pub automatic_correction_batches: u64,
    pub automatic_plan_approvals: u64,
    pub test_actions: u64,
}

impl Input {
    pub fn begins_run(self) -> bool {
        matches!(
            self,
            Self::Plan
                | Self::Automate
                | Self::PrepareRepair
                | Self::Promote
                | Self::PromoteRecovering
        )
    }
}

impl Inputs {
    pub fn record(&mut self, origin: Origin, action: Input) {
        use Input::*;
        match origin {
            Origin::Test => self.test_actions += 1,
            Origin::Engine => match action {
                AutomaticCorrection => self.automatic_correction_batches += 1,
                AutomaticRetry => self.automatic_retries += 1,
                Approve => self.automatic_plan_approvals += 1,
                _ => {}
            },
            Origin::Operator => {
                self.operator_actions += 1;
                self.interventions += u64::from(matches!(
                    action,
                    Decline
                        | Answer
                        | Edit
                        | Ask
                        | Resolve
                        | Retry
                        | Revoke
                        | Cancel
                        | RecoverVerification
                ));
                self.policy_approvals += u64::from(action == Approve);
                self.execution_consents += u64::from(matches!(
                    action,
                    Automate | Promote | PromoteRecovering | Execute
                ));
                self.review_consents += u64::from(matches!(
                    action,
                    Automate
                        | Promote
                        | PromoteRecovering
                        | RecoverVerification
                        | Review
                        | ReviewAndRepair
                        | Repair
                ));
                self.correction_consents += u64::from(matches!(
                    action,
                    Automate | PromoteRecovering | RecoverVerification | ReviewAndRepair | Repair
                ));
                self.clarification_answers += u64::from(action == Answer);
                self.plan_edits += u64::from(action == Edit);
                self.manual_retry_requests += u64::from(action == Retry);
            }
        }
    }
}

#[test]
fn one_grant_has_multiple_scopes_and_test_commands_never_count_as_operator_input() {
    use Input::*;
    let mut inputs = Inputs::default();
    for action in [Automate, Approve, Answer, Edit, Retry] {
        inputs.record(Origin::Operator, action);
    }
    for action in [Execute, Repair, Answer] {
        inputs.record(Origin::Test, action);
    }
    for action in [AutomaticCorrection, Approve] {
        inputs.record(Origin::Engine, action);
    }
    assert_eq!(
        inputs,
        Inputs {
            operator_actions: 5,
            interventions: 3,
            policy_approvals: 1,
            execution_consents: 1,
            review_consents: 1,
            correction_consents: 1,
            clarification_answers: 1,
            plan_edits: 1,
            manual_retry_requests: 1,
            automatic_retries: 0,
            automatic_correction_batches: 1,
            automatic_plan_approvals: 1,
            test_actions: 3
        }
    );
}
