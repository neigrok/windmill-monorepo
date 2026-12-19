use std::sync::Arc;
use std::time::Instant;

use axum::extract::State;
use axum::response::Response;
use domain::gallery::GalleryAsk;
use domain::reads::reader::Reader;

use crate::errors::ContentFault;
use crate::public::pages::routes::{Page, PageRoutes};
use crate::public::pages::shell::ShellFile;
use crate::public::pages::wall_cards::WallCards;

// `GET /gallery`: the web's gallery page with the first page of public listings as its wall, as anyone sees it, or word that it did not load.
pub async fn gallery(State(pages): State<Arc<PageRoutes>>) -> Response {
    let began = Instant::now();

    let cards = match pages.gallery().run(&Reader::Anonymous, GalleryAsk::first_page()).await {
        Ok(gallery) => Ok(WallCards::new(&gallery, pages.origin()).markup()),
        Err(failure) => Err(ContentFault::Gallery(failure)),
    };
    let page = pages.web_root().page(ShellFile::Gallery, cards).await;

    Page::Gallery.html(began, page)
}
