use std::collections::BTreeSet;
use std::sync::Arc;

use sync_core::id::{ScopeKey, ScopePlace};
use sync_core::seq::Seq;

use crate::access::{Access, Reader, Readership};
use crate::live::frame::LiveFrame;
use crate::live::room::{HeldFrame, LiveRoom};
use crate::live::socket::{Socket, SocketId};
use crate::ports::store::ScopeHead;

// Who follows a tree and its overlays, or a product scope; each access decision and frame is one step, never half seen.
pub struct Audience {
    scope: ScopeKey,
    reads: Reads,
    // In the order their sockets opened, two of a socket at most: a tree's, and that of its account's overlay.
    followers: Vec<Follower>,
}

// A product scope is its account's alone; a tree and its overlays read as its newest head says, none before a `sub`.
enum Reads {
    Product,
    Tree(Option<KnownTree>),
}

// What is kept of a tree's newest head: a service has room for few whole ones.
struct KnownTree {
    readership: Readership,
    seq: Seq,
}

struct Follower {
    scope: ScopeKey,
    socket: Arc<Socket>,
    standing: Standing,
}

// A follower mid-`sub` hears nothing: its socket keeps the newest change it could read, whose seq says if it missed one.
enum Standing {
    Asking,
    Following,
}

impl Reads {
    fn access(&self, reader: Reader<'_>) -> Access<()> {
        match self {
            Self::Product => Access::Readable(()),
            Self::Tree(known) => reader.access(known.as_ref().map(|known| &known.readership)),
        }
    }
}

impl Follower {
    fn follows(&self, scope: &ScopeKey, socket: SocketId) -> bool {
        self.socket.id() == socket && self.scope == *scope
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
            followers: Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.followers.is_empty()
    }

    // From here on no change of the scope passes the socket by, though it hears none until it is let in.
    pub fn ask(&mut self, scope: &ScopeKey, socket: &Arc<Socket>) {
        let follower = Follower {
            scope: scope.clone(),
            socket: Arc::clone(socket),
            standing: Standing::Asking,
        };
        let place = self.followers.partition_point(|before| before.socket.id() <= socket.id());
        self.followers.reserve_exact(1);
        self.followers.insert(place, follower);
    }

    // Lets a socket in, or answers it as a pull would, by the newer of its `sub`'s head and the one known here.
    pub fn decide(
        &mut self,
        scope: &ScopeKey,
        reference: &Arc<str>,
        tree: Option<&ScopeHead>,
        reader: Reader<'_>,
        socket: &Socket,
    ) {
        if let Some(tree) = tree {
            self.learn(tree);
        }

        if let Some(ended) = LiveFrame::ended(self.reads.access(reader), reference) {
            self.leave(scope, socket.id());
            socket.unfollow(scope);
            socket.push(ended);
            return;
        }

        let mut followers = self.followers.iter_mut();
        let Some(follower) = followers.find(|follower| follower.follows(scope, socket.id())) else {
            return;
        };
        follower.standing = Standing::Following;
        socket.let_in(scope);
    }

    // Keeps the tree's newest head: a death is final, else the later seq; one closing it ends its strangers' follows.
    pub fn learn(&mut self, tree: &ScopeHead) {
        let known = match &mut self.reads {
            Reads::Tree(known) if *tree.key() == self.scope => known,
            Reads::Tree(_) | Reads::Product => return,
        };
        let is_newer = known.as_ref().is_none_or(|known| {
            known.readership.is_alive() && (!tree.is_alive() || tree.seq() > known.seq)
        });
        if !is_newer {
            return;
        }

        let was_open = known.as_ref().is_some_and(|known| known.readership.open());
        *known = Some(KnownTree {
            readership: tree.readership().clone(),
            seq: tree.seq(),
        });
        if was_open && !tree.open() && tree.is_alive() {
            let scopes: BTreeSet<ScopeKey> =
                self.followers.iter().map(|follower| follower.scope.clone()).collect();
            for scope in scopes {
                self.turn_away(&scope);
            }
        }
    }

    // Nobody hears a change unreadable then or now, but a dying tree's owner, to whom that last one goes alone.
    pub fn change(&mut self, head: &ScopeHead, change: LiveFrame, room: &Arc<LiveRoom>) {
        self.learn(head);

        let change = Arc::new(HeldFrame::new(change, Arc::clone(room)));
        self.keep(|reads, follower| {
            let reader = follower.socket.reader();
            if follower.scope != *head.key() || !reader.reads(head) {
                return true;
            }

            match follower.standing {
                Standing::Asking => follower.socket.miss(head.key(), Arc::clone(&change)),
                Standing::Following => match reads.access(reader) {
                    Access::Readable(()) | Access::Gone => {
                        follower.socket.queue(Arc::clone(&change))
                    }
                    Access::NotFound => true,
                },
            }
        });
    }

    // A scope's death once its tree's is learned; the tree dies last, and a never-written overlay sends no frame.
    pub fn end(&mut self, scope: &ScopeKey) {
        self.turn_away(scope);
        if *scope != self.scope {
            return;
        }

        self.keep(|_, follower| match follower.standing {
            Standing::Asking => true,
            Standing::Following => {
                follower.socket.unfollow(&follower.scope);
                false
            }
        });
    }

    pub fn leave(&mut self, scope: &ScopeKey, socket: SocketId) {
        self.keep(|_, follower| !follower.follows(scope, socket));
    }

    // Ends each follower who reads the scope no more, as a pull would answer; one mid-`sub` is answered by it.
    fn turn_away(&mut self, scope: &ScopeKey) {
        let reference: Arc<str> = scope.place().reference().to_string().into();
        self.keep(|reads, follower| {
            if follower.scope != *scope {
                return true;
            }

            let ended = match follower.standing {
                Standing::Asking => return true,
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
    }

    // The one way followers go, so the room they took goes with them.
    fn keep(&mut self, mut stays: impl FnMut(&Reads, &Follower) -> bool) {
        self.followers.retain(|follower| stays(&self.reads, follower));
        self.followers.shrink_to_fit();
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
        audience.decide(
            tree.key(),
            &reference,
            Some(&head(3, true)),
            socket.reader(),
            &socket,
        );

        let epoch = Epoch::new("Epoch one").unwrap();
        let change = |head: &ScopeHead| LiveFrame::change(head, &epoch, None);
        for head in [head(2, false), head(4, true)] {
            audience.change(&head, change(&head), roster.room());
        }

        let heard = socket.take(EpochMs::ZERO).unwrap().unwrap();
        assert_eq!(*heard.frame(), change(&head(4, true)));
        assert!(socket.take(EpochMs::ZERO).unwrap().is_none());
    }
}
