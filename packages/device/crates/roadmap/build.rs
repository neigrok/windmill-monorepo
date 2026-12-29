use std::error::Error;
use std::path::Path;
use std::{env, fs};

use device_coach::catalog::PhoneCatalog;

// The library carries of the shared catalog only what a phone reads of it.
fn main() -> Result<(), Box<dyn Error>> {
    let shared = "../../../api-contract/roadmap/catalog.json";
    println!("cargo::rerun-if-changed={shared}");

    let catalog = PhoneCatalog::new(&fs::read_to_string(shared)?)?;
    let folder = env::var("OUT_DIR")?;
    fs::write(Path::new(&folder).join("catalog.json"), catalog.text())?;

    Ok(())
}
