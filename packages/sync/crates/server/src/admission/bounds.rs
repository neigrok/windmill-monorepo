use sync_core::limits::{
    ByteCount, EFFECT_MAX_BYTES, MAX_RECORD_BYTES, PUSH_RESPONSE_MAX_BYTES, RECEIPT_MAX_BYTES,
    SCOPED_RESPONSE_MAX_BYTES,
};

// §9.7's bounds of one admission: a record it stores, every effect it generates, the receipt of a
// scoped command, the push response that carries a scoped result, and the push response of ordinary
// results, which also fills a push's batch. A test may shrink one, and nothing raises one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    record: ByteCount,
    effects: ByteCount,
    receipt: ByteCount,
    scoped_response: ByteCount,
    push_response: ByteCount,
}

impl Bounds {
    pub fn new() -> Self {
        Self {
            record: MAX_RECORD_BYTES,
            effects: EFFECT_MAX_BYTES,
            receipt: RECEIPT_MAX_BYTES,
            scoped_response: SCOPED_RESPONSE_MAX_BYTES,
            push_response: PUSH_RESPONSE_MAX_BYTES,
        }
    }

    pub fn shrink_record(self, bytes: ByteCount) -> Self {
        Self {
            record: self.record.min(bytes),
            ..self
        }
    }

    pub fn shrink_effects(self, bytes: ByteCount) -> Self {
        Self {
            effects: self.effects.min(bytes),
            ..self
        }
    }

    pub fn shrink_receipt(self, bytes: ByteCount) -> Self {
        Self {
            receipt: self.receipt.min(bytes),
            ..self
        }
    }

    pub fn shrink_scoped_response(self, bytes: ByteCount) -> Self {
        Self {
            scoped_response: self.scoped_response.min(bytes),
            ..self
        }
    }

    pub fn shrink_push_response(self, bytes: ByteCount) -> Self {
        Self {
            push_response: self.push_response.min(bytes),
            ..self
        }
    }

    pub fn record(&self) -> ByteCount {
        self.record
    }

    pub fn effects(&self) -> ByteCount {
        self.effects
    }

    pub fn receipt(&self) -> ByteCount {
        self.receipt
    }

    pub fn scoped_response(&self) -> ByteCount {
        self.scoped_response
    }

    pub fn push_response(&self) -> ByteCount {
        self.push_response
    }
}

impl Default for Bounds {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_override_shrinks_its_own_bound_and_raises_none() {
        let huge = ByteCount::new(usize::MAX);

        let raised = Bounds::new()
            .shrink_record(huge)
            .shrink_effects(huge)
            .shrink_receipt(huge)
            .shrink_scoped_response(huge)
            .shrink_push_response(huge);
        let shrunk = Bounds::new()
            .shrink_record(ByteCount::new(100))
            .shrink_effects(ByteCount::new(200))
            .shrink_receipt(ByteCount::new(300))
            .shrink_scoped_response(ByteCount::new(400))
            .shrink_push_response(ByteCount::new(500));

        assert_eq!(
            [
                raised.record(),
                raised.effects(),
                raised.receipt(),
                raised.scoped_response(),
                raised.push_response()
            ],
            [
                MAX_RECORD_BYTES,
                EFFECT_MAX_BYTES,
                RECEIPT_MAX_BYTES,
                SCOPED_RESPONSE_MAX_BYTES,
                PUSH_RESPONSE_MAX_BYTES
            ]
        );
        assert_eq!(
            [
                shrunk.record(),
                shrunk.effects(),
                shrunk.receipt(),
                shrunk.scoped_response(),
                shrunk.push_response()
            ],
            [100, 200, 300, 400, 500].map(ByteCount::new)
        );
    }
}
