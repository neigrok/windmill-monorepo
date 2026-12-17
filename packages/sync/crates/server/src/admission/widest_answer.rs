use sync_core::id::AccountId;
use sync_core::jcs::{Canonical, ObjectWriter};
use sync_core::json::{Json, Object};
use sync_core::limits::ByteCount;
use sync_core::number::Number;
use sync_core::seq::IntentNumber;

use crate::ports::store::Epoch;

// A result under its `n`, its members in jcs order, as a push's answer carries it.
#[derive(Clone, Debug, PartialEq)]
pub struct NumberedResult(Canonical);

impl NumberedResult {
    pub fn new(n: IntentNumber, result: &Json) -> Self {
        let members = result.as_object().map_or(&[][..], Object::members);
        let before_n = members.partition_point(|(name, _)| &**name < "n");
        let (before_n, after_n) = members.split_at(before_n);

        let mut numbered = ObjectWriter::new();
        for (name, member) in before_n {
            numbered.json(name, member);
        }
        numbered.count("n", n.get());
        for (name, member) in after_n {
            numbered.json(name, member);
        }
        Self(numbered.finish())
    }

    pub fn canonical(&self) -> &Canonical {
        &self.0
    }
}

// A push's `200` measured at its widest: canonical UTF-8, `serverTime`, `lastN`, `retry.n` and
// `retry.retryAfterMs` at the largest safe integer, beside the numbered results it carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WidestAnswer {
    bytes: usize,
    results: usize,
}

impl WidestAnswer {
    // Served as `account` in `epoch`, carrying no result yet.
    pub fn new(epoch: &Epoch, account: &AccountId) -> Self {
        let widest = Number::MAX_SAFE_COUNT;

        let mut envelope = ObjectWriter::new();
        envelope.str("as", account.as_str());
        envelope.str("epoch", epoch.as_str());
        envelope.count("lastN", widest);
        envelope.stored_items("results", "");
        {
            let mut retry = envelope.object("retry");
            retry.count("n", widest);
            retry.count("retryAfterMs", widest);
        }
        envelope.count("serverTime", widest);

        Self {
            bytes: envelope.finish().as_str().len(),
            results: 0,
        }
    }

    // One result carried alone under the widest `n`, as admission measures it.
    pub fn alone(epoch: &Epoch, account: &AccountId, result: &Json) -> Self {
        let numbered = NumberedResult::new(IntentNumber::LAST, result);
        Self::new(epoch, account).with_result(&numbered)
    }

    // With one more result, after a comma when it follows another.
    pub fn with_result(self, result: &NumberedResult) -> Self {
        let comma = usize::from(self.results > 0);
        Self {
            bytes: self.bytes + comma + result.canonical().as_str().len(),
            results: self.results + 1,
        }
    }

    pub fn bytes(&self) -> ByteCount {
        ByteCount::new(self.bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_measures_as_its_whole_widest_text_however_many_results_it_carries() {
        let epoch = Epoch::new("Epoch one");
        let account = AccountId::new("John Doe").unwrap();
        let created = Json::parse(br#"{"s": "ok", "seq": 20, "write": []}"#).unwrap();
        let refused =
            Json::parse(br#"{"code": "stale", "detail": {"id": "Big task"}, "s": "refused"}"#)
                .unwrap();

        let first = NumberedResult::new(IntentNumber::new(1).unwrap(), &created);
        let second = NumberedResult::new(IntentNumber::new(20).unwrap(), &refused);
        let empty = WidestAnswer::new(&epoch, &account);
        let carried = empty.with_result(&first).with_result(&second);
        let alone = WidestAnswer::alone(&epoch, &account, &refused);

        let widest = "9007199254740991";
        let envelope = |results: &str| {
            format!(
                r#"{{"as":"John Doe","epoch":"Epoch one","lastN":{widest},"results":[{results}],"retry":{{"n":{widest},"retryAfterMs":{widest}}},"serverTime":{widest}}}"#
            )
        };
        let whole = [
            envelope(""),
            envelope(
                r#"{"n":1,"s":"ok","seq":20,"write":[]},{"code":"stale","detail":{"id":"Big task"},"n":20,"s":"refused"}"#,
            ),
            envelope(&format!(
                r#"{{"code":"stale","detail":{{"id":"Big task"}},"n":{widest},"s":"refused"}}"#
            )),
        ];
        assert_eq!(
            [empty.bytes(), carried.bytes(), alone.bytes()],
            whole.map(|text| ByteCount::new(text.len()))
        );
    }
}
