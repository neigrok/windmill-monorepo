use sync_core::json::{Json, ObjectBuilder};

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

// Whom a request is served as, by a credential that resolves or not, under the registry version its
// `Sync-Schema` carries where it names one other than the server's own, and when.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Served {
    account: Option<String>,
    unresolved: bool,
    schema: Option<String>,
    server_now: u64,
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
        let line = ObjectBuilder::new().str("op", self.op());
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

    // When it is served; a seed, a dump and digests are served at no time.
    pub fn server_now(&self) -> Option<u64> {
        match self {
            Self::Push { served, .. } | Self::Pull { served, .. } | Self::Hello { served } => {
                Some(served.server_now)
            }
            Self::Call { server_now, .. } => Some(*server_now),
            Self::Seed { .. } | Self::Dump | Self::Digests => None,
        }
    }

    // The same request, served at another time.
    pub fn at(self, server_now: u64) -> Self {
        match self {
            Self::Push { served, request } => Self::Push {
                served: served.at(server_now),
                request,
            },
            Self::Pull { served, request } => Self::Pull {
                served: served.at(server_now),
                request,
            },
            Self::Hello { served } => Self::Hello {
                served: served.at(server_now),
            },
            Self::Call {
                account,
                request_id,
                tool,
                args,
                intents,
                ..
            } => Self::Call {
                account,
                request_id,
                tool,
                args,
                intents,
                server_now,
            },
            Self::Seed { .. } | Self::Dump | Self::Digests => self,
        }
    }
}

impl Served {
    pub fn new(account: Option<&str>, server_now: u64) -> Self {
        Self {
            account: account.map(str::to_string),
            unresolved: false,
            schema: None,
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

    // A request carrying another registry version than the server's own, as its `Sync-Schema` sends it.
    pub fn with_schema(self, schema: &str) -> Self {
        Self {
            schema: Some(schema.to_string()),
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

    fn members(&self, line: ObjectBuilder) -> ObjectBuilder {
        let line = match &self.account {
            Some(account) => line.str("account", account),
            None => line.json("account", Json::Null),
        };
        let line = line.count("serverNow", self.server_now);
        let line = match &self.schema {
            Some(schema) => line.str("schema", schema),
            None => line,
        };
        if self.unresolved {
            return line.str("credential", "unresolved");
        }
        line
    }
}
