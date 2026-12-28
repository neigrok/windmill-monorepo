use std::ops::Range;
use std::sync::Arc;

use sync_core::cursor::Cursor;
use sync_core::declarations::registry::Registry;
use sync_core::digest::Digest;
use sync_core::errors::JsonError;
use sync_core::id::ScopeRef;
use sync_core::json::{Json, JsonWalk, Object, ObjectBuilder};
use sync_core::number::Number;

use crate::clock::ClockReading;
use crate::model::confirmed_row::Kept;
use crate::sender::server_answer::{ServerAnswer, UnreadAnswer};

// The answer to a pull. It may be megabytes long and is taken in over many turns, so it is walked once, off the store: each row is read, held to its type and let go of, and what stays is the bytes and where each row stands in them. A turn reads the few rows it takes again.
#[derive(Clone, Debug)]
pub struct PullAnswer {
    // All of the answer but its pages.
    head: ServerAnswer,
    body: Arc<Vec<u8>>,
    pages: Arc<Vec<PulledPage>>,
}

// One page of an answer, and what it says of its scope.
#[derive(Clone, Debug, PartialEq)]
pub struct PulledPage {
    scope: ScopeRef,
    content: PageContent,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PageContent {
    Rows(RowsPage),
    Reset,
    Gone,
    NotFound,
    // It names its scope and does not read otherwise, a row of it among the rest.
    Unread,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RowsPage {
    rows: Vec<Range<u32>>,
    cursor: Cursor,
    more: bool,
    seq: u64,
    digest: Digest,
}

impl RowsPage {
    pub fn count(&self) -> usize {
        self.rows.len()
    }

    pub fn cursor(&self) -> &Cursor {
        &self.cursor
    }

    pub fn more(&self) -> bool {
        self.more
    }

    // The scope's head as the server answered, and its digest there.
    pub fn seq(&self) -> u64 {
        self.seq
    }

    pub fn digest(&self) -> Digest {
        self.digest
    }
}

impl PulledPage {
    pub fn scope(&self) -> &ScopeRef {
        &self.scope
    }

    pub fn content(&self) -> &PageContent {
        &self.content
    }

    // Whether the scope comes any further by the page than the cursor it was asked from: one that says to ask again from the same place is no answer yet.
    pub fn advances(&self, asked: Option<&Cursor>) -> bool {
        match &self.content {
            PageContent::Rows(rows) => !rows.more || asked != Some(&rows.cursor),
            PageContent::Reset => asked.is_some(),
            PageContent::Gone | PageContent::NotFound => true,
            PageContent::Unread => false,
        }
    }

    // A page from what the walk kept of it; none where it names no scope.
    fn new(page: &Object, rows: Option<Vec<Range<u32>>>) -> Option<Self> {
        let scope = ScopeRef::new(page.get("scope")?.as_str()?).ok()?;
        let content = match page.get("kind").and_then(Json::as_str) {
            Some("rows") => Self::rows(page, rows).map_or(PageContent::Unread, PageContent::Rows),
            Some("reset") => PageContent::Reset,
            Some("gone") => PageContent::Gone,
            Some("not-found") => PageContent::NotFound,
            Some(_) | None => PageContent::Unread,
        };
        Some(Self { scope, content })
    }

    fn rows(page: &Object, rows: Option<Vec<Range<u32>>>) -> Option<RowsPage> {
        let more = match page.get("more")? {
            Json::Bool(more) => *more,
            Json::Null | Json::Number(_) | Json::String(_) | Json::Array(_) | Json::Object(_) => {
                return None;
            }
        };
        Some(RowsPage {
            rows: rows?,
            cursor: Cursor::decode(page.get("cursor")?.as_str()?).ok()?,
            more,
            seq: page.get("seq")?.as_number().and_then(Number::safe_count)?,
            digest: Digest::parse(page.get("digest")?.as_str()?).ok()?,
        })
    }
}

impl PullAnswer {
    pub fn new(
        registry: &Registry,
        status: u16,
        body: Vec<u8>,
        send: ClockReading,
        recv: ClockReading,
    ) -> Self {
        let (head, pages) = match status {
            200 => Self::walk(registry, &body).unwrap_or((Json::Null, Vec::new())),
            _ => (Json::parse(&body).unwrap_or(Json::Null), Vec::new()),
        };

        Self {
            head: ServerAnswer::read(status, head, body.len(), send, recv),
            body: Arc::new(body),
            pages: Arc::new(pages),
        }
    }

    pub fn head(&self) -> &ServerAnswer {
        &self.head
    }

    pub fn pages(&self) -> &[PulledPage] {
        &self.pages
    }

    // Some rows of a page, as the server wrote them.
    pub fn rows(&self, page: &RowsPage, taken: Range<usize>) -> Result<Vec<Json>, UnreadAnswer> {
        let rows = page.rows.get(taken).ok_or(UnreadAnswer)?.iter();
        let rows = rows.map(|row| {
            let bytes = self.body.get(row.start as usize..row.end as usize);
            bytes.and_then(|bytes| Json::parse(bytes).ok()).ok_or(UnreadAnswer)
        });
        rows.collect()
    }

    // The body's members without its pages, and the pages by where their rows stand. A body that is no JSON, or holds a page that names no scope, is no answer.
    fn walk(registry: &Registry, body: &[u8]) -> Result<(Json, Vec<PulledPage>), JsonError> {
        let mut walk = JsonWalk::new(body)?;
        let mut head = ObjectBuilder::new();
        let mut pages = Vec::new();

        walk.open_object()?;
        while let Some(key) = walk.next_key()? {
            if &*key != "pages" {
                head = head.json(&key, walk.value()?.0);
                continue;
            }

            walk.open_array()?;
            while walk.next_item()? {
                let at = body.len();
                let page = Self::walk_page(registry, &mut walk)?;
                pages.push(page.ok_or(JsonError::Expected { at, what: "a page" })?);
            }
        }
        walk.end()?;

        Ok((head.object(), pages))
    }

    fn walk_page(
        registry: &Registry,
        walk: &mut JsonWalk<'_>,
    ) -> Result<Option<PulledPage>, JsonError> {
        let mut members = ObjectBuilder::new();
        let mut rows = Some(Vec::new());

        walk.open_object()?;
        while let Some(key) = walk.next_key()? {
            if &*key != "rows" {
                members = members.json(&key, walk.value()?.0);
                continue;
            }

            walk.open_array()?;
            while walk.next_item()? {
                let (row, stands) = walk.value()?;
                let read = Kept::new(registry, &row).ok();
                let start = u32::try_from(stands.start).ok();
                let place = start.zip(u32::try_from(stands.end).ok()).filter(|_| read.is_some());
                rows = rows.zip(place).map(|(mut rows, (start, end))| {
                    rows.push(start..end);
                    rows
                });
            }
        }

        let members = members.object();
        Ok(members.as_object().and_then(|page| PulledPage::new(page, rows)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The bytes of a second answer behind the first say that a connection mixed two, and nothing tells which part is whose.
    #[test]
    fn an_answer_with_more_behind_its_end_is_none() {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let clock = ClockReading::new(5000, 0, "first boot");
        let check = |body: &str| {
            let body = body.as_bytes().to_vec();
            PullAnswer::new(&registry, 200, body, clock.clone(), clock.clone()).head().check_body()
        };

        let whole = r#"{"as":"John Doe","epoch":"ep-1","pages":[]}"#;
        assert_eq!(check(whole), Ok(()));
        assert_eq!(check(&format!("{whole}{whole}")), Err(UnreadAnswer));
    }
}
