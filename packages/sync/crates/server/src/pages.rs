use sync_core::cursor::{Cursor, CursorKey, CursorMode};
use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::ScopeKind;
use sync_core::digest::Digest;
use sync_core::id::{RecordKey, ScopeKey, ScopeRef};
use sync_core::jcs::{ObjectWriter, OpenText};
use sync_core::json::Json;
use sync_core::limits::ByteCount;
use sync_core::seq::Seq;

use crate::access::{Access, Reader};
use crate::errors::{PullRequestError, ResetCause};
use crate::ports::store::{
    Account, BootPosition, Epoch, FeedMark, FeedPage, FeedPageBuilder, ScopeHead,
};

// A pull request: exactly `{scopes}`, each exactly `{scope: string, cursor: string | null}`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullRequest {
    scopes: Vec<WantedScope>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WantedScope {
    scope: Box<str>,
    cursor: Option<Box<str>>,
}

impl PullRequest {
    // The body's shape, then its count of scopes.
    pub fn new(body: &[u8], max_scopes: usize) -> Result<Self, PullRequestError> {
        let value = Json::parse(body).map_err(PullRequestError::NotJson)?;
        let Some(members) = value.as_object() else {
            return Err(PullRequestError::NotScopes);
        };
        let [(name, scopes)] = members.members() else {
            return Err(PullRequestError::NotScopes);
        };
        let Some(entries) = scopes.as_array().filter(|_| &**name == "scopes") else {
            return Err(PullRequestError::NotScopes);
        };

        let mut wanted = Vec::with_capacity(entries.len());
        for (at, entry) in entries.iter().enumerate() {
            let members = entry.as_object().map(|members| members.members());
            let Some([(cursor_name, cursor), (scope_name, scope)]) = members else {
                return Err(PullRequestError::NotAScope { at });
            };
            let cursor = match cursor {
                Json::Null => None,
                Json::String(cursor) => Some(&**cursor),
                Json::Bool(_) | Json::Number(_) | Json::Array(_) | Json::Object(_) => {
                    return Err(PullRequestError::NotAScope { at });
                }
            };
            let Some(scope) = scope.as_str() else {
                return Err(PullRequestError::NotAScope { at });
            };
            if &**cursor_name != "cursor" || &**scope_name != "scope" {
                return Err(PullRequestError::NotAScope { at });
            }

            wanted.push(WantedScope::new(scope, cursor));
        }

        if wanted.len() > max_scopes {
            return Err(PullRequestError::TooManyScopes {
                count: wanted.len(),
                max: max_scopes,
            });
        }
        Ok(Self { scopes: wanted })
    }

    pub fn scopes(&self) -> &[WantedScope] {
        &self.scopes
    }
}

impl WantedScope {
    pub fn new(scope: &str, cursor: Option<&str>) -> Self {
        Self {
            scope: scope.into(),
            cursor: cursor.map(Box::from),
        }
    }

    pub fn scope(&self) -> &str {
        &self.scope
    }

    pub fn cursor(&self) -> Option<&str> {
        self.cursor.as_deref()
    }
}

// The scope a reference names for its reader, and the heads that decide what the reader reads of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    reference: ScopeRef,
    kind: ScopeKind,
    key: ScopeKey,
    tree: Option<ScopeKey>,
}

impl Target {
    // None, answered `not-found`, for a reference the registry declares no scope for, a device
    // scope, and a `self/…` scope of anonymous.
    pub fn new(registry: &Registry, reference: &str, reader: Reader<'_>) -> Option<Self> {
        let reference = ScopeRef::new(reference).ok()?;
        let kind = registry.scope_kind(&reference)?;
        let key = ScopeKey::new(&reference, reader.principal()).ok()?;

        let tree = match &reference {
            ScopeRef::Tree(tree) | ScopeRef::Overlay(tree) => Some(ScopeKey::tree(tree)),
            ScopeRef::Product(_) | ScopeRef::Device(_) => None,
        };
        Some(Self {
            reference,
            kind,
            key,
            tree,
        })
    }

    pub fn reference(&self) -> &ScopeRef {
        &self.reference
    }

    pub fn kind(&self) -> ScopeKind {
        self.kind
    }

    pub fn key(&self) -> &ScopeKey {
        &self.key
    }

    // The tree it is or is an overlay of, whose head says who reads it.
    pub fn tree(&self) -> Option<&ScopeKey> {
        self.tree.as_ref()
    }

    // The scope's own key, and its tree's when it is an overlay.
    pub fn head_keys(&self) -> Vec<ScopeKey> {
        let tree = self.tree.iter().filter(|tree| **tree != self.key);
        [&self.key].into_iter().chain(tree).cloned().collect()
    }

    // A product scope reads to its account; a tree, and an overlay through its tree, to whom the tree
    // reads. A readable scope may be absent.
    pub fn access<'h>(
        &self,
        reader: Reader<'_>,
        heads: &'h [ScopeHead],
    ) -> Access<Option<&'h ScopeHead>> {
        let head = heads.iter().find(|head| *head.key() == self.key);
        let Some(tree) = &self.tree else {
            return Access::Readable(head);
        };

        let tree = heads.iter().find(|head| head.key() == tree);
        match reader.tree(tree) {
            Access::Readable(_) => Access::Readable(head),
            Access::Gone => Access::Gone,
            Access::NotFound => Access::NotFound,
        }
    }
}

// Where a page resumes: a boot as of its seq, from the start or after a mark, or live after a mark.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resume {
    Boot(BootPosition),
    Live(FeedMark),
}

impl Resume {
    // The cursor read against the scope's seq, 0 when the scope is absent.
    pub fn new(
        registry: &Registry,
        cursor: Option<&str>,
        epoch: &Epoch,
        head_seq: Seq,
    ) -> Result<Self, ResetCause> {
        let Some(cursor) = cursor else {
            let position = BootPosition::new(head_seq, None);
            let Ok(position) = position else {
                unreachable!("a boot from the start resumes after no mark");
            };
            return Ok(Self::Boot(position));
        };

        let cursor = Cursor::decode(cursor).map_err(ResetCause::Undecodable)?;
        if cursor.epoch() != epoch.as_str() {
            return Err(ResetCause::OtherEpoch {
                cursor: cursor.epoch().into(),
                epoch: epoch.as_str().into(),
            });
        }
        if cursor.seq() > head_seq {
            return Err(ResetCause::Ahead {
                cursor: cursor.seq(),
                head: head_seq,
            });
        }

        let key = match cursor.key() {
            Some(key) => {
                let Some(type_id) = registry.type_id(key.type_name()) else {
                    return Err(ResetCause::UndeclaredType(key.type_name().into()));
                };
                Some(RecordKey::new(type_id, key.id().clone()))
            }
            None => None,
        };
        let mark = FeedMark::new(cursor.seq(), key);

        match cursor.mode() {
            CursorMode::Boot { as_of } => {
                let Ok(position) = BootPosition::new(as_of, Some(mark)) else {
                    unreachable!("a decoded boot cursor's asOf is at or above its seq");
                };
                Ok(Self::Boot(position))
            }
            CursorMode::Live => Ok(Self::Live(mark)),
        }
    }
}

// What a pull answers for one scope, and why when it is `reset`.
#[derive(Clone, Debug, PartialEq)]
pub enum ScopePage {
    NotFound,
    Gone,
    Reset(ResetCause),
    Rows(RowsPage),
}

// A rows page: its stored rows, where the next pull resumes, and the head it was read at.
#[derive(Clone, Debug, PartialEq)]
pub struct RowsPage {
    rows: FeedPage,
    cursor: Cursor,
    more: bool,
    seq: Seq,
    digest: Digest,
    total: Option<u64>,
    header: Option<Box<str>>,
}

impl RowsPage {
    // An absent product scope or overlay: no rows, live at seq 0 with digest 0, nothing more.
    pub fn absent(epoch: &Epoch) -> Self {
        Self {
            rows: FeedPageBuilder::new(ByteCount::new(0)).finish(None),
            cursor: Cursor::live(epoch.as_str(), Seq::ZERO, None),
            more: false,
            seq: Seq::ZERO,
            digest: Digest::ZERO,
            total: None,
            header: None,
        }
    }

    // The page read at `resume`, its next cursor, and whether the scope holds more. A boot ends live at
    // its asOf once its scan is exhausted; a live page ends inside a seq with a key. `total` is a
    // boot's, and `owner` a tree's owner as the accounts read, its name '' when absent.
    pub fn new(
        registry: &Registry,
        epoch: &Epoch,
        head: &ScopeHead,
        resume: &Resume,
        rows: FeedPage,
        total: Option<u64>,
        owner: Option<&[Account]>,
    ) -> Self {
        let last_key = rows.last().and_then(FeedMark::key).map(|key| {
            let declared = registry.type_decl_by_id(key.type_id());
            CursorKey::new(declared.name(), key.id().clone())
        });
        let cursor = match (resume, rows.last()) {
            (Resume::Boot(position), Some(last)) if rows.next().is_some() => {
                let mode = CursorMode::Boot {
                    as_of: position.as_of(),
                };
                let Ok(cursor) = Cursor::new(epoch.as_str(), mode, last.seq(), last_key) else {
                    unreachable!("a boot page holds rows through its asOf alone");
                };
                cursor
            }
            (Resume::Boot(position), Some(_) | None) => {
                Cursor::live(epoch.as_str(), position.as_of(), None)
            }
            (Resume::Live(after), None) => Cursor::live(epoch.as_str(), after.seq(), None),
            (Resume::Live(_), Some(last)) if rows.next() == Some(last.seq()) => {
                Cursor::live(epoch.as_str(), last.seq(), last_key)
            }
            (Resume::Live(_), Some(last)) => Cursor::live(epoch.as_str(), last.seq(), None),
        };

        let at_head = match cursor.mode() {
            CursorMode::Live => cursor.key().is_none() && cursor.seq() == head.seq(),
            CursorMode::Boot { .. } => false,
        };
        let header = owner.map(|accounts| accounts.first().map_or("", Account::name).into());

        Self {
            rows,
            cursor,
            more: !at_head,
            seq: head.seq(),
            digest: head.digest(),
            total,
            header,
        }
    }

    pub fn cursor(&self) -> &Cursor {
        &self.cursor
    }

    pub fn more(&self) -> bool {
        self.more
    }
}

impl ScopePage {
    // A pull page's `kind` on the wire.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::NotFound => "not-found",
            Self::Gone => "gone",
            Self::Reset(_) => "reset",
            Self::Rows(_) => "rows",
        }
    }

    // The page in jcs member order, `scope` the reference as the request sent it.
    pub fn write(&self, scope: &str, mut page: ObjectWriter<&mut OpenText>) {
        let Self::Rows(rows) = self else {
            page.str("kind", self.kind());
            page.str("scope", scope);
            return;
        };

        page.str("cursor", &rows.cursor.encode());
        page.str("digest", &rows.digest.to_string());
        if let Some(name) = &rows.header {
            page.object("header").object("owner").str("name", name);
        }
        page.str("kind", self.kind());
        page.bool("more", rows.more);
        page.stored_items("rows", rows.rows.wire());
        page.str("scope", scope);
        page.count("seq", rows.seq.get());
        if let Some(total) = rows.total {
            page.count("total", total);
        }
    }
}

#[cfg(test)]
mod tests {
    use sync_core::errors::{CursorError, JsonError};
    use sync_core::id::{AccountId, ProductName, RecordId, TreeId};

    use super::*;

    fn probe() -> Registry {
        let document = include_bytes!("../../../../api-contract/sync/probe.registry.json");
        Registry::load(&Json::parse(document).unwrap()).unwrap()
    }

    fn card(registry: &Registry, id: &str) -> RecordKey {
        let id = RecordId::new(&Json::String(id.into())).unwrap();
        RecordKey::new(registry.type_id("card").unwrap(), id)
    }

    #[test]
    fn a_pull_body_is_exactly_scopes_of_scope_and_cursor_within_the_count() {
        let bodies = [
            r#"{"scopes":[{"cursor":null,"scope":"self/probe"},{"cursor":"eyJ9","scope":"tree/b_1"}]}"#,
            r#"{"scopes":[{"scope":"self/probe"}]}"#,
            r#"{"scopes":[{"cursor":1,"scope":"self/probe"}]}"#,
            r#"{"scopes":[],"extra":true}"#,
            r#"{"scopes":[{"cursor":null,"scope":"a"},{"cursor":null,"scope":"b"},{"cursor":null,"scope":"c"}]}"#,
            r#"{"scopes":[{"cursor":null,"scope":"a","scope":"b"}]}"#,
        ];

        let requests = bodies.map(|body| {
            let request = PullRequest::new(body.as_bytes(), 2);
            request.map(|request| request.scopes().to_vec())
        });

        assert_eq!(
            requests,
            [
                Ok(vec![
                    WantedScope::new("self/probe", None),
                    WantedScope::new("tree/b_1", Some("eyJ9"))
                ]),
                Err(PullRequestError::NotAScope { at: 0 }),
                Err(PullRequestError::NotAScope { at: 0 }),
                Err(PullRequestError::NotScopes),
                Err(PullRequestError::TooManyScopes { count: 3, max: 2 }),
                Err(PullRequestError::NotJson(JsonError::RepeatedKey {
                    at: 38,
                    key: "scope".into()
                })),
            ]
        );
    }

    #[test]
    fn a_cursor_resumes_where_it_stands_or_resets_naming_what_it_disagrees_with() {
        let registry = probe();
        let epoch = Epoch::new("Epoch one").unwrap();
        let head = Seq::new(40).unwrap();
        let cursor = |epoch: &str, mode: CursorMode, seq: u64, key: Option<CursorKey>| {
            Cursor::new(epoch, mode, Seq::new(seq).unwrap(), key).unwrap().encode()
        };
        let card_key = |type_name: &str| {
            Some(CursorKey::new(
                type_name,
                RecordId::new(&Json::String("card0002".into())).unwrap(),
            ))
        };
        let boot = CursorMode::Boot {
            as_of: Seq::new(30).unwrap(),
        };

        let cursors = [
            None,
            Some(cursor("Epoch one", boot, 20, card_key("card"))),
            Some(cursor("Epoch one", CursorMode::Live, 40, None)),
            Some(cursor("Epoch two", CursorMode::Live, 10, None)),
            Some(cursor("Epoch one", CursorMode::Live, 41, None)),
            Some(cursor("Epoch one", CursorMode::Live, 10, card_key("chart"))),
            Some("e30".to_string()),
        ];
        let resumed = cursors.map(|cursor| Resume::new(&registry, cursor.as_deref(), &epoch, head));

        let after_card = FeedMark::new(Seq::new(20).unwrap(), Some(card(&registry, "card0002")));
        assert_eq!(
            resumed,
            [
                Ok(Resume::Boot(BootPosition::new(head, None).unwrap())),
                Ok(Resume::Boot(
                    BootPosition::new(Seq::new(30).unwrap(), Some(after_card)).unwrap()
                )),
                Ok(Resume::Live(FeedMark::new(head, None))),
                Err(ResetCause::OtherEpoch {
                    cursor: "Epoch two".into(),
                    epoch: "Epoch one".into()
                }),
                Err(ResetCause::Ahead {
                    cursor: Seq::new(41).unwrap(),
                    head
                }),
                Err(ResetCause::UndeclaredType("chart".into())),
                Err(ResetCause::Undecodable(CursorError::MissingMember("e"))),
            ]
        );
    }

    #[test]
    fn a_page_ends_live_at_the_head_or_keyed_inside_a_seq_and_a_boot_keeps_its_as_of() {
        let registry = probe();
        let epoch = Epoch::new("Epoch one").unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let head = ScopeHead::product(john, ProductName::new("probe").unwrap());
        let head = head.with_seq(Seq::new(9).unwrap());
        let seq = |seq: u64| Seq::new(seq).unwrap();

        let boot_as_of_8 = Resume::Boot(BootPosition::new(seq(8), None).unwrap());
        let live_after_5 = Resume::Live(FeedMark::new(seq(5), None));
        let cut = |rows: &[(u64, &str)], next: u64| {
            let mut page = FeedPageBuilder::new(ByteCount::new(2 * rows.len()));
            for (row_seq, _) in rows {
                page.offer(seq(*row_seq), "{}");
            }
            page.offer(seq(next), "{}");
            page.finish(rows.last().map(|(_, id)| card(&registry, id)))
        };
        let whole = |rows: &[(u64, &str)]| {
            let mut page = FeedPageBuilder::new(ByteCount::new(1_000_000));
            for (row_seq, _) in rows {
                page.offer(seq(*row_seq), "{}");
            }
            page.finish(rows.last().map(|(_, id)| card(&registry, id)))
        };

        let pages = [
            (&boot_as_of_8, cut(&[(3, "card0001"), (6, "card0002")], 7)),
            (&boot_as_of_8, whole(&[(3, "card0001"), (6, "card0002")])),
            (&live_after_5, cut(&[(6, "card0002"), (7, "card0003")], 7)),
            (&live_after_5, cut(&[(6, "card0002"), (7, "card0003")], 8)),
            (&live_after_5, whole(&[(6, "card0002"), (9, "card0003")])),
            (&live_after_5, whole(&[])),
        ];
        let ends = pages.map(|(resume, rows)| {
            let page = RowsPage::new(&registry, &epoch, &head, resume, rows, None, None);
            let key =
                page.cursor().key().map(|key| (key.type_name().to_string(), key.id().clone()));
            (
                page.cursor().mode(),
                page.cursor().seq().get(),
                key,
                page.more(),
            )
        });

        let card_id = |id: &str| {
            Some((
                "card".to_string(),
                RecordId::new(&Json::String(id.into())).unwrap(),
            ))
        };
        let boot_8 = CursorMode::Boot { as_of: seq(8) };
        assert_eq!(
            ends,
            [
                (boot_8, 6, card_id("card0002"), true),
                (CursorMode::Live, 8, None, true),
                (CursorMode::Live, 7, card_id("card0003"), true),
                (CursorMode::Live, 7, None, true),
                (CursorMode::Live, 9, None, false),
                (CursorMode::Live, 5, None, true),
            ]
        );
    }

    #[test]
    fn an_overlay_reads_as_its_tree_does_and_a_product_scope_to_its_account_alone() {
        let registry = probe();
        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let tree_id = TreeId::new("b_00000001").unwrap();
        let product = ScopeKey::parse("acct:John Doe/probe").unwrap();
        let tree = ScopeHead::tree(
            tree_id.clone(),
            john.clone(),
            product,
            registry.governor().unwrap(),
        )
        .unwrap();
        let johns_overlay = ScopeHead::overlay(john.clone(), tree_id);
        let heads = [tree.clone(), johns_overlay.clone()];

        let reads = |reference: &str, reader: Reader<'_>| {
            let target = Target::new(&registry, reference, reader)?;
            Some((target.head_keys(), target.access(reader, &heads)))
        };
        let john_reads = Reader::new(Some(&john));
        let jane_reads = Reader::new(Some(&jane));
        let anonymous = Reader::new(None);

        let key = |text: &str| ScopeKey::parse(text).unwrap();
        assert_eq!(
            [
                reads("self/overlay/b_00000001", john_reads),
                reads("self/overlay/b_00000001", jane_reads),
                reads("tree/b_00000001", anonymous),
                reads("self/probe", jane_reads),
                reads("self/probe", anonymous),
                reads("device/probe", john_reads),
                reads("tree/not a tree id", john_reads),
            ],
            [
                Some((
                    vec![
                        key("acct:John Doe/overlay/b_00000001"),
                        key("tree:b_00000001")
                    ],
                    Access::Readable(Some(&johns_overlay))
                )),
                Some((
                    vec![
                        key("acct:Jane Doe/overlay/b_00000001"),
                        key("tree:b_00000001")
                    ],
                    Access::NotFound
                )),
                Some((vec![key("tree:b_00000001")], Access::NotFound)),
                Some((vec![key("acct:Jane Doe/probe")], Access::Readable(None))),
                None,
                None,
                None,
            ]
        );
    }
}
