use domain::batch::Batch;
use domain::connection::{Connection, ConnectionId, IssuedTokens, TokenPair};
use domain::consent::CodeExchange;

use crate::action::{Action, AttemptError, Workbench};

// An agent comes for its tokens with the code its person's yes left. Whatever it brings beside it, the code is spent.
pub struct ExchangeCode {
    workbench: Workbench,
}

impl ExchangeCode {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for ExchangeCode {
    type Input = CodeExchange;
    // None where the code opens nothing, which its bringer is told no more about.
    type Outcome = Option<IssuedTokens>;

    async fn attempt(&self, exchange: &CodeExchange) -> Result<Option<IssuedTokens>, AttemptError> {
        let database = &self.workbench.database;
        let now = self.workbench.clock.now();
        let Some(consent) = database.consents().find(&exchange.code).await? else {
            return Ok(None);
        };

        let mut batch = Batch::new();
        batch.spend_consent(consent.clone());

        let signed_in = self.workbench.find_signed_in(consent.session(), now).await?;
        let signed_in = signed_in.filter(|signed_in| {
            signed_in.account().id() == consent.account() && consent.is_answered_by(exchange, now)
        });
        let Some(signed_in) = signed_in else {
            database.commit(&batch, now).await?;
            return Ok(None);
        };

        let standing = database.connections().find(consent.account(), consent.client()).await?;
        let connection = match standing {
            Some(standing) if !standing.is_ended() => {
                let connection = standing.approved_again(&consent, now);
                batch.save_connection(connection.clone());
                connection
            }
            ended => {
                let id = ConnectionId::new(self.workbench.mint.id());
                let connection = Connection::new(id, &consent, ended.as_ref(), now);
                batch.begin_connection(connection.clone());
                connection
            }
        };

        let issued = IssuedTokens {
            access: self.workbench.mint.token(),
            refresh: self.workbench.mint.token(),
            scope: consent.scope().clone(),
        };
        batch.save_tokens(TokenPair::new(
            &issued,
            &connection,
            consent.resource(),
            now,
        ));

        // The account is saved as it was, so a close at the same moment ends this connection too.
        batch.save_account(signed_in.account().clone());
        database.commit(&batch, now).await?;

        Ok(Some(issued))
    }
}
