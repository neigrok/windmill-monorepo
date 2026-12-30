use std::collections::{BTreeMap, BTreeSet};

use sync_core::id::ScopeRef;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::limits::BACKOFF_LIVE_CEILING;

use crate::instance::request_wait::RequestWait;

// What the engine makes of the server's word that a scope is no more, where the replica knows better: the scope is in doubt until a page brings its rows. It is pulled again alone, after a sleep that grows with each such word, and not followed meanwhile.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Doubts {
    scopes: BTreeMap<ScopeRef, Doubt>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Doubt {
    standing: bool,
    // How many pulls were put off since the scope was last followed for long.
    slept: u32,
    // When it is pulled again; none while that pull is out.
    due: Option<u64>,
    // Since when the socket follows it with no doubt between.
    followed_since: Option<u64>,
}

impl Doubt {
    // How long a scope is followed until what was doubted of it counts no longer, in milliseconds.
    const SETTLED: u64 = 30_000;

    // A stretch of following ends: one that lasted long enough starts the sleeps from the shortest again.
    fn unfollowed(self, mono: u64) -> Self {
        let since = self.followed_since;
        let settled = since.is_some_and(|since| mono.saturating_sub(since) >= Self::SETTLED);
        Self {
            slept: if settled { 0 } else { self.slept },
            followed_since: None,
            ..self
        }
    }

    fn put_off(self, mono: u64, drawn: [u8; RequestWait::DRAWS]) -> Self {
        let slept = RequestWait::sleep(self.slept, BACKOFF_LIVE_CEILING, drawn);
        Self {
            slept: self.slept.saturating_add(1),
            due: Some(mono.saturating_add(slept)),
            ..self
        }
    }
}

impl Doubts {
    fn with(mut self, scope: &ScopeRef, doubt: Doubt) -> Self {
        match doubt == Doubt::default() {
            true => self.scopes.remove(scope),
            false => self.scopes.insert(scope.clone(), doubt),
        };
        self
    }

    fn doubt(&self, scope: &ScopeRef) -> Doubt {
        self.scopes.get(scope).copied().unwrap_or_default()
    }

    pub fn holds(&self, scope: &ScopeRef) -> bool {
        self.doubt(scope).standing
    }

    // The scopes whose next pull waits for no answer and is still to be put off, of those given.
    pub fn unscheduled(&self, scopes: &[ScopeRef]) -> Vec<ScopeRef> {
        let doubted = scopes.iter().filter(|scope| {
            let doubt = self.doubt(scope);
            doubt.standing && doubt.due.is_none()
        });
        doubted.cloned().collect()
    }

    // The server said a scope is no more, and was not believed. One in doubt already stays as it is.
    pub fn ended(self, scope: &ScopeRef, mono: u64, drawn: [u8; RequestWait::DRAWS]) -> Self {
        let doubt = self.doubt(scope).unfollowed(mono);
        if doubt.standing {
            return self.with(scope, doubt);
        }

        let doubt = Doubt {
            standing: true,
            ..doubt
        };
        self.with(scope, doubt.put_off(mono, drawn))
    }

    // A pull of some scopes ended. Those still in doubt with no pull before them are given the next.
    pub fn pulled(self, scopes: &[ScopeRef], mono: u64, drawn: [u8; RequestWait::DRAWS]) -> Self {
        let unscheduled = self.unscheduled(scopes);
        unscheduled.iter().fold(self, |doubts, scope| {
            let doubt = doubts.doubt(scope).put_off(mono, drawn);
            doubts.with(scope, doubt)
        })
    }

    // Rows of a scope came: it is there.
    pub fn answered(self, scope: &ScopeRef) -> Self {
        let doubt = Doubt {
            standing: false,
            due: None,
            ..self.doubt(scope)
        };
        self.with(scope, doubt)
    }

    // The socket follows these scopes and no other from now on. A stretch under way goes on, and none begins in doubt.
    pub fn followed(self, following: &BTreeSet<ScopeRef>, mono: u64) -> Self {
        let left = self.scopes.keys().filter(|scope| !following.contains(scope));
        let left: Vec<ScopeRef> = left.cloned().collect();
        let doubts = left.iter().fold(self, |doubts, scope| {
            let doubt = doubts.doubt(scope).unfollowed(mono);
            doubts.with(scope, doubt)
        });

        following.iter().fold(doubts, |doubts, scope| {
            let doubt = doubts.doubt(scope);
            let since = doubt.followed_since.or((!doubt.standing).then_some(mono));
            let doubt = Doubt {
                followed_since: since,
                ..doubt
            };
            doubts.with(scope, doubt)
        })
    }

    // The scope whose own pull is due first by its name, of all that are due.
    pub fn due(&self, mono: u64) -> Option<&ScopeRef> {
        let mut doubts = self.scopes.iter();
        let due = doubts.find(|(_, doubt)| doubt.due.is_some_and(|due| due <= mono));
        due.map(|(scope, _)| scope)
    }

    // When the first of them is due.
    pub fn next_due(&self) -> Option<u64> {
        self.scopes.values().filter_map(|doubt| doubt.due).min()
    }

    // The pull a scope was given is out, or waits for the scope's record to be sent, which pulls it too.
    pub fn taken(self, scope: &ScopeRef) -> Self {
        let doubt = Doubt {
            due: None,
            ..self.doubt(scope)
        };
        self.with(scope, doubt)
    }

    // A scope that left the subscription set takes its doubt along.
    pub fn kept(mut self, set: &[ScopeRef]) -> Self {
        let set: BTreeSet<&ScopeRef> = set.iter().collect();
        self.scopes.retain(|scope, _| set.contains(scope));
        self
    }

    pub fn to_json(&self) -> Json {
        let doubts = self.scopes.iter().map(|(scope, doubt)| {
            let form = ObjectBuilder::new().str("scope", &scope.to_string());
            let form = form.count("slept", u64::from(doubt.slept)).bool("standing", doubt.standing);
            let form = match doubt.due {
                Some(due) => form.count("due", due),
                None => form,
            };
            match doubt.followed_since {
                Some(since) => form.count("followedSince", since).object(),
                None => form.object(),
            }
        });
        Json::Array(doubts.collect())
    }

    pub(crate) fn decode(doubts: &Json) -> Option<Self> {
        let known = ["due", "followedSince", "scope", "slept", "standing"];
        let scopes = doubts.as_array()?.iter().map(|doubt| {
            let members = doubt.as_object().filter(|doubt| doubt.holds_only(&known))?;
            let count = |member: &str| members.get(member)?.as_number()?.safe_count();
            let read = Doubt {
                standing: *members.get("standing")? == Json::Bool(true),
                slept: u32::try_from(count("slept")?).ok()?,
                due: count("due"),
                followed_since: count("followedSince"),
            };
            Some((ScopeRef::new(members.get("scope")?.as_str()?).ok()?, read))
        });
        Some(Self {
            scopes: scopes.collect::<Option<BTreeMap<ScopeRef, Doubt>>>()?,
        })
    }
}
