pub mod account;
pub mod addresses;
pub mod batch;
pub mod branches;
pub mod changes;
pub mod coach;
pub mod commands;
pub mod commit;
pub mod deeds;
pub mod errors;
pub mod folders;
pub mod gallery;
pub mod ids;
pub mod intent;
pub mod plans;
mod reachability;
pub mod reads;
pub mod records;
pub mod refresh;
pub mod repositories;
pub mod roadmap;
pub mod rules;
pub mod time;
pub mod typed_address;
pub mod values;
pub mod written_plan;

// The name roadmap goes by: its scopes', its schema's, and that of what it reports.
pub const PRODUCT: &str = "roadmap";
