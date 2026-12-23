fn main() {
    // PostgreSQL tests run where SERVICE_TEST_DATABASE_URL names a server, elsewhere ignored.
    println!("cargo::rerun-if-env-changed=SERVICE_TEST_DATABASE_URL");
    println!("cargo::rustc-check-cfg=cfg(postgres_tests)");
    if std::env::var_os("SERVICE_TEST_DATABASE_URL").is_some() {
        println!("cargo::rustc-cfg=postgres_tests");
    }
}
