use std::sync::Arc;
use std::time::Instant;

use axum::extract::State;
use axum::response::Response;
use domain::gallery::GalleryAsk;
use domain::reads::reader::Reader;

use crate::errors::ApiError;
use crate::public::pages::routes::{Page, PageRoutes};
use crate::public::pages::shell::ShellFile;
use crate::public::pages::wall_cards::WallCards;

// `GET /gallery`: the web's gallery page with the first page of public listings as its wall, as anyone sees it.
pub async fn gallery(State(pages): State<Arc<PageRoutes>>) -> Response {
    let began = Instant::now();

    let answered: Result<Response, ApiError> = async {
        let shell = pages.web_root().shell(ShellFile::Gallery).await?;
        let gallery = pages.gallery().run(&Reader::Anonymous, GalleryAsk::first_page()).await?;

        let page = match WallCards::new(&gallery, pages.origin()).markup() {
            None => shell.text().to_owned(),
            Some(cards) => shell.spliced(&cards),
        };

        Ok(Page::html(page))
    }
    .await;

    Page::Gallery.answer(began, answered)
}
