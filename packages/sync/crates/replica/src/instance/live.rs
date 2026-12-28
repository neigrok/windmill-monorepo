use std::collections::BTreeSet;

use sync_core::id::ScopeRef;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::limits::PULL_MAX_SCOPES;

use crate::model::replica_meta::Binding;

// The live socket, by which the server tells of a change as it is made. A replica without one is in an ordinary state: its pulls bring the same later.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Live {
    #[default]
    Closed,
    Open(Following),
}

// What an open socket is told to follow, and what it was opened under.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Following {
    binding: Binding,
    scopes: BTreeSet<ScopeRef>,
    // The replica was bound anew, or took another id, since the socket opened: it is to be closed, and the next one opens in its place.
    outlived: bool,
}

// What the client says over the socket, in the wire's words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiveFrame {
    Sub(Vec<ScopeRef>),
    Unsub(Vec<ScopeRef>),
}

impl LiveFrame {
    // The bytes the host sends as they are.
    pub fn canonical(&self) -> Canonical {
        let (op, scopes) = match self {
            Self::Sub(scopes) => ("sub", scopes),
            Self::Unsub(scopes) => ("unsub", scopes),
        };
        let scopes = scopes.iter().map(|scope| Json::String(scope.to_string().into()));
        let frame = ObjectBuilder::new().str("op", op);
        Canonical::new(&frame.json("scopes", Json::Array(scopes.collect())).object())
    }
}

impl Live {
    // A socket that opens follows nothing yet.
    pub fn opened(binding: Binding) -> Self {
        Self::Open(Following {
            binding,
            scopes: BTreeSet::new(),
            outlived: false,
        })
    }

    // The scopes the server tells of, none where no socket is open.
    pub fn following(&self) -> BTreeSet<ScopeRef> {
        match self {
            Self::Open(following) => following.scopes.clone(),
            Self::Closed => BTreeSet::new(),
        }
    }

    // Whether the server tells the replica of a binding of a scope.
    pub fn tells_of(&self, scope: &ScopeRef, binding: &Binding) -> bool {
        match self {
            Self::Open(following) => {
                following.binding == *binding && following.scopes.contains(scope)
            }
            Self::Closed => false,
        }
    }

    pub fn is_outlived(&self) -> bool {
        match self {
            Self::Open(following) => following.outlived,
            Self::Closed => false,
        }
    }

    pub fn outlived(self) -> Self {
        match self {
            Self::Open(following) => Self::Open(Following {
                outlived: true,
                ..following
            }),
            Self::Closed => Self::Closed,
        }
    }

    // The socket under the binding that stands.
    pub fn bound(self, binding: &Binding) -> Self {
        let another = match &self {
            Self::Open(following) => following.binding != *binding,
            Self::Closed => false,
        };
        match another {
            true => self.outlived(),
            false => self,
        }
    }

    // The server ended its telling of a scope, and keeps nothing of it.
    pub fn dropped(mut self, scope: &ScopeRef) -> Self {
        if let Self::Open(following) = &mut self {
            following.scopes.remove(scope);
        }
        self
    }

    // The one place where what is followed changes by the client's word, with the frames that say so: a closed socket is told nothing.
    pub fn follow(self, wanted: &BTreeSet<ScopeRef>) -> (Self, Vec<LiveFrame>) {
        let following = match self {
            Self::Open(following) => following,
            Self::Closed => return (Self::Closed, Vec::new()),
        };

        let left: Vec<ScopeRef> = following.scopes.difference(wanted).cloned().collect();
        let joined: Vec<ScopeRef> = wanted.difference(&following.scopes).cloned().collect();
        let left = left.chunks(PULL_MAX_SCOPES).map(|scopes| LiveFrame::Unsub(scopes.to_vec()));
        let joined = joined.chunks(PULL_MAX_SCOPES).map(|scopes| LiveFrame::Sub(scopes.to_vec()));
        let said = left.chain(joined).collect();

        let following = Following {
            scopes: wanted.clone(),
            ..following
        };
        (Self::Open(following), said)
    }

    pub fn to_json(&self) -> Json {
        match self {
            Self::Closed => ObjectBuilder::new().object(),
            Self::Open(following) => {
                let scopes = following.scopes.iter();
                let scopes = scopes.map(|scope| Json::String(scope.to_string().into()));
                let live = ObjectBuilder::new().json("binding", following.binding.to_json());
                let live = live.json("following", Json::Array(scopes.collect()));
                live.bool("outlived", following.outlived).object()
            }
        }
    }

    pub(crate) fn decode(live: &Json) -> Option<Self> {
        let known = ["binding", "following", "outlived"];
        let members = live.as_object().filter(|live| live.holds_only(&known))?;
        if members.members().is_empty() {
            return Some(Self::Closed);
        }

        let scopes = members.get("following")?.as_array()?.iter();
        let scopes = scopes.map(|scope| ScopeRef::new(scope.as_str()?).ok());
        Some(Self::Open(Following {
            binding: Binding::decode(members.get("binding")?)?,
            scopes: scopes.collect::<Option<BTreeSet<ScopeRef>>>()?,
            outlived: *members.get("outlived")? == Json::Bool(true),
        }))
    }
}
