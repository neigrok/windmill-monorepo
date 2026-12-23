use std::sync::Arc;

use actions::list_trees::ListTrees;
use actions::read_activity::ReadActivity;
use actions::read_gallery::ReadGallery;
use actions::read_tree::ReadTree;
use binding::codec::RecordCodec;
use domain::addresses::AppOrigin;
use domain::gallery::GalleryAsk;
use domain::ids::{AccountId, TreeId};
use domain::plans::planned::Caller;
use domain::reads::activity::ActivityAsk;
use domain::reads::reader::Reader;
use mcp::tools::get_tree::GetTree;
use mcp::tools::list_trees::ListTrees as ListTreesTool;
use rest::gallery::GalleryEntryOut;
use rest::tree_activity::ActivityOut;
use serde_json::{Value, json};
use service_mcp::arguments::Arguments;
use sqlx::PgConnection;
use storage::activity::PgActivity;
use storage::forks::PgForks;
use storage::listings::PgListings;
use sync_postgres::store::{PgRead, PgStore};
use sync_server::ports::store::ReadTransaction;

use crate::errors::{CopyError, CppRead};
use crate::verification::cpp_answers::CppAnswers;

// The service's own reads, in the copy's transaction: MCP get_tree and list_trees, and the apps' activity and gallery.
pub struct ServiceReads {
    read_tree: ReadTree<PgStore>,
    list_trees: ListTrees<PgStore>,
    activity: ReadActivity<PgStore, PgActivity>,
    gallery: ReadGallery<PgStore, PgListings, PgForks>,
    origin: AppOrigin,
}

impl ServiceReads {
    pub fn new(store: &Arc<PgStore>, codec: &Arc<RecordCodec>, origin: AppOrigin) -> ServiceReads {
        ServiceReads {
            read_tree: ReadTree::new(Arc::clone(store), Arc::clone(codec)),
            list_trees: ListTrees::new(Arc::clone(store), Arc::clone(codec)),
            activity: ReadActivity::new(Arc::clone(store), Arc::clone(codec), PgActivity::new()),
            gallery: ReadGallery::new(
                Arc::clone(store),
                Arc::clone(codec),
                PgListings::new(),
                PgForks::new(),
            ),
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

    // The tree's activity as its owner reads it, as many events as one C++ page held, shaped as its `events`.
    pub async fn activity(
        &self,
        read: &mut PgRead<&mut PgConnection>,
        owner: &AccountId,
        tree: &str,
    ) -> Result<Value, CopyError> {
        let refused = |cause: String| CopyError::ServiceRefused {
            read: CppRead::Activity,
            key: tree.into(),
            cause,
        };

        let id = TreeId::new(tree).map_err(|error| refused(error.to_string()))?;
        let most = ActivityAsk::MOST.to_string();
        let asked =
            ActivityAsk::new(None, Some(&most)).map_err(|error| refused(error.to_string()))?;
        let reader = Reader::Account(owner.clone());
        let events = self.activity.run_in(read, &reader, id, asked).await;
        let events = events.map_err(|failure| refused(failure.to_string()))?;

        serde_json::to_value(ActivityOut::from(events)).map_err(|error| refused(error.to_string()))
    }

    // The whole gallery as one asker or nobody sees it, walked page after page by `nextCursor` and told as one page.
    pub async fn gallery(
        &self,
        read: &mut PgRead<&mut PgConnection>,
        asker: Option<&AccountId>,
    ) -> Result<Value, CopyError> {
        let key = asker.map_or(CppAnswers::ANONYMOUS, AccountId::as_str);
        let refused = |cause: String| CopyError::ServiceRefused {
            read: CppRead::Gallery,
            key: key.into(),
            cause,
        };
        let reader = asker.map_or(Reader::Anonymous, |asker| Reader::Account(asker.clone()));

        let mut entries = Vec::new();
        let mut cursor = None;
        let mut page = 1;
        loop {
            let asked = GalleryAsk::new(None, cursor.as_deref());
            let asked = asked.map_err(|error| refused(error.to_string()))?;
            let limit = asked.limit().count();
            let gallery = self.gallery.run_in(read, &reader, asked).await;
            let gallery = gallery.map_err(|failure| refused(failure.to_string()))?;

            entries.extend(gallery.entries().into_iter().map(GalleryEntryOut::from));
            let Some(next) = gallery.next_cursor() else {
                let entries = serde_json::to_value(&entries);
                let entries = entries.map_err(|error| refused(error.to_string()))?;
                return Ok(json!({"count": gallery.count(), "entries": entries}));
            };

            // The snapshot's count bounds the walk, so a cursor that does not advance fails here by name and never hangs.
            let count = gallery.count();
            let most = count / limit + 1;
            if page >= most {
                return Err(refused(format!(
                    "page {page} names a next cursor {} past the {most} pages that {count} listings fill at {limit} a page",
                    next.text()
                )));
            }

            cursor = Some(next.text());
            page += 1;
        }
    }
}
