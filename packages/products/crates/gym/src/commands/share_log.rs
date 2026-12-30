use crate::errors::{RecordRef, Refusal};
use crate::ids::LogShareId;
use crate::share::{LogShare, ShareMode, ShareScope, ShareToken};
use crate::time::EpochMillis;

// A link to the log as its owner asks for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShareLog {
    id: LogShareId,
    mode: ShareMode,
    scope: ShareScope,
}

impl ShareLog {
    pub fn new(id: LogShareId, mode: ShareMode, scope: ShareScope) -> ShareLog {
        ShareLog { id, mode, scope }
    }

    pub fn id(&self) -> &LogShareId {
        &self.id
    }

    pub fn mode(&self) -> ShareMode {
        self.mode
    }

    // The link already made under the id, where it still opens and is the one asked for.
    pub fn standing(
        &self,
        held: Option<LogShare>,
        now: EpochMillis,
    ) -> Result<Option<LogShare>, Refusal> {
        let Some(held) = held else {
            return Ok(None);
        };
        if !held.is_live(now) {
            return Err(Refusal::LogShareOver(self.id.clone()));
        }
        if (held.mode(), held.scope()) != (self.mode, self.scope) {
            return Err(Refusal::IdTaken(RecordRef::LogShare(self.id.clone())));
        }

        Ok(Some(held))
    }

    pub fn minted(&self, token: ShareToken, now: EpochMillis) -> LogShare {
        let expires_at = now.after(ShareToken::LIFETIME);
        LogShare::new(
            self.id.clone(),
            token,
            self.mode,
            self.scope,
            now,
            expires_at,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::Period;

    #[test]
    fn asking_again_for_a_link_answers_it_and_its_id_makes_no_other_not_even_once_it_is_over() {
        let now = EpochMillis::new(1_800_000_000_000);
        let id = LogShareId::new("log-link-1").unwrap();
        let january = Period::new(EpochMillis::new(1_000), EpochMillis::new(2_000)).unwrap();
        let asked = ShareLog::new(id.clone(), ShareMode::Live, ShareScope::Range(january));
        let whole = ShareLog::new(id.clone(), ShareMode::Live, ShareScope::All);
        let snapshot = ShareLog::new(id, ShareMode::Snapshot, ShareScope::Range(january));

        let made = asked.minted(ShareToken::minted(&[7; 32]), now);
        let last = EpochMillis::new(made.expires_at().millis() - 1);
        let again = |asked: &ShareLog, held: LogShare, now: EpochMillis| {
            asked.standing(Some(held), now).map_err(|refusal| refusal.to_string())
        };
        let taken = "log link log-link-1 is there already and is not the one sent";
        let over = "log link log-link-1 is over, and its id opens no other";

        assert_eq!(asked.standing(None, now), Ok(None));
        assert_eq!(
            made.expires_at().since(made.created_at()),
            ShareToken::LIFETIME
        );
        assert_eq!(again(&asked, made.clone(), last), Ok(Some(made.clone())));
        assert_eq!(
            [
                again(&whole, made.clone(), now),
                again(&snapshot, made.clone(), now),
                again(&asked, made.clone(), made.expires_at()),
                again(&asked, made.with_revoked(true), now),
            ],
            [taken, taken, over, over].map(|refused| Err(refused.to_owned()))
        );
    }
}
