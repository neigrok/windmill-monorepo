use sync_core::json::{Json, Object};

// The members of an object that holds these and no other. The wire has no member that a reader may pass over.
pub(crate) fn whole_object<'a>(value: &'a Json, names: &[&str]) -> Option<&'a Object> {
    let object = value.as_object()?;
    let is_whole = object.members().len() == names.len() && object.holds_only(names);

    is_whole.then_some(object)
}

// One of the classes of model that serve a call.
pub(crate) fn is_class(value: &Json) -> bool {
    matches!(value.as_str(), Some("large" | "medium" | "small"))
}

// A sum of US dollars, counted in billionths of one as the wire writes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Amount(u64);

impl Amount {
    const PLACES: usize = 9;

    // Whole digits without a leading zero, and up to nine more after a point.
    pub(crate) fn parse(value: &Json) -> Option<Amount> {
        let text = value.as_str()?;
        let (whole, fraction) = match text.split_once('.') {
            Some((whole, fraction)) => (whole, Some(fraction)),
            None => (text, None),
        };

        let is_digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
        let is_plain = whole == "0" || !whole.starts_with('0');
        let is_fraction =
            fraction.is_none_or(|text| is_digits(text) && text.len() <= Amount::PLACES);
        if !(is_digits(whole) && is_plain && is_fraction) {
            return None;
        }

        let billionths = format!(
            "{whole}{:0<1$}",
            fraction.unwrap_or_default(),
            Amount::PLACES
        );
        billionths.parse().ok().map(Amount)
    }

    pub fn is_nothing(self) -> bool {
        self.0 == 0
    }

    // As a decimal number of dollars.
    pub fn decimal(self) -> String {
        let billion = 10_u64.pow(9);

        format!("{}.{:09}", self.0 / billion, self.0 % billion)
    }
}

// An ability as the model calls it, whole.
pub(crate) fn is_tool_call(value: &Json) -> bool {
    let Some(call) = whole_object(value, &["id", "name", "input"]) else {
        return false;
    };

    let text = |name: &str| call.get(name).and_then(Json::as_str);
    let is_named = text("name").is_some_and(|name| {
        let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_');
        (1..=64).contains(&name.len()) && name.bytes().all(is_plain)
    });
    let has_input = call.get("input").is_some_and(|input| input.as_object().is_some());
    text("id").is_some_and(|id| !id.is_empty()) && is_named && has_input
}

// The model's message as the next round sends it back: its texts and calls, and the service's own seal.
pub(crate) fn is_message(value: &Json) -> bool {
    let Some(message) = whole_object(value, &["role", "parts", "carry"]) else {
        return false;
    };

    let is_part = |part: &Json| {
        let text = whole_object(part, &["text"]).and_then(|part| part.get("text"));
        let call = whole_object(part, &["toolCall"]).and_then(|part| part.get("toolCall"));
        text.is_some_and(|text| text.as_str().is_some()) || call.is_some_and(is_tool_call)
    };
    let parts = message.get("parts").and_then(Json::as_array);
    message.get("role").and_then(Json::as_str) == Some("assistant")
        && message.get("carry").is_some_and(|carry| carry.as_str().is_some())
        && parts.is_some_and(|parts| parts.iter().all(is_part))
}
