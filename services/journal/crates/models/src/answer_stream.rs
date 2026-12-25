use echoes::answers::Refusal;
use serde_json::Value;

// How one ask of the AI service ended.
#[derive(PartialEq, Eq)]
pub enum CallEnd {
    // The text of a completed answer.
    Completed(String),
    // Why there is none: a word of the wire's, and what it is to Echoes.
    Refused {
        code: &'static str,
        refusal: Refusal,
    },
    // An end that says nothing the wire knows.
    Unreadable,
    // It broke off before its end, or no service answered for itself.
    Broken,
    // Nothing connected, so nothing was asked.
    Unreached,
}

impl CallEnd {
    // Every stop and code of the wire's. A log line names one of these, and none that came with an answer.
    pub const REFUSALS: [(&'static str, Refusal); 28] = [
        ("declined", Refusal::Declined),
        ("truncated", Refusal::Unusable),
        ("tool_calls", Refusal::Unusable),
        ("provider_rejected", Refusal::Unusable),
        ("invalid_request", Refusal::Unusable),
        ("too_large", Refusal::Unusable),
        ("conflict", Refusal::Unusable),
        ("provider_failed", Refusal::ProviderFailed),
        ("result_gone", Refusal::ResultGone),
        ("call_unknown", Refusal::ResultGone),
        ("subject_exhausted", Refusal::SubjectExhausted),
        ("concurrency_exhausted", Refusal::AccountBusy),
        ("rate_limited", Refusal::AccountBusy),
        ("background_exhausted", Refusal::ServiceUnavailable),
        ("busy", Refusal::ServiceUnavailable),
        ("paused", Refusal::ServiceUnavailable),
        ("accounting_unavailable", Refusal::ServiceUnavailable),
        ("provider_unavailable", Refusal::ServiceUnavailable),
        ("pass_expired", Refusal::PassExpired),
        ("pass_missing", Refusal::PassRefused),
        ("pass_signature", Refusal::PassRefused),
        ("pass_audience", Refusal::PassRefused),
        ("pass_malformed", Refusal::PassRefused),
        ("funding_required", Refusal::Unexpected),
        ("device_bound", Refusal::Unexpected),
        ("free_month_exhausted", Refusal::Unexpected),
        ("free_day_exhausted", Refusal::Unexpected),
        ("picture_gone", Refusal::Unexpected),
    ];

    // Why there is no answer, or none where the body holds neither a code nor a stop.
    pub fn refused(body: &Value) -> Option<CallEnd> {
        let word = body.get("code").or_else(|| body.get("stop"))?.as_str()?;
        let known = CallEnd::REFUSALS.into_iter().find(|(code, _)| *code == word);

        let (code, refusal) = known.unwrap_or(("unknown", Refusal::Unexpected));
        Some(CallEnd::Refused { code, refusal })
    }

    // What an `ended` or a `failed` event holds. The text of an answer is all of its message's.
    pub fn new(event: &str, data: &[u8]) -> CallEnd {
        let Ok(end) = serde_json::from_slice::<Value>(data) else {
            return CallEnd::Unreadable;
        };
        if event == "failed" || end["stop"] != "completed" {
            return CallEnd::refused(&end).unwrap_or(CallEnd::Unreadable);
        }

        let Some(parts) = end["message"]["parts"].as_array() else {
            return CallEnd::Unreadable;
        };
        CallEnd::Completed(parts.iter().filter_map(|part| part["text"].as_str()).collect())
    }

    // The end of a call whose first ask broke off, and may have been paid for. What the service says before it looks a call up tells nothing of that one.
    pub fn after_broken(self) -> CallEnd {
        match self {
            CallEnd::Unreached
            | CallEnd::Refused {
                code: "rate_limited" | "busy" | "accounting_unavailable" | "pass_expired",
                ..
            } => CallEnd::Broken,
            CallEnd::Completed(_)
            | CallEnd::Refused { .. }
            | CallEnd::Unreadable
            | CallEnd::Broken => self,
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            CallEnd::Completed(_) => "completed",
            CallEnd::Refused { code, .. } => code,
            CallEnd::Unreadable => "unreadable",
            CallEnd::Broken => "broken",
            CallEnd::Unreached => "unreached",
        }
    }

    pub fn answer(self) -> Result<String, Refusal> {
        match self {
            CallEnd::Completed(text) => Ok(text),
            CallEnd::Refused { refusal, .. } => Err(refusal),
            CallEnd::Unreadable => Err(Refusal::Unusable),
            CallEnd::Broken => Err(Refusal::NoAnswer),
            CallEnd::Unreached => Err(Refusal::ServiceUnavailable),
        }
    }
}

// The event stream of one answer, read to its first `ended` or `failed`. Every other event and the heartbeats are passed over.
#[derive(Default)]
pub struct AnswerStream {
    // The line that is not whole yet.
    line: Vec<u8>,
    event: Vec<u8>,
    data: Vec<u8>,
    read: usize,
}

impl AnswerStream {
    // An answer of 16,000 tokens comes to well under a quarter of it.
    pub const MOST_BYTES: usize = 4 * 1024 * 1024;

    pub fn new() -> AnswerStream {
        AnswerStream::default()
    }

    // The answer's end once these bytes brought it.
    pub fn feed(&mut self, bytes: &[u8]) -> Option<CallEnd> {
        self.read += bytes.len();
        if self.read > AnswerStream::MOST_BYTES {
            return Some(CallEnd::Unreadable);
        }

        for part in bytes.split_inclusive(|byte| *byte == b'\n') {
            self.line.extend_from_slice(part);
            if !self.line.ends_with(b"\n") {
                break;
            }

            let line = std::mem::take(&mut self.line);
            let line = line.trim_ascii_end();
            if let Some(event) = line.strip_prefix(b"event:") {
                self.event = event.trim_ascii_start().to_vec();
            } else if let Some(data) = line.strip_prefix(b"data:") {
                self.data.extend_from_slice(data);
                self.data.push(b'\n');
            } else if line.is_empty() {
                let event = std::mem::take(&mut self.event);
                let data = std::mem::take(&mut self.data);
                match event.as_slice() {
                    b"ended" => return Some(CallEnd::new("ended", &data)),
                    b"failed" => return Some(CallEnd::new("failed", &data)),
                    _ => {}
                }
            }
        }

        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wire() -> Value {
        let fixtures = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../../packages/api-contract/ai/wire/fixtures.json"
        );
        serde_json::from_slice(&std::fs::read(fixtures).unwrap()).unwrap()
    }

    // What the service's own code makes of an end, beside it.
    fn told(end: CallEnd) -> String {
        let code = end.code().to_owned();
        match end.answer() {
            Ok(text) => format!("{code}: {text}"),
            Err(refusal) => format!("{code}: {refusal:?}"),
        }
    }

    #[test]
    fn every_end_the_wire_knows_says_whose_fault_it_is() {
        let wire = wire();

        let refusals = wire["refusals"].as_array().unwrap().iter();
        let refusals = refusals.map(|refusal| told(CallEnd::refused(&refusal["body"]).unwrap()));
        assert_eq!(
            refusals.collect::<Vec<_>>(),
            [
                "invalid_request: Unusable",
                "provider_rejected: Unusable",
                "pass_missing: PassRefused",
                "pass_signature: PassRefused",
                "pass_audience: PassRefused",
                "pass_malformed: PassRefused",
                "pass_expired: PassExpired",
                "funding_required: Unexpected",
                "device_bound: Unexpected",
                "call_unknown: ResultGone",
                "conflict: Unusable",
                "result_gone: ResultGone",
                "picture_gone: Unexpected",
                "too_large: Unusable",
                "subject_exhausted: SubjectExhausted",
                "free_month_exhausted: Unexpected",
                "free_day_exhausted: Unexpected",
                "background_exhausted: ServiceUnavailable",
                "concurrency_exhausted: AccountBusy",
                "rate_limited: AccountBusy",
                "busy: ServiceUnavailable",
                "paused: ServiceUnavailable",
                "accounting_unavailable: ServiceUnavailable",
                "provider_unavailable: ServiceUnavailable",
            ]
        );

        let mut ends: Vec<String> = wire["textTerminals"]
            .as_object()
            .unwrap()
            .values()
            .map(|end| {
                let data = serde_json::to_vec(&end["data"]).unwrap();
                told(CallEnd::new(end["event"].as_str().unwrap(), &data))
            })
            .collect();
        ends.sort();
        assert_eq!(
            ends,
            [
                "completed: Hello",
                "completed: Hello",
                "declined: Declined",
                "provider_failed: ProviderFailed",
                "provider_rejected: Unusable",
                "provider_unavailable: ServiceUnavailable",
                "tool_calls: Unusable",
                "truncated: Unusable",
            ]
        );
    }

    // A code goes into a log line, so what the wire does not know is told as unknown.
    #[test]
    fn an_end_that_is_none_of_the_wire_s_repeats_nothing() {
        let ends = [
            "not json",
            "{}",
            r#"{"stop": "completed", "message": {}}"#,
            r#"{"stop": "I saw a quokka"}"#,
            r#"{"code": "quokka"}"#,
        ]
        .map(|data| told(CallEnd::new("ended", data.as_bytes())));

        let unreadable = "unreadable: Unusable";
        let unknown = "unknown: Unexpected";
        assert_eq!(ends, [unreadable, unreadable, unreadable, unknown, unknown]);
    }

    #[test]
    fn a_word_said_before_the_call_is_looked_up_tells_nothing_of_the_ask_that_broke_off() {
        let refusals = CallEnd::REFUSALS.iter();
        let silent = refusals.filter(|(code, refusal)| {
            let again = CallEnd::Refused {
                code,
                refusal: *refusal,
            };
            again.after_broken() == CallEnd::Broken
        });

        assert_eq!(
            silent.map(|(code, _)| *code).collect::<Vec<_>>(),
            [
                "rate_limited",
                "busy",
                "accounting_unavailable",
                "pass_expired"
            ]
        );
        assert_eq!(told(CallEnd::Unreached.after_broken()), "broken: NoAnswer");
        let answered = CallEnd::Completed("Big answer".to_owned());
        assert_eq!(told(answered.after_broken()), "completed: Big answer");
    }

    #[test]
    fn an_answer_is_read_to_its_end_however_its_bytes_arrive() {
        let events: Vec<String> = wire()["textEvents"]
            .as_array()
            .unwrap()
            .iter()
            .map(|event| {
                format!(
                    "event: {}\r\ndata: {}\r\n\r\n",
                    event["event"].as_str().unwrap(),
                    event["data"]
                )
            })
            .collect();
        let answer = format!(": beat\n\n{}", events.concat());
        let ended = events[4].len();

        let mut stream = AnswerStream::new();
        let mut read = 0;
        let mut end = None;
        for byte in answer.as_bytes().chunks(1) {
            read += 1;
            end = stream.feed(byte);
            if end.is_some() {
                break;
            }
        }
        assert_eq!(read, answer.len() - ended);
        assert_eq!(told(end.unwrap()), "completed: Hello");

        let whole = AnswerStream::new().feed(answer.as_bytes());
        assert_eq!(told(whole.unwrap()), "completed: Hello");

        let broken_off = &answer.as_bytes()[..answer.len() - ended - 1];
        assert!(AnswerStream::new().feed(broken_off).is_none());
    }

    #[test]
    fn an_answer_without_an_end_is_not_held_for_ever() {
        let mut stream = AnswerStream::new();
        let megabyte = vec![b'a'; 1024 * 1024];

        let ends: Vec<Option<String>> = (0..5).map(|_| stream.feed(&megabyte).map(told)).collect();

        let unreadable = Some("unreadable: Unusable".to_owned());
        assert_eq!(ends, [None, None, None, None, unreadable]);
    }
}
