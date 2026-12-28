// Whether the person has turned on the feature that would ask the AI service, as it stands now.
pub trait AiConsent {
    fn is_turned_on(&self) -> bool;
}

// That the person has the feature turned on, asked a moment ago. Nothing a person wrote is sent without one, one serves one sending, and there is no way to one but to ask.
#[derive(Debug)]
pub struct TurnedOn(());

impl TurnedOn {
    pub fn asked(consent: &dyn AiConsent) -> Option<TurnedOn> {
        consent.is_turned_on().then_some(TurnedOn(()))
    }
}
