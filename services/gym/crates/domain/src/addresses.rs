use crate::ids::RoutineProposalId;
use crate::share::ShareToken;

// The web app's addresses on its origin: a proposal a person has to settle, and a workout someone was sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppOrigin(String);

impl AppOrigin {
    pub fn new(origin: &str) -> AppOrigin {
        AppOrigin(origin.trim_end_matches('/').to_owned())
    }

    pub fn proposal_url(&self, proposal: &RoutineProposalId) -> String {
        format!("{}/#/gym/proposals/{}", self.0, proposal.as_str())
    }

    pub fn share_url(&self, token: &ShareToken) -> String {
        format!("{}/#/gym/shared/{}", self.0, token.as_str())
    }
}
