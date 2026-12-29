use std::env;

// The tests that need PostgreSQL run where ACCOUNTS_TEST_DATABASE_URL names one, and are listed as ignored elsewhere.
fn main() {
    println!("cargo::rerun-if-changed=../../migrations");
    println!("cargo::rustc-check-cfg=cfg(postgres_tests)");
    println!("cargo::rerun-if-env-changed=ACCOUNTS_TEST_DATABASE_URL");
    if env::var_os("ACCOUNTS_TEST_DATABASE_URL").is_some() {
        println!("cargo::rustc-cfg=postgres_tests");
    }
}
