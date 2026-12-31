pub mod account;
pub mod account_doors;
pub mod ai_answers;
pub mod ai_call;
pub mod ai_passes;
pub mod apple_walk;
mod blocked_people;
pub mod coach_pictures;
pub mod coach_turn;
pub mod device;
pub mod door_call;
pub mod echoes;
pub mod events;
pub mod graph;
pub mod gym;
pub mod gym_coach;
pub mod gym_proposals;
pub mod history;
pub mod journal;
pub mod not_taken;
pub mod notes;
pub mod plan;
#[cfg(feature = "probe")]
pub mod probe;
#[cfg(feature = "probe")]
pub mod probe_coach;
pub mod roadmap;
mod roadmap_activity;
pub mod roadmap_coach;
pub mod roadmap_details;
mod roadmap_folders;
mod roadmap_openable;
pub mod roadmap_proposals;
mod roadmap_report;
mod roadmap_set_aside;
mod roadmap_shared;
mod roadmap_sharing;
mod roadmap_step;
pub mod shell;
pub mod store_on_phone;
pub mod sync;
pub mod talk;
#[cfg(test)]
mod testing;
pub mod turn;
pub mod workout;
pub mod workout_link;

uniffi::setup_scaffolding!();
