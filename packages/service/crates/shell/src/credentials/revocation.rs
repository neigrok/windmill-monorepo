use std::sync::Arc;

use sync_server::live::hub::LiveHub;
use sync_server::ports::principal::SessionId;

use crate::credentials::cache::CredentialCache;
use crate::credentials::credential::{CredentialId, CredentialSource};

// A credential ended here: its cached answers dropped, then its session's sockets closed.
pub struct Revocation<S> {
    credentials: Arc<CredentialCache<S>>,
    hub: Arc<LiveHub>,
}

impl<S: CredentialSource> Revocation<S> {
    pub fn new(credentials: Arc<CredentialCache<S>>, hub: Arc<LiveHub>) -> Self {
        Self { credentials, hub }
    }

    // The cache first, so an upgrade under way finds neither its answer nor its socket.
    pub fn revoke(&self, credential: &CredentialId) {
        self.credentials.revoke(credential);
        self.hub.revoke(&SessionId::new(credential.as_str()));
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use sync_core::clock::EpochMs;
    use sync_core::id::AccountId;
    use sync_memory::clock::MemoryClock;
    use sync_server::client::Client;
    use sync_server::envelope::SentCredentials;
    use sync_server::errors::CredentialsFault;
    use sync_server::live::outbox::CloseReason;
    use sync_server::ports::principal::{Principal, Session, SessionToken, Sessions};

    use super::*;
    use crate::credentials::credential::{AppSession, Audience, Credential};

    // Knows every token as John's phone, and counts how often it is asked.
    struct FakePlatform {
        phone: Session,
        asked: Arc<AtomicUsize>,
    }

    impl CredentialSource for FakePlatform {
        async fn resolve(
            &self,
            _token: &SessionToken,
            _audience: Audience,
        ) -> Result<Option<Credential>, CredentialsFault> {
            self.asked.fetch_add(1, Ordering::SeqCst);
            let session = AppSession::new(self.phone.clone(), false);
            Ok(Some(Credential::Session(session)))
        }
    }

    #[tokio::test]
    async fn a_revoked_session_is_asked_for_again_and_its_live_socket_is_closed() {
        let john = AccountId::new("John Doe").unwrap();
        let expires_at = EpochMs::new(60_000).unwrap();
        let phone = Session::new(SessionId::new("s-phone"), john.clone(), expires_at);
        let clock = Arc::new(MemoryClock::new(EpochMs::ZERO));
        let asked = Arc::new(AtomicUsize::new(0));
        let platform = FakePlatform {
            phone: phone.clone(),
            asked: Arc::clone(&asked),
        };
        let credentials = Arc::new(CredentialCache::new(platform, Arc::clone(&clock) as _));
        let hub = Arc::new(LiveHub::new(clock));

        let sent = SentCredentials::new(&[("Authorization", b"Bearer john-phone")]);
        let principal = Principal::Account(Sessions::new(phone));
        let registered = hub.register(principal, Client::Account(john)).unwrap();
        let proven = registered.prove(&sent, &*credentials).await.unwrap();
        let (_inbox, _subscriber, mut outbox) = proven.unwrap();
        sent.resolve(&*credentials).await.unwrap();
        let asked_before = asked.load(Ordering::SeqCst);

        let revocation = Revocation::new(Arc::clone(&credentials), hub);
        revocation.revoke(&CredentialId::new("s-phone"));
        sent.resolve(&*credentials).await.unwrap();

        assert_eq!((asked_before, asked.load(Ordering::SeqCst)), (1, 2));
        assert_eq!(outbox.next().await, Err(CloseReason::SessionRevoked));
    }
}
