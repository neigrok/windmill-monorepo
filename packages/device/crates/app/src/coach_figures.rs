use device_account::event_queue::{Event, EventValue};
use device_coach::end::EndCode;
use device_coach::told::Told;

// What our figures call the turns of a Coach and the calls that the model made in them, and the words of its own that stand there.
pub(crate) trait CoachFigures {
    const TURN: &'static str;
    const ABILITY: &'static str;

    // None for a name that is no ability's.
    fn ability_label(name: &str) -> Option<&'static str>;

    fn refusal_label(code: &str) -> &'static str;

    // What a turn told of itself. A name or a code outside our own lists goes by a word of ours.
    fn event(told: &Told) -> Option<Event> {
        match told {
            Told::Ability { name, refused } => {
                let name = name.as_deref().and_then(Self::ability_label);
                let outcome = refused.as_deref();
                let outcome = outcome.map_or("ok", Self::refusal_label);

                Some(Event::new(
                    Self::ABILITY,
                    vec![
                        ("name", EventValue::Label(name.unwrap_or("unoffered"))),
                        ("outcome", EventValue::Label(outcome)),
                    ],
                ))
            }
            Told::Turn(told) => {
                let label =
                    |name: &'static str, value: &'static str| (name, EventValue::Label(value));
                let count = |name: &'static str, value: u64| {
                    let value = u32::try_from(value).unwrap_or(u32::MAX);
                    (name, EventValue::Number(value))
                };
                let truncated = if told.is_truncated() { "true" } else { "false" };

                let mut properties = vec![
                    label("state", told.state().name()),
                    label("seat", told.seat().name()),
                    label("truncated", truncated),
                    count("rounds", told.rounds()),
                    count("ability_calls", told.runs()),
                    count("refusals", told.refusals()),
                    count("answer_bytes", told.answer_bytes() as u64),
                    count("duration_ms", told.duration_ms()),
                ];
                let code = told.code().map(|code| match code {
                    EndCode::Product(refusal) => Self::refusal_label(refusal),
                    EndCode::Pass(_)
                    | EndCode::Call(_)
                    | EndCode::Answer(_)
                    | EndCode::InvalidAnswer
                    | EndCode::AnswerTimeout
                    | EndCode::ModelCallLimit
                    | EndCode::HostFault => code.label(),
                });
                properties.extend(code.map(|code| label("code", code)));
                Some(Event::new(Self::TURN, properties))
            }
            // It is reported, and is no figure.
            Told::Fault(_) => None,
        }
    }
}
