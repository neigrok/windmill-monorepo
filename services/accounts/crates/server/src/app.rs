use std::sync::Arc;

use actions::action::Workbench;
use domain::sign_in::Reviewer;
use domain::tool_scope::{McpResource, ToolScope};
use service_web::service_name::ServiceName;
use sync_http::head::AddressSource;
use vendors::apple::Apple;
use vendors::google::Google;
use vendors::product_doors::ProductClient;
use vendors::resend::Resend;

use crate::cookies::Cookies;
use crate::limits::SignInLimits;
use crate::owed_calls::OwedCalls;
use crate::page_policy::PagePolicy;

// What the routes share.
pub struct App {
    pub workbench: Workbench,
    pub postman: Arc<Resend>,
    pub doors: Arc<ProductClient>,
    pub owed_calls: OwedCalls,
    pub reviewer: Option<Reviewer>,
    pub apple: Option<Arc<Apple>>,
    // Whether an app's own identity token opens the door too.
    pub serves_apple_tokens: bool,
    pub google: Option<Google>,
    pub pages: PagePolicy,
    pub app_origin: String,
    // Where agents find these routes, and what their tokens are bound to.
    pub api_origin: String,
    pub mcp: Arc<McpResource>,
    pub cookies: Cookies,
    pub limits: SignInLimits,
    pub addresses: AddressSource,
}

impl App {
    pub const NAME: ServiceName = ServiceName::new("accounts");

    pub fn page(&self, path: &str) -> String {
        format!("{}{path}", self.app_origin)
    }

    pub fn foreign_resource(&self) -> String {
        format!("access is granted to {} alone", self.mcp.uri())
    }

    pub fn foreign_scope(&self) -> String {
        format!("a scope names any of {}", ToolScope::every().text())
    }
}
