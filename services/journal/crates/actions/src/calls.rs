use std::sync::Arc;

use echoes::answers::Refusal;
use echoes::ids::AccountId;
use echoes::passages::Atoms;
use echoes::ports::{CallId, Curator, Pass, PassSigner, Segmenter};
use echoes::verdicts::{CuratorQuestion, Verdict};
use sync_server::ports::clock::Entropy;

// What one paid call asks, and which of the AI service's answers it is after.
pub trait PaidQuestion<A>: Sync {
    type Answer: Send;

    fn put(
        &self,
        ai_service: &A,
        pass: &Pass,
        call: &CallId,
    ) -> impl Future<Output = Result<Self::Answer, Refusal>> + Send;
}

// Where the ideas of a page start.
impl<A: Segmenter> PaidQuestion<A> for Atoms<'_> {
    type Answer = Vec<i64>;

    async fn put(&self, ai_service: &A, pass: &Pass, call: &CallId) -> Result<Vec<i64>, Refusal> {
        ai_service.find_starts(pass, call, &self.numbered()).await
    }
}

impl<A: Curator> PaidQuestion<A> for CuratorQuestion {
    type Answer = Vec<Verdict>;

    async fn put(
        &self,
        ai_service: &A,
        pass: &Pass,
        call: &CallId,
    ) -> Result<Vec<Verdict>, Refusal> {
        ai_service.judge(pass, call, self).await
    }
}

// Echoes' paid calls, each under a pass signed for it alone.
pub struct SignedCalls<P, A> {
    platform: Arc<P>,
    ai_service: Arc<A>,
    entropy: Arc<dyn Entropy>,
}

impl<P: PassSigner, A: Send + Sync> SignedCalls<P, A> {
    pub fn new(
        platform: Arc<P>,
        ai_service: Arc<A>,
        entropy: Arc<dyn Entropy>,
    ) -> SignedCalls<P, A> {
        SignedCalls {
            platform,
            ai_service,
            entropy,
        }
    }

    // The answer to one question. A call whose pass expired is signed for once more, and goes again by the same name.
    pub async fn ask<Q: PaidQuestion<A>>(
        &self,
        account: &AccountId,
        question: &Q,
    ) -> Result<Q::Answer, Refusal> {
        let mut random = [0; 16];
        self.entropy.fill(&mut random);
        let call = CallId::new(random);

        let pass = self.platform.sign(account).await?;
        match question.put(&self.ai_service, &pass, &call).await {
            Err(Refusal::PassExpired) => {}
            answer => return answer,
        }

        let pass = self.platform.sign(account).await?;
        question.put(&self.ai_service, &pass, &call).await
    }
}
