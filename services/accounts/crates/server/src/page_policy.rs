use axum::http::header::{CONTENT_TYPE, COOKIE, ORIGIN};
use axum::http::{HeaderMap, StatusCode};
use service_web::cors::{AllowedOrigins, Cors, Exposure};

use crate::errors::ApiError;

// Which pages may change a door. A browser sends its cookies for any page, so a request with cookies names one of ours.
pub struct PagePolicy {
    pages: Cors,
}

impl PagePolicy {
    pub fn new(origins: AllowedOrigins) -> Self {
        Self {
            pages: Cors::new(origins),
        }
    }

    // An app sends neither an origin nor a cookie, and is let by.
    pub fn check(&self, headers: &HeaderMap) -> Result<(), ApiError> {
        let is_named = headers.contains_key(ORIGIN);
        let has_cookies = headers.contains_key(COOKIE);
        let is_listed = match self.pages.exposure(headers) {
            Exposure::Listed(_) => true,
            Exposure::Unlisted => false,
        };
        if (is_named || has_cookies) && !is_listed {
            return Err(ApiError::refused(
                StatusCode::FORBIDDEN,
                "untrusted-origin",
                "untrusted origin",
            ));
        }

        Ok(())
    }

    // JSON, which no plain form of another site can send.
    pub fn check_json(&self, headers: &HeaderMap) -> Result<(), ApiError> {
        self.check(headers)?;

        let named = headers.get(CONTENT_TYPE).and_then(|named| named.to_str().ok());
        let essence = named.and_then(|named| named.split(';').next()).unwrap_or_default();
        if !essence.trim().eq_ignore_ascii_case("application/json") {
            return Err(ApiError::refused(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "unsupported-media-type",
                "application/json required",
            ));
        }
        Ok(())
    }
}
