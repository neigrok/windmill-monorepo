use std::sync::Arc;
use std::time::Instant;

use axum::extract::State;
use axum::response::Response;
use product_roadmap::gallery::GalleryAsk;
use product_roadmap::reads::reader::Reader;

use crate::public::pages::routes::{Page, PageRoutes};
use crate::public::pages::shell::PageContent;
use crate::public::pages::wall_cards::WallCards;

// `GET /gallery`: the web's gallery page with the first page of public listings as its wall, as anyone sees it, or word that it did not load.
pub async fn gallery(State(pages): State<Arc<PageRoutes>>) -> Response {
    let began = Instant::now();

    let cards = pages
        .gallery()
        .run(&Reader::Anonymous, GalleryAsk::first_page())
        .await
        .map(|gallery| WallCards::new(&gallery, pages.origin()).markup());

    Page::html(began, pages.web_root(), PageContent::Gallery(cards)).await
}
