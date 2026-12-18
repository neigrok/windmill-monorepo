use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::net::Ipv4Addr;
use std::sync::Arc;

use sync_core::clock::EpochMs;
use sync_core::id::AccountId;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_core::number::Number;
use sync_memory::clock::MemoryClock;
use sync_memory::credentials::MemoryCredentials;
use sync_probe::memory::MemoryProbeTables;
use sync_probe::tables::ProbeTables;
use sync_server::actions::open_live::{OpenLive, Upgrade};
use sync_server::actions::push::PushLimits;
use sync_server::client::ClientAddress;
use sync_server::envelope::Received;
use sync_server::live::hub::LiveHub;
use sync_server::live::inbox::Inbox;
use sync_server::live::outbox::{CloseReason, Outbox};
use sync_server::live::subscriber::Subscriber;
use sync_server::ports::principal::{Session, SessionId};
use sync_server::ports::store::Store;

use crate::corpus::{CorpusFile, Vector};
use crate::errors::CorpusError;
use crate::families::cut_store::Cuts;
use crate::families::probe_server::ProbeServer;
use crate::families::sent::SentRequest;
use crate::stores::CorpusStore;

// A device's live socket, its door left out: what it follows it asks for as a client does.
pub struct LiveDevice {
    inbox: Inbox,
    subscriber: Option<Subscriber>,
    outbox: Outbox,
}

impl LiveDevice {
    const BEARER: &[u8] = b"Bearer corpus-device";
    const TOKEN: &str = "corpus-device";

    // Signed in as this account for as long as any file runs.
    pub async fn open<S: Store>(
        store: &S,
        hub: &Arc<LiveHub>,
        account: &AccountId,
    ) -> Result<Self, &'static str> {
        let Some(never) = EpochMs::new(Number::MAX_SAFE_COUNT) else {
            return Err("the last time of all is a safe count");
        };
        let session = Session::new(SessionId::new("s_device"), account.clone(), never);
        let credentials = MemoryCredentials::new(Arc::new(MemoryClock::new(EpochMs::ZERO)));
        let credentials = credentials.with_session(Self::TOKEN, session);

        let version = store.registry().version().to_string();
        let headers = [("Authorization", Self::BEARER)];
        let received = Received::new(Some(&version), &headers, &[]);
        let nearby = ClientAddress::new(Ipv4Addr::LOCALHOST.into());
        let open_live = OpenLive::new(store, &credentials, hub);
        let opened = open_live.run(&received, nearby, EpochMs::ZERO).await;

        match opened {
            Ok(Upgrade::Open(inbox, subscriber, outbox)) => Ok(Self {
                inbox,
                subscriber: Some(subscriber),
                outbox,
            }),
            Ok(Upgrade::Refused(_)) => Err("a device's upgrade is refused"),
            Err(_) => Err("a device's upgrade failed"),
        }
    }

    pub async fn follow<S: Store>(&mut self, store: &S, scopes: &[&Json]) {
        let scopes: Vec<Json> = scopes.iter().copied().cloned().collect();
        let sub = Object::new(BTreeMap::from([
            (Box::from("op"), Json::String("sub".into())),
            (Box::from("scopes"), Json::Array(scopes.into())),
        ]));
        let sub = Canonical::new(&Json::Object(sub));
        self.inbox.receive(sub.as_str().as_bytes());

        if let Some(subscriber) = self.subscriber.take() {
            self.subscriber = subscriber.carry_out_next(store).await;
        }
    }

    // The next text its socket sends, as its door would write it, or why the socket closed.
    pub fn take(&mut self) -> Result<Option<Canonical>, CloseReason> {
        self.outbox.take()
    }

    // The next frame its socket sends, or why there is none.
    pub fn receive(&mut self) -> Result<Option<Json>, &'static str> {
        let text = self.take().map_err(|_| "a device's socket closed")?;
        let Some(text) = text else {
            return Ok(None);
        };
        Json::parse(text.as_str().as_bytes()).map(Some).map_err(|_| "a frame is not JSON")
    }

    // The frame a script delivers as `expected`: one it loses on the way it leaves out, and that is always a
    // change of the same scope at an earlier seq.
    pub fn delivered(&mut self, expected: &Json) -> Result<Option<Json>, &'static str> {
        let place = |frame: &Json| {
            let scope = frame.get("scope").and_then(Json::as_str).map(str::to_string);
            let seq = frame.get("seq").and_then(Json::as_number).and_then(Number::safe_count);
            (scope, seq)
        };
        let (expected_scope, expected_seq) = place(expected);

        loop {
            let Some(frame) = self.receive()? else {
                return Ok(None);
            };
            let (scope, seq) = place(&frame);
            let lost = scope == expected_scope && seq.is_some() && seq < expected_seq;
            if !lost {
                return Ok(Some(frame));
            }
        }
    }
}

// The devices a script delivers frames to, each on one socket from its first pull, following every scope
// it has pulled.
pub struct LiveDevices<'j> {
    names: BTreeSet<&'j str>,
    open: BTreeMap<&'j str, LiveDevice>,
}

impl<'j> LiveDevices<'j> {
    pub fn new(file: &'j CorpusFile) -> Result<Self, CorpusError> {
        let delivered = file.lines()?.filter(|(_, entry)| entry.get("frame").is_some());
        let names = delivered.filter_map(|(_, entry)| entry.get("device").and_then(Json::as_str));
        Ok(Self {
            names: names.collect(),
            open: BTreeMap::new(),
        })
    }

    // The scopes a pull line asks for, followed before the pull is served, as a client does.
    pub async fn follow<C>(
        &mut self,
        server: &ProbeServer<'_, C>,
        entry: &'j Json,
    ) -> Result<(), &'static str>
    where
        C: CorpusStore<MemoryProbeTables, Store: Store<ProductStorage: ProbeTables>>,
    {
        let name = entry.get("device").and_then(Json::as_str);
        let Some(name) = name.filter(|name| self.names.contains(name)) else {
            return Ok(());
        };
        let account = entry.get("account").and_then(Json::as_str).map(AccountId::new);
        let Some(Ok(account)) = account else {
            return Err("a live device's pull names no account");
        };

        let scopes = entry.get("request").and_then(|request| request.get("scopes"));
        let scopes = scopes.and_then(Json::as_array).unwrap_or_default();
        let scopes: Vec<&Json> = scopes.iter().filter_map(|entry| entry.get("scope")).collect();
        let device = match self.open.entry(name) {
            Entry::Occupied(open) => open.into_mut(),
            Entry::Vacant(unopened) => unopened.insert(server.open_live(&account).await?),
        };
        server.follow(device, &scopes).await;
        Ok(())
    }

    pub fn deliver(&mut self, entry: &Json, frame: &Json) -> Result<Json, &'static str> {
        let name = entry.get("device").and_then(Json::as_str);
        let device = name.and_then(|name| self.open.get_mut(name));
        let device = device.ok_or("a frame is delivered to a device that never pulled")?;

        let delivered = device.delivered(frame)?;
        Ok(delivered.unwrap_or_else(|| Json::String("no frame".into())))
    }

    // What the sockets sent that no line delivered.
    pub fn undelivered(&mut self) -> Result<Vec<Json>, &'static str> {
        let mut undelivered = Vec::new();
        for device in self.open.values_mut() {
            while let Some(frame) = device.receive()? {
                undelivered.push(frame);
            }
        }
        Ok(undelivered)
    }
}

// `live/death.json`: the one frame a socket that followed the scope alive is sent as its tree dies,
// `{frame}`, null when it is sent none. The state is the one the death left, so the vector runs from the
// state before it and kills the tree again, by the delete its governing record holds.
pub async fn death<C>(file: &CorpusFile, vector: &Vector, stores: &C) -> Result<Json, CorpusError>
where
    C: CorpusStore<MemoryProbeTables, Store: Store<ProductStorage: ProbeTables>>,
{
    let malformed = |reason| file.malformed(vector, reason);
    let input = vector.input();
    let (Some(left), Some(scope)) = (input.get("state"), input.get("scope")) else {
        return Err(malformed("input has no state or no scope"));
    };
    let account = input.get("account").and_then(Json::as_str).map(AccountId::new);
    let Some(Ok(account)) = account else {
        return Err(malformed("account is no account id"));
    };
    let death = TreeDeath::new(left).map_err(malformed)?;

    let server = match ProbeServer::new(stores, &death.before).await {
        Ok(server) => server,
        Err(error) => return Ok(Json::String(format!("refused: {error}").into())),
    };
    let mut device = server.open_live(&account).await.map_err(malformed)?;
    server.follow(&mut device, &[scope]).await;

    let sent = SentRequest::new(&death.push).map_err(malformed)?;
    server.push(&sent, PushLimits::new(), Cuts::new()).await.map_err(malformed)?;

    let frame = device.receive().map_err(malformed)?;
    if device.receive().map_err(malformed)?.is_some() {
        return Ok(Json::String("more than one frame".into()));
    }
    let answer = BTreeMap::from([(Box::from("frame"), frame.unwrap_or(Json::Null))]);
    Ok(Json::Object(Object::new(answer)))
}

// A tree's death as the state it left tells it: the state before, every dead scope and the tree's governing
// record alive, and the push of that record's delete.
struct TreeDeath {
    before: Json,
    push: Json,
}

impl TreeDeath {
    const REPLICA: &str = "rp_0000000000000000000000000000000f";

    fn new(left: &Json) -> Result<Self, &'static str> {
        let scopes = left.get("scopes").and_then(Json::as_object).map(Object::members);
        let scopes = scopes.ok_or("the state has no scopes")?;
        let tree = scopes.iter().find_map(|(key, head)| {
            let dead = key.starts_with("tree:") && head.get("deadAt").is_some();
            head.get("governedBy").and_then(Json::as_str).filter(|_| dead)
        });
        let governor = tree.map(|governor| governor.split('#').collect::<Vec<&str>>());
        let Some([scope, type_name, id]) = governor.as_deref() else {
            return Err("the state holds no dead tree");
        };

        let alive_scopes = scopes.iter().map(|(key, head)| {
            let members = head.as_object().map(Object::members).unwrap_or_default();
            let mut head: BTreeMap<Box<str>, Json> = members.iter().cloned().collect();
            head.remove("deadAt");
            head.insert("state".into(), Json::String("alive".into()));
            (key.clone(), Json::Object(Object::new(head)))
        });
        let alive_scopes = Json::Object(Object::new(alive_scopes.collect()));

        let rows = left.get("rows").and_then(Json::as_object).map(Object::members);
        let rows = rows.ok_or("the state has no rows")?;
        let mut governing = None;
        let alive_rows = rows.iter().map(|(key, rows)| {
            let rows = rows.as_array().unwrap_or_default().iter().map(|row| {
                let named = |member, name| row.get(member).and_then(Json::as_str) == Some(name);
                if **key != **scope || !named("t", *type_name) || !named("id", *id) {
                    return row.clone();
                }

                governing = Some(row);
                let members = row.as_object().map(Object::members).unwrap_or_default();
                let mut alive: BTreeMap<Box<str>, Json> = members.iter().cloned().collect();
                let born = row.get("born").cloned().unwrap_or(Json::Null);
                let life = Json::Array([Json::String("alive".into()), born].into());
                alive.insert("life".into(), life);
                Json::Object(Object::new(alive))
            });
            (key.clone(), Json::Array(rows.collect()))
        });
        let alive_rows = Json::Object(Object::new(alive_rows.collect()));

        let members = left.as_object().map(Object::members).unwrap_or_default();
        let mut before: BTreeMap<Box<str>, Json> = members.iter().cloned().collect();
        before.insert("scopes".into(), alive_scopes);
        before.insert("rows".into(), alive_rows);

        let written = |member| governing.and_then(|row| row.get(member)).map(Canonical::new);
        let (Some(born), Some(life)) = (written("born"), written("life")) else {
            return Err("the dead tree's governing record is no dead row");
        };
        let owner = scope.strip_prefix("acct:").and_then(|scope| scope.split_once('/'));
        let (owner, product) = owner.ok_or("the tree is governed from no account's scope")?;
        let push = format!(
            r#"{{"account": "{owner}", "serverNow": 1000000, "request": {{"replica": "{}", "account": "{owner}",
                "ackThrough": 0, "intents": [{{"n": 1, "scope": "self/{product}", "d": [{{"t": "{type_name}",
                "id": "{id}", "born": {}, "life": {}}}]}}]}}}}"#,
            Self::REPLICA,
            born.as_str(),
            life.as_str()
        );

        Ok(Self {
            before: Json::Object(Object::new(before)),
            push: Json::parse(push.as_bytes()).map_err(|_| "the delete is not JSON")?,
        })
    }
}
