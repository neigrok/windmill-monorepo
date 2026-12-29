use std::sync::Arc;

use domain::agent_client::{ClientId, RedirectUri};
use domain::batch::Batch;
use domain::consent::{Consent, ConsentRefused, ConsentRequest};
use domain::secrets::{Digest, Token};
use domain::tool_scope::McpResource;

use crate::action::{Action, AttemptError, Workbench};

pub struct ConsentDecision {
    pub session: Digest,
    pub request: ConsentRequest,
    pub is_approved: bool,
}

#[derive(Debug)]
pub enum DecisionOutcome {
    Approved { redirect: RedirectUri, code: Token },
    Declined { redirect: RedirectUri },
    // What was asked is judged again here, since the page it was shown on proves nothing.
    Refused(ConsentRefused),
    NobodySignedIn,
}

pub struct DecideConsent {
    workbench: Workbench,
    mcp: Arc<McpResource>,
}

impl DecideConsent {
    pub fn new(workbench: Workbench, mcp: Arc<McpResource>) -> Self {
        Self { workbench, mcp }
    }
}

impl Action for DecideConsent {
    type Input = ConsentDecision;
    type Outcome = DecisionOutcome;

    async fn attempt(&self, decision: &ConsentDecision) -> Result<DecisionOutcome, AttemptError> {
        let database = &self.workbench.database;
        let client = match ClientId::parse(&decision.request.client) {
            Some(client) => database.agent_clients().find(&client).await?,
            None => None,
        };
        let terms = match decision.request.terms(client.as_ref(), &self.mcp) {
            Ok(terms) => terms,
            Err(refused) => return Ok(DecisionOutcome::Refused(refused)),
        };

        let redirect = terms.redirect.clone();
        if !decision.is_approved {
            return Ok(DecisionOutcome::Declined { redirect });
        }

        let now = self.workbench.clock.now();
        let Some(signed_in) = self.workbench.find_signed_in(&decision.session, now).await? else {
            return Ok(DecisionOutcome::NobodySignedIn);
        };

        // The account is saved as it was, so a close at the same moment takes this code too.
        let code = self.workbench.mint.token();
        let mut batch = Batch::new();
        batch.save_account(signed_in.account().clone());
        batch.save_consent(Consent::new(
            code.digest(),
            terms,
            &signed_in,
            &self.mcp,
            now,
        ));
        database.commit(&batch, now).await?;

        Ok(DecisionOutcome::Approved { redirect, code })
    }
}
