pub mod gallery;
pub mod og_card;
pub mod share;

use std::sync::Arc;
use std::time::Instant;

use actions::read_gallery::ReadGallery;
use actions::read_shared_roadmap::ReadSharedRoadmap;
use axum::Router;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use domain::addresses::AppOrigin;
use storage::forks::PgForks;
use storage::listings::PgListings;
use sync_postgres::store::PgStore;

use crate::errors::{ApiError, Outcome, ShellError};
use crate::public::pages::shell::{PageText, WebRoot};

// The pages served beside the app: a roadmap's share page, the gallery's page and a roadmap's card.
pub fn router(pages: Arc<PageRoutes>) -> Router {
    Router::new()
        .route("/t/{id}", get(share::share))
        .route("/gallery", get(gallery::gallery))
        .route("/og/{card}", get(og_card::og_card))
        .with_state(pages)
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
    // A shell gone out as read, and a failure, are kept nowhere: the next ask may find the page whole.
    pub const UNCACHED: &str = "no-store";

    pub fn operation(self) -> &'static str {
        match self {
            Self::Share => "roadmap.page.share",
            Self::Gallery => "roadmap.page.gallery",
            Self::OgCard => "roadmap.page.og_card",
        }
    }

    // The page its web root made; one gone out as read is kept nowhere and reported, the front door open all the same.
    pub fn html(self, began: Instant, page: Result<PageText, ShellError>) -> Response {
        match page {
            Ok(PageText::Made(text)) => {
                let headers = [
                    (CONTENT_TYPE, "text/html; charset=utf-8"),
                    (CACHE_CONTROL, Self::REVALIDATED),
                ];
                self.answer(began, Ok((headers, text).into_response()))
            }
            Ok(PageText::Fallback { text, fault }) => {
                let headers = [
                    (CONTENT_TYPE, "text/html; charset=utf-8"),
                    (CACHE_CONTROL, Self::UNCACHED),
                ];
                let response = (headers, text).into_response();

                let operation = self.operation();
                let outcome = Outcome::Fault.name();
                let status = response.status().as_u16();
                let micros = began.elapsed().as_micros();
                tracing::error!(operation, outcome, status, micros, error = %fault);

                response
            }
            Err(unread) => self.answer(began, Err(ApiError::from(unread))),
        }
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

        error.log(operation, micros);
        let headers = [
            (CONTENT_TYPE, "text/plain; charset=utf-8"),
            (CACHE_CONTROL, Self::UNCACHED),
        ];
        (error.status(), headers, error.sentence().to_owned()).into_response()
    }
}
