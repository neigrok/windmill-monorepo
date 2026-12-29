use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use base64::Engine;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use domain::secrets::{Digest, SealedSecret};

use crate::system::System;

// AES-256-GCM under one key, for a secret that is to be sent again: the nonce, the sealed bytes and the tag in base64url.
pub struct Seal {
    key: LessSafeKey,
    key_id: String,
}

impl Seal {
    // Bound into every box, so that none of another kind opens as this one.
    const PURPOSE: &[u8] = b"windmill sealed secret v1";
    const KEY_ID_LETTERS: usize = 16;

    // None unless it is 32 bytes in unpadded base64url.
    pub fn new(key: &str) -> Option<Self> {
        let bytes = BASE64_URL_SAFE_NO_PAD.decode(key).ok()?;
        let unbound = UnboundKey::new(&AES_256_GCM, &bytes).ok()?;
        let digest = Digest::over(&bytes);

        Some(Self {
            key: LessSafeKey::new(unbound),
            key_id: digest.as_str().chars().take(Self::KEY_ID_LETTERS).collect(),
        })
    }

    pub fn seal(&self, secret: &str) -> SealedSecret {
        let mut nonce = [0; NONCE_LEN];
        System::fill(&mut nonce);

        let mut sealed = secret.as_bytes().to_vec();
        let tag = self.key.seal_in_place_separate_tag(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(Self::PURPOSE),
            &mut sealed,
        );
        let Ok(tag) = tag else {
            unreachable!("a token is far shorter than what AES-GCM seals");
        };

        SealedSecret {
            key_id: self.key_id.clone(),
            sealed: BASE64_URL_SAFE_NO_PAD.encode([&nonce, &sealed[..], tag.as_ref()].concat()),
        }
    }

    // None where another key sealed it, or it was changed since.
    pub fn open(&self, secret: &SealedSecret) -> Option<String> {
        if secret.key_id != self.key_id {
            return None;
        }

        let sealed = BASE64_URL_SAFE_NO_PAD.decode(&secret.sealed).ok()?;
        let (nonce, sealed) = sealed.split_at_checked(NONCE_LEN)?;
        let nonce = Nonce::try_assume_unique_for_key(nonce).ok()?;
        let mut sealed = sealed.to_vec();
        let opened = self.key.open_in_place(nonce, Aad::from(Self::PURPOSE), &mut sealed).ok()?;
        String::from_utf8(opened.to_vec()).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_opens_under_its_own_key_alone_and_only_as_it_was_sealed() {
        let seal = Seal::new(&"A".repeat(43)).unwrap();
        let other = Seal::new(&format!("{}E", "A".repeat(42))).unwrap();

        let sealed = seal.seal("john-refresh-token");
        let again = seal.seal("john-refresh-token");
        let (before, after) = sealed.sealed.split_at(20);
        let another = if after.starts_with('A') { "B" } else { "A" };
        let changed = SealedSecret {
            sealed: format!("{before}{another}{}", &after[1..]),
            ..sealed.clone()
        };
        let renamed = SealedSecret {
            key_id: other.key_id.clone(),
            ..sealed.clone()
        };

        assert_eq!(seal.open(&sealed), Some("john-refresh-token".to_owned()));
        assert_ne!(sealed, again);
        assert_eq!(seal.open(&changed), None);
        assert_eq!(other.open(&sealed), None);
        assert_eq!(other.open(&renamed), None);
        assert!(Seal::new("short").is_none());
    }

    #[test]
    fn a_token_the_cpp_server_sealed_opens() {
        let seal = Seal::new(&"A".repeat(43)).unwrap();
        let sealed = SealedSecret {
            key_id: "66687aadf862bd77".to_owned(),
            sealed: "kJjMoXpykW19IKvg75wlcBEnF889k2rcLiMzBac-4PDLADWKkl0CsZ65WOlbBw".to_owned(),
        };

        assert_eq!(seal.open(&sealed), Some("john-refresh-token".to_owned()));
    }
}
