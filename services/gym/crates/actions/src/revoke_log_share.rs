use binding::door::held_account::HeldAccount;
use binding::door::write_action::{Decided, Undecided, WriteAction, Written};
use product_gym::ids::LogShareId;

// Ends a link to the log. One that is over, or was never made, is done with already.
pub struct RevokeLogShareAction(LogShareId);

impl RevokeLogShareAction {
    pub fn new(share: LogShareId) -> Self {
        Self(share)
    }
}

impl WriteAction for RevokeLogShareAction {
    type Answer = ();

    const NAME: &'static str = "revoke_log_share";

    async fn decide<A: HeldAccount>(&self, account: &mut A) -> Result<Decided<()>, Undecided> {
        account.revoke_log_share(&self.0).await?;

        Ok(Decided::new((), Written::Nothing))
    }
}
