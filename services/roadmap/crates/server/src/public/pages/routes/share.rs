use std::sync::Arc;
use std::time::Instant;

use actions::errors::ReadFailure;
use axum::extract::{Path, State};
use axum::response::Response;
use product_roadmap::ids::TreeId;

use crate::public::pages::routes::{Page, PageRoutes};
use crate::public::pages::share_meta::ShareMeta;
use crate::public::pages::shell::PageContent;

// `GET /t/{id}`: the web's shell with the roadmap's share meta, or the shell as it is where no one with the link reads one.
pub async fn share(State(pages): State<Arc<PageRoutes>>, Path(id): Path<String>) -> Response {
    let began = Instant::now();

    let meta: Result<Option<String>, ReadFailure> = async {
        let Ok(tree) = TreeId::new(&id) else {
            return Ok(None);
        };

        match pages.share().run(tree).await {
            Ok(shared) => Ok(Some(ShareMeta::new(&shared, pages.origin()).markup())),
            Err(ReadFailure::NoSuchTree(_)) => Ok(None),
            Err(failure) => Err(failure),
        }
    }
    .await;

    Page::html(began, pages.web_root(), PageContent::Share(meta)).await
}
