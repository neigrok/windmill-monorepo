use domain::door::{AppleClient, AppleToken};
use domain::secrets::SealedSecret;

use crate::errors::StoreFault;

// How a row keeps Apple's refresh token, in whichever table it is.
#[derive(sqlx::FromRow)]
pub struct AppleTokenColumns {
    seal_key: Option<String>,
    refresh_token_sealed: Option<String>,
    token_client: String,
}

impl AppleTokenColumns {
    pub fn token(self) -> Result<Option<AppleToken>, StoreFault> {
        let client = AppleClient::parse(&self.token_client).ok_or(StoreFault::Unread {
            column: "token_client",
        })?;

        let sealed = self.seal_key.zip(self.refresh_token_sealed);
        Ok(sealed.map(|(key_id, sealed)| AppleToken {
            client,
            sealed: SealedSecret { key_id, sealed },
        }))
    }
}
