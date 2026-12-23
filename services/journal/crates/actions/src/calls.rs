use std::sync::Arc;

use echoes::answers::Refusal;
use echoes::ids::AccountId;
use echoes::ports::{CallId, Curator, PassSigner, Segmenter};
use echoes::verdicts::{CuratorQuestion, Verdict};
use sync_server::ports::clock::Entropy;

// Echoes' two paid calls, each under a pass signed for it alone. One whose pass expired is signed for once more, and goes again by the same name.
pub struct SignedCalls<M> {
    models: Arc<M>,
    entropy: Arc<dyn Entropy>,
}

impl<M> SignedCalls<M>
where
    M: PassSigner + Segmenter + Curator,
{
    pub fn new(models: Arc<M>, entropy: Arc<dyn Entropy>) -> SignedCalls<M> {
        SignedCalls { models, entropy }
    }

    pub async fn find_starts(
        &self,
        account: &AccountId,
        numbered_atoms: &str,
    ) -> Result<Vec<i64>, Refusal> {
        let call = self.name_call();
        let pass = self.models.sign(account).await?;
        let answer = self.models.find_starts(&pass, &call, numbered_atoms).await;
        if answer != Err(Refusal::PassExpired) {
            return answer;
        }

        let pass = self.models.sign(account).await?;
        self.models.find_starts(&pass, &call, numbered_atoms).await
    }

    pub async fn judge(
        &self,
        account: &AccountId,
        question: &CuratorQuestion,
    ) -> Result<Vec<Verdict>, Refusal> {
        let call = self.name_call();
        let pass = self.models.sign(account).await?;
        let answer = self.models.judge(&pass, &call, question).await;
        if answer != Err(Refusal::PassExpired) {
            return answer;
        }

        let pass = self.models.sign(account).await?;
        self.models.judge(&pass, &call, question).await
    }

    fn name_call(&self) -> CallId {
        let mut random = [0; 16];
        self.entropy.fill(&mut random);

        CallId::new(random)
    }
}
