use sync_replica::queries::due::Silence;

// What the rest of a store waits for, where not all that its service holds of it is here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Awaits {
    // The next answers, which come by themselves.
    Answers,
    Network,
    // The session of its account has ended, so nobody may ask for it.
    SignIn,
    // The service has no more answers for this version of the app.
    Update,
}

impl Awaits {
    // A network brings nothing to a store that asks for nothing, so that is told of first.
    pub fn new(silence: Option<Silence>, has_network: bool) -> Awaits {
        match silence {
            Some(Silence::CredentialFails) => Awaits::SignIn,
            Some(Silence::BuildRefused | Silence::ReaderRefused) => Awaits::Update,
            None if has_network => Awaits::Answers,
            None => Awaits::Network,
        }
    }
}
