#![cfg(test)]

mod corpus;
mod differential;
#[cfg(postgres_tests)]
mod echo_pages;
#[cfg(postgres_tests)]
mod echo_tables;
#[cfg(postgres_tests)]
mod forgetting;
#[cfg(postgres_tests)]
mod locks;
mod memory_tables;
#[cfg(postgres_tests)]
mod postgres;
mod section;
mod support;
#[cfg(postgres_tests)]
mod worker;
