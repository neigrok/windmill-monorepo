use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use sync_core::id::AccountId;
use sync_core::limits::{ByteCount, SCOPED_RESPONSE_MAX_BYTES};
use sync_server::ports::principal::Principal;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::errors::ShareRefusal;
use crate::head::ClientAddress;

// Whose share an exchange takes: the account's it is served as, or, anonymous or refused, its address's.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Client {
    Account(AccountId),
    Address(ClientAddress),
}

impl Client {
    pub fn new(principal: &Principal, address: ClientAddress) -> Self {
        match principal.account() {
            Some(account) => Self::Account(account.clone()),
            None => Self::Address(address),
        }
    }
}

// What the exchanges under way hold in memory, the bodies they were sent and the answers not yet sent, and
// what one client may have of it and of the engine's turns, so no client takes the doors from the others.
pub struct Allowance {
    held: ByteCount,
    client_turns: usize,
    taken: Mutex<Taken>,
}

#[derive(Default)]
struct Taken {
    bytes: usize,
    clients: HashMap<Client, TakenByClient>,
}

struct TakenByClient {
    exchanges: usize,
    bytes: usize,
    turns: Arc<Semaphore>,
}

impl Allowance {
    // A replica has a push and a pull under way at most: this is eight devices of one account at once, and
    // one part in sixteen of what may wait for the engine.
    pub const CLIENT_EXCHANGES: usize = 16;

    // What a client holds beside one exchange: the longest answer counted, a scoped push's or a pull's of every
    // page it may ask for with 64 KiB for what each has beside its rows. One that holds nothing else is served
    // whatever its answer's length, so no answer is refused each time it is asked for.
    pub const CLIENT_HELD: ByteCount = SCOPED_RESPONSE_MAX_BYTES;

    // A client has at most half of the engine's turns, one for each of its workers, and never less than one.
    pub fn new(held: ByteCount, workers: usize) -> Self {
        Self {
            held,
            client_turns: (workers / 2).max(1),
            taken: Mutex::new(Taken::default()),
        }
    }

    // A share for one exchange of this client's, holding nothing yet.
    pub fn share(self: &Arc<Self>, client: Client) -> Result<Share, ShareRefusal> {
        let mut taken = self.taken();
        let by_client = taken.clients.entry(client.clone()).or_insert_with(|| TakenByClient {
            exchanges: 0,
            bytes: 0,
            turns: Arc::new(Semaphore::new(self.client_turns)),
        });
        if by_client.exchanges >= Self::CLIENT_EXCHANGES {
            return Err(ShareRefusal::ClientExchanges);
        }

        by_client.exchanges += 1;
        Ok(Share {
            allowance: Arc::clone(self),
            client,
            turns: Arc::clone(&by_client.turns),
            bytes: 0,
        })
    }

    fn taken(&self) -> MutexGuard<'_, Taken> {
        self.taken.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

// One exchange's share, given back as it is dropped.
pub struct Share {
    allowance: Arc<Allowance>,
    client: Client,
    turns: Arc<Semaphore>,
    bytes: usize,
}

impl Share {
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    // This exchange holds `bytes` now in place of what it held, where its client and the doors have room for
    // them. Where they have not, it holds what it held.
    pub fn hold(&mut self, bytes: usize) -> Result<(), ShareRefusal> {
        let mut taken = self.allowance.taken();
        let by_all = taken.bytes - self.bytes + bytes;
        let Some(by_client) = taken.clients.get_mut(&self.client) else {
            unreachable!("a client is counted while it has a share");
        };
        let held_beside = by_client.bytes - self.bytes;
        let by_this_client = held_beside + bytes;

        if held_beside > 0 && by_this_client > Allowance::CLIENT_HELD.get() {
            return Err(ShareRefusal::ClientHeld {
                asked: ByteCount::new(by_this_client),
            });
        }
        if by_all > self.allowance.held.get() {
            return Err(ShareRefusal::DoorsHeld {
                asked: ByteCount::new(by_all),
                bound: self.allowance.held,
            });
        }

        by_client.bytes = by_this_client;
        taken.bytes = by_all;
        drop(taken);
        self.bytes = bytes;
        Ok(())
    }

    // One of its client's turns on the engine's threads, given in the order they are asked for. Its work has
    // it until it ends, whoever still waits for it.
    pub async fn turn(&self) -> OwnedSemaphorePermit {
        let Ok(turn) = Arc::clone(&self.turns).acquire_owned().await else {
            unreachable!("a client's turns are never closed");
        };
        turn
    }
}

impl Drop for Share {
    fn drop(&mut self) {
        let mut taken = self.allowance.taken();
        taken.bytes -= self.bytes;

        if let Entry::Occupied(mut entry) = taken.clients.entry(self.client.clone()) {
            let by_client = entry.get_mut();
            by_client.exchanges -= 1;
            by_client.bytes -= self.bytes;

            if by_client.exchanges == 0 {
                entry.remove();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_client_has_sixteen_exchanges_and_takes_none_of_anothers() {
        let allowance = Arc::new(Allowance::new(ByteCount::new(1_000), 8));
        let john = Client::Account(AccountId::new("John Doe").unwrap());
        let nearby = Client::Address(ClientAddress::new("192.0.2.10".parse().unwrap()));

        let mut johns: Vec<Share> =
            (0..16).map(|_| allowance.share(john.clone()).unwrap()).collect();
        let past = allowance.share(john.clone()).err();
        let other = allowance.share(nearby).err();
        johns.pop();
        let freed = allowance.share(john).err();

        assert_eq!(past, Some(ShareRefusal::ClientExchanges));
        assert_eq!([other, freed], [None, None]);

        drop(johns);
        assert_eq!(allowance.taken().clients.len(), 0);
    }

    #[test]
    fn a_client_passes_its_bound_only_with_one_exchange_alone_and_nothing_passes_the_doors() {
        let allowance = Arc::new(Allowance::new(ByteCount::new(100_000_000), 8));
        let share = |name: &str| {
            let account = AccountId::new(name).unwrap();
            allowance.share(Client::Account(account)).unwrap()
        };

        let mut johns = share("John Doe");
        let mut other = share("John Doe");
        assert_eq!(johns.hold(80_000_000), Ok(()));
        assert_eq!(other.hold(1), Err(client_held(80_000_001)));
        assert_eq!(johns.hold(71_303_167), Ok(()));
        assert_eq!(other.hold(1), Ok(()));
        assert_eq!(johns.hold(80_000_000), Err(client_held(80_000_001)));
        assert_eq!(other.hold(2), Err(client_held(71_303_169)));

        let mut janes = share("Jane Doe");
        let doors_held = ShareRefusal::DoorsHeld {
            asked: ByteCount::new(100_000_001),
            bound: ByteCount::new(100_000_000),
        };
        assert_eq!(janes.hold(28_696_833), Err(doors_held));
        assert_eq!(janes.hold(28_696_832), Ok(()));
        assert_eq!(
            [johns.bytes(), other.bytes(), janes.bytes()],
            [71_303_167, 1, 28_696_832]
        );

        drop(johns);
        assert_eq!(other.hold(71_303_168), Ok(()));
        drop(other);
        drop(janes);
        assert_eq!(allowance.taken().bytes, 0);
    }

    fn client_held(asked: usize) -> ShareRefusal {
        ShareRefusal::ClientHeld {
            asked: ByteCount::new(asked),
        }
    }
}
