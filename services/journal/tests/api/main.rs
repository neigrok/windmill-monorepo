#![cfg(test)]
#![cfg(postgres_tests)]

mod internal;
mod logs;
#[allow(dead_code, reason = "the tests of `actions` play more of it")]
#[path = "../../crates/actions/tests/postgres/played_services.rs"]
mod played_services;
mod public;
mod service;
mod support;
