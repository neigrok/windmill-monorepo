use std::collections::HashSet;
use std::mem;
use std::sync::Arc;

use sync_core::id::AccountId;
use sync_core::jcs::{Canonical, ObjectWriter};
use sync_core::json::Json;
use sync_core::limits::LIVE_FRAME_BYTES;

use crate::access::Access;
use crate::errors::ClientFrameError;
use crate::ports::store::{Epoch, ScopeHead};

// Only `as` differs between sockets, so a scope's sockets share a change written once and each adds its `as`.
#[derive(Debug, PartialEq, Eq)]
pub enum LiveFrame {
    Change(Canonical),
    Gone(Arc<str>),
    NotFound(Arc<str>),
    Pong,
}

impl LiveFrame {
    // A change of the head's scope, its rows comma-joined as stored, or left out.
    pub fn change(head: &ScopeHead, epoch: &Epoch, rows: Option<&str>) -> Self {
        Self::Change(Self::change_members(head, epoch, rows).shrunk())
    }

    // Every member of a change but `as`.
    pub fn change_members(head: &ScopeHead, epoch: &Epoch, rows: Option<&str>) -> Canonical {
        let mut change = ObjectWriter::new();
        change.str("digest", &head.digest().to_string());
        change.str("epoch", epoch.as_str());
        change.str("op", "change");
        if let Some(rows) = rows {
            change.stored_items("rows", rows);
        }
        change.str("scope", &head.key().place().reference().to_string());
        change.count("seq", head.seq().get());
        change.finish()
    }

    // What a pull would answer instead of a page, under the reference asked for; none for a scope that reads.
    pub fn ended(access: Access<()>, reference: &Arc<str>) -> Option<Self> {
        match access {
            Access::Readable(()) => None,
            Access::Gone => Some(Self::Gone(Arc::clone(reference))),
            Access::NotFound => Some(Self::NotFound(Arc::clone(reference))),
        }
    }

    // The bytes it keeps in a queue.
    pub fn size(&self) -> usize {
        let text = match self {
            Self::Change(change) => change.as_str().len(),
            Self::Gone(reference) | Self::NotFound(reference) => reference.len(),
            Self::Pong => 0,
        };
        mem::size_of::<Self>() + text
    }

    // The text a socket served as this account sends: `as` is the first member of every frame but `pong`.
    pub fn text(&self, served: Option<&AccountId>) -> Canonical {
        let mut frame = ObjectWriter::new();
        let (op, reference) = match self {
            Self::Change(change) => {
                frame.str_or_null("as", served.map(AccountId::as_str));
                frame.members(change);
                return frame.finish();
            }
            Self::Pong => {
                frame.str("op", "pong");
                return frame.finish();
            }
            Self::Gone(reference) => ("gone", reference),
            Self::NotFound(reference) => ("not-found", reference),
        };

        frame.str_or_null("as", served.map(AccountId::as_str));
        frame.str("op", op);
        frame.str("scope", reference);
        frame.finish()
    }
}

// A frame a client sent: one answered as it comes, or a request that takes its turn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClientFrame {
    Ping,
    Request(LiveRequest),
}

// What a client asks of the scopes it names, each once and in its order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiveRequest {
    Sub(Vec<Arc<str>>),
    Unsub(Vec<Arc<str>>),
}

impl LiveRequest {
    // The bytes it keeps while it waits: each text beside its pointer and the two counts it is shared by.
    pub fn size(&self) -> usize {
        let (Self::Sub(scopes) | Self::Unsub(scopes)) = self;
        let beside = mem::size_of::<Arc<str>>() + 2 * mem::size_of::<usize>();
        let texts: usize = scopes.iter().map(|scope| scope.len()).sum();
        mem::size_of::<Self>() + scopes.len() * beside + texts
    }
}

impl ClientFrame {
    // A scope is answered by the text it was named by, which still fits a frame with every byte escaped.
    pub const MAX_SCOPE_BYTES: usize = LIVE_FRAME_BYTES.get() / 8;

    pub fn new(text: &[u8]) -> Result<Self, ClientFrameError> {
        let frame = Json::parse(text).map_err(ClientFrameError::NotJson)?;
        let request = match frame.get("op").and_then(Json::as_str) {
            Some("sub") => LiveRequest::Sub,
            Some("unsub") => LiveRequest::Unsub,
            Some("ping") => return Ok(Self::Ping),
            Some(_) | None => return Err(ClientFrameError::NoOp),
        };

        let Some(entries) = frame.get("scopes").and_then(Json::as_array) else {
            return Err(ClientFrameError::NotScopes);
        };
        let mut scopes = Vec::with_capacity(entries.len());
        let mut seen = HashSet::new();
        for entry in entries {
            let Some(scope) = entry.as_str() else {
                return Err(ClientFrameError::NotScopes);
            };
            if scope.len() > Self::MAX_SCOPE_BYTES {
                return Err(ClientFrameError::ScopeTooLong {
                    bytes: scope.len(),
                    max: Self::MAX_SCOPE_BYTES,
                });
            }
            if seen.insert(scope) {
                scopes.push(Arc::from(scope));
            }
        }
        Ok(Self::Request(request(scopes)))
    }
}

#[cfg(test)]
mod tests {
    use sync_core::digest::Digest;
    use sync_core::id::ProductName;
    use sync_core::seq::Seq;

    use super::*;

    #[test]
    fn each_frame_says_whom_it_is_served_as_first_and_a_pong_says_nothing_else() {
        let john = AccountId::new("John Doe").unwrap();
        let head = ScopeHead::product(john.clone(), ProductName::new("probe").unwrap());
        let head = head.with_seq(Seq::new(7).unwrap()).with_digest(Digest::ZERO);
        let epoch = Epoch::new("Epoch one").unwrap();
        let reference: Arc<str> = Arc::from("tree/\"oak\"");

        let frames = [
            LiveFrame::change(&head, &epoch, Some(r#"{"id":"a"},{"id":"b"}"#)),
            LiveFrame::change(&head, &epoch, None),
            LiveFrame::ended(Access::Gone, &reference).unwrap(),
            LiveFrame::ended(Access::NotFound, &reference).unwrap(),
            LiveFrame::Pong,
        ];
        let served = frames.each_ref().map(|frame| frame.text(Some(&john)).as_str().to_string());
        let anonymous = frames[0].text(None).as_str().to_string();

        let zero = "0".repeat(64);
        assert_eq!(
            served,
            [
                format!(
                    r#"{{"as":"John Doe","digest":"{zero}","epoch":"Epoch one","op":"change","rows":[{{"id":"a"}},{{"id":"b"}}],"scope":"self/probe","seq":7}}"#
                ),
                format!(
                    r#"{{"as":"John Doe","digest":"{zero}","epoch":"Epoch one","op":"change","scope":"self/probe","seq":7}}"#
                ),
                r#"{"as":"John Doe","op":"gone","scope":"tree/\"oak\""}"#.to_string(),
                r#"{"as":"John Doe","op":"not-found","scope":"tree/\"oak\""}"#.to_string(),
                r#"{"op":"pong"}"#.to_string(),
            ]
        );
        assert_eq!(
            anonymous,
            format!(
                r#"{{"as":null,"digest":"{zero}","epoch":"Epoch one","op":"change","rows":[{{"id":"a"}},{{"id":"b"}}],"scope":"self/probe","seq":7}}"#
            )
        );
        assert_eq!(LiveFrame::ended(Access::Readable(()), &reference), None);
    }

    #[test]
    fn a_client_names_each_scope_once_and_a_text_that_is_no_frame_says_why() {
        let long = "a".repeat(ClientFrame::MAX_SCOPE_BYTES + 1);
        let texts = [
            r#"{"op":"sub","scopes":["tree/b","self/probe","tree/b"]}"#.to_string(),
            r#"{"op":"unsub","scopes":[],"later":true}"#.to_string(),
            r#"{"op":"ping"}"#.to_string(),
            r#"{"op":"pong"}"#.to_string(),
            r#"{"op":"sub"}"#.to_string(),
            r#"{"op":"sub","scopes":["tree/b",1]}"#.to_string(),
            format!(r#"{{"op":"sub","scopes":["{long}"]}}"#),
            "ping".to_string(),
        ];

        let [sub, unsub, ping, refused @ ..] = texts.map(|text| ClientFrame::new(text.as_bytes()));

        let named = LiveRequest::Sub(vec!["tree/b".into(), "self/probe".into()]);
        assert_eq!(sub, Ok(ClientFrame::Request(named)));
        assert_eq!(unsub, Ok(ClientFrame::Request(LiveRequest::Unsub(vec![]))));
        assert_eq!(ping, Ok(ClientFrame::Ping));
        assert_eq!(
            refused.map(|refused| refused.unwrap_err().to_string()),
            [
                "the frame's op is none of sub, unsub and ping",
                "the frame's scopes are not an array of strings",
                "the frame's scopes are not an array of strings",
                "the frame names a scope of 16385 bytes, whose answer may not fit a frame past 16384",
                "the frame is not JSON: expected a value at byte 0",
            ]
        );
    }

    #[test]
    fn the_longest_scope_a_client_names_is_answered_within_one_frame() {
        let reference: Arc<str> = "\u{1}".repeat(ClientFrame::MAX_SCOPE_BYTES).into();
        let john = AccountId::new(&"J".repeat(64)).unwrap();

        let answer = LiveFrame::ended(Access::NotFound, &reference).unwrap().text(Some(&john));

        assert!(answer.as_str().len() <= LIVE_FRAME_BYTES.get());
    }
}
