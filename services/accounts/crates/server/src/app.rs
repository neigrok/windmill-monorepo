use std::sync::Arc;

use actions::action::Workbench;
use domain::account::Owners;
use domain::membership::PaidLine;
use domain::sign_in::Reviewer;
use domain::tool_scope::{McpResource, ToolScope};
use service_web::service_name::ServiceName;
use sync_http::head::AddressSource;
use vendors::apple::Apple;
use vendors::google::Google;
use vendors::product_doors::ProductClient;
use vendors::resend::Resend;
use vendors::restore_keys::RestoreKeys;

use crate::ai_access::AiAccess;
use crate::cookies::Cookies;
use crate::event_teller::EventTeller;
use crate::limits::DoorLimits;
use crate::owed_calls::OwedCalls;
use crate::page_policy::PagePolicy;
use crate::windmill_one::WindmillOne;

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
    // None where no phone takes a session along to the next.
    pub restore_keys: Option<Arc<RestoreKeys>>,
    pub pages: PagePolicy,
    pub app_origin: String,
    // Where agents find these routes, and what their tokens are bound to.
    pub api_origin: String,
    pub mcp: Arc<McpResource>,
    pub cookies: Cookies,
    pub limits: DoorLimits,
    pub addresses: AddressSource,
    pub owners: Arc<Owners>,
    pub ai: Arc<AiAccess>,
    // None where no product analytics are told.
    pub event_teller: Option<Arc<EventTeller>>,
    pub paid_line: PaidLine,
    // None where no ledger of subscriptions is followed.
    pub windmill_one: Option<Arc<WindmillOne>>,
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
