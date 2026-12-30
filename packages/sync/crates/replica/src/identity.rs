use sync_core::id::{GestureId, ReplicaId};
use sync_core::stamp::Actor;

use crate::errors::EntropyError;
use crate::instance::actor::EngineActor;
use crate::model::device_meta::ForkGuard;

// The ids a host has minted for it, of a closed list. A record's id is none of them: its type says how that is minted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdKind {
    Replica,
    Actor,
    ForkGuard,
    Gesture,
}

impl IdKind {
    pub const ALL: [Self; 4] = [Self::Replica, Self::Actor, Self::ForkGuard, Self::Gesture];

    pub fn name(self) -> &'static str {
        match self {
            Self::Replica => "replica",
            Self::Actor => "actor",
            Self::ForkGuard => "forkGuard",
            Self::Gesture => "gesture",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }

    // One id of the kind from random bytes, 64 of which cover any. Each has the law's form: an actor D-2's, and a replica id, a fork guard and a gesture id D-3's.
    pub fn mint(self, entropy: &[u8]) -> Result<Minted, EntropyError> {
        let hex = b"0123456789abcdef";
        let lowercase = b"0123456789abcdefghijklmnopqrstuvwxyz";
        let (prefix, alphabet, length): (&str, &[u8], usize) = match self {
            Self::Replica => ("rp_", hex, 32),
            Self::Actor => ("r_", lowercase, 12),
            Self::ForkGuard => ("fg_", hex, 32),
            Self::Gesture => ("g_", lowercase, 24),
        };

        // A symbol takes a byte by rejection: one past the alphabet's last whole run is passed over, so each symbol is as likely as another, and a byte below the alphabet's length is its own symbol.
        let fair = 256 - 256 % alphabet.len();
        let fair_bytes = entropy.iter().map(|byte| usize::from(*byte)).filter(|byte| *byte < fair);
        let symbols: String = fair_bytes
            .take(length)
            .map(|byte| char::from(alphabet[byte % alphabet.len()]))
            .collect();
        if symbols.len() < length {
            return Err(EntropyError::new(self, symbols.len(), length));
        }
        let id = format!("{prefix}{symbols}");

        match self {
            Self::Replica => match ReplicaId::new(&id) {
                Ok(replica) => Ok(Minted::Replica(replica)),
                Err(_) => unreachable!("a replica id is minted in its own form"),
            },
            Self::Actor => match Actor::new(&id).ok().and_then(EngineActor::new) {
                Some(actor) => Ok(Minted::Actor(actor)),
                None => {
                    unreachable!("an actor is minted in its own form, which is not the server's")
                }
            },
            Self::ForkGuard => Ok(Minted::ForkGuard(ForkGuard::new(&id))),
            Self::Gesture => Ok(Minted::Gesture(GestureId::new(&id))),
        }
    }
}

// An id as it was minted, of its own type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Minted {
    Replica(ReplicaId),
    Actor(EngineActor),
    ForkGuard(ForkGuard),
    Gesture(GestureId),
}

impl Minted {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Replica(replica) => replica.as_str(),
            Self::Actor(actor) => actor.as_str(),
            Self::ForkGuard(guard) => guard.as_str(),
            Self::Gesture(gesture) => gesture.as_str(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_is_minted_in_its_form_and_a_byte_below_its_alphabets_length_is_its_own_symbol() {
        let entropy: Vec<u8> = (0..64).collect();

        let minted = IdKind::ALL.map(|kind| kind.mint(&entropy).unwrap());
        let ids = minted.each_ref().map(Minted::as_str);

        assert_eq!(
            ids,
            [
                "rp_0123456789abcdef0123456789abcdef",
                "r_0123456789ab",
                "fg_0123456789abcdef0123456789abcdef",
                "g_0123456789abcdefghijklmn",
            ]
        );
        assert_eq!(
            minted[1],
            Minted::Actor(EngineActor::new(Actor::new("r_0123456789ab").unwrap()).unwrap())
        );
    }

    // 256 bytes hold seven whole runs of 36 symbols and four bytes more, which would make four symbols likelier than the rest.
    #[test]
    fn every_symbol_is_as_likely_as_another() {
        let mut drawn = Vec::new();
        for byte in 0..=255 {
            match IdKind::Actor.mint(&[byte; 12]) {
                Ok(actor) => drawn.extend(actor.as_str().chars().last()),
                Err(error) => assert_eq!(error, EntropyError::new(IdKind::Actor, 0, 12)),
            }
        }

        let times = |symbol: char| drawn.iter().filter(|drawn| **drawn == symbol).count();
        let counts: Vec<usize> =
            "0123456789abcdefghijklmnopqrstuvwxyz".chars().map(times).collect();

        assert_eq!(drawn.len(), 252);
        assert_eq!(counts, [7; 36]);
    }

    #[test]
    fn a_byte_past_the_last_whole_run_is_passed_over_and_too_few_bytes_mint_nothing() {
        let with_passed_over = [252, 35, 253, 36, 254, 251, 255, 0, 1, 2, 3, 4, 5, 6, 7, 8];
        let too_few = [252, 35, 253, 36, 254, 251, 255, 0];

        let actor = IdKind::Actor.mint(&with_passed_over).unwrap();
        let short = IdKind::Actor.mint(&too_few).unwrap_err();

        assert_eq!(actor.as_str(), "r_z0z012345678");
        assert_eq!(short, EntropyError::new(IdKind::Actor, 4, 12));
        assert_eq!(
            short.to_string(),
            "the random bytes gave 4 of the 12 symbols an id of the kind `actor` takes"
        );
    }
}
