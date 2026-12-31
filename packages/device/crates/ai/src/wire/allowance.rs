use sync_core::json::Json;

use crate::refusals::CallRefusal;
use crate::wire::shapes::{Amount, is_class, whole_object};

// What holds a question back that an allowance has no room for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortfall {
    // Nothing is left.
    Spent,
    // Earlier calls hold the rest until what they cost is known.
    Held,
    // Something is left, and the question needs more.
    TooLarge,
}

// What the service says is left to whoever asked, beside an answer or a refusal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Allowance {
    refusal: Option<CallRefusal>,
    shortfall: Shortfall,
    returns_at: Option<u64>,
    writes_down_speech: bool,
    is_windmill_ones: bool,
    limit: Amount,
    remaining: Amount,
}

impl Allowance {
    // Where the service tells it to whoever asks for nothing else.
    pub const PATH: &'static str = "/v1/allowance";

    // What a question asked now would be refused with, or none where one could be answered.
    pub fn refusal(&self) -> Option<CallRefusal> {
        self.refusal
    }

    // Why a question was refused, where it was refused for want of it.
    pub fn shortfall(&self) -> Shortfall {
        self.shortfall
    }

    // When what the refusal names is there again, in milliseconds of UTC.
    pub fn returns_at(&self) -> Option<u64> {
        self.returns_at
    }

    // Whether it pays for writing down what a person says.
    pub fn writes_down_speech(&self) -> bool {
        self.writes_down_speech
    }

    // Whether Windmill One pays for it.
    pub fn is_windmill_ones(&self) -> bool {
        self.is_windmill_ones
    }

    // The most that its period gives.
    pub fn limit(&self) -> Amount {
        self.limit
    }

    pub fn remaining(&self) -> Amount {
        self.remaining
    }

    // What the service answered to whoever asked for nothing else. None for a refusal, and for what no allowance reads like.
    pub fn heard(status: u16, body: &[u8]) -> Option<Allowance> {
        let told = Json::parse(body).ok().filter(|_| status == 200)?;

        Allowance::parse(&told)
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
        let tier = text("tier")?;
        let is_known = matches!(tier, "anonymous" | "free" | "one")
            && matches!(
                text("period")?,
                "lifetime" | "calendar_month_utc" | "billing_period"
            );

        let amount = |name: &str| Amount::parse(allowance.get(name)?);
        let limit = amount("limit")?;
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
        let shortfall = match (remaining.is_nothing(), reserved.is_nothing()) {
            (true, true) => Shortfall::Spent,
            (true, false) => Shortfall::Held,
            (false, _) => Shortfall::TooLarge,
        };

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
            shortfall,
            returns_at,
            writes_down_speech,
            is_windmill_ones: tier == "one",
            limit,
            remaining,
        })
    }
}

#[cfg(test)]
mod tests {
    use sync_core::json::{Object, ObjectBuilder};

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
                let shortfall = allowance.shortfall();
                let returns_at = allowance.returns_at();
                let speech = allowance.writes_down_speech();
                format!("{name}: {refusal}, {shortfall:?}, {returns_at:?}, {speech}")
            })
            .collect();

        assert_eq!(
            told,
            [
                "anonymous: ok, TooLarge, None, false",
                "concurrency_exhausted: concurrency_exhausted, TooLarge, None, false",
                "free: ok, TooLarge, None, false",
                "free_day_exhausted: free_day_exhausted, TooLarge, Some(1800057600000), false",
                "free_month_exhausted: free_month_exhausted, TooLarge, Some(1801440000000), false",
                "one_owner: ok, TooLarge, None, true",
                "one_subscription: ok, TooLarge, None, true",
                "one_without_grant: ok, TooLarge, None, false",
                "subject_exhausted: subject_exhausted, Spent, Some(1801440000000), false",
            ]
        );
    }

    #[test]
    fn an_allowance_without_room_says_what_holds_the_question_back() {
        let wire = wire();
        let exhausted = wire.get("allowances").unwrap().get("subject_exhausted").unwrap();
        let shortfall = |remaining: &str, reserved: &str| {
            let members = exhausted.as_object().unwrap().members().iter();
            let same = members.fold(ObjectBuilder::new(), |same, (name, value)| {
                same.json(name, value.clone())
            });
            let changed = same.str("remaining", remaining).str("reserved", reserved);
            Allowance::parse(&changed.object()).unwrap().shortfall()
        };

        assert_eq!(shortfall("0", "0"), Shortfall::Spent);
        assert_eq!(shortfall("0", "0.1"), Shortfall::Held);
        assert_eq!(shortfall("0.1", "0.1"), Shortfall::TooLarge);
    }

    #[test]
    fn what_is_left_is_told_to_the_billionth_and_with_whether_windmill_one_pays_for_it() {
        let wire = wire();
        let allowances = wire.get("allowances").unwrap().as_object().unwrap().members().iter();
        let left: Vec<String> = allowances
            .map(|(name, allowance)| {
                let allowance = Allowance::parse(allowance).unwrap();
                let remaining = allowance.remaining().decimal();
                let limit = allowance.limit().decimal();
                let is_ones = allowance.is_windmill_ones();
                format!("{name}: {remaining} of {limit}, {is_ones}")
            })
            .collect();

        assert_eq!(
            left,
            [
                "anonymous: 0.250000000 of 0.250000000, false",
                "concurrency_exhausted: 0.498000000 of 0.500000000, false",
                "free: 0.470000000 of 0.500000000, false",
                "free_day_exhausted: 0.500000000 of 0.500000000, false",
                "free_month_exhausted: 0.500000000 of 0.500000000, false",
                "one_owner: 7.000000000 of 7.000000000, true",
                "one_subscription: 6.700000000 of 7.000000000, true",
                "one_without_grant: 0.500000000 of 0.500000000, false",
                "subject_exhausted: 0.000000000 of 0.500000000, false",
            ]
        );

        let amount = |text: &str| Amount::parse(&Json::String(text.into())).map(Amount::decimal);
        assert_eq!(amount("12.000000001").as_deref(), Some("12.000000001"));
        assert_eq!(amount("99999999999"), None);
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
