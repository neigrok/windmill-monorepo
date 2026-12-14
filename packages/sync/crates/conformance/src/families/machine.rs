use std::collections::BTreeMap;

use sync_core::json::{Json, Object};
use sync_server::admission::lifecycle::{ScopeEvent, ScopeLife};

use crate::corpus::CorpusFile;
use crate::errors::CorpusError;
use crate::names::EntryName;

// `machine/scope.json`: §8.3's scope machine, `{to}` for a move it takes, else `{error: true}`.
pub fn scope_moves(file: &CorpusFile) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let mut answers = Vec::new();

    for vector in file.vectors()? {
        let input = vector.input();
        let named = |member: &str| input.get(member).and_then(Json::as_str);

        let from = ScopeLife::ALL.into_iter().find(|life| named("from") == Some(life.name()));
        let Some(from) = from else {
            return Err(file.malformed(vector, "from names no scope life"));
        };
        let event = ScopeEvent::ALL.into_iter().find(|event| named("event") == Some(event.name()));
        let Some(event) = event else {
            return Err(file.malformed(vector, "event names no scope event"));
        };
        let to = match named("to") {
            Some(to) => match ScopeLife::ALL.into_iter().find(|life| life.name() == to) {
                Some(to) => Some(to),
                None => return Err(file.malformed(vector, "to names no scope life")),
            },
            None => None,
        };

        let moved = from.transition(event).filter(|next| to.is_none_or(|to| to == *next));
        let answer = match moved {
            Some(next) => (Box::from("to"), Json::String(next.name().into())),
            None => (Box::from("error"), Json::Bool(true)),
        };
        let answer = Json::Object(Object::new(BTreeMap::from([answer])));
        answers.push((vector.name().clone(), answer));
    }

    Ok(answers)
}
