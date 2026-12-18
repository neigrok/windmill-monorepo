use std::collections::{BTreeMap, BTreeSet};
use std::net::Ipv4Addr;
use std::sync::Arc;

use sync_core::clock::EpochMs;
use sync_core::declarations::registry::Registry;
use sync_core::id::{AccountId, ScopeKey, ScopeRef, TreeId, TypeId};
use sync_core::json::Json;
use sync_core::limits::LIVE_QUEUE_BYTES;
use sync_core::number::Number;
use sync_core::seq::Seq;
use sync_memory::clock::MemoryClock;
use sync_probe::binding::ProbeBinding;
use sync_server::actions::open_live::{OpenLive, Upgrade};
use sync_server::client::ClientAddress;
use sync_server::envelope::Received;
use sync_server::live::hub::{LiveHub, LiveLimits};
use sync_server::live::inbox::Inbox;
use sync_server::live::outbox::Outbox;
use sync_server::ports::principal::{Session, SessionId};
use sync_server::ports::publisher::{Frame, Publisher};
use sync_server::ports::store::{Epoch, ScopeHead};

use crate::model::{Event, Model, Request, Tree, tree_key};
use crate::world::{Paused, PausedSessions, PausedStore};

// Numbers of one sequence, the same on every run (splitmix64).
struct Dice(u64);

impl Dice {
    fn below(&mut self, bound: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mixed = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        usize::try_from((mixed ^ (mixed >> 31)) % bound as u64).unwrap()
    }

    fn in_hundred(&mut self, chances: usize) -> bool {
        self.below(100) < chances
    }

    fn pick<'i, T>(&mut self, items: &'i [T]) -> Option<&'i T> {
        match items.is_empty() {
            true => None,
            false => items.get(self.below(items.len())),
        }
    }
}

// What an admission committed and has yet to publish, under the gates of these accounts.
struct Unpublished {
    gates: BTreeSet<&'static str>,
    events: Vec<Event>,
    frames: Vec<Frame>,
}

// What one admission writes: the scopes it changes, its own first, a tree it creates without a row, and those
// that die with it.
struct Plan {
    gates: BTreeSet<&'static str>,
    changed: Vec<String>,
    born: Option<String>,
    dying: BTreeSet<String>,
}

// An upgrade in flight: each session it sent is looked up twice, and it is registered in between.
struct Opening {
    sessions: Vec<usize>,
    expires_at: Option<u64>,
    lookups: usize,
}

// One client: its upgrade, then its socket's parts, the subscriber as the future that runs it, the scopes it
// believes it follows, how many frames it heard, and the last change of each scope with its place in them.
#[derive(Default)]
struct Client {
    account: Option<&'static str>,
    upgrade: Option<(Paused<Upgrade>, Opening)>,
    inbox: Option<Inbox>,
    subscriber: Option<Paused<()>>,
    outbox: Option<Outbox>,
    reads: bool,
    wanted: BTreeSet<String>,
    frames: u64,
    heard: BTreeMap<String, (u64, u64)>,
}

struct Script {
    dice: Dice,
    clock: Arc<MemoryClock>,
    hub: Arc<LiveHub>,
    store: Arc<PausedStore>,
    sessions: Arc<PausedSessions>,
    governor: TypeId,
    model: Model,
    now: u64,
    trees: BTreeMap<String, Tree>,
    seqs: BTreeMap<String, u64>,
    readers: BTreeMap<(String, u64), Option<&'static str>>,
    unpublished: Vec<Unpublished>,
    clients: BTreeMap<usize, Client>,
    live_sessions: BTreeMap<usize, (&'static str, u64)>,
    changes: u64,
    entered: usize,
    issued: usize,
    tally: BTreeMap<&'static str, u64>,
}

impl Script {
    fn new(seed: u64, registry: Arc<Registry>) -> Self {
        let clock = Arc::new(MemoryClock::new(EpochMs::new(1_000).unwrap()));
        let limits = LiveLimits::new()
            .with_sockets(10)
            .with_subscriptions(8)
            .with_queue(12, LIVE_QUEUE_BYTES);
        let hub = LiveHub::new(clock.clone()).with_limits(limits);
        let governor = registry.governor().unwrap();

        Self {
            dice: Dice(seed),
            clock,
            hub: Arc::new(hub),
            store: Arc::new(PausedStore::new(registry)),
            sessions: Arc::new(PausedSessions::default()),
            governor,
            model: Model::new(12, 8),
            now: 1_000,
            trees: BTreeMap::new(),
            seqs: BTreeMap::new(),
            readers: BTreeMap::new(),
            unpublished: Vec::new(),
            clients: BTreeMap::new(),
            live_sessions: BTreeMap::new(),
            changes: 0,
            entered: 0,
            issued: 0,
            tally: BTreeMap::new(),
        }
    }

    fn accounts() -> [&'static str; 3] {
        ["Jane Doe", "John Doe", "Kate Roe"]
    }

    fn account(&mut self) -> &'static str {
        self.dice.pick(&Self::accounts()).unwrap()
    }

    fn count(&mut self, what: &'static str) {
        *self.tally.entry(what).or_default() += 1;
    }

    fn step(&mut self) {
        match self.dice.below(1_000) {
            0..280 => self.commit(),
            280..520 => self.publish(),
            520..650 => self.subscribe(),
            650..900 => self.advance(),
            900..925 => self.unsubscribe(),
            925..935 => self.ping(),
            935..970 => self.open(),
            970..975 => self.leave(),
            975..980 => self.revoke(),
            980..985 => self.wait(),
            _ => self.look_away(),
        }
        self.check();
    }

    fn head(&self, scope: &str) -> ScopeHead {
        let key = ScopeKey::parse(scope).unwrap();
        let place = key.place();
        if let Some(tree) = self.trees.get(scope) {
            let id = TreeId::new(scope.strip_prefix("tree:").unwrap()).unwrap();
            let owner = AccountId::new(tree.owner).unwrap();
            let product = ScopeKey::parse(&format!("acct:{}/probe", tree.owner)).unwrap();
            let head = ScopeHead::tree(id, owner, product, self.governor).unwrap();
            let head = head.with_seq(Seq::new(tree.seq).unwrap()).with_open(tree.open);
            return match tree.alive {
                true => head,
                false => head.killed(EpochMs::new(self.now).unwrap()),
            };
        }

        let account = place.account().unwrap().clone();
        let head = match place.reference() {
            ScopeRef::Product(product) => ScopeHead::product(account, product),
            ScopeRef::Overlay(tree) => ScopeHead::overlay(account, tree),
            ScopeRef::Tree(_) | ScopeRef::Device(_) => {
                unreachable!("a tree is among the trees")
            }
        };
        let seq = self.seqs.get(scope).copied().unwrap_or_default();
        let dead = tree_key(scope).is_some_and(|tree| !self.trees[&tree].alive);
        let head = head.with_seq(Seq::new(seq).unwrap());
        match dead {
            true => head.killed(EpochMs::new(self.now).unwrap()),
            false => head,
        }
    }

    fn alive_trees(&self, account: &str, reads_open: bool) -> Vec<String> {
        let trees = self
            .trees
            .iter()
            .filter(|(_, tree)| tree.alive && (tree.owner == account || (reads_open && tree.open)));
        trees.map(|(key, _)| key.clone()).collect()
    }

    // What one admission of the account changes: its product scope, with a tree created at times, its overlay
    // of a tree it reads, a tree of its own, which it may open or close, several scopes at once as a restore
    // does, or trees of its own it kills.
    fn plan(&mut self, account: &'static str) -> Option<Plan> {
        let own = self.alive_trees(account, false);
        let mut plan = Plan {
            gates: BTreeSet::from([account]),
            changed: Vec::new(),
            born: None,
            dying: BTreeSet::new(),
        };

        match self.dice.below(20) {
            0..4 => {
                plan.changed.push(format!("acct:{account}/probe"));
                if own.len() < 3 {
                    self.create_tree(account, &mut plan);
                }
            }
            4..8 => {
                let readable = self.alive_trees(account, true);
                let tree = self.dice.pick(&readable)?;
                plan.changed.push(tree.replace("tree:", &format!("acct:{account}/overlay/")));
            }
            8..17 => {
                let tree = self.dice.pick(&own)?.clone();
                if self.dice.in_hundred(30) {
                    let head = self.trees.get_mut(&tree)?;
                    head.open = !head.open;
                }
                plan.changed.push(tree);
            }
            17..19 => {
                plan.changed.push(format!("acct:{account}/probe"));
                plan.changed.extend(own.into_iter().take(1 + self.dice.below(2)));
                self.count("several scopes changed at once");
            }
            _ => {
                let dying: Vec<String> = own.into_iter().take(1 + self.dice.below(2)).collect();
                self.kill_trees(account, dying, &mut plan)?;
            }
        }
        Some(plan)
    }

    fn create_tree(&mut self, account: &'static str, plan: &mut Plan) {
        let tree = format!("tree:b_{:08}", self.trees.len() + 1);
        let head = Tree {
            owner: account,
            open: false,
            alive: true,
            seq: 0,
        };
        self.trees.insert(tree.clone(), head);

        if self.dice.in_hundred(50) {
            plan.changed.push(tree);
            return;
        }
        plan.born = Some(tree);
        self.count("tree born without a row");
    }

    // The trees die with every overlay of them, under each overlay owner's gate too, and some change as they
    // do. None while another admission holds one of those gates.
    fn kill_trees(
        &mut self,
        account: &'static str,
        trees: Vec<String>,
        plan: &mut Plan,
    ) -> Option<()> {
        let scopes = self.seqs.keys();
        let governed =
            scopes.filter(|scope| tree_key(scope).is_some_and(|key| trees.contains(&key)));
        let overlays: Vec<String> = governed.cloned().collect();
        plan.gates.extend(Self::accounts().into_iter().filter(|owner| {
            let scope = format!("acct:{owner}/");
            overlays.iter().any(|overlay| overlay.starts_with(&scope))
        }));
        if trees.is_empty() || !self.unheld(&plan.gates) {
            return None;
        }

        plan.changed.push(format!("acct:{account}/probe"));
        let own_scope = format!("acct:{account}/");
        for overlay in overlays.iter().filter(|overlay| overlay.starts_with(&own_scope)) {
            if self.dice.in_hundred(30) {
                plan.changed.push(overlay.clone());
            }
        }
        for tree in &trees {
            if self.dice.in_hundred(40) {
                plan.changed.push(tree.clone());
                self.trees.get_mut(tree)?.open = self.dice.in_hundred(50);
                self.count("tree changed and killed at once");
            }
        }

        plan.dying.extend(overlays);
        plan.dying.extend(trees);
        self.count("death");
        Some(())
    }

    // Whether no admission that has yet to publish holds one of these gates.
    fn unheld(&self, gates: &BTreeSet<&'static str>) -> bool {
        self.unpublished.iter().all(|waiting| waiting.gates.is_disjoint(gates))
    }

    // One admission of an account whose gate is free, committed and left to be published.
    fn commit(&mut self) {
        let account = self.account();
        if !self.unheld(&BTreeSet::from([account])) {
            return;
        }
        let Some(mut plan) = self.plan(account) else {
            return;
        };
        plan.changed[1..].sort();

        let mut events = Vec::new();
        let mut frames = Vec::new();
        for scope in &plan.changed {
            let (event, frame) = self.change(account, scope, &plan.dying);
            events.push(event);
            frames.push(frame);
        }
        if let Some(tree) = &plan.born {
            let head = self.head(tree);
            frames.push(Frame::Birth { head });
            events.push(Event::Birth {
                head: self.trees[tree].clone(),
                tree: tree.clone(),
            });
        }

        for scope in &plan.dying {
            if let Some(tree) = self.trees.get_mut(scope) {
                tree.alive = false;
            }
        }
        for scope in &plan.dying {
            let head = self.head(scope);
            frames.push(Frame::Death { head });
            events.push(Event::Death {
                scope: scope.clone(),
                head: self.trees.get(scope).cloned(),
            });
        }

        let written = plan.changed.iter().chain(&plan.born).chain(&plan.dying);
        let heads: Vec<ScopeHead> = written.map(|scope| self.head(scope)).collect();
        self.store.commit(&heads);
        self.unpublished.push(Unpublished {
            gates: plan.gates,
            events,
            frames,
        });
        self.count("commit");
    }

    // The scope's next seq, which only its owner reads if the tree is private by then or dies with it.
    fn change(
        &mut self,
        account: &'static str,
        scope: &str,
        dying: &BTreeSet<String>,
    ) -> (Event, Frame) {
        self.changes += 1;
        let seq = match self.trees.get_mut(scope) {
            Some(tree) => &mut tree.seq,
            None => self.seqs.entry(scope.into()).or_default(),
        };
        *seq += 1;
        let seq = *seq;

        let tree = self.trees.get(scope).cloned();
        let everyone = tree.as_ref().is_some_and(|tree| tree.open && !dying.contains(scope));
        self.readers.insert((scope.into(), seq), (!everyone).then_some(account));

        let rows = format!(r#"{{"n":{}}}"#, self.changes);
        let frame = Frame::Change {
            head: self.head(scope),
            epoch: Epoch::new("Epoch one").unwrap(),
            rows: (!self.changes.is_multiple_of(5)).then(|| rows.into()),
        };
        let event = Event::Change {
            scope: scope.into(),
            seq,
            head: tree,
            number: self.changes,
        };
        (event, frame)
    }

    fn publish(&mut self) {
        if self.unpublished.is_empty() {
            return;
        }

        let next = self.dice.below(self.unpublished.len());
        let published = self.unpublished.remove(next);
        self.model.publish(&published.events);
        self.hub.publish(&published.frames);
        self.count("publication");
    }

    // Clients with a live socket.
    fn connected(&self) -> Vec<usize> {
        let connected = self.clients.iter().filter(|(_, client)| client.inbox.is_some());
        connected.map(|(id, _)| *id).collect()
    }

    fn references(&mut self, account: Option<&str>) -> Vec<(String, Option<String>)> {
        let alive = self.trees.iter().filter(|(_, tree)| tree.alive);
        let mut names: Vec<String> = alive.map(|(key, _)| key.clone()).collect();
        names.extend(self.trees.keys().next_back().cloned());
        names.push(format!("tree:b_{:08}", self.trees.len() + 1));

        let mut references: BTreeMap<String, Option<String>> = BTreeMap::new();
        for _ in 0..=self.dice.below(5) {
            let tree = self.dice.pick(&names).unwrap().replace("tree:", "");
            let (reference, scope) = match self.dice.below(12) {
                0 => (
                    "self/probe".into(),
                    account.map(|account| format!("acct:{account}/probe")),
                ),
                1 => ("self/absent".into(), None),
                2 => ("no scope \"at\" all".into(), None),
                3..6 => {
                    let scope = account.map(|account| format!("acct:{account}/overlay/{tree}"));
                    (format!("self/overlay/{tree}"), scope)
                }
                _ => (format!("tree/{tree}"), Some(format!("tree:{tree}"))),
            };
            references.insert(reference, scope);
        }
        references.into_iter().collect()
    }

    fn frame(op: &str, references: &[(String, Option<String>)]) -> String {
        let named: Vec<String> =
            references.iter().map(|(reference, _)| format!("{reference:?}")).collect();
        format!(r#"{{"op":"{op}","scopes":[{}]}}"#, named.join(","))
    }

    fn subscribe(&mut self) {
        let Some(id) = self.dice.pick(&self.connected()).copied() else {
            return;
        };
        let references = self.references(self.clients[&id].account);
        if self.model.sockets[&id].is_open() {
            let client = self.clients.get_mut(&id).unwrap();
            client.wanted.extend(references.iter().map(|(reference, _)| reference.clone()));
        }

        self.send(id, &Self::frame("sub", &references));
        self.model.request(id, Request::Sub(references));
        self.count("sub");
    }

    fn unsubscribe(&mut self) {
        let Some(id) = self.dice.pick(&self.connected()).copied() else {
            return;
        };
        let references = self.references(self.clients[&id].account);
        let client = self.clients.get_mut(&id).unwrap();
        for (reference, _) in &references {
            client.wanted.remove(reference);
        }

        self.send(id, &Self::frame("unsub", &references));
        self.model.request(id, Request::Unsub(references));
        self.count("unsub");
    }

    // Answered at once, whatever the socket has yet to carry out.
    fn ping(&mut self) {
        let Some(id) = self.dice.pick(&self.connected()).copied() else {
            return;
        };
        if self.model.sockets[&id].is_open() && self.model.is_busy(id) {
            self.count("ping behind a request");
        }

        self.send(id, r#"{"op":"ping"}"#);
        self.model.pong(id);
    }

    fn send(&mut self, id: usize, text: &str) {
        let inbox = self.clients.get_mut(&id).unwrap().inbox.as_mut();
        inbox.unwrap().receive(text.as_bytes());
    }

    // Moves one client's upgrade, or what its socket has to carry out, to its next pause.
    fn advance(&mut self) {
        let busy = self.clients.iter().filter(|(id, client)| match client.subscriber {
            Some(_) => self.model.is_busy(**id),
            None => client.upgrade.is_some(),
        });
        let busy: Vec<usize> = busy.map(|(id, _)| *id).collect();
        let Some(id) = self.dice.pick(&busy).copied() else {
            return;
        };

        match self.clients[&id].upgrade {
            Some(_) => self.advance_upgrade(id),
            None => self.advance_subscriber(id),
        }
        self.count("pause passed");
    }

    fn advance_subscriber(&mut self, id: usize) {
        let client = self.clients.get_mut(&id).unwrap();
        let finished = client.subscriber.as_mut().unwrap().step();

        let runs = self.model.work(id, &self.trees);
        assert_eq!(
            finished.is_none(),
            runs,
            "a subscriber runs as long as its model"
        );
        if !runs {
            client.subscriber = None;
        }
    }

    // A client comes on one session or two of one account, each new or another client's too, or as no one.
    fn open(&mut self) {
        if self.clients.len() >= 12 {
            return;
        }

        self.entered += 1;
        let id = self.entered;
        let account = self.dice.in_hundred(80).then(|| self.account());
        let mut sessions: Vec<usize> = Vec::new();
        let mut expires_at = None;
        if let Some(account) = account {
            for _ in 0..=self.dice.below(2) {
                let (session, ends_at) = self.sign_in(account);
                expires_at =
                    Some(expires_at.map_or(ends_at, |earliest: u64| earliest.min(ends_at)));
                sessions.push(session);
            }
        }

        let mut headers: Vec<(&'static str, Vec<u8>)> = Vec::new();
        if let Some(cookie) = sessions.first() {
            headers.push(("Cookie", format!("wm_session=s{cookie}").into_bytes()));
        }
        if let Some(bearer) = sessions.get(1) {
            headers.push(("Authorization", format!("Bearer s{bearer}").into_bytes()));
        }
        let store = Arc::clone(&self.store);
        let credentials = Arc::clone(&self.sessions);
        let hub = Arc::clone(&self.hub);
        let upgrade = Paused::new(async move {
            let lines: Vec<(&str, &[u8])> =
                headers.iter().map(|(name, value)| (*name, value.as_slice())).collect();
            let received = Received::new(Some("1000"), &lines, &[]);
            let nearby = ClientAddress::new(Ipv4Addr::new(192, 0, 2, 10).into());
            let open = OpenLive::new(&*store, &*credentials, &hub);
            open.run(&received, nearby, EpochMs::ZERO).await.unwrap()
        });

        let opening = Opening {
            sessions,
            expires_at,
            lookups: 0,
        };
        let client = Client {
            account,
            upgrade: Some((upgrade, opening)),
            reads: true,
            ..Client::default()
        };
        self.clients.insert(id, client);
        self.advance_upgrade(id);
        self.count("upgrade");
    }

    // A session of the account and when it ends: one that is live already, or a new one.
    fn sign_in(&mut self, account: &'static str) -> (usize, u64) {
        let live = self.live_sessions.iter().filter(|(_, (holder, _))| *holder == account);
        let live = live.filter(|(_, (_, ends_at))| *ends_at > self.now);
        let shared: Vec<(usize, u64)> =
            live.map(|(session, (_, ends_at))| (*session, *ends_at)).collect();
        if self.dice.in_hundred(30)
            && let Some(session) = self.dice.pick(&shared)
        {
            return *session;
        }

        self.issued += 1;
        let session = self.issued;
        let ends_at = self.now + 40 + self.dice.below(400) as u64;
        self.live_sessions.insert(session, (account, ends_at));
        self.sessions.add(Session::new(
            SessionId::new(&format!("s{session}")),
            AccountId::new(account).unwrap(),
            EpochMs::new(ends_at).unwrap(),
        ));
        (session, ends_at)
    }

    fn advance_upgrade(&mut self, id: usize) {
        let (mut upgrade, mut opening) = self.clients.get_mut(&id).unwrap().upgrade.take().unwrap();
        let finished = upgrade.step();

        // The first step only reaches the first lookup; each one after it answers the one before. An account's
        // upgrade then reads whether the account is erased: two steps more, its snapshot opened and closed.
        let sent = opening.sessions.len();
        let mark_read = match self.clients[&id].account {
            Some(_) => 2,
            None => 0,
        };
        let live = match opening.lookups {
            0 => true,
            lookup if lookup > 2 * sent => true,
            lookup => self.live_sessions.contains_key(&opening.sessions[(lookup - 1) % sent]),
        };
        let mut refused = !live;
        if live && opening.lookups == sent {
            refused = self.model.open_sockets() == 10;
            if !refused {
                let account = self.clients[&id].account;
                self.model.enter(id, account, opening.sessions.clone(), opening.expires_at);
            }
        }
        if refused {
            self.refuse(id, upgrade, finished);
            return;
        }

        let opened = opening.lookups == 2 * sent + mark_read;
        opening.lookups += 1;
        let client = self.clients.get_mut(&id).unwrap();
        match finished {
            Some(Upgrade::Open(inbox, subscriber, outbox)) => {
                assert!(opened, "a socket opens once its sessions are proven again");
                let store = Arc::clone(&self.store);
                client.inbox = Some(inbox);
                client.subscriber = Some(Paused::new(async move { subscriber.run(&*store).await }));
                client.outbox = Some(outbox);
            }
            Some(Upgrade::Refused(_)) => panic!("a proven upgrade is refused"),
            None => {
                assert!(!opened, "a proven upgrade opens");
                client.upgrade = Some((upgrade, opening));
            }
        }
    }

    fn refuse(&mut self, id: usize, mut upgrade: Paused<Upgrade>, finished: Option<Upgrade>) {
        let mut finished = finished;
        while finished.is_none() {
            finished = upgrade.step();
        }
        assert!(
            matches!(finished, Some(Upgrade::Refused(_))),
            "an unproven upgrade opens"
        );

        drop(upgrade);
        self.clients.remove(&id);
        if self.model.sockets.contains_key(&id) {
            self.model.close(id, "departed");
            self.model.sockets.remove(&id);
        }
        self.count("upgrade refused");
    }

    // A connection ends, whatever its socket was at.
    fn leave(&mut self) {
        let ids: Vec<usize> = self.clients.keys().copied().collect();
        let Some(id) = self.dice.pick(&ids).copied() else {
            return;
        };

        self.clients.remove(&id);
        if self.model.sockets.contains_key(&id) {
            self.model.close(id, "departed");
            self.model.sockets.remove(&id);
        }
        self.count("connection ended");
    }

    fn revoke(&mut self) {
        let sessions: Vec<usize> = self.live_sessions.keys().copied().collect();
        let Some(session) = self.dice.pick(&sessions).copied() else {
            return;
        };

        let id = SessionId::new(&format!("s{session}"));
        self.live_sessions.remove(&session);
        self.sessions.delete(&id);
        self.hub.revoke(&id);
        self.model.revoke(session);
        self.count("revocation");
    }

    fn wait(&mut self) {
        self.now += 1 + self.dice.below(40) as u64;
        self.clock.set(EpochMs::new(self.now).unwrap());
    }

    fn look_away(&mut self) {
        let ids: Vec<usize> = self.clients.keys().copied().collect();
        if let Some(id) = self.dice.pick(&ids).copied() {
            let reads = self.dice.in_hundred(60);
            self.clients.get_mut(&id).unwrap().reads = reads;
        }
    }

    // Every client that reads is sent exactly the model's frames, and the hub holds what the model holds.
    fn check(&mut self) {
        let metrics = self.hub.metrics();
        let load = (
            metrics.subscriptions(),
            metrics.queued_frames(),
            metrics.longest_queue(),
        );
        assert_eq!(metrics.sockets(), self.model.open_sockets());
        assert_eq!(load, self.model.load());
        assert_eq!(metrics.closes(), &self.model.closes);

        let ids: Vec<usize> = self.clients.keys().copied().collect();
        for id in ids {
            if self.clients[&id].reads && self.clients[&id].outbox.is_some() {
                self.read(id);
            }
        }
    }

    fn read(&mut self, id: usize) {
        let client = self.clients.get_mut(&id).unwrap();
        let outbox = client.outbox.as_mut().unwrap();
        let mut sent = Vec::new();
        let closed = loop {
            match outbox.take() {
                Ok(Some(text)) => sent.push(text.as_str().to_string()),
                Ok(None) => break None,
                Err(reason) => break Some(reason.name()),
            }
        };

        assert_eq!((sent.clone(), closed), self.model.read(id, self.now));
        for text in &sent {
            self.heed(id, text);
        }
        if closed.is_some() {
            self.clients.remove(&id);
            self.model.sockets.remove(&id);
            self.count("socket closed");
        }
    }

    // What no model says: a change reaches only who could read it as it was committed, and of the changes of
    // a scope a client follows it misses none but those it could not read.
    fn heed(&mut self, id: usize, text: &str) {
        let client = self.clients.get_mut(&id).unwrap();
        client.frames += 1;
        let frame = Json::parse(text.as_bytes()).unwrap();
        let Some(reference) = frame.get("scope").and_then(Json::as_str) else {
            return;
        };
        if frame.get("op").and_then(Json::as_str) != Some("change") {
            client.wanted.remove(reference);
            return;
        }

        let account = client.account.unwrap_or_default();
        let scope = match reference.split_once('/').unwrap() {
            ("tree", tree) => format!("tree:{tree}"),
            (_, rest) => format!("acct:{account}/{rest}"),
        };
        let seq = frame.get("seq").and_then(Json::as_number).and_then(Number::safe_count).unwrap();
        let account = client.account;
        let reads = |seq: u64| match self.readers[&(scope.clone(), seq)] {
            Some(reader) => account == Some(reader),
            None => true,
        };
        assert!(reads(seq), "{id} reads {text}");

        let last = client.heard.insert(reference.into(), (seq, client.frames));
        assert!(
            last.is_none_or(|(last, _)| last < seq),
            "{id} hears an old {text}"
        );
        let began = self.model.began(id, &scope);
        if let Some((last, _)) = last.filter(|(_, at)| *at > began) {
            let missed = (last + 1..seq).any(reads);
            assert!(!missed, "{id} misses one before {text}");
        }
        self.count("change heard");
    }

    // Everything in flight lands, and no client counts on a living scope the hub has let go of. One that asks
    // again before it reads an older `not-found` is followed though it thinks it is not.
    fn settle(&mut self) {
        while !self.unpublished.is_empty() {
            self.publish();
            self.check();
        }
        for client in self.clients.values_mut() {
            client.reads = true;
        }
        self.check();
        for _ in 0..400 {
            self.advance();
            self.check();
        }

        let mut follows = Vec::new();
        for (id, client) in &self.clients {
            let alive = |reference: &&String| {
                let tree = reference.rsplit_once('/').map(|(_, tree)| format!("tree:{tree}"));
                tree.and_then(|tree| self.trees.get(&tree)).is_none_or(|tree| tree.alive)
            };
            let believed: BTreeSet<String> = client.wanted.iter().filter(alive).cloned().collect();
            let served = self.model.following(*id).into_iter().map(|scope| {
                match (scope.split_once("/overlay/"), scope.strip_prefix("tree:")) {
                    (Some((_, tree)), _) => format!("self/overlay/{tree}"),
                    (None, Some(tree)) => format!("tree/{tree}"),
                    (None, None) => "self/probe".into(),
                }
            });
            follows.push((believed, served.collect::<BTreeSet<String>>()));
        }
        for (believed, served) in follows {
            let forgotten: Vec<&String> = believed.difference(&served).collect();
            assert!(forgotten.is_empty(), "{forgotten:?} are believed followed");
        }
    }
}

// 150 000 steps, each of them checked.
#[test]
fn every_live_socket_is_sent_exactly_what_the_model_of_live_push_gives_it_whatever_the_order() {
    let registry = Arc::clone(ProbeBinding::new().unwrap().registry());
    let mut tally: BTreeMap<&'static str, u64> = BTreeMap::new();

    for seed in 0..150 {
        let mut script = Script::new(seed, Arc::clone(&registry));
        for _ in 0..1_000 {
            script.step();
        }
        script.settle();
        for (what, count) in script.model.closes.iter().chain(&script.tally) {
            *tally.entry(what).or_default() += count;
        }
    }

    let met: Vec<&str> = tally.into_keys().collect();
    assert_eq!(
        met,
        [
            "change heard",
            "commit",
            "connection ended",
            "death",
            "departed",
            "pause passed",
            "ping behind a request",
            "publication",
            "revocation",
            "session-expired",
            "session-revoked",
            "several scopes changed at once",
            "slow-reader",
            "socket closed",
            "sub",
            "too-many-subscriptions",
            "tree born without a row",
            "tree changed and killed at once",
            "unsub",
            "upgrade",
            "upgrade refused",
        ]
    );
}
