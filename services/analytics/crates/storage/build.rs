fn main() {
    // `sqlx::migrate!` reads migrations/ when it compiles, and the compiler watches only the files it saw.
    println!("cargo::rerun-if-changed=migrations");
}
