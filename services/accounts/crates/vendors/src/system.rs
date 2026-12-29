use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use domain::clock::{Clock, EpochMillis};
use domain::secrets::{Mint, SignInCode, Token};
use uuid::{Builder, Uuid};

// The machine's own clock and randomness.
pub struct System;

impl System {
    pub fn fill(bytes: &mut [u8]) {
        if let Err(error) = getrandom::fill(bytes) {
            unreachable!("the host gives random bytes: {error}");
        }
    }
}

impl Clock for System {
    fn now(&self) -> EpochMillis {
        let elapsed = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        EpochMillis::new(i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX))
    }
}

impl Mint for System {
    fn token(&self) -> Token {
        let mut bytes = [0; 32];
        Self::fill(&mut bytes);
        Token::new(BASE64_URL_SAFE_NO_PAD.encode(bytes))
    }

    // A byte of 250 or more is drawn again, so every digit is as likely as another.
    fn code(&self) -> SignInCode {
        let mut digits = String::new();
        while digits.len() < SignInCode::DIGITS {
            let mut byte = [0];
            Self::fill(&mut byte);
            if byte[0] < 250 {
                digits.push(char::from(b'0' + byte[0] % 10));
            }
        }

        let Some(code) = SignInCode::parse(&digits) else {
            unreachable!("six digits are a code");
        };
        code
    }

    fn id(&self) -> Uuid {
        let mut bytes = [0; 16];
        Self::fill(&mut bytes);
        Builder::from_random_bytes(bytes).into_uuid()
    }
}
