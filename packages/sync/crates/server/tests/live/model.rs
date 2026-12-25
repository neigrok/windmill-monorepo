use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use sync_server::live::frame::{LiveFrame, LiveRequest};

// What each socket is to be sent, as plain lists walked whole; a scope named by its server key, an account by id.

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Tree {
    pub(crate) owner: &'static str,
    pub(crate) open: bool,
    pub(crate) alive: bool,
    pub(crate) seq: u64,
}

impl Tree {
    fn reads(&self, reader: Option<&str>) -> bool {
        self.alive && (self.open || reader == Some(self.owner))
    }

    fn is_newer(&self, known: Option<&Tree>) -> bool {
        match known {
            None => true,
            Some(known) => known.alive && (!self.alive || self.seq > known.seq),
        }
    }
}

// What one admission committed, frame by frame, each change by its number.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Event {
    Birth {
        tree: String,
        head: Tree,
    },
    Change {
        scope: String,
        seq: u64,
        head: Option<Tree>,
        number: u64,
    },
    Death {
        scope: String,
        head: Option<Tree>,
    },
}

// A text that waits, with what it takes of the room: a change, by its number, once for all who wait to hear it.
#[derive(Clone, Debug, PartialEq)]
struct Waiting {
    text: String,
    bytes: usize,
    number: Option<u64>,
}

#[derive(Clone, Debug, PartialEq)]
enum Standing {
    Asking(Option<Waiting>),
    Following,
}

// What a client asks, each scope by the reference it names and its key, none where no scope is meant.
#[derive(Clone, Debug)]
pub(crate) enum Request {
    Sub(Vec<(String, Option<String>)>),
    Unsub(Vec<(String, Option<String>)>),
}

impl Request {
    fn bytes(&self) -> usize {
        let named = |scopes: &[(String, Option<String>)]| -> Vec<Arc<str>> {
            scopes.iter().map(|(reference, _)| reference.as_str().into()).collect()
        };
        match self {
            Self::Sub(scopes) => LiveRequest::Sub(named(scopes)).size(),
            Self::Unsub(scopes) => LiveRequest::Unsub(named(scopes)).size(),
        }
    }
}

// A `sub` in progress: what it asks, then what of it began, then the trees its snapshot read beside.
#[derive(Debug)]
enum Sub {
    Waiting(Vec<(String, Option<String>)>),
    Reading(Vec<(String, Option<String>)>),
    Read(Vec<(String, Option<String>)>, BTreeMap<String, Tree>),
}

// One socket, with how many frames it was ever given, and had been as it last began to follow each scope.
#[derive(Debug)]
pub(crate) struct ModelSocket {
    place: usize,
    account: Option<&'static str>,
    sessions: Vec<usize>,
    expires_at: Option<u64>,
    closed: Option<&'static str>,
    scopes: BTreeMap<String, Standing>,
    requests: VecDeque<Request>,
    under_way: usize,
    sub: Option<Sub>,
    queue: VecDeque<Waiting>,
    queued: u64,
    began: BTreeMap<String, u64>,
}

pub(crate) struct Model {
    known: BTreeMap<String, Tree>,
    pub(crate) sockets: BTreeMap<usize, ModelSocket>,
    pub(crate) closes: BTreeMap<&'static str, u64>,
    entered: usize,
    max_queue: usize,
    max_scopes: usize,
    max_followed: usize,
    max_room: usize,
}

impl ModelSocket {
    pub(crate) fn is_open(&self) -> bool {
        self.closed.is_none()
    }

    // The frames it holds: those that wait to be sent, and those kept until a `sub` lets it in.
    fn frames(&self) -> impl Iterator<Item = &Waiting> {
        let missed = self.scopes.values().filter_map(|standing| match standing {
            Standing::Asking(missed) => missed.as_ref(),
            Standing::Following => None,
        });
        self.queue.iter().chain(missed)
    }

    fn requested(&self) -> usize {
        self.under_way + self.requests.iter().map(Request::bytes).sum::<usize>()
    }

    fn waiting(&self) -> usize {
        self.requested() + self.frames().map(|frame| frame.bytes).sum::<usize>()
    }

    // The bytes that what it follows takes: 432 each, and its name twice.
    fn followed(&self) -> usize {
        self.scopes.keys().map(|scope| 432 + 2 * scope.len()).sum()
    }

    fn reference(&self, scope: &str) -> String {
        match scope.split_once("/overlay/") {
            Some((_, tree)) => format!("self/overlay/{tree}"),
            None => match scope.strip_prefix("tree:") {
                Some(tree) => format!("tree/{tree}"),
                None => format!("self/{}", scope.split_once('/').unwrap().1),
            },
        }
    }

    fn served(&self) -> String {
        self.account.map_or("null".into(), |account| format!("{account:?}"))
    }

    fn ended(&self, op: &str, reference: &str) -> Waiting {
        let text = format!(
            r#"{{"as":{},"op":"{op}","scope":{reference:?}}}"#,
            self.served()
        );
        Waiting {
            text,
            bytes: LiveFrame::Pong.size() + reference.len(),
            number: None,
        }
    }

    // Written once for every account, so without its `as`.
    fn change(&self, scope: &str, seq: u64, number: u64) -> Waiting {
        let rows = if number.is_multiple_of(5) {
            String::new()
        } else {
            format!(r#""rows":[{{"n":{number}}}],"#)
        };
        let members = format!(
            r#""digest":"{}","epoch":"Epoch one","op":"change",{rows}"scope":"{}","seq":{seq}}}"#,
            "0".repeat(64),
            self.reference(scope)
        );
        Waiting {
            bytes: LiveFrame::Pong.size() + "{".len() + members.len(),
            text: format!(r#"{{"as":{},{members}"#, self.served()),
            number: Some(number),
        }
    }
}

impl Model {
    pub(crate) fn new(
        max_queue: usize,
        max_scopes: usize,
        max_followed: usize,
        max_room: usize,
    ) -> Self {
        Self {
            known: BTreeMap::new(),
            sockets: BTreeMap::new(),
            closes: BTreeMap::new(),
            entered: 0,
            max_queue,
            max_scopes,
            max_followed,
            max_room,
        }
    }

    pub(crate) fn enter(
        &mut self,
        id: usize,
        account: Option<&'static str>,
        sessions: Vec<usize>,
        expires_at: Option<u64>,
    ) {
        self.entered += 1;
        let socket = ModelSocket {
            place: self.entered,
            account,
            sessions,
            expires_at,
            closed: None,
            scopes: BTreeMap::new(),
            requests: VecDeque::new(),
            under_way: 0,
            sub: None,
            queue: VecDeque::new(),
            queued: 0,
            began: BTreeMap::new(),
        };
        self.sockets.insert(id, socket);
    }

    pub(crate) fn open_sockets(&self) -> usize {
        self.sockets.values().filter(|socket| socket.closed.is_none()).count()
    }

    // How many scopes the open sockets follow, how many frames wait, and the longest queue of them.
    pub(crate) fn load(&self) -> (usize, usize, usize) {
        let open = self.sockets.values().filter(|socket| socket.closed.is_none());
        open.fold((0, 0, 0), |(scopes, frames, longest), socket| {
            let queued = socket.queue.len();
            (
                scopes + socket.scopes.len(),
                frames + queued,
                longest.max(queued),
            )
        })
    }

    // What waits in all sockets together: each change once, all else for each socket.
    pub(crate) fn held_bytes(&self) -> usize {
        let mut changes = BTreeMap::new();
        let mut held = 0;
        for socket in self.sockets.values() {
            held += socket.requested();
            for frame in socket.frames() {
                match frame.number {
                    Some(number) => {
                        changes.insert(number, frame.bytes);
                    }
                    None => held += frame.bytes,
                }
            }
        }
        held + changes.values().sum::<usize>()
    }

    // While more waits than may, the client whose sockets hold the most loses its fullest, the newest of equals.
    fn make_room(&mut self) {
        while self.held_bytes() > self.max_room {
            let mut by_client: BTreeMap<Option<&str>, usize> = BTreeMap::new();
            for socket in self.sockets.values() {
                *by_client.entry(socket.account).or_default() += socket.waiting();
            }

            let fullest = self.sockets.iter().max_by_key(|(_, socket)| {
                (by_client[&socket.account], socket.waiting(), socket.place)
            });
            let fullest = *fullest.unwrap().0;
            self.close(fullest, "no-room");
        }
    }

    // The same for what all sockets follow: the client that follows the most loses the socket that does.
    fn make_room_to_follow(&mut self) {
        while self.sockets.values().map(ModelSocket::followed).sum::<usize>() > self.max_followed {
            let mut by_client: BTreeMap<Option<&str>, usize> = BTreeMap::new();
            for socket in self.sockets.values() {
                *by_client.entry(socket.account).or_default() += socket.followed();
            }

            let widest = self.sockets.iter().max_by_key(|(_, socket)| {
                (by_client[&socket.account], socket.followed(), socket.place)
            });
            let widest = *widest.unwrap().0;
            self.close(widest, "too-much-followed");
        }
    }

    // The sockets in the order they opened, as the hub goes through a scope's followers.
    fn by_place(&self) -> Vec<usize> {
        let mut ids: Vec<usize> = self.sockets.keys().copied().collect();
        ids.sort_by_key(|id| self.sockets[id].place);
        ids
    }

    pub(crate) fn close(&mut self, id: usize, reason: &'static str) {
        let socket = self.sockets.get_mut(&id).unwrap();
        if socket.closed.is_some() {
            return;
        }

        socket.closed = Some(reason);
        socket.scopes.clear();
        socket.requests.clear();
        socket.under_way = 0;
        socket.queue.clear();
        *self.closes.entry(reason).or_default() += 1;
    }

    pub(crate) fn revoke(&mut self, session: usize) {
        let ids: Vec<usize> = self.sockets.keys().copied().collect();
        for id in ids {
            if self.sockets[&id].sessions.contains(&session) {
                self.close(id, "session-revoked");
            }
        }
    }

    fn push(&mut self, id: usize, frame: Waiting) {
        self.queue(id, frame);
        self.make_room();
    }

    fn queue(&mut self, id: usize, frame: Waiting) {
        let socket = self.sockets.get_mut(&id).unwrap();
        if socket.closed.is_some() {
            return;
        }
        if socket.queue.len() == self.max_queue {
            self.close(id, "slow-reader");
            return;
        }

        socket.queue.push_back(frame);
        socket.queued += 1;
    }

    pub(crate) fn pong(&mut self, id: usize) {
        let pong = Waiting {
            text: r#"{"op":"pong"}"#.into(),
            bytes: LiveFrame::Pong.size(),
            number: None,
        };
        self.push(id, pong);
    }

    pub(crate) fn request(&mut self, id: usize, request: Request) {
        let socket = self.sockets.get_mut(&id).unwrap();
        if socket.is_open() {
            socket.requests.push_back(request);
        }
        self.make_room();
    }

    // Whether a socket has anything to carry out, its own end among it.
    pub(crate) fn is_busy(&self, id: usize) -> bool {
        let socket = &self.sockets[&id];
        !socket.is_open() || socket.sub.is_some() || !socket.requests.is_empty()
    }

    // Runs a socket's requests to its next pause, saying if it goes on; a `sub` pauses for room and around its reads.
    pub(crate) fn work(&mut self, id: usize, stored: &BTreeMap<String, Tree>) -> bool {
        loop {
            let max_queue = self.max_queue;
            let socket = self.sockets.get_mut(&id).unwrap();
            match socket.sub.take() {
                None if !socket.is_open() => return false,
                None => {
                    let next = socket.requests.pop_front();
                    socket.under_way = next.as_ref().map_or(0, Request::bytes);
                    match next {
                        None => return true,
                        Some(Request::Sub(scopes)) => socket.sub = Some(Sub::Waiting(scopes)),
                        Some(Request::Unsub(scopes)) => self.unsubscribe(id, &scopes),
                    }
                }
                Some(Sub::Waiting(scopes))
                    if !socket.queue.is_empty()
                        && socket.queue.len() + scopes.len() > max_queue =>
                {
                    socket.sub = Some(Sub::Waiting(scopes));
                    return true;
                }
                Some(Sub::Waiting(scopes)) => {
                    let asked = self.ask(id, &scopes);
                    let mut keys = asked.iter().filter_map(|(_, scope)| scope.as_ref());
                    if keys.any(|scope| tree_key(scope).is_some()) {
                        self.sockets.get_mut(&id).unwrap().sub = Some(Sub::Reading(asked));
                        return true;
                    }
                    self.decide(id, &asked, &BTreeMap::new());
                }
                Some(Sub::Reading(asked)) => {
                    socket.sub = Some(Sub::Read(asked, stored.clone()));
                    return true;
                }
                Some(Sub::Read(asked, trees)) => self.decide(id, &asked, &trees),
            }
        }
    }

    // The scopes a `sub` begins to follow, by their place in it; a reference with no scope is kept as none.
    fn ask(
        &mut self,
        id: usize,
        scopes: &[(String, Option<String>)],
    ) -> Vec<(String, Option<String>)> {
        let mut asked = Vec::new();
        for (reference, scope) in scopes {
            if let Some(scope) = scope {
                let socket = self.sockets.get_mut(&id).unwrap();
                if socket.closed.is_some() {
                    break;
                }
                if socket.scopes.contains_key(scope) {
                    continue;
                }
                if socket.scopes.len() == self.max_scopes {
                    self.close(id, "too-many-subscriptions");
                    break;
                }
                socket.scopes.insert(scope.clone(), Standing::Asking(None));
                socket.began.insert(scope.clone(), socket.queued);
            }
            asked.push((reference.clone(), scope.clone()));
        }
        self.make_room_to_follow();
        asked
    }

    // Each scope asked for, let in or answered, by the newest of the trees read and those known.
    fn decide(
        &mut self,
        id: usize,
        asked: &[(String, Option<String>)],
        read: &BTreeMap<String, Tree>,
    ) {
        for (reference, scope) in asked {
            let Some(scope) = scope else {
                let text = self.sockets[&id].ended("not-found", reference);
                self.push(id, text);
                continue;
            };

            let tree_key = tree_key(scope);
            if let Some(tree) = tree_key.as_ref().and_then(|key| read.get(key)) {
                self.learn(&tree_key.clone().unwrap(), tree);
            }

            let account = self.sockets[&id].account;
            let tree = tree_key.as_ref().map(|key| self.known.get(key));
            let answer = match tree {
                None => None,
                Some(Some(tree)) if tree.reads(account) => None,
                Some(Some(tree)) if !tree.alive && account == Some(tree.owner) => Some("gone"),
                Some(Some(_) | None) => Some("not-found"),
            };

            let socket = self.sockets.get_mut(&id).unwrap();
            if let Some(op) = answer {
                socket.scopes.remove(scope);
                let text = socket.ended(op, reference);
                self.push(id, text);
                continue;
            }
            let Some(standing) = socket.scopes.get_mut(scope) else {
                continue;
            };
            if let Standing::Asking(Some(missed)) = std::mem::replace(standing, Standing::Following)
            {
                self.queue(id, missed);
            }
        }
    }

    fn unsubscribe(&mut self, id: usize, scopes: &[(String, Option<String>)]) {
        let socket = self.sockets.get_mut(&id).unwrap();
        for (_, scope) in scopes {
            if let Some(scope) = scope {
                socket.scopes.remove(scope);
            }
        }
    }

    pub(crate) fn publish(&mut self, events: &[Event]) {
        for event in events {
            if let Event::Death {
                scope,
                head: Some(head),
            } = event
            {
                self.learn(scope, head);
            }
        }

        for event in events {
            match event {
                Event::Birth { tree, head } => self.learn(tree, head),
                Event::Change {
                    scope,
                    seq,
                    head,
                    number,
                } => {
                    if let Some(head) = head {
                        self.learn(scope, head);
                    }
                    self.change(scope, *seq, head.as_ref(), *number);
                }
                Event::Death { scope, .. } => self.die(scope),
            }
        }
    }

    // A follower hears what it could read then by the newest tree, an owner a last time; one mid-`sub` keeps it.
    fn change(&mut self, scope: &str, seq: u64, committed: Option<&Tree>, number: u64) {
        let tree = tree_key(scope).map(|key| self.known.get(&key).cloned());
        for id in self.by_place() {
            let socket = self.sockets.get_mut(&id).unwrap();
            if !committed.is_none_or(|tree| tree.reads(socket.account)) {
                continue;
            }

            let text = socket.change(scope, seq, number);
            match socket.scopes.get_mut(scope) {
                Some(Standing::Asking(missed)) => *missed = Some(text),
                Some(Standing::Following) => {
                    let hears = tree.as_ref().is_none_or(|tree| {
                        let tree = tree.as_ref().unwrap();
                        tree.reads(socket.account) || socket.account == Some(tree.owner)
                    });
                    if hears {
                        self.queue(id, text);
                    }
                }
                None => {}
            }
        }
        self.make_room();
    }

    // A dead scope answers its followers as a pull would; a dead tree leaves its other overlays silent.
    fn die(&mut self, scope: &str) {
        let tree = self.known.get(&tree_key(scope).unwrap()).cloned().unwrap();
        for id in self.by_place() {
            let socket = self.sockets.get_mut(&id).unwrap();
            if socket.scopes.get(scope) == Some(&Standing::Following) {
                socket.scopes.remove(scope);
                let op = if socket.account == Some(tree.owner) {
                    "gone"
                } else {
                    "not-found"
                };
                let text = socket.ended(op, &socket.reference(scope));
                self.push(id, text);
            }

            let socket = self.sockets.get_mut(&id).unwrap();
            if scope.starts_with("tree:") {
                socket.scopes.retain(|followed, standing| {
                    tree_key(followed).as_deref() != Some(scope) || *standing != Standing::Following
                });
            }
        }
    }

    // The newest the server heard of a tree. One closed to its strangers ends what they follow of it.
    fn learn(&mut self, key: &str, tree: &Tree) {
        if !tree.is_newer(self.known.get(key)) {
            return;
        }
        self.known.insert(key.into(), tree.clone());
        if !tree.alive || tree.open {
            return;
        }

        let followed = self.sockets.values().flat_map(|socket| socket.scopes.keys());
        let governed: BTreeSet<String> =
            followed.filter(|scope| tree_key(scope).as_deref() == Some(key)).cloned().collect();
        for scope in governed {
            for id in self.by_place() {
                let socket = self.sockets.get_mut(&id).unwrap();
                if socket.account == Some(tree.owner)
                    || socket.scopes.get(&scope) != Some(&Standing::Following)
                {
                    continue;
                }

                socket.scopes.remove(&scope);
                let text = socket.ended("not-found", &socket.reference(&scope));
                self.push(id, text);
            }
        }
    }

    // What a client that reads to the end of its queue is sent, and why it is sent no more.
    pub(crate) fn read(&mut self, id: usize, now: u64) -> (Vec<String>, Option<&'static str>) {
        if self.sockets[&id].expires_at.is_some_and(|at| at <= now) {
            self.close(id, "session-expired");
        }

        let socket = self.sockets.get_mut(&id).unwrap();
        let sent = socket.queue.drain(..).map(|frame| frame.text).collect();
        (sent, socket.closed)
    }

    // How many frames the socket was sent before it last began to follow the scope.
    pub(crate) fn began(&self, id: usize, scope: &str) -> u64 {
        self.sockets[&id].began.get(scope).copied().unwrap_or_default()
    }

    pub(crate) fn following(&self, id: usize) -> BTreeSet<&str> {
        self.sockets[&id].scopes.keys().map(String::as_str).collect()
    }
}

// The tree a scope is, or is an overlay of; a product scope has none.
pub(crate) fn tree_key(scope: &str) -> Option<String> {
    if scope.starts_with("tree:") {
        return Some(scope.into());
    }
    scope.split_once("/overlay/").map(|(_, tree)| format!("tree:{tree}"))
}
