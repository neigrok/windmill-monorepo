use sync_replica::identity::{IdKind, Minted};

// Where an engine gets its random bytes, which no store holds and no caller knows. Whoever opens an engine hands it one: the system's, or in a test one whose bytes are known.
pub trait Entropy: Send + Sync {
    // So many random bytes, or none where the source has not so many to give.
    fn draw(&self, count: usize) -> Option<Vec<u8>>;

    // One id of the kind, of the 64 bytes that cover any.
    fn mint(&self, kind: IdKind) -> Option<Minted> {
        let drawn = self.draw(64)?;
        kind.mint(&drawn).ok()
    }
}

// The random source of the system.
pub struct SystemEntropy;

impl Entropy for SystemEntropy {
    fn draw(&self, count: usize) -> Option<Vec<u8>> {
        let mut drawn = vec![0; count];
        getrandom::fill(&mut drawn).ok()?;
        Some(drawn)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn the_systems_bytes_mint_every_kind_and_no_id_twice() {
        let minted = IdKind::ALL.into_iter().cycle().take(400);
        let minted: BTreeSet<String> =
            minted.map(|kind| SystemEntropy.mint(kind).unwrap().as_str().to_string()).collect();

        assert_eq!(minted.len(), 400);
    }

    // A byte that stands at zero in a hundred draws is not random.
    #[test]
    fn each_byte_of_a_draw_is_random() {
        let mut met = [0; 64];
        for _ in 0..100 {
            for (met, drawn) in met.iter_mut().zip(SystemEntropy.draw(64).unwrap()) {
                *met |= drawn;
            }
        }

        assert!(!met.contains(&0));
    }
}
