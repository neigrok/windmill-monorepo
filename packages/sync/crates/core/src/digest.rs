use std::fmt;

use sha2::{Digest as _, Sha256};

use crate::errors::DigestError;
use crate::id::AccountId;
use crate::jcs::Canonical;

// The SHA-256 of a text a row stores: of an alive row's page form, the h(r) a scope digest sums.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RowHash([u8; 32]);

impl RowHash {
    pub fn new(text: &Canonical) -> Self {
        Self::sha256(text.as_str().as_bytes())
    }

    // Of bytes not known to be a text yet, which only a hash kept for them can make one.
    pub fn sha256(text: &[u8]) -> Self {
        Self(Sha256::digest(text).into())
    }

    // One a store kept as its `bytes`.
    pub fn from_bytes(kept: [u8; 32]) -> Self {
        Self(kept)
    }

    pub fn bytes(&self) -> &[u8; 32] {
        &self.0
    }

    // Most significant first.
    pub fn limbs(&self) -> [u64; 4] {
        let mut limbs = [0; 4];
        for (limb, bytes) in limbs.iter_mut().zip(self.0.as_chunks::<8>().0) {
            *limb = u64::from_be_bytes(*bytes);
        }

        limbs
    }
}

impl fmt::Display for RowHash {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(formatter, "{byte:02x}")?;
        }

        Ok(())
    }
}

// An erased account as a store keeps it: the SHA-256 of its id, naming nobody without the id, refusing later writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AccountMark([u8; 32]);

impl AccountMark {
    pub fn new(account: &AccountId) -> Self {
        Self(Sha256::digest(account.as_str().as_bytes()).into())
    }

    // One a store kept as its `bytes`.
    pub fn from_bytes(kept: [u8; 32]) -> Self {
        Self(kept)
    }

    pub fn bytes(&self) -> &[u8; 32] {
        &self.0
    }

    // The key each write of the account and its erasure hold whole, one at a time: the mark's first eight bytes.
    pub fn lock_key(&self) -> i64 {
        let [b0, b1, b2, b3, b4, b5, b6, b7, ..] = self.0;
        i64::from_be_bytes([b0, b1, b2, b3, b4, b5, b6, b7])
    }
}

impl fmt::Display for AccountMark {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(formatter, "{byte:02x}")?;
        }

        Ok(())
    }
}

// The scope digest: a sum modulo 2^256, held as four limbs, most significant first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Digest {
    limbs: [u64; 4],
}

impl Digest {
    pub const ZERO: Self = Self { limbs: [0; 4] };
    pub const HEX_LENGTH: usize = 64;
    const LIMB_DIGITS: usize = 16;

    pub fn parse(hex: &str) -> Result<Self, DigestError> {
        if hex.len() != Self::HEX_LENGTH {
            return Err(DigestError::Length(hex.len()));
        }

        let mut limbs = [0; 4];
        for (at, digit) in hex.char_indices() {
            let lowercase = matches!(digit, '0'..='9' | 'a'..='f');
            let Some(value) = digit.to_digit(16).filter(|_| lowercase) else {
                return Err(DigestError::NotLowercaseHex { at, found: digit });
            };

            let limb = &mut limbs[at / Self::LIMB_DIGITS];
            *limb = (*limb << 4) | u64::from(value);
        }

        Ok(Self { limbs })
    }

    pub fn add_hash(self, hash: RowHash) -> Self {
        let mut limbs = self.limbs;
        let mut carry = false;
        for (limb, term) in limbs.iter_mut().zip(hash.limbs()).rev() {
            let (sum, overflow) = limb.overflowing_add(term);
            let (sum, carried_over) = sum.overflowing_add(u64::from(carry));
            *limb = sum;
            carry = overflow || carried_over;
        }

        Self { limbs }
    }

    pub fn sub_hash(self, hash: RowHash) -> Self {
        let mut limbs = self.limbs;
        let mut borrow = false;
        for (limb, term) in limbs.iter_mut().zip(hash.limbs()).rev() {
            let (difference, underflow) = limb.overflowing_sub(term);
            let (difference, borrowed_under) = difference.overflowing_sub(u64::from(borrow));
            *limb = difference;
            borrow = underflow || borrowed_under;
        }

        Self { limbs }
    }

    // One row change: absent and non-alive rows hash to nothing.
    pub fn apply(self, before: Option<RowHash>, after: Option<RowHash>) -> Self {
        let mut digest = self;
        if let Some(before) = before {
            digest = digest.sub_hash(before);
        }

        if let Some(after) = after {
            digest = digest.add_hash(after);
        }

        digest
    }
}

impl fmt::Display for Digest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for limb in self.limbs {
            write!(formatter, "{limb:016x}")?;
        }

        Ok(())
    }
}

// The SHA-256 of a payload's canonical text: an intent, or a server call's {tool, args}.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PayloadDigest([u8; 32]);

impl PayloadDigest {
    pub fn new(payload: &Canonical) -> Self {
        let hash = Sha256::digest(payload.as_str().as_bytes());
        Self(hash.into())
    }

    // 64 lowercase hexadecimal characters, as a scope digest is written.
    pub fn parse(hex: &str) -> Result<Self, DigestError> {
        let limbs = Digest::parse(hex)?.limbs;

        let mut bytes = [0; 32];
        for (chunk, limb) in bytes.as_chunks_mut::<8>().0.iter_mut().zip(limbs) {
            *chunk = limb.to_be_bytes();
        }

        Ok(Self(bytes))
    }
}

impl fmt::Display for PayloadDigest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(formatter, "{byte:02x}")?;
        }

        Ok(())
    }
}

// What a registry is, whichever load holds it: the first 128 bits of the SHA-256 of the canonical text the engine reads.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct RegistryFingerprint([u8; 16]);

impl RegistryFingerprint {
    pub fn new(read: &Canonical) -> Self {
        let hash: [u8; 32] = Sha256::digest(read.as_str().as_bytes()).into();

        let mut first_half = [0; 16];
        first_half.copy_from_slice(&hash[..16]);
        Self(first_half)
    }
}

impl fmt::Display for RegistryFingerprint {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(formatter, "{byte:02x}")?;
        }

        Ok(())
    }
}

// The hex a fault names it by, so an assertion's diff reads as its message does.
impl fmt::Debug for RegistryFingerprint {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "RegistryFingerprint({self})")
    }
}

#[cfg(test)]
mod tests {
    use proptest::collection::vec;
    use proptest::prelude::*;
    use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};

    use super::*;
    use crate::json::Json;
    use crate::number::Number;

    // Every law runs a thousand deterministic cases, so CI checks the same thousand each time.
    fn thousand_case_runner() -> TestRunner {
        let rng = TestRng::deterministic_rng(RngAlgorithm::ChaCha);
        TestRunner::new_with_rng(Config::with_cases(1_000), rng)
    }

    // The key reads the mark's first eight bytes as signed big-endian, as PostgreSQL gives them back from `pg_locks`.
    #[test]
    fn an_accounts_mark_is_the_sha256_of_its_id_and_its_key_the_marks_first_eight_bytes() {
        let marks =
            ["John Doe", "Kate Doe"].map(|id| AccountMark::new(&AccountId::new(id).unwrap()));

        let written = marks.map(|mark| mark.to_string());
        let keys = marks.map(|mark| mark.lock_key());

        assert_eq!(
            written,
            [
                "6cea57c2fb6cbc2a40411135005760f241fffc3e5e67ab99882726431037f908",
                "f97a59da326d2cb7cac3a9b43cabefda8b03dd35e6a10b749de368b03f03e654",
            ]
        );
        assert_eq!(keys, [7_848_181_795_599_989_802, -469_964_417_423_037_257]);
    }

    // The hash of a synthetic row standing for any page form.
    fn row_hash(row: u32) -> RowHash {
        RowHash::new(&Canonical::new(&Json::Number(Number::from(row))))
    }

    #[test]
    fn a_scope_digest_is_the_same_whatever_the_order_of_its_rows() {
        let orders = vec(any::<u32>(), 0..24)
            .prop_flat_map(|rows| (Just(rows.clone()), Just(rows).prop_shuffle()));

        let outcome = thousand_case_runner().run(&orders, |(rows, shuffled)| {
            let summed =
                rows.iter().fold(Digest::ZERO, |digest, row| digest.add_hash(row_hash(*row)));
            let reordered =
                shuffled.iter().fold(Digest::ZERO, |digest, row| digest.add_hash(row_hash(*row)));

            prop_assert_eq!(summed, reordered);
            Ok(())
        });

        outcome.unwrap();
    }

    #[test]
    fn adding_then_subtracting_a_row_hash_leaves_the_digest() {
        let changes = (any::<[u64; 4]>(), any::<u32>());

        let outcome = thousand_case_runner().run(&changes, |(limbs, row)| {
            let hex: String = limbs.iter().map(|limb| format!("{limb:016x}")).collect();
            let digest = Digest::parse(&hex).unwrap();
            let hash = row_hash(row);

            prop_assert_eq!(digest.to_string(), hex);
            prop_assert_eq!(digest.add_hash(hash).sub_hash(hash), digest);
            prop_assert_eq!(digest.sub_hash(hash).add_hash(hash), digest);
            prop_assert_eq!(digest.apply(Some(hash), Some(hash)), digest);
            Ok(())
        });

        outcome.unwrap();
    }

    #[test]
    fn a_sum_wraps_modulo_two_to_the_256_carrying_and_borrowing_through_every_limb() {
        let largest = Digest::parse(&"f".repeat(64)).unwrap();
        let hash = row_hash(10);

        let past_the_top = largest.add_hash(hash);
        let below_zero = Digest::ZERO.sub_hash(hash);
        let carried_back = below_zero.add_hash(hash);
        let borrowed_back = past_the_top.sub_hash(hash);

        assert_eq!(
            past_the_top.to_string(),
            "4a44dc15364204a80fe80e9039455cc1608281820fe2b24f1e5233ade6af1dd4"
        );
        assert_eq!(
            below_zero.to_string(),
            "b5bb23eac9bdfb57f017f16fc6baa33e9f7d7e7df01d4db0e1adcc521950e22b"
        );
        assert_eq!(carried_back, Digest::ZERO);
        assert_eq!(borrowed_back, largest);
    }

    #[test]
    fn a_payload_digest_and_a_row_hash_are_the_sha256_of_a_canonical_text_written_in_lowercase_hex()
    {
        let empty = Canonical::new(&Json::parse(b"{}").unwrap());
        let written = "44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a";

        let digest = PayloadDigest::new(&empty);
        let parsed = PayloadDigest::parse(written);
        let refused = PayloadDigest::parse(&written.to_uppercase());

        let row_hash = RowHash::new(&empty);

        assert_eq!(digest.to_string(), written);
        assert_eq!(parsed, Ok(digest));
        assert_eq!(
            refused,
            Err(DigestError::NotLowercaseHex { at: 5, found: 'F' })
        );
        assert_eq!(row_hash.to_string(), written);
        assert_eq!(RowHash::from_bytes(*row_hash.bytes()), row_hash);
    }

    #[test]
    fn a_digest_is_exactly_64_lowercase_hexadecimal_characters() {
        let refusals = [
            Digest::parse(&"0".repeat(63)),
            Digest::parse(&format!("{}A{}", "0".repeat(5), "0".repeat(58))),
            Digest::parse(&format!("{}é{}", "0".repeat(10), "0".repeat(52))),
        ];

        assert_eq!(
            refusals,
            [
                Err(DigestError::Length(63)),
                Err(DigestError::NotLowercaseHex { at: 5, found: 'A' }),
                Err(DigestError::NotLowercaseHex {
                    at: 10, found: 'é'
                }),
            ]
        );
    }
}
