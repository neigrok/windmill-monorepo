use std::env;
use std::path::Path;

use device_kit::store::DataPlace;
use serde_json::{Value, json};
use sync_core::declarations::registry::Registry;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_replica::queries::device::DeviceQuery;
use sync_replica::replica::Replica;
use sync_replica_sqlite::file::StoreFile;

// What the stores of a phone hold, for a drive that compares them with the services: stored_records <folder>, where `stores` lies as it was copied off the phone. By the name of each product it says whose the store is, the text of every living record as the service gave it, and what was written here and is not sent, or was refused and is still to be told. A store that is not there or that this build cannot read whole ends it with that store's name, since nothing read is not the same as nothing there.
fn main() -> Result<(), String> {
    let folder = env::args().nth(1).ok_or("which folder? stored_records <folder>")?;
    let place = DataPlace::new(Path::new(&folder), Path::new(&folder));
    let products = [
        (
            "gym",
            include_str!("../../../../api-contract/gym/sync/gym.registry.json"),
        ),
        (
            "journal",
            include_str!("../../../../api-contract/journal/sync/journal.registry.json"),
        ),
        (
            "roadmap",
            include_str!("../../../../api-contract/roadmap/sync/roadmap.registry.json"),
        ),
    ];

    let mut stores = json!({});
    for (product, registry) in products {
        let read = read_store(&place.store(product), registry);
        stores[product] = read.map_err(|why| format!("the store of {product}: {why}"))?;
    }

    println!("{stores}");
    Ok(())
}

// The file is opened for reading alone, so whoever looks changes nothing of what they look at.
fn read_store(path: &Path, registry: &str) -> Result<Value, String> {
    let registry = Json::parse(registry.as_bytes()).map_err(|error| error.to_string())?;
    let registry = Registry::load(&registry).map_err(|error| error.to_string())?;
    let replica = Replica::new(registry);

    let reader = StoreFile::new(path).open_reader();
    let mut reader = reader.map_err(|error| error.to_string())?;
    let device = reader.read(&replica, &DeviceQuery::Decoded);
    let device = device.map_err(|error| error.to_string())?;
    let unread = device.unread_tables();
    if !unread.is_empty() {
        return Err(format!("this build cannot read {}", unread.join(", ")));
    }

    let device = Json::parse(device.canonical().as_str().as_bytes());
    let device = device.map_err(|error| error.to_string())?;
    let replicas = device.get("replicas").and_then(Json::as_array).unwrap_or_default();
    let text = |row: &Json| Canonical::new(row).as_str().to_owned();

    // The records are the ones that whoever has the store now is shown.
    let name = |replica: &Json| replica.get("meta")?.get("replica").cloned();
    let active = replicas.iter().find(|replica| name(replica).as_ref() == device.get("active"));
    let account = active.and_then(|active| active.get("meta")?.get("account")?.as_str());
    let confirmed = active.and_then(|active| active.get("confirmed")?.as_object());
    let scopes = confirmed.map(|scopes| scopes.members()).unwrap_or_default();
    let rows = scopes.iter().filter_map(|(_, rows)| rows.as_array()).flatten();
    let living = rows.filter(|row| {
        let life = row.get("life").and_then(Json::as_array).and_then(<[Json]>::first);
        life.is_none_or(|life| life.as_str() == Some("alive"))
    });
    let records: Vec<String> = living.map(text).collect();

    // What is unsent counts whoever wrote it: a person who signed out and kept their work has a replica beside the active one.
    let of_all = |table: &str| -> Vec<String> {
        let rows = replicas.iter().filter_map(|replica| replica.get(table)?.as_array());
        rows.flatten().map(text).collect()
    };

    Ok(json!({
        "account": account,
        "records": records,
        "unsent": of_all("outbox"),
        "notices": of_all("notices"),
    }))
}
