use crate::clock::DocumentStamp;
use crate::day::Day;
use crate::document::Document;
use crate::errors::ValueError;

// The id a signed-out device gives a claim before it is sent, kept for every retry.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ClaimId(String);

impl ClaimId {
    pub const MAX_BYTES: usize = 128;

    pub fn new(text: &str) -> Result<ClaimId, ValueError> {
        if text.is_empty() || text.len() > ClaimId::MAX_BYTES {
            return Err(ValueError::ClaimIdLength { bytes: text.len() });
        }

        Ok(ClaimId(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// What a signed-out device wrote on a day, sent once to the account it signed in to and laid on that day's page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Claim {
    id: ClaimId,
    document: Document,
}

impl Claim {
    pub fn new(id: ClaimId, document: Document) -> Claim {
        Claim { id, document }
    }

    pub fn id(&self) -> &ClaimId {
        &self.id
    }

    pub fn document(&self) -> &Document {
        &self.document
    }
}

// The proof that a claim was laid on a day's page, and the stamp it left there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaimReceipt {
    claim_id: ClaimId,
    day: Day,
    stamp: DocumentStamp,
}

impl ClaimReceipt {
    pub fn new(claim_id: ClaimId, day: Day, stamp: DocumentStamp) -> ClaimReceipt {
        ClaimReceipt {
            claim_id,
            day,
            stamp,
        }
    }

    pub fn claim_id(&self) -> &ClaimId {
        &self.claim_id
    }

    pub fn day(&self) -> Day {
        self.day
    }

    pub fn stamp(&self) -> &DocumentStamp {
        &self.stamp
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_claim_s_id_is_bounded_in_bytes_and_never_trimmed() {
        let longest = "é".repeat(64);

        assert_eq!(ClaimId::new(&longest).unwrap().as_str(), longest);
        assert_eq!(ClaimId::new(" ").unwrap().as_str(), " ");

        assert_eq!(
            ClaimId::new("").unwrap_err().to_string(),
            "a claim's id is 1 to 128 bytes, and this one is 0"
        );
        assert_eq!(
            ClaimId::new(&(longest + "x")).unwrap_err().to_string(),
            "a claim's id is 1 to 128 bytes, and this one is 129"
        );
    }
}
