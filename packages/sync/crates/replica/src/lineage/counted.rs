use sync_core::json::Json;

// The names a question of an account change counts its work by, in the order it counts them, which an answer to it pins: an entry by its local id, a refused save by the id of its notice. Work that came or went since is other work.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counted(Vec<Box<str>>);

impl Counted {
    pub fn new(names: Vec<Box<str>>) -> Self {
        Self(names)
    }

    // The list of texts a question was answered as, which its answer hands back.
    pub fn decode(names: &Json) -> Option<Self> {
        let names = names.as_array()?.iter().map(|name| name.as_str().map(Box::from));
        names.collect::<Option<Vec<Box<str>>>>().map(Self::new)
    }

    pub fn names(&self) -> &[Box<str>] {
        &self.0
    }

    // Whether an answer that pinned some work is given to this. One that pinned none is given to the question as it stands.
    pub fn is_pinned_by(&self, pinned: Option<&Self>) -> bool {
        pinned.is_none_or(|pinned| pinned == self)
    }

    pub fn to_json(&self) -> Json {
        Json::Array(self.0.iter().map(|name| Json::String(name.clone())).collect())
    }
}
