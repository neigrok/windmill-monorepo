use std::collections::BTreeSet;
use std::sync::Arc;

use actions::list_trees::ListTrees;
use actions::read_tree::ReadTree;
use binding::codec::RecordCodec;
use binding::stored_account::StoredAccount;
use domain::gallery::{Asker, Gallery, GalleryEntry, Listing, Source};
use domain::ids::AccountId;
use domain::plans::planned::Caller;
use domain::records::{Hue, Visibility};
use domain::repositories::{ForkRepository, ListingRepository};
use mcp::arguments::Arguments;
use mcp::shapes::AppOrigin;
use mcp::tools::get_tree::GetTree;
use mcp::tools::list_trees::ListTrees as ListTreesTool;
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use storage::forks::PgForks;
use storage::listings::PgListings;
use sync_postgres::store::PgStore;
use sync_server::ports::store::ReadTransaction;

use crate::errors::{CopyError, CppRead};

// The service's own reads, in the copy's transaction: MCP get_tree and list_trees, and the domain's gallery.
pub struct ServiceReads {
    read_tree: ReadTree<PgStore>,
    list_trees: ListTrees<PgStore>,
    origin: AppOrigin,
}

impl ServiceReads {
    pub fn new(store: &Arc<PgStore>, codec: &Arc<RecordCodec>, origin: AppOrigin) -> ServiceReads {
        ServiceReads {
            read_tree: ReadTree::new(Arc::clone(store), Arc::clone(codec)),
            list_trees: ListTrees::new(Arc::clone(store), Arc::clone(codec)),
            origin,
        }
    }

    // `get_tree` page after page, each later one asked with the same arguments and the page before's `nextCursor`.
    pub async fn get_tree<R: ReadTransaction>(
        &self,
        read: &mut R,
        caller: &Caller,
        tree: &str,
        arguments: &Value,
    ) -> Result<Vec<Value>, CopyError> {
        let refused = |cause: String| CopyError::ServiceRefused {
            read: CppRead::GetTree,
            key: tree.into(),
            cause,
        };

        let mut pages = Vec::new();
        let mut asked = arguments.clone();
        loop {
            let sent = Arguments::new(&asked).map_err(|refusal| refused(refusal.to_string()))?;
            let call = GetTree::new(&sent).map_err(|refusal| refused(refusal.to_string()))?;
            let tree_read = self.read_tree.run_in(read, caller, call.tree(), call.around()).await;
            let tree_read = tree_read.map_err(|failure| refused(failure.to_string()))?;
            let page = call
                .answer(&tree_read, &self.origin)
                .map_err(|refusal| refused(refusal.to_string()))?;

            let next_cursor = page.get("nextCursor").cloned();
            pages.push(page);
            let (Some(cursor), Value::Object(members)) = (next_cursor, &mut asked) else {
                return Ok(pages);
            };
            members.insert("cursor".to_owned(), cursor);
        }
    }

    // `list_trees` of the caller's own roadmaps: one page, since the door pages none.
    pub async fn list_trees<R: ReadTransaction>(
        &self,
        read: &mut R,
        caller: &Caller,
        arguments: &Value,
    ) -> Result<Vec<Value>, CopyError> {
        let refused = |cause: String| CopyError::ServiceRefused {
            read: CppRead::ListTrees,
            key: caller.account().as_str().into(),
            cause,
        };

        let sent = Arguments::new(arguments).map_err(|refusal| refused(refusal.to_string()))?;
        let call = ListTreesTool::new(&sent).map_err(|refusal| refused(refusal.to_string()))?;
        let summaries = self.list_trees.run_in(read, caller).await;
        let summaries = summaries.map_err(|failure| refused(failure.to_string()))?;
        let page = call
            .answer(&summaries, &self.origin)
            .map_err(|refusal| refused(refusal.to_string()))?;

        Ok(vec![page])
    }

    // The whole gallery as one asker or nobody sees it, shaped as the C++ `GET /v1/gallery` entries.
    pub async fn gallery(
        &self,
        connection: &mut PgConnection,
        asker: Option<&AccountId>,
        accounts: &[StoredAccount],
    ) -> Result<Value, CopyError> {
        let key = asker.map_or("anonymous", AccountId::as_str);
        let refused = |cause: String| CopyError::ServiceRefused {
            read: CppRead::Gallery,
            key: key.into(),
            cause,
        };

        let listings = PgListings::new();
        let held =
            listings.find_all(connection).await.map_err(|fault| refused(fault.to_string()))?;
        let count = held.iter().filter(|listing| listing.reach() == Visibility::Public).count();
        let page = listings.find_public_page(connection, 0, count).await;
        let page = page.map_err(|fault| refused(fault.to_string()))?;

        let forked = match asker {
            None => BTreeSet::new(),
            Some(asker) => {
                let forks = PgForks::new().find_by_owner(connection, asker).await;
                let forks = forks.map_err(|fault| refused(fault.to_string()))?;
                forks.iter().map(|fork| fork.source()).collect()
            }
        };
        let asker = Asker::new(asker.cloned(), forked);

        let sources = ServiceReads::gallery_sources(&page, accounts);
        let gallery = Gallery::new(page, count, sources);
        let entries: Vec<Value> =
            gallery.entries(&asker).iter().map(ServiceReads::gallery_entry).collect();

        Ok(json!({"count": gallery.count(), "entries": entries}))
    }

    // The source of each forked listing on the page, where its owner's records still name it.
    pub fn gallery_sources(page: &[Listing], accounts: &[StoredAccount]) -> Vec<Source> {
        let mut sources = Vec::new();
        for listing in page {
            let Some(source) = listing.source() else {
                continue;
            };
            let found = accounts.iter().map(StoredAccount::account).find_map(|account| {
                let tree = account.tree(source)?;
                let meta = account.roadmap(source)?.meta()?;
                Some(Source::new(tree.clone(), meta.clone()))
            });
            sources.extend(found);
        }
        sources
    }

    // One gallery entry as the C++ `GET /v1/gallery` shows it.
    pub fn gallery_entry(entry: &GalleryEntry) -> Value {
        let listing = entry.listing();
        let mut shown = Map::new();
        shown.insert("id".to_owned(), json!(listing.tree().text()));
        shown.insert("title".to_owned(), json!(listing.cover().title()));
        shown.insert("total".to_owned(), json!(listing.cover().counts().total()));
        shown.insert("done".to_owned(), json!(listing.cover().counts().done()));
        shown.insert(
            "updatedAt".to_owned(),
            json!(listing.ranking().updated_at().millis()),
        );
        if let Some(hue) = listing.cover().dominant_kind() {
            shown.insert("dominantKind".to_owned(), json!(Hue::name(hue)));
        }
        shown.insert("forks".to_owned(), json!(listing.ranking().forks()));
        shown.insert("mine".to_owned(), json!(entry.mine()));
        shown.insert("forked".to_owned(), json!(entry.forked()));
        if let Some(title) = entry.source_title() {
            shown.insert("sourceTitle".to_owned(), json!(title));
        }
        Value::Object(shown)
    }
}
