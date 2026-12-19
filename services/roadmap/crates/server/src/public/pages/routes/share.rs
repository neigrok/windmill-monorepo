use std::sync::Arc;
use std::time::Instant;

use actions::errors::ReadFailure;
use axum::extract::{Path, State};
use axum::response::Response;
use domain::ids::TreeId;

use crate::errors::ApiError;
use crate::public::pages::routes::{Page, PageRoutes};
use crate::public::pages::share_meta::ShareMeta;
use crate::public::pages::shell::ShellFile;

// `GET /t/{id}`: the web's shell with the roadmap's share meta, or the shell as it is where no one with the link reads one.
pub async fn share(State(pages): State<Arc<PageRoutes>>, Path(id): Path<String>) -> Response {
    let began = Instant::now();

    let answered: Result<Response, ApiError> = async {
        let shell = pages.web_root().shell(ShellFile::Index).await?;
        let Ok(tree) = TreeId::new(&id) else {
            return Ok(Page::html(shell.text().to_owned()));
        };

        let page = match pages.share().run(tree).await {
            Ok(shared) => shell.spliced(&ShareMeta::new(&shared, pages.origin()).markup()),
            Err(ReadFailure::NoSuchTree(_)) => shell.text().to_owned(),
            Err(failure) => return Err(ApiError::from(failure)),
        };

        Ok(Page::html(page))
    }
    .await;

    Page::Share.answer(began, answered)
}
