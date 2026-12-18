use std::sync::Arc;

use sync_server::live::hub::LiveHub;
use sync_server::ports::principal::SessionId;

use crate::credentials::cache::CredentialCache;
use crate::credentials::credential::{CredentialId, CredentialSource};

// A credential ended here: its cached answers dropped, then its session's sockets closed (roadmap-service.md §8.2).
pub struct Revocation<S> {
    credentials: Arc<CredentialCache<S>>,
    hub: Arc<LiveHub>,
}

impl<S: CredentialSource> Revocation<S> {
    pub fn new(credentials: Arc<CredentialCache<S>>, hub: Arc<LiveHub>) -> Self {
        Self { credentials, hub }
    }

    // The cache first, so an upgrade under way finds neither its answer nor its socket (sync-server.md §8.4).
    pub fn revoke(&self, credential: &CredentialId) {
        self.credentials.revoke(credential);
        self.hub.revoke(&SessionId::new(credential.as_str()));
    }
}
