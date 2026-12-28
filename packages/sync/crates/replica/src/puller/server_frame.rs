use sync_core::declarations::registry::Registry;
use sync_core::digest::Digest;
use sync_core::id::{AccountId, ScopeRef};
use sync_core::json::{Json, Object};
use sync_core::number::Number;

use crate::model::confirmed_row::Kept;
use crate::sender::server_answer::UnreadAnswer;

// One message of the live socket, as the server sent it of itself.
#[derive(Clone, Debug, PartialEq)]
pub enum ServerFrame {
    Scope(ScopeFrame),
    // A word this build does not know, or one that tells nothing of a scope.
    Other,
}

// What it tells of one scope, and the account its socket is served as.
#[derive(Clone, Debug, PartialEq)]
pub struct ScopeFrame {
    served_as: Option<Box<str>>,
    scope: ScopeRef,
    word: ScopeWord,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ScopeWord {
    Change(ScopeChange),
    Gone,
    NotFound,
}

// The rows one intent wrote in a scope, which the server leaves out where they are too long, with the scope's seq and digest after it.
#[derive(Clone, Debug, PartialEq)]
pub struct ScopeChange {
    epoch: Box<str>,
    seq: u64,
    digest: Digest,
    rows: Option<Vec<Json>>,
}

impl ServerFrame {
    // The message its bytes hold. One that does not read is no word of the server's, a row of it among the rest.
    pub fn new(registry: &Registry, bytes: &[u8]) -> Result<Self, UnreadAnswer> {
        let frame = Json::parse(bytes).map_err(|_| UnreadAnswer)?;
        let members = frame.as_object().ok_or(UnreadAnswer)?;
        let op = members.get("op").and_then(Json::as_str).ok_or(UnreadAnswer)?;
        let word = match op {
            "change" => ScopeWord::Change(ScopeChange::new(registry, members)?),
            "gone" => ScopeWord::Gone,
            "not-found" => ScopeWord::NotFound,
            _ => return Ok(Self::Other),
        };

        let scope = members.get("scope").and_then(Json::as_str);
        let scope = scope.and_then(|scope| ScopeRef::new(scope).ok()).ok_or(UnreadAnswer)?;
        Ok(Self::Scope(ScopeFrame {
            served_as: members.get("as").and_then(Json::as_str).map(Box::from),
            scope,
            word,
        }))
    }
}

impl ScopeFrame {
    pub fn scope(&self) -> &ScopeRef {
        &self.scope
    }

    pub fn word(&self) -> &ScopeWord {
        &self.word
    }

    // Whether its socket is served as anyone but a replica's account.
    pub fn is_of_another(&self, account: Option<&AccountId>) -> bool {
        account.is_some_and(|account| self.served_as.as_deref() != Some(account.as_str()))
    }

    // Whether the server follows the scope no more once it sent this.
    pub fn ends(&self) -> bool {
        match self.word {
            ScopeWord::Gone | ScopeWord::NotFound => true,
            ScopeWord::Change(_) => false,
        }
    }
}

impl ScopeChange {
    fn new(registry: &Registry, frame: &Object) -> Result<Self, UnreadAnswer> {
        let rows = match frame.get("rows") {
            Some(rows) => {
                let rows = rows.as_array().ok_or(UnreadAnswer)?;
                let read = rows.iter().all(|row| Kept::new(registry, row).is_ok());
                if !read {
                    return Err(UnreadAnswer);
                }
                Some(rows.to_vec())
            }
            None => None,
        };
        let epoch = frame.get("epoch").and_then(Json::as_str).ok_or(UnreadAnswer)?;
        let seq = frame.get("seq").and_then(Json::as_number).and_then(Number::safe_count);
        let digest = frame.get("digest").and_then(Json::as_str);
        let digest = digest.and_then(|digest| Digest::parse(digest).ok());

        Ok(Self {
            epoch: epoch.into(),
            seq: seq.ok_or(UnreadAnswer)?,
            digest: digest.ok_or(UnreadAnswer)?,
            rows,
        })
    }

    pub fn epoch(&self) -> &str {
        &self.epoch
    }

    pub fn seq(&self) -> u64 {
        self.seq
    }

    pub fn digest(&self) -> Digest {
        self.digest
    }

    pub fn rows(&self) -> Option<&[Json]> {
        self.rows.as_deref()
    }
}
