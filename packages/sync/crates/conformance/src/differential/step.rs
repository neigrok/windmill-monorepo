use std::collections::BTreeMap;

use sync_core::json::{Json, Object};
use sync_core::number::Number;

// One request of the differential protocol. Its line is what both servers read: the reference process on its
// stdin (`reference/server/oracle.js`), and the Rust server as the corpus's readers read an entry.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Seed {
        state: Json,
    },
    Push {
        served: Served,
        request: Json,
    },
    Call {
        account: String,
        request_id: Option<String>,
        tool: String,
        args: Json,
        intents: Vec<Json>,
        server_now: u64,
    },
    Pull {
        served: Served,
        request: Json,
    },
    Hello {
        served: Served,
    },
    Dump,
    Digests,
}

// Whom a request is served as, by a credential that resolves or not, and when.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Served {
    account: Option<String>,
    unresolved: bool,
    server_now: u64,
}

// A JSON object built member by member, in any order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Members {
    members: BTreeMap<Box<str>, Json>,
}

impl Step {
    pub fn op(&self) -> &'static str {
        match self {
            Self::Seed { .. } => "seed",
            Self::Push { .. } => "push",
            Self::Call { .. } => "call",
            Self::Pull { .. } => "pull",
            Self::Hello { .. } => "hello",
            Self::Dump => "dump",
            Self::Digests => "digests",
        }
    }

    pub fn line(&self) -> Json {
        let line = Members::new().str("op", self.op());
        match self {
            Self::Seed { state } => line.json("state", state.clone()).object(),
            Self::Push { served, request } | Self::Pull { served, request } => {
                served.members(line).json("request", request.clone()).object()
            }
            Self::Call {
                account,
                request_id,
                tool,
                args,
                intents,
                server_now,
            } => {
                let line = line
                    .str("account", account)
                    .str("tool", tool)
                    .json("args", args.clone())
                    .json("intents", Json::Array(intents.clone().into()))
                    .count("serverNow", *server_now);
                match request_id {
                    Some(request_id) => line.str("requestId", request_id).object(),
                    None => line.object(),
                }
            }
            Self::Hello { served } => served.members(line).object(),
            Self::Dump | Self::Digests => line.object(),
        }
    }
}

impl Served {
    pub fn new(account: Option<&str>, server_now: u64) -> Self {
        Self {
            account: account.map(str::to_string),
            unresolved: false,
            server_now,
        }
    }

    // A credential that resolves to no one, whoever it names.
    pub fn unresolved(self) -> Self {
        Self {
            unresolved: true,
            ..self
        }
    }

    // The same principal, served at another time.
    pub fn at(self, server_now: u64) -> Self {
        Self { server_now, ..self }
    }

    pub fn account(&self) -> Option<&str> {
        self.account.as_deref()
    }

    fn members(&self, line: Members) -> Members {
        let line = match &self.account {
            Some(account) => line.str("account", account),
            None => line.json("account", Json::Null),
        };
        let line = line.count("serverNow", self.server_now);
        if self.unresolved {
            return line.str("credential", "unresolved");
        }
        line
    }
}

impl Members {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn json(mut self, name: &str, value: Json) -> Self {
        self.members.insert(name.into(), value);
        self
    }

    pub fn str(self, name: &str, text: &str) -> Self {
        self.json(name, Json::String(text.into()))
    }

    pub fn count(self, name: &str, count: u64) -> Self {
        self.json(name, Json::Number(Number::count(count)))
    }

    pub fn bool(self, name: &str, value: bool) -> Self {
        self.json(name, Json::Bool(value))
    }

    pub fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    pub fn object(self) -> Json {
        Json::Object(Object::new(self.members))
    }
}
