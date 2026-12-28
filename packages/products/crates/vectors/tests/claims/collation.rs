use std::fs;
use std::path::Path;

use product_gym::collation::CollationKey;
use serde_json::Value;

#[test]
fn names_stand_in_the_order_every_client_lists_them_in() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../api-contract/gym/rules/collation.json");
    let cases: Vec<Value> = serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap();

    for case in &cases {
        let mut names = case["input"]["names"].as_array().unwrap().clone();
        names.sort_by_key(|name| CollationKey::new(name.as_str().unwrap()));

        assert_eq!(
            Value::Array(names),
            case["expect"]["result"]["order"],
            "{}",
            case["name"]
        );
    }
    assert_eq!(cases.len(), 19);
}
