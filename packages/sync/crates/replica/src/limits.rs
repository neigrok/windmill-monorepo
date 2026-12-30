use sync_core::limits::{
    ByteCount, EFFECT_MAX_BYTES, PULL_MAX_SCOPES, PUSH_MAX_BYTES, PUSH_MAX_INTENTS,
    SCOPED_RESPONSE_MAX_BYTES,
};

// The bounds a replica writes and sends within, each its constant unless a corpus vector shrinks it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    push_max_bytes: ByteCount,
    push_max_intents: usize,
    effect_max_bytes: ByteCount,
    scoped_response_max_bytes: ByteCount,
    results_per_turn: usize,
    rows_per_turn: usize,
    settled_per_turn: usize,
}

impl Limits {
    // How many results of a push one turn takes, so that a write of a person's waits for no more of them.
    const RESULTS: usize = 16;

    // How many rows of a page one turn takes in, or deletes of those a boot replaced, and how many entries it lets go of that a page covers.
    const ROWS: usize = 64;
    const SETTLED: usize = 32;
    // How many scopes one pull asks for: the law allows more, and an answer of so many whole pages would be more than a phone should hold at once.
    const PULLED: usize = if PULL_MAX_SCOPES < 16 {
        PULL_MAX_SCOPES
    } else {
        16
    };

    pub fn new() -> Self {
        Self {
            push_max_bytes: PUSH_MAX_BYTES,
            push_max_intents: PUSH_MAX_INTENTS,
            effect_max_bytes: EFFECT_MAX_BYTES,
            scoped_response_max_bytes: SCOPED_RESPONSE_MAX_BYTES,
            results_per_turn: Self::RESULTS,
            rows_per_turn: Self::ROWS,
            settled_per_turn: Self::SETTLED,
        }
    }

    pub fn with_push_max_bytes(self, push_max_bytes: ByteCount) -> Self {
        Self {
            push_max_bytes,
            ..self
        }
    }

    pub fn with_push_max_intents(self, push_max_intents: usize) -> Self {
        Self {
            push_max_intents,
            ..self
        }
    }

    pub fn with_effect_max_bytes(self, effect_max_bytes: ByteCount) -> Self {
        Self {
            effect_max_bytes,
            ..self
        }
    }

    pub fn with_scoped_response_max_bytes(self, scoped_response_max_bytes: ByteCount) -> Self {
        Self {
            scoped_response_max_bytes,
            ..self
        }
    }

    pub fn with_results_per_turn(self, results_per_turn: usize) -> Self {
        Self {
            results_per_turn,
            ..self
        }
    }

    pub fn with_rows_per_turn(self, rows_per_turn: usize) -> Self {
        Self {
            rows_per_turn,
            ..self
        }
    }

    pub fn with_settled_per_turn(self, settled_per_turn: usize) -> Self {
        Self {
            settled_per_turn,
            ..self
        }
    }

    // The most bytes a push may be, which one intent alone fits or is refused.
    pub fn push_max_bytes(&self) -> ByteCount {
        self.push_max_bytes
    }

    pub fn push_max_intents(&self) -> usize {
        self.push_max_intents
    }

    // The most bytes a command may be expected to leave in all the scopes it names.
    pub fn effect_max_bytes(&self) -> ByteCount {
        self.effect_max_bytes
    }

    // The most bytes an answer to a push that calls a scoped command may be.
    pub fn scoped_response_max_bytes(&self) -> ByteCount {
        self.scoped_response_max_bytes
    }

    pub fn results_per_turn(&self) -> usize {
        self.results_per_turn
    }

    pub fn rows_per_turn(&self) -> usize {
        self.rows_per_turn
    }

    pub fn settled_per_turn(&self) -> usize {
        self.settled_per_turn
    }

    pub fn pull_max_scopes(&self) -> usize {
        Self::PULLED
    }
}

impl Default for Limits {
    fn default() -> Self {
        Self::new()
    }
}
