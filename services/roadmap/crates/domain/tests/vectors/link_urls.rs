use std::fs;
use std::path::Path;

use domain::values::Links;
use serde_json::Value;

#[test]
fn a_link_url_is_shown_as_every_case_of_the_shared_file_says() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../packages/api-contract/roadmap-link-urls.json");
    let text = fs::read_to_string(corpus).unwrap();
    let file: Value = serde_json::from_str(&text).unwrap();
    let cases = file["cases"].as_array().unwrap();

    let answered: Vec<(&str, bool)> = cases
        .iter()
        .map(|case| case["url"].as_str().unwrap())
        .map(|url| (url, Links::shown_url(url).is_some()))
        .collect();
    let expected: Vec<(&str, bool)> = cases
        .iter()
        .map(|case| {
            (
                case["url"].as_str().unwrap(),
                case["shown"].as_bool().unwrap(),
            )
        })
        .collect();

    assert_eq!(answered, expected);
}
