use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use sync_core::limits::{ByteCount, SCOPED_RESPONSE_MAX_BYTES};
use sync_server::client::Client;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::errors::ShareRefusal;

// What exchanges under way hold in memory, and one client's cap on it and on engine turns, so none starves the rest.
pub struct Allowance {
    held: ByteCount,
    client_held: ByteCount,
    client_exchanges: usize,
    turns: Arc<ClientTurns>,
    taken: Mutex<Taken>,
}

#[derive(Default)]
struct Taken {
    bytes: usize,
    clients: HashMap<Client, TakenByClient>,
}

#[derive(Default)]
struct TakenByClient {
    exchanges: usize,
    bytes: usize,
}

// Each client's turns on the engine, the same ones in every room it has exchanges in.
struct ClientTurns {
    each: usize,
    clients: Mutex<HashMap<Client, Weak<Semaphore>>>,
}

impl ClientTurns {
    // A client has at most half of the engine's turns, one for each of its workers, and never less than one.
    fn new(workers: usize) -> Self {
        Self {
            each: (workers / 2).max(1),
            clients: Mutex::default(),
        }
    }

    // The client's turns while a share or a turn of its lives, or new ones; those no one has any more are let go.
    fn turns(&self, client: &Client) -> Arc<Semaphore> {
        let mut clients = self.clients.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(turns) = clients.get(client).and_then(Weak::upgrade) {
            return turns;
        }

        clients.retain(|_, turns| turns.strong_count() > 0);
        let turns = Arc::new(Semaphore::new(self.each));
        clients.insert(client.clone(), Arc::downgrade(&turns));
        turns
    }
}

impl Allowance {
    // A replica runs a push and a pull at once at most: this is eight devices of one account, a sixteenth of the queue.
    pub const CLIENT_EXCHANGES: usize = 16;

    // The longest counted answer, a scoped push's or a whole pull's; a client holding nothing else gets any length.
    pub const CLIENT_HELD: ByteCount = SCOPED_RESPONSE_MAX_BYTES;

    pub fn new(held: ByteCount, workers: usize) -> Self {
        Self {
            held,
            client_held: Self::CLIENT_HELD,
            client_exchanges: Self::CLIENT_EXCHANGES,
            turns: Arc::new(ClientTurns::new(workers)),
            taken: Mutex::new(Taken::default()),
        }
    }

    // A room beside this one, its bytes and exchanges its own; a client has the same turns in both.
    pub fn beside(&self, held: ByteCount, client_held: ByteCount, client_exchanges: usize) -> Self {
        Self {
            held,
            client_held,
            client_exchanges,
            turns: Arc::clone(&self.turns),
            taken: Mutex::new(Taken::default()),
        }
    }

    // A share for one exchange of this client's, holding nothing yet.
    pub fn share(self: &Arc<Self>, client: Client) -> Result<Share, ShareRefusal> {
        let mut taken = self.taken();
        let by_client = taken.clients.entry(client.clone()).or_default();
        if by_client.exchanges >= self.client_exchanges {
            return Err(ShareRefusal::ClientExchanges {
                most: self.client_exchanges,
            });
        }

        by_client.exchanges += 1;
        let turns = self.turns.turns(&client);
        Ok(Share {
            allowance: Arc::clone(self),
            client,
            turns,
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

    // Holds `bytes` in place of what it held where its client and the doors have room; otherwise keeps what it held.
    pub fn hold(&mut self, bytes: usize) -> Result<(), ShareRefusal> {
        let mut taken = self.allowance.taken();
        let by_all = taken.bytes - self.bytes + bytes;
        let Some(by_client) = taken.clients.get_mut(&self.client) else {
            unreachable!("a client is counted while it has a share");
        };
        let held_beside = by_client.bytes - self.bytes;
        let by_this_client = held_beside + bytes;

        if held_beside > 0 && by_this_client > self.allowance.client_held.get() {
            return Err(ShareRefusal::ClientHeld {
                asked: ByteCount::new(by_this_client),
                bound: self.allowance.client_held,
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

    // One of its client's engine turns, in asking order, held by its work until the work ends, whoever still waits.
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
    use futures_util::FutureExt;
    use sync_core::id::AccountId;
    use sync_server::client::ClientAddress;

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

        assert_eq!(past, Some(ShareRefusal::ClientExchanges { most: 16 }));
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

    #[tokio::test]
    async fn a_room_beside_has_its_own_bytes_and_exchanges_and_the_same_turns_of_each_client() {
        let doors = Arc::new(Allowance::new(ByteCount::new(100_000_000), 4));
        let beside = Arc::new(doors.beside(ByteCount::new(1_000), ByteCount::new(500), 4));
        let john = Client::Account(AccountId::new("John Doe").unwrap());
        let jane = Client::Account(AccountId::new("Jane Doe").unwrap());

        let mut johns: Vec<Share> = (0..4).map(|_| beside.share(john.clone()).unwrap()).collect();
        assert_eq!(johns[0].hold(400), Ok(()));
        assert_eq!(
            johns[1].hold(101),
            Err(ShareRefusal::ClientHeld {
                asked: ByteCount::new(501),
                bound: ByteCount::new(500),
            })
        );
        assert_eq!(
            beside.share(john.clone()).err(),
            Some(ShareRefusal::ClientExchanges { most: 4 })
        );

        let mut janes = beside.share(jane).unwrap();
        assert_eq!(janes.hold(600), Ok(()));
        assert_eq!(
            johns[1].hold(1),
            Err(ShareRefusal::DoorsHeld {
                asked: ByteCount::new(1_001),
                bound: ByteCount::new(1_000),
            })
        );

        let mut at_the_doors = doors.share(john.clone()).unwrap();
        assert_eq!(at_the_doors.hold(100_000_000), Ok(()));

        let first = johns[0].turn().await;
        let _second = at_the_doors.turn().await;
        assert!(johns[1].turn().now_or_never().is_none());
        drop(first);
        assert!(at_the_doors.turn().now_or_never().is_some());

        drop(johns);
        drop(janes);
        let taken = beside.taken();
        assert_eq!((taken.bytes, taken.clients.len()), (0, 0));
    }

    #[tokio::test]
    async fn a_turn_still_held_counts_against_a_client_that_comes_back_and_is_forgotten_with_it() {
        let allowance = Arc::new(Allowance::new(ByteCount::new(1_000), 2));
        let john = Client::Account(AccountId::new("John Doe").unwrap());
        let jane = Client::Account(AccountId::new("Jane Doe").unwrap());

        let share = allowance.share(john.clone()).unwrap();
        let turn = share.turn().await;
        drop(share);
        let back = allowance.share(john).unwrap();
        assert!(back.turn().now_or_never().is_none());

        drop(turn);
        assert!(back.turn().now_or_never().is_some());

        drop(back);
        let _janes = allowance.share(jane.clone()).unwrap();
        let clients = allowance.turns.clients.lock().unwrap();
        assert_eq!(clients.keys().collect::<Vec<_>>(), [&jane]);
    }

    fn client_held(asked: usize) -> ShareRefusal {
        ShareRefusal::ClientHeld {
            asked: ByteCount::new(asked),
            bound: ByteCount::new(71_303_168),
        }
    }
}
