use sync_core::stamp::Actor;

// The actor of an engine instance, which stamps what its device writes: any actor but `srv`, which stamps what the server writes. None is made of the server's, so no instance bears it and no device's stamp is taken for the server's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EngineActor(Actor);

impl EngineActor {
    pub fn new(actor: Actor) -> Option<Self> {
        if actor == Actor::SERVER {
            return None;
        }

        Some(Self(actor))
    }

    // The actor a stamp of the instance bears.
    pub fn get(self) -> Actor {
        self.0
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}
