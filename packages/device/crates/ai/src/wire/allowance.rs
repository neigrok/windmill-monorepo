use sync_core::json::Json;

use crate::refusals::CallRefusal;
use crate::wire::shapes::{Amount, is_class, whole_object};

// What the service says is left to whoever asked, beside an answer or a refusal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Allowance {
    refusal: Option<CallRefusal>,
    is_used_up: bool,
    returns_at: Option<u64>,
    writes_down_speech: bool,
}

impl Allowance {
    // Where the service tells it to whoever asks for nothing else.
    pub const PATH: &'static str = "/v1/allowance";

    // What a question asked now would be refused with, or none where one could be answered.
    pub fn refusal(&self) -> Option<CallRefusal> {
        self.refusal
    }

    // Whether nothing is left and nothing is held by a call under way. Where that is not so, a question refused for want of it was too large.
    pub fn is_used_up(&self) -> bool {
        self.is_used_up
    }

    // When what the refusal names is there again, in milliseconds of UTC.
    pub fn returns_at(&self) -> Option<u64> {
        self.returns_at
    }

    // Whether it pays for writing down what a person says.
    pub fn writes_down_speech(&self) -> bool {
        self.writes_down_speech
    }

    // What an answer or a refusal tells of it, which is null where the service could not know it.
    pub(crate) fn told(beside: &Json) -> Option<Option<Allowance>> {
        let allowance = beside.get("allowance")?;
        if *allowance == Json::Null {
            return Some(None);
        }

        Allowance::parse(allowance).map(Some)
    }

    pub(crate) fn parse(value: &Json) -> Option<Allowance> {
        let names = [
            "tier",
            "period",
            "limit",
            "used",
            "reserved",
            "remaining",
            "resetsAt",
            "budgetResetsAt",
            "code",
            "capabilities",
        ];
        let allowance = whole_object(value, &names)?;
        let text = |name: &str| allowance.get(name)?.as_str();
        let is_known = matches!(text("tier")?, "anonymous" | "free" | "one")
            && matches!(
                text("period")?,
                "lifetime" | "calendar_month_utc" | "billing_period"
            );

        let amount = |name: &str| Amount::parse(allowance.get(name)?);
        amount("limit")?;
        amount("used")?;
        let remaining = amount("remaining")?;
        let reserved = amount("reserved")?;

        let moment = |name: &str| match allowance.get(name)? {
            Json::Null => Some(None),
            Json::Number(number) => number.safe_count().map(Some),
            Json::Bool(_) | Json::String(_) | Json::Array(_) | Json::Object(_) => None,
        };
        moment("resetsAt")?;
        let returns_at = moment("budgetResetsAt")?;

        let capabilities =
            whole_object(allowance.get("capabilities")?, &["text", "transcription"])?;
        let writes_down_speech = capabilities.get("transcription")?.as_bool()?;
        let served = whole_object(capabilities.get("text")?, &["large", "medium", "small"])?;
        let are_served = served.members().iter().all(|(_, class)| is_class(class));

        let refusal = match text("code")? {
            "ok" => None,
            code => Some(CallRefusal::new(code).filter(|refusal| refusal.is_of_an_allowance())?),
        };
        (is_known && are_served).then_some(Allowance {
            refusal,
            is_used_up: remaining.is_nothing() && reserved.is_nothing(),
            returns_at,
            writes_down_speech,
        })
    }
}

#[cfg(test)]
mod tests {
    use sync_core::json::Object;

    use super::*;

    fn wire() -> Json {
        let wire = include_str!("../../../../../api-contract/ai/wire/fixtures.json");
        Json::parse(wire.as_bytes()).unwrap()
    }

    #[test]
    fn every_allowance_of_the_shared_wire_says_what_a_question_meets_now() {
        let wire = wire();
        let allowances = wire.get("allowances").unwrap().as_object().unwrap().members().iter();
        let told: Vec<String> = allowances
            .map(|(name, allowance)| {
                let allowance = Allowance::parse(allowance).unwrap();
                let refusal = allowance.refusal().map_or("ok", CallRefusal::code);
                let is_used_up = allowance.is_used_up();
                let returns_at = allowance.returns_at();
                let speech = allowance.writes_down_speech();
                format!("{name}: {refusal}, {is_used_up}, {returns_at:?}, {speech}")
            })
            .collect();

        assert_eq!(
            told,
            [
                "anonymous: ok, false, None, false",
                "concurrency_exhausted: concurrency_exhausted, false, None, false",
                "free: ok, false, None, false",
                "free_day_exhausted: free_day_exhausted, false, Some(1800057600000), false",
                "free_month_exhausted: free_month_exhausted, false, Some(1801440000000), false",
                "one_owner: ok, false, None, true",
                "one_subscription: ok, false, None, true",
                "one_without_grant: ok, false, None, false",
                "subject_exhausted: subject_exhausted, true, Some(1801440000000), false",
            ]
        );
    }

    #[test]
    fn an_allowance_with_a_member_of_another_kind_is_none() {
        let wire = wire();
        let allowance = wire.get("allowance").unwrap().as_object().unwrap().clone();
        assert!(Allowance::parse(&Json::Object(allowance.clone())).is_some());

        let text = |text: &str| Json::String(text.into());
        let changed = [
            ("tier", text("gold")),
            ("period", text("week")),
            ("limit", text("1.")),
            ("used", text("00.5")),
            ("reserved", text("1.0000000001")),
            ("remaining", text("-1")),
            ("resetsAt", text("tomorrow")),
            ("budgetResetsAt", Json::Bool(false)),
            ("code", text("busy")),
            ("capabilities", Json::Null),
            ("more", Json::Null),
        ];
        let read = changed.map(|(name, value)| {
            let changed: Object = allowance.with_member(name, value);
            Allowance::parse(&Json::Object(changed)).is_some()
        });
        assert_eq!(read, [false; 11]);
    }
}
