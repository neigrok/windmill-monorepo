use std::collections::HashMap;

use url::form_urlencoded::{self, Serializer};

// What a query or a form says by name, as OAuth sends it. A name that is not there says nothing.
pub struct Parameters(HashMap<String, String>);

impl Parameters {
    pub fn new(encoded: &[u8]) -> Self {
        Self(form_urlencoded::parse(encoded).into_owned().collect())
    }

    pub fn text(&self, name: &str) -> &str {
        self.0.get(name).map(String::as_str).unwrap_or_default()
    }

    pub fn encoded(pairs: &[(&str, &str)]) -> String {
        Serializer::new(String::new()).extend_pairs(pairs).finish()
    }
}
