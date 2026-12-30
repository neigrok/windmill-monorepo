use std::fmt;

// The form the service takes of an id its caller makes.
fn is_of_the_form(text: &str) -> bool {
    (22..=64).contains(&text.len())
        && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

// The name of one call to the service. With a pass it opens the call's answer, so it is printed nowhere.
#[derive(Clone, PartialEq, Eq)]
pub struct CallId(Box<str>);

impl CallId {
    const ALPHABET: &'static [u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

    // None of a text the service would refuse.
    pub fn new(text: &str) -> Option<CallId> {
        is_of_the_form(text).then(|| CallId(text.into()))
    }

    // Of 128 bits that a cryptographic source has drawn, as unpadded base64url.
    pub fn drawn(bits: u128) -> CallId {
        let digits = (0_u32..22).map(|digit| {
            let shifted = match 122_u32.checked_sub(digit * 6) {
                Some(shift) => bits >> shift,
                None => bits << 4,
            };
            let place = usize::try_from(shifted & 63).unwrap_or_default();
            char::from(*CallId::ALPHABET.get(place).unwrap_or(&b'A'))
        });

        CallId(digits.collect::<String>().into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for CallId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("CallId")
    }
}

// Where the names of calls come from, or none where the source has nothing to give.
pub trait CallIds {
    fn mint(&mut self) -> Option<CallId>;
}

// The name of a picture the service holds for a while.
#[derive(Clone, PartialEq, Eq)]
pub struct PictureId(Box<str>);

impl PictureId {
    pub fn new(text: &str) -> Option<PictureId> {
        is_of_the_form(text).then(|| PictureId(text.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for PictureId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("PictureId")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // By RFC 4648 the 128 bits are followed by four that are zero.
    #[test]
    fn a_drawn_id_is_the_unpadded_base64url_of_its_bits() {
        let drawn = [
            0,
            u128::MAX,
            0x0001_0203_0405_0607_0809_0a0b_0c0d_0e0f,
            0xfbff_0000_0000_0000_0000_0000_0000_0001,
        ];

        assert_eq!(
            drawn.map(|bits| CallId::drawn(bits).as_str().to_owned()),
            [
                "AAAAAAAAAAAAAAAAAAAAAA",
                "_____________________w",
                "AAECAwQFBgcICQoLDA0ODw",
                "-_8AAAAAAAAAAAAAAAAAAQ",
            ]
        );
    }

    #[test]
    fn a_text_that_the_service_would_refuse_is_no_id() {
        let short = "A".repeat(21);
        let least = "A".repeat(22);
        let most = "-".repeat(64);
        let long = "A".repeat(65);
        let slashed = "/".repeat(22);

        let texts = [&short, &least, &most, &long, &slashed];
        let is_an_id = texts.map(|text| CallId::new(text).is_some());
        assert_eq!(is_an_id, [false, true, true, false, false]);
        assert_eq!(texts.map(|text| PictureId::new(text).is_some()), is_an_id);
    }
}
