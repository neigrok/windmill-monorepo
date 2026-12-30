use axum::extract::FromRequestParts;
use axum::http::HeaderMap;
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use domain::owed::ProductService;
use service_web::secret::Secret;

use crate::internal::errors::InternalError;
use crate::internal::routes::InternalApp;

// The product services that may ask here, each by a secret of its own.
pub struct Askers(Vec<(ProductService, Secret)>);

impl Askers {
    pub fn new(secrets: Vec<(ProductService, Secret)>) -> Self {
        Self(secrets)
    }

    // Every secret is compared, so the time taken says nothing of whose it is.
    pub fn named(&self, headers: &HeaderMap) -> Option<ProductService> {
        let mut lines = headers.get_all(AUTHORIZATION).iter();
        let (Some(line), None) = (lines.next(), lines.next()) else {
            return None;
        };
        let presented = line.to_str().ok()?.strip_prefix("Bearer ")?;

        let admitted = self.0.iter().filter(|(_, secret)| secret.admits(presented));
        admitted.map(|(service, _)| *service).fold(None, |_, service| Some(service))
    }
}

// The service that asks. A door that takes it opens to no one else.
pub struct Asker(pub ProductService);

impl FromRequestParts<InternalApp> for Asker {
    type Rejection = InternalError;

    async fn from_request_parts(
        parts: &mut Parts,
        app: &InternalApp,
    ) -> Result<Self, InternalError> {
        app.askers.named(&parts.headers).map(Self).ok_or(InternalError::NoSecret)
    }
}
