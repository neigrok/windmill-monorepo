use sync_core::clock::EpochMs;
use sync_core::seq::IntentNumber;

// John Doe's phone, sending one intent after another into his probe scope: each scores sixteen days anew,
// every delta stamped at the millisecond the intent is sent, one later than the last.
pub struct Phone {
    sent: u64,
}

impl Phone {
    pub const REPLICA: &str = "rp_0000000000000000000000000000000a";
    pub const DELTAS: u64 = 16;
    const FIRST_SENT_AT: u64 = 1_000_000;

    pub fn new() -> Self {
        Self { sent: 0 }
    }

    // The next intent, sent a millisecond after the last.
    pub fn send(&mut self) -> IntentNumber {
        self.sent += 1;
        let Some(n) = IntentNumber::new(self.sent) else {
            unreachable!("a phone sends fewer intents than a safe count");
        };
        n
    }

    pub fn sent_at(&self) -> EpochMs {
        let Some(sent_at) = EpochMs::new(Self::FIRST_SENT_AT + self.sent) else {
            unreachable!("a phone sends fewer intents than a safe count");
        };
        sent_at
    }

    // The deltas of the last intent sent.
    pub fn deltas(&self) -> String {
        let sent_at = Self::FIRST_SENT_AT + self.sent;
        let days: Vec<String> = (1..=Self::DELTAS)
            .map(|day| {
                format!(
                    r#"{{"t": "day", "id": "2000-01-{day:02}", "life": ["alive", "{sent_at}:0:r_aaaaaaaaaaaa"],
                        "f": {{"score": [{}, "{sent_at}:0:r_aaaaaaaaaaaa"]}}}}"#,
                    (self.sent + day) % 11
                )
            })
            .collect();

        format!("[{}]", days.join(", "))
    }

    // The last intent sent, without its `n`.
    pub fn intent(&self) -> String {
        format!(r#"{{"scope": "self/probe", "d": {}}}"#, self.deltas())
    }

    // A push of the last intent alone, acknowledging every result before it.
    pub fn push(&self) -> String {
        format!(
            r#"{{"replica": "{}", "account": "John Doe", "ackThrough": {}, "intents": [{{"n": {}, "scope": "self/probe", "d": {}}}]}}"#,
            Self::REPLICA,
            self.sent - 1,
            self.sent,
            self.deltas()
        )
    }
}

impl Default for Phone {
    fn default() -> Self {
        Self::new()
    }
}
