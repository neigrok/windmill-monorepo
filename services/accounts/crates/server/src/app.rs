use std::sync::Arc;

use actions::action::Workbench;
use domain::sign_in::Reviewer;
use service_web::service_name::ServiceName;
use sync_http::head::AddressSource;
use vendors::resend::Resend;

use crate::cookies::SessionCookies;
use crate::limits::SignInLimits;

// What the routes share.
pub struct App {
    pub workbench: Workbench,
    pub postman: Arc<Resend>,
    pub reviewer: Option<Reviewer>,
    pub cookies: SessionCookies,
    pub limits: SignInLimits,
    pub addresses: AddressSource,
}

impl App {
    pub const NAME: ServiceName = ServiceName::new("accounts");
}
