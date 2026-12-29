pub mod gallery;
pub mod og_card;
pub mod share;

use std::sync::Arc;
use std::time::Instant;

use actions::read_gallery::ReadGallery;
use actions::read_shared_roadmap::ReadSharedRoadmap;
use axum::Router;
use axum::http::StatusCode;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, RETRY_AFTER};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use product_roadmap::addresses::AppOrigin;
use service_web::failure::{Outcome, Sender};
use storage::forks::PgForks;
use storage::listings::PgListings;
use sync_postgres::store::PgStore;

use crate::errors::{ApiError, ContentFault};
use crate::product::ROADMAP;
use crate::public::pages::shell::{PageContent, PageText, WebRoot};

// The pages served beside the app: a roadmap's share page, the gallery's page and a roadmap's card.
pub fn router(pages: PageRoutes) -> Router {
    Router::new()
        .route("/t/{id}", get(share::share))
        .route("/gallery", get(gallery::gallery))
        .route("/og/{card}", get(og_card::og_card))
        .with_state(Arc::new(pages))
}

// What the pages are made of: the deployed web, the app's origin they link to, and one read each.
pub struct PageRoutes {
    web_root: WebRoot,
    origin: AppOrigin,
    share: ReadSharedRoadmap<PgStore, PgForks>,
    gallery: ReadGallery<PgStore, PgListings, PgForks>,
}

impl PageRoutes {
    pub fn new(
        web_root: WebRoot,
        origin: AppOrigin,
        share: ReadSharedRoadmap<PgStore, PgForks>,
        gallery: ReadGallery<PgStore, PgListings, PgForks>,
    ) -> Self {
        Self {
            web_root,
            origin,
            share,
            gallery,
        }
    }

    pub fn web_root(&self) -> &WebRoot {
        &self.web_root
    }

    pub fn origin(&self) -> &AppOrigin {
        &self.origin
    }

    pub fn share(&self) -> &ReadSharedRoadmap<PgStore, PgForks> {
        &self.share
    }

    pub fn gallery(&self) -> &ReadGallery<PgStore, PgListings, PgForks> {
        &self.gallery
    }
}

// The pages, each by the name its lines carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Share,
    Gallery,
    OgCard,
}

impl Page {
    // A page names the web's hashed assets, which a deploy deletes, so a cache asks again before it shows one.
    pub const REVALIDATED: &str = "no-cache";
    // The card's redirect names none of them and reads no credential, so any cache keeps it five minutes.
    pub const CACHED: &str = "public, max-age=300";
    // A page gone out without its content, and a failure, are kept nowhere: the next ask may find the page whole.
    pub const UNCACHED: &str = "no-store";
    // A wall that did not load is worth asking for again in a minute.
    pub const RETRY_AFTER: &str = "60";

    pub fn operation(self) -> String {
        let name = match self {
            Self::Share => "share",
            Self::Gallery => "gallery",
            Self::OgCard => "og_card",
        };

        ROADMAP.operation(&format!("page.{name}"))
    }

    // The page its content makes, answered by the page it names: whole revalidated, without its content kept nowhere and reported.
    pub async fn html(began: Instant, web_root: &WebRoot, content: PageContent) -> Response {
        let page = match &content {
            PageContent::Share(_) => Page::Share,
            PageContent::Gallery(_) => Page::Gallery,
        };

        let (text, fault) = match web_root.page(content).await {
            Ok(PageText::Made(text)) => {
                let headers = [
                    (CONTENT_TYPE, "text/html; charset=utf-8"),
                    (CACHE_CONTROL, Self::REVALIDATED),
                ];
                return page.answer(began, Ok((headers, text).into_response()));
            }
            Ok(PageText::Fallback { text, fault }) => (text, fault),
            Err(unmade) => return page.answer(began, Err(ApiError::from(*unmade))),
        };

        let headers = [
            (CONTENT_TYPE, "text/html; charset=utf-8"),
            (CACHE_CONTROL, Self::UNCACHED),
        ];
        let html = (headers, text);

        // A share page is the app's front door and opens all the same; the gallery is no one's, so its wall asks again.
        let response = match fault.failure() {
            None | Some(ContentFault::Share(_)) => html.into_response(),
            Some(ContentFault::Gallery(_)) => {
                let unavailable = StatusCode::SERVICE_UNAVAILABLE;
                (unavailable, [(RETRY_AFTER, Self::RETRY_AFTER)], html).into_response()
            }
        };

        let operation = page.operation();
        let outcome = Outcome::Fault.name();
        let status = response.status().as_u16();
        let micros = began.elapsed().as_micros();
        tracing::error!(operation, outcome, status, micros, error = %fault);

        response
    }

    // The page's answer, logged once with its outcome, status and time; a failure is never kept, and its text says no cause.
    pub fn answer(self, began: Instant, answered: Result<Response, ApiError>) -> Response {
        let operation = self.operation();
        let micros = began.elapsed().as_micros();

        let error = match answered {
            Ok(response) => {
                let status = response.status().as_u16();
                tracing::info!(operation, outcome = "ok", status, micros);
                return response;
            }
            Err(error) => error,
        };

        let failure = error.failure();
        failure.log(&operation, Sender::App, micros);
        let headers = [
            (CONTENT_TYPE, "text/plain; charset=utf-8"),
            (CACHE_CONTROL, Self::UNCACHED),
        ];
        let sentence = failure.sentence(ROADMAP.service(), Sender::App);
        (failure.status(), headers, sentence).into_response()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use actions::errors::{GalleryFailure, ReadFailure};
    use sync_server::errors::{AdapterReport, FaultCause, StoreFault};

    use super::*;

    #[tokio::test]
    async fn a_page_is_kept_only_whole_opens_without_its_content_unless_its_wall_did_not_load_and_fails_only_unread()
     {
        let web = std::env::temp_dir().join(format!("roadmap-page-answers-{}", std::process::id()));
        fs::create_dir_all(&web).unwrap();

        let index = "<head><!-- meta:unfurl:start --><title>Windmill</title><!-- meta:unfurl:end --></head>";
        let gallery =
            "<main><!-- wall:cards:start --><p>No roadmaps yet.</p><!-- wall:cards:end --></main>";
        fs::write(web.join("index.html"), index).unwrap();
        fs::write(web.join("gallery.html"), gallery).unwrap();
        let web_root = WebRoot::new(&web).await.unwrap();

        let outage = || {
            StoreFault::Fault(FaultCause::Adapter(AdapterReport::new(
                "postgres",
                "Big outage",
            )))
        };
        let share_failed = || PageContent::Share(Err(ReadFailure::Store(outage())));
        let wall_failed = || PageContent::Gallery(Err(GalleryFailure::Store(outage())));

        let mut answers = Vec::new();
        let whole = PageContent::Share(Ok(Some("<title>Big plan</title>".to_owned())));
        answers.push(Page::html(Instant::now(), &web_root, whole).await);
        answers.push(Page::html(Instant::now(), &web_root, share_failed()).await);
        answers.push(Page::html(Instant::now(), &web_root, wall_failed()).await);

        fs::write(
            web.join("index.html"),
            index.replace("<!-- meta:unfurl:end -->", ""),
        )
        .unwrap();
        fs::write(
            web.join("gallery.html"),
            gallery.replace("<!-- wall:cards:end -->", ""),
        )
        .unwrap();
        answers.push(Page::html(Instant::now(), &web_root, share_failed()).await);
        answers.push(Page::html(Instant::now(), &web_root, PageContent::Gallery(Ok(None))).await);
        answers.push(Page::html(Instant::now(), &web_root, wall_failed()).await);

        fs::remove_file(web.join("gallery.html")).unwrap();
        answers.push(Page::html(Instant::now(), &web_root, wall_failed()).await);
        fs::remove_dir_all(&web).unwrap();

        let answered: Vec<(u16, String, Option<String>)> = answers
            .iter()
            .map(|response| {
                let headers = response.headers();
                (
                    response.status().as_u16(),
                    headers[CACHE_CONTROL].to_str().unwrap().to_owned(),
                    headers.get(RETRY_AFTER).map(|retry| retry.to_str().unwrap().to_owned()),
                )
            })
            .collect();
        let kept = (200, "no-cache".to_owned(), None);
        let open = || (200, "no-store".to_owned(), None);
        let unavailable = || (503, "no-store".to_owned(), Some("60".to_owned()));
        let failed = (500, "no-store".to_owned(), None);
        assert_eq!(
            answered,
            [
                kept,
                open(),
                unavailable(),
                open(),
                open(),
                unavailable(),
                failed
            ]
        );
    }
}
