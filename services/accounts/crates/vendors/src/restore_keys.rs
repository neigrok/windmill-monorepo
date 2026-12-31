use std::error::Error;
use std::fmt;

use aws_lc_rs::digest::{SHA256, digest};
use aws_lc_rs::signature::{ECDSA_P256_SHA256_ASN1, ParsedPublicKey, UnparsedPublicKey};
use base64::Engine;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use domain::restore_key::{MadeKey, PublicHalf, RestoreKeyId, SignatureJudge, SignedChallenge};
use domain::secrets::Digest;
use serde_json::Value;

// The keys a phone's Google services make for our Android app, in the answers WebAuthn has for a key made and a challenge signed.
pub struct RestoreKeys {
    // Our app, once for each certificate it is signed by.
    origins: Vec<String>,
}

impl RestoreKeys {
    pub const DOMAIN: &str = "windmill.works";
    pub const PACKAGE: &str = "works.windmill.app";
    const MOST_PART_LETTERS: usize = 4_096;

    // The certificates' fingerprints as Google Play writes them, `AB:CD:…`, with a comma between two.
    pub fn new(certificates: &str) -> Option<Self> {
        let origins = certificates.split(',').map(|certificate| {
            let pairs = certificate.trim().split(':');
            let bytes: Option<Vec<u8>> = pairs
                .map(|pair| {
                    let is_byte =
                        pair.len() == 2 && pair.bytes().all(|digit| digit.is_ascii_hexdigit());
                    u8::from_str_radix(pair, 16).ok().filter(|_| is_byte)
                })
                .collect();
            let fingerprint = bytes.filter(|bytes| bytes.len() == 32)?;

            let encoded = BASE64_URL_SAFE_NO_PAD.encode(fingerprint);
            Some(format!("android:apk-key-hash:{encoded}"))
        });

        Some(Self {
            origins: origins.collect::<Option<_>>()?,
        })
    }

    // Nobody signs that a key was made, so this finds our own mistakes and no forger. The session it comes with says whose it is.
    pub fn made(&self, answer: &Value) -> Result<MadeKey, UnfitAnswer> {
        self.client_data(answer, "webauthn.create")?;
        let statement = Self::part(answer, "attestationObject")?;
        let statement = Attestation::parse(&statement).ok_or(UnfitAnswer("attestation"))?;
        Self::check_domain(&statement.authenticator)?;

        let attested = AttestedKey::parse(&statement.authenticator).ok_or(UnfitAnswer("key"))?;
        ParsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, attested.public_half.as_bytes())
            .map_err(|_| UnfitAnswer("key"))?;
        if Self::id(answer)? != attested.id {
            return Err(UnfitAnswer("id"));
        }

        Ok(MadeKey {
            id: attested.id,
            public_half: attested.public_half,
        })
    }

    // What the answer says and what its signature is over. Whether the key signed it is asked once the key is found.
    pub fn signed(&self, answer: &Value) -> Result<SignedChallenge, UnfitAnswer> {
        let client = self.client_data(answer, "webauthn.get")?;
        let mut signed = Self::part(answer, "authenticatorData")?;
        Self::check_domain(&signed)?;
        // Its flags are left unread: a restore key signs with nobody at the phone, so they say nothing of a person.
        signed.extend_from_slice(digest(&SHA256, &client.bytes).as_ref());

        Ok(SignedChallenge {
            key: Self::id(answer)?,
            challenge: client.challenge()?,
            signed,
            signature: Self::part(answer, "signature")?,
        })
    }

    fn client_data(&self, answer: &Value, kind: &str) -> Result<ClientData, UnfitAnswer> {
        let bytes = Self::part(answer, "clientDataJSON")?;
        let said: Value =
            serde_json::from_slice(&bytes).map_err(|_| UnfitAnswer("clientDataJSON"))?;
        if said["type"] != kind {
            return Err(UnfitAnswer("type"));
        }
        if !self.origins.iter().any(|origin| said["origin"] == *origin) {
            return Err(UnfitAnswer("origin"));
        }
        // Google's services name the app as they make a key, and no more as they sign with it.
        if said.get("androidPackageName").is_some_and(|name| name != Self::PACKAGE) {
            return Err(UnfitAnswer("app"));
        }

        Ok(ClientData { bytes, said })
    }

    // An answer opens with the hash of the domain its key is for.
    fn check_domain(authenticator: &[u8]) -> Result<(), UnfitAnswer> {
        if !authenticator.starts_with(digest(&SHA256, Self::DOMAIN.as_bytes()).as_ref()) {
            return Err(UnfitAnswer("domain"));
        }
        Ok(())
    }

    fn id(answer: &Value) -> Result<RestoreKeyId, UnfitAnswer> {
        let id = answer["id"].as_str().and_then(Self::decoded);
        id.and_then(|id| RestoreKeyId::parse(&id)).ok_or(UnfitAnswer("id"))
    }

    fn part(answer: &Value, name: &'static str) -> Result<Vec<u8>, UnfitAnswer> {
        let part = answer["response"][name].as_str().and_then(Self::decoded);
        part.ok_or(UnfitAnswer(name))
    }

    fn decoded(part: &str) -> Option<Vec<u8>> {
        let is_short = part.len() <= Self::MOST_PART_LETTERS;
        BASE64_URL_SAFE_NO_PAD.decode(part).ok().filter(|_| is_short)
    }
}

impl SignatureJudge for RestoreKeys {
    fn is_signed_by(&self, public_half: &PublicHalf, answer: &SignedChallenge) -> bool {
        UnparsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, public_half.as_bytes())
            .verify(&answer.signed, &answer.signature)
            .is_ok()
    }
}

// The first thing of an answer that is not as our app's keys have it. None of what was sent is in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnfitAnswer(&'static str);

impl fmt::Display for UnfitAnswer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "the restore key's {} does not hold", self.0)
    }
}

impl Error for UnfitAnswer {}

// What the phone says of the asking, in the very bytes the signature is over.
struct ClientData {
    bytes: Vec<u8>,
    said: Value,
}

impl ClientData {
    fn challenge(&self) -> Result<Digest, UnfitAnswer> {
        let challenge = self.said["challenge"].as_str().filter(|challenge| !challenge.is_empty());
        challenge.map(Digest::new).ok_or(UnfitAnswer("challenge"))
    }
}

struct Attestation {
    authenticator: Vec<u8>,
}

impl Attestation {
    // A restore key is attested by nobody, so there is no word of another to judge.
    fn parse(object: &[u8]) -> Option<Self> {
        let mut pieces = Pieces::new(object);
        let Piece::Map(3) = pieces.next()? else {
            return None;
        };

        let mut authenticator = None;
        for _ in 0..3 {
            let Piece::Text(name) = pieces.next()? else {
                return None;
            };
            match (name, pieces.next()?) {
                (b"fmt", Piece::Text(b"none")) | (b"attStmt", Piece::Map(0)) => {}
                (b"authData", Piece::Bytes(data)) => authenticator = Some(data.to_vec()),
                _ => return None,
            }
        }

        authenticator.map(|authenticator| Self { authenticator })
    }
}

struct AttestedKey {
    id: RestoreKeyId,
    public_half: PublicHalf,
}

impl AttestedKey {
    // Before the key stand the domain's hash, a byte of flags and a count; the maker's name and the id's length come next.
    const FLAGS_AT: usize = 32;
    const HAS_KEY: u8 = 0x40;
    const ID_LENGTH_AT: usize = 53;

    fn parse(authenticator: &[u8]) -> Option<Self> {
        if authenticator.get(Self::FLAGS_AT)? & Self::HAS_KEY == 0 {
            return None;
        }

        let (length, rest) = authenticator.get(Self::ID_LENGTH_AT..)?.split_first_chunk::<2>()?;
        let (id, key) = rest.split_at_checked(usize::from(u16::from_be_bytes(*length)))?;
        Some(Self {
            id: RestoreKeyId::parse(id)?,
            public_half: Self::public_half(key)?,
        })
    }

    // The numbers COSE has for a point of P-256 that signs over SHA-256.
    fn public_half(key: &[u8]) -> Option<PublicHalf> {
        let mut pieces = Pieces::new(key);
        let Piece::Map(5) = pieces.next()? else {
            return None;
        };

        let mut x = None;
        let mut y = None;
        for _ in 0..5 {
            let Piece::Number(name) = pieces.next()? else {
                return None;
            };
            match (name, pieces.next()?) {
                (1, Piece::Number(2)) | (3, Piece::Number(-7)) | (-1, Piece::Number(1)) => {}
                (-2, Piece::Bytes(bytes)) => x = bytes.try_into().ok(),
                (-3, Piece::Bytes(bytes)) => y = bytes.try_into().ok(),
                _ => return None,
            }
        }

        Some(PublicHalf::new(x?, y?))
    }
}

enum Piece<'b> {
    Number(i64),
    Bytes(&'b [u8]),
    Text(&'b [u8]),
    // How many pairs follow.
    Map(u64),
}

// The part of CBOR a key is written in, read piece by piece. Anything else it can say ends the reading.
struct Pieces<'b> {
    left: &'b [u8],
}

impl<'b> Pieces<'b> {
    fn new(left: &'b [u8]) -> Self {
        Self { left }
    }

    fn next(&mut self) -> Option<Piece<'b>> {
        let head = self.take(1)?[0];
        let argument = match head & 0b1_1111 {
            short @ 0..=23 => u64::from(short),
            24 => u64::from(self.take(1)?[0]),
            25 => u64::from(u16::from_be_bytes(self.take(2)?.try_into().ok()?)),
            _ => return None,
        };

        match head >> 5 {
            0 => i64::try_from(argument).ok().map(Piece::Number),
            1 => i64::try_from(argument).ok().map(|below| Piece::Number(-1 - below)),
            2 => self.take(usize::try_from(argument).ok()?).map(Piece::Bytes),
            3 => self.take(usize::try_from(argument).ok()?).map(Piece::Text),
            5 => Some(Piece::Map(argument)),
            _ => None,
        }
    }

    fn take(&mut self, length: usize) -> Option<&'b [u8]> {
        let (taken, left) = self.left.split_at_checked(length)?;
        self.left = left;
        Some(taken)
    }
}

#[cfg(test)]
mod tests {
    use aws_lc_rs::rand::SystemRandom;
    use aws_lc_rs::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair};
    use serde_json::json;

    use super::*;

    fn our_keys() -> RestoreKeys {
        let second = ["CD"; 32].join(":");
        RestoreKeys::new(&format!("{}, {second}", ["ab"; 32].join(":"))).unwrap()
    }

    // A phone's Google services as WebAuthn has them answer, with one key for one app.
    struct Phone {
        key: EcdsaKeyPair,
        id: Vec<u8>,
    }

    impl Phone {
        fn new() -> Self {
            Self {
                key: EcdsaKeyPair::generate(&ECDSA_P256_SHA256_ASN1_SIGNING).unwrap(),
                id: vec![7; 32],
            }
        }

        fn authenticator(&self, domain: &str) -> Vec<u8> {
            let mut data = digest(&SHA256, domain.as_bytes()).as_ref().to_vec();
            data.extend([0x49, 0, 0, 0, 0]);
            data.extend([0; 16]);
            data.extend([0, 32]);
            data.extend(&self.id);

            let point = self.key.public_key().as_ref();
            data.extend([0xa5, 0x01, 0x02, 0x03, 0x26, 0x20, 0x01, 0x21, 0x58, 32]);
            data.extend(&point[1..33]);
            data.extend([0x22, 0x58, 32]);
            data.extend(&point[33..]);
            data
        }

        fn attestation(&self, domain: &str) -> Vec<u8> {
            let authenticator = self.authenticator(domain);
            let mut object = b"\xa3\x63fmt\x64none\x67attStmt\xa0\x68authData\x58".to_vec();
            object.push(u8::try_from(authenticator.len()).unwrap());
            object.extend(authenticator);
            object
        }

        fn made(&self, client: &Value, attestation: &[u8]) -> Value {
            json!({
                "id": BASE64_URL_SAFE_NO_PAD.encode(&self.id),
                "response": {
                    "clientDataJSON": BASE64_URL_SAFE_NO_PAD.encode(client.to_string()),
                    "attestationObject": BASE64_URL_SAFE_NO_PAD.encode(attestation),
                },
            })
        }

        fn signed(&self, client: &Value) -> Value {
            let mut authenticator = digest(&SHA256, b"windmill.works").as_ref().to_vec();
            authenticator.extend([0x09, 0, 0, 0, 0]);
            let mut over = authenticator.clone();
            over.extend(digest(&SHA256, client.to_string().as_bytes()).as_ref());
            let signature = self.key.sign(&SystemRandom::new(), &over).unwrap();

            json!({
                "id": BASE64_URL_SAFE_NO_PAD.encode(&self.id),
                "response": {
                    "clientDataJSON": BASE64_URL_SAFE_NO_PAD.encode(client.to_string()),
                    "authenticatorData": BASE64_URL_SAFE_NO_PAD.encode(authenticator),
                    "signature": BASE64_URL_SAFE_NO_PAD.encode(signature),
                },
            })
        }
    }

    fn client(kind: &str, certificate: u8) -> Value {
        let fingerprint = BASE64_URL_SAFE_NO_PAD.encode([certificate; 32]);
        let mut said = json!({
            "type": kind,
            "challenge": "a-challenge-of-ours",
            "origin": format!("android:apk-key-hash:{fingerprint}"),
        });
        if kind == "webauthn.create" {
            said["androidPackageName"] = json!("works.windmill.app");
        }

        said
    }

    #[test]
    fn a_key_opens_by_its_own_signature_over_the_challenge_and_by_no_other() {
        let phone = Phone::new();
        let other_phone = Phone::new();
        let asking = client("webauthn.create", 0xab);

        let made = our_keys().made(&phone.made(&asking, &phone.attestation("windmill.works")));
        let made = made.unwrap();
        let signed = our_keys().signed(&phone.signed(&client("webauthn.get", 0xcd))).unwrap();
        let foreign = our_keys().signed(&other_phone.signed(&client("webauthn.get", 0xcd)));

        assert_eq!(made.public_half.as_bytes(), phone.key.public_key().as_ref());
        assert_eq!(signed.key, made.id);
        assert_eq!(signed.challenge, Digest::new("a-challenge-of-ours"));
        assert!(our_keys().is_signed_by(&made.public_half, &signed));
        assert!(!our_keys().is_signed_by(&made.public_half, &foreign.unwrap()));
    }

    // What Google Play services said on an emulator, of a build signed by a certificate of its own: a key made on one phone, and its signature on the next.
    #[test]
    fn a_key_of_googles_services_opens_on_the_phone_they_copied_it_to() {
        let certificate = "2C:AE:51:43:B6:C2:1C:93:FE:9A:2C:D5:10:01:F4:77:58:2C:C3:66:7F:C3:E5:47:6F:D1:82:2A:A6:89:04:51";
        let made = json!({
            "id": "VRO6ZNXbxPSdbMpHDTNZevGBcOy5lGkrGLTCcWt4yR0",
            "rawId": "VRO6ZNXbxPSdbMpHDTNZevGBcOy5lGkrGLTCcWt4yR0",
            "type": "public-key",
            "authenticatorAttachment": "platform",
            "response": {
                "clientDataJSON": "eyJ0eXBlIjoid2ViYXV0aG4uY3JlYXRlIiwiY2hhbGxlbmdlIjoiWTJoaGJHeGxibWRsSUc5bUlHOW1abXhwYm1VdGJXRmtaU0FnSUNBZ0lDQSIsIm9yaWdpbiI6ImFuZHJvaWQ6YXBrLWtleS1oYXNoOkxLNVJRN2JDSEpQLW1pelZFQUgwZDFnc3cyWl93LVZIYjlHQ0txYUpCRkUiLCJhbmRyb2lkUGFja2FnZU5hbWUiOiJ3b3Jrcy53aW5kbWlsbC5hcHAifQ",
                "attestationObject": "o2NmbXRkbm9uZWdhdHRTdG10oGhhdXRoRGF0YVikcOH9ziZlS9meGlpU4ONN7pqX2xGFDKUoCPiGsnLWJyFJAAAAAAAAAAAAAAAAAAAAAAAAAAAAIFUTumTV28T0nWzKRw0zWXrxgXDsuZRpKxi0wnFreMkdpQECAyYgASFYID_ExFHsACx9pCjz1Jl2dCSb43fckhLjrS3PN6Ude1glIlgga4AkxuPbFQWEL6jEmeReWmoPhtgLxLS71tMp5YUWeFc",
                "transports": ["internal", "hybrid"],
                "publicKeyAlgorithm": -7,
                "publicKey": "pQECAyYgASFYID_ExFHsACx9pCjz1Jl2dCSb43fckhLjrS3PN6Ude1glIlgga4AkxuPbFQWEL6jEmeReWmoPhtgLxLS71tMp5YUWeFc",
            },
            "clientExtensionResults": {},
        });
        let signed = json!({
            "id": "VRO6ZNXbxPSdbMpHDTNZevGBcOy5lGkrGLTCcWt4yR0",
            "rawId": "VRO6ZNXbxPSdbMpHDTNZevGBcOy5lGkrGLTCcWt4yR0",
            "type": "public-key",
            "authenticatorAttachment": "platform",
            "response": {
                "clientDataJSON": "eyJ0eXBlIjoid2ViYXV0aG4uZ2V0IiwiY2hhbGxlbmdlIjoiWTJoaGJHeGxibWRsSUc5bUlHNWxkeTF3YUc5dVpTQWdJQ0FnSUNBZ0lDQSIsIm9yaWdpbiI6ImFuZHJvaWQ6YXBrLWtleS1oYXNoOkxLNVJRN2JDSEpQLW1pelZFQUgwZDFnc3cyWl93LVZIYjlHQ0txYUpCRkUifQ",
                "authenticatorData": "cOH9ziZlS9meGlpU4ONN7pqX2xGFDKUoCPiGsnLWJyEJAAAAAA",
                "signature": "MEQCIQDPGF_afVv9rtIE5oRlecLjsARYBzf34rpG9DTxmtFlyQIfAtrij4XKkWQLYABxkYJty3V5DZF1wg1jrEC66WOENg",
                "userHandle": "am9obi1kb2UtMTIzNDU2Nzg",
            },
            "clientExtensionResults": {},
        });

        let keys = RestoreKeys::new(certificate).unwrap();
        let made = keys.made(&made).unwrap();
        let signed = keys.signed(&signed).unwrap();

        assert_eq!(signed.key, made.id);
        assert_eq!(
            signed.challenge,
            Digest::new("Y2hhbGxlbmdlIG9mIG5ldy1waG9uZSAgICAgICAgICA")
        );
        assert!(keys.is_signed_by(&made.public_half, &signed));
    }

    #[test]
    fn a_word_changed_after_the_signing_leaves_the_answer_unsigned() {
        let phone = Phone::new();
        let whole = phone.signed(&client("webauthn.get", 0xab));
        let mut later = client("webauthn.get", 0xab);
        later["challenge"] = json!("another-challenge");

        let mut answer = whole.clone();
        answer["response"]["clientDataJSON"] =
            json!(BASE64_URL_SAFE_NO_PAD.encode(later.to_string()));
        let answer = our_keys().signed(&answer).unwrap();

        let point = PublicHalf::stored(phone.key.public_key().as_ref()).unwrap();
        assert_eq!(answer.challenge, Digest::new("another-challenge"));
        assert!(!our_keys().is_signed_by(&point, &answer));
    }

    #[test]
    fn a_key_that_is_not_for_our_app_and_domain_is_told_by_what_does_not_hold() {
        let phone = Phone::new();
        let ours = phone.attestation("windmill.works");
        let whole = client("webauthn.create", 0xab);
        let mut unnamed = whole.clone();
        unnamed["androidPackageName"] = json!("com.example.other");

        let mut other_algorithm = ours.clone();
        let algorithm_at = ours.len() - 74;
        other_algorithm[algorithm_at] = 0x27;
        let mut off_the_curve = ours.clone();
        *off_the_curve.last_mut().unwrap() ^= 1;
        let mut another_id = phone.made(&whole, &ours);
        another_id["id"] = json!(BASE64_URL_SAFE_NO_PAD.encode([8; 32]));

        let answers = [
            phone.made(&client("webauthn.get", 0xab), &ours),
            phone.made(&client("webauthn.create", 0xef), &ours),
            phone.made(&unnamed, &ours),
            phone.made(&whole, &phone.attestation("example.com")),
            phone.made(&whole, &other_algorithm),
            phone.made(&whole, &off_the_curve),
            another_id,
            Value::Null,
        ];
        let told: Vec<_> =
            answers.iter().map(|answer| our_keys().made(answer).unwrap_err().to_string()).collect();

        let parts = [
            "type",
            "origin",
            "app",
            "domain",
            "key",
            "key",
            "id",
            "clientDataJSON",
        ];
        assert_eq!(
            told,
            parts.map(|part| format!("the restore key's {part} does not hold"))
        );
    }

    #[test]
    fn an_answer_that_breaks_off_anywhere_makes_no_key() {
        let phone = Phone::new();
        let whole = phone.attestation("windmill.works");
        let asking = client("webauthn.create", 0xab);

        let read: Vec<_> = (0..=whole.len())
            .filter(|length| our_keys().made(&phone.made(&asking, &whole[..*length])).is_ok())
            .collect();
        assert_eq!(read, [whole.len()]);
    }

    #[test]
    fn a_certificate_is_all_thirty_two_bytes_of_its_fingerprint() {
        let short = ["AB"; 31].join(":");
        let joined = "AB".repeat(32);
        let signed = format!("{short}:+B");

        let named = [short.as_str(), &joined, &signed, ""];
        assert!(named.iter().all(|certificates| RestoreKeys::new(certificates).is_none()));
    }
}
