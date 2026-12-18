use std::collections::{BTreeMap, HashMap};
use std::mem;
use std::sync::Arc;

use sync_core::id::{ScopeKey, ScopePlace};

use crate::access::{Access, Reader};
use crate::live::frame::LiveFrame;
use crate::live::socket::{Socket, SocketId};
use crate::ports::store::ScopeHead;

// Who follows a tree and its overlays, or a product scope; each access decision and frame is one step, never half seen.
pub struct Audience {
    scope: ScopeKey,
    reads: Reads,
    followers: BTreeMap<ScopeKey, HashMap<SocketId, Follower>>,
}

// A product scope is its account's alone; a tree and its overlays read as its newest head says, none before a `sub`.
enum Reads {
    Product,
    Tree(Option<ScopeHead>),
}

struct Follower {
    socket: Arc<Socket>,
    standing: Standing,
}

// A follower mid-`sub` hears nothing but keeps the newest change it could read; its seq then says if it missed one.
enum Standing {
    Asking(Option<LiveFrame>),
    Following,
}

impl Reads {
    fn access(&self, reader: Reader<'_>) -> Access<()> {
        let tree = match self {
            Self::Product => return Access::Readable(()),
            Self::Tree(tree) => reader.tree(tree.as_ref()),
        };
        match tree {
            Access::Readable(_) => Access::Readable(()),
            Access::Gone => Access::Gone,
            Access::NotFound => Access::NotFound,
        }
    }
}

impl Audience {
    // The audience of a scope that decides its own access: a product scope, or a tree.
    pub fn new(scope: ScopeKey) -> Self {
        let reads = match scope.place() {
            ScopePlace::Product { .. } => Reads::Product,
            ScopePlace::Tree(_) | ScopePlace::Overlay { .. } => Reads::Tree(None),
        };
        Self {
            scope,
            reads,
            followers: BTreeMap::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.followers.is_empty()
    }

    // From here on no change of the scope passes the socket by, though it hears none until it is let in.
    pub fn ask(&mut self, scope: &ScopeKey, socket: &Arc<Socket>) {
        let follower = Follower {
            socket: Arc::clone(socket),
            standing: Standing::Asking(None),
        };
        self.followers.entry(scope.clone()).or_default().insert(socket.id(), follower);
    }

    // Lets a socket in, or answers it as a pull would, by the newer of its `sub`'s head and the one known here.
    pub fn decide(
        &mut self,
        scope: &ScopeKey,
        reference: &Arc<str>,
        tree: Option<&ScopeHead>,
        socket: &Socket,
    ) {
        if let Some(tree) = tree {
            self.learn(tree);
        }

        if let Some(ended) = LiveFrame::ended(self.reads.access(socket.reader()), reference) {
            self.leave(scope, socket.id());
            socket.unfollow(scope);
            socket.push(ended);
            return;
        }

        let followers = self.followers.get_mut(scope);
        let Some(follower) = followers.and_then(|followers| followers.get_mut(&socket.id())) else {
            return;
        };
        match mem::replace(&mut follower.standing, Standing::Following) {
            Standing::Asking(Some(missed)) => {
                socket.push(missed);
            }
            Standing::Asking(None) | Standing::Following => {}
        }
    }

    // Keeps the tree's newest head: a death is final, else the later seq; one closing it ends its strangers' follows.
    pub fn learn(&mut self, tree: &ScopeHead) {
        let known = match &mut self.reads {
            Reads::Tree(known) if *tree.key() == self.scope => known,
            Reads::Tree(_) | Reads::Product => return,
        };
        let is_newer = known
            .as_ref()
            .is_none_or(|known| known.is_alive() && (!tree.is_alive() || tree.seq() > known.seq()));
        if !is_newer {
            return;
        }

        let was_open = known.as_ref().is_some_and(ScopeHead::open);
        *known = Some(tree.clone());
        if was_open && !tree.open() && tree.is_alive() {
            let scopes: Vec<ScopeKey> = self.followers.keys().cloned().collect();
            for scope in scopes {
                self.turn_away(&scope);
            }
        }
    }

    // Nobody hears a change unreadable then or now, but a dying tree's owner, to whom that last one goes alone.
    pub fn change(&mut self, head: &ScopeHead, change: &LiveFrame) {
        self.learn(head);
        let Some(followers) = self.followers.get_mut(head.key()) else {
            return;
        };

        let reads = &self.reads;
        followers.retain(|_, follower| {
            let reader = follower.socket.reader();
            if !reader.reads(head) {
                return true;
            }

            match &mut follower.standing {
                Standing::Asking(missed) => {
                    *missed = Some(change.clone());
                    true
                }
                Standing::Following => match reads.access(reader) {
                    Access::Readable(()) | Access::Gone => follower.socket.push(change.clone()),
                    Access::NotFound => true,
                },
            }
        });
        if followers.is_empty() {
            self.followers.remove(head.key());
        }
    }

    // A scope's death once its tree's is learned; the tree dies last, and a never-written overlay sends no frame.
    pub fn end(&mut self, scope: &ScopeKey) {
        self.turn_away(scope);
        if *scope != self.scope {
            return;
        }

        self.followers.retain(|overlay, followers| {
            followers.retain(|_, follower| match follower.standing {
                Standing::Asking(_) => true,
                Standing::Following => {
                    follower.socket.unfollow(overlay);
                    false
                }
            });
            !followers.is_empty()
        });
    }

    pub fn leave(&mut self, scope: &ScopeKey, socket: SocketId) {
        let Some(followers) = self.followers.get_mut(scope) else {
            return;
        };

        followers.remove(&socket);
        if followers.is_empty() {
            self.followers.remove(scope);
        }
    }

    // Ends each follower who reads the scope no more, as a pull would answer; one mid-`sub` is answered by it.
    fn turn_away(&mut self, scope: &ScopeKey) {
        let Some(followers) = self.followers.get_mut(scope) else {
            return;
        };

        let reads = &self.reads;
        let reference: Arc<str> = scope.place().reference().to_string().into();
        followers.retain(|_, follower| {
            let ended = match follower.standing {
                Standing::Asking(_) => return true,
                Standing::Following => {
                    LiveFrame::ended(reads.access(follower.socket.reader()), &reference)
                }
            };
            let Some(ended) = ended else {
                return true;
            };
            follower.socket.unfollow(scope);
            follower.socket.push(ended);
            false
        });
        if followers.is_empty() {
            self.followers.remove(scope);
        }
    }
}

#[cfg(test)]
mod tests {
    use sync_core::clock::EpochMs;
    use sync_core::declarations::registry::Registry;
    use sync_core::id::{AccountId, TreeId};
    use sync_core::json::Json;
    use sync_core::seq::Seq;

    use super::*;
    use crate::client::Client;
    use crate::live::hub::LiveLimits;
    use crate::live::roster::Roster;
    use crate::ports::principal::Principal;
    use crate::ports::store::Epoch;

    #[test]
    fn a_follower_hears_no_change_it_could_not_read_as_that_was_committed_though_it_reads_now() {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let product = ScopeKey::parse("acct:John Doe/probe").unwrap();
        let tree = TreeId::new("b_00000001").unwrap();
        let tree = ScopeHead::tree(tree, john, product, registry.governor().unwrap()).unwrap();
        let head =
            |seq: u64, open: bool| tree.clone().with_seq(Seq::new(seq).unwrap()).with_open(open);

        let roster = Arc::new(Roster::new());
        let jane = Client::Account(AccountId::new("Jane Doe").unwrap());
        let socket = roster.enter(Principal::Anonymous, jane, LiveLimits::new()).unwrap();
        let mut audience = Audience::new(tree.key().clone());
        audience.ask(tree.key(), &socket);
        let reference: Arc<str> = "tree/b_00000001".into();
        audience.decide(tree.key(), &reference, Some(&head(3, true)), &socket);

        let changes = [(2, false), (4, true)].map(|(seq, open)| {
            let head = head(seq, open);
            let change = LiveFrame::change(&head, &Epoch::new("Epoch one").unwrap(), None);
            audience.change(&head, &change);
            change
        });

        let heard = [(); 2].map(|()| socket.take(EpochMs::ZERO));
        assert_eq!(heard, [Ok(Some(changes[1].clone())), Ok(None)]);
    }
}
