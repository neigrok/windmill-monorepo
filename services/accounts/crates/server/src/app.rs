use std::sync::Arc;

use actions::action::Workbench;
use domain::sign_in::Reviewer;
use service_web::service_name::ServiceName;
use sync_http::head::AddressSource;
use vendors::apple::Apple;
use vendors::google::Google;
use vendors::resend::Resend;

use crate::cookies::Cookies;
use crate::limits::SignInLimits;
use crate::page_policy::PagePolicy;

// What the routes share.
pub struct App {
    pub workbench: Workbench,
    pub postman: Arc<Resend>,
    pub reviewer: Option<Reviewer>,
    pub apple: Option<Apple>,
    // Whether an app's own identity token opens the door too.
    pub serves_apple_tokens: bool,
    pub google: Option<Google>,
    pub pages: PagePolicy,
    pub app_origin: String,
    pub cookies: Cookies,
    pub limits: SignInLimits,
    pub addresses: AddressSource,
}

impl App {
    pub const NAME: ServiceName = ServiceName::new("accounts");

    pub fn page(&self, path: &str) -> String {
        format!("{}{path}", self.app_origin)
    }
}
