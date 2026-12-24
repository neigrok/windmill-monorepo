use sync_core::id::RecordId;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::order_key::{DrawnList, ListMember, OrderKey, StoredList};

use crate::corpus::CorpusFile;
use crate::errors::CorpusError;
use crate::names::EntryName;

pub fn between(file: &CorpusFile) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let mut answers = Vec::new();

    for vector in file.vectors()? {
        let input = vector.input();
        let ends = ["a", "b"].map(|end| match input.get(end) {
            Some(Json::Null) => Some(Ok(None)),
            Some(Json::String(key)) => Some(OrderKey::new(key).map(Some)),
            Some(Json::Bool(_) | Json::Number(_) | Json::Array(_) | Json::Object(_)) | None => None,
        });
        let [Some(lower), Some(upper)] = ends else {
            return Err(file.malformed(vector, "an end is neither a string nor null"));
        };

        let key = match (lower, upper) {
            (Ok(lower), Ok(upper)) => OrderKey::between(lower.as_ref(), upper.as_ref()).ok(),
            (Err(_), _) | (_, Err(_)) => None,
        };
        let answer = match key {
            Some(key) => ObjectBuilder::new().str("key", key.as_str()),
            None => ObjectBuilder::new().bool("error", true),
        };
        answers.push((vector.name().clone(), answer.object()));
    }

    Ok(answers)
}

pub fn drops(file: &CorpusFile) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let mut answers = Vec::new();

    for vector in file.vectors()? {
        let input = vector.input();
        let views = ["stored", "drawn"].map(|view| {
            let members = input.get(view).and_then(Json::as_array)?;
            let members = members.iter().map(|member| {
                let id = RecordId::new(member.get("id")?).ok()?;
                let key = OrderKey::new(member.get("key")?.as_str()?).ok()?;
                Some(ListMember::new(id, key))
            });
            members.collect::<Option<Vec<ListMember>>>()
        });
        let [Some(stored), Some(drawn)] = views else {
            return Err(file.malformed(vector, "a view is not a list of ids with their keys"));
        };
        let stored = StoredList::new(stored);
        let drawn = DrawnList::new(drawn);

        let Some(placed) = input.get("moved").and_then(|id| RecordId::new(id).ok()) else {
            return Err(file.malformed(vector, "moved is not an id"));
        };
        let anchor = match input.get("above") {
            Some(Json::Null) => Some(None),
            Some(id) => RecordId::new(id).ok().map(Some),
            None => None,
        };
        let Some(anchor) = anchor else {
            return Err(file.malformed(vector, "above is neither an id nor null"));
        };

        let Ok(key) = OrderKey::dropped(&stored, &drawn, &placed, anchor.as_ref()) else {
            let refused = ObjectBuilder::new().bool("error", true);
            answers.push((vector.name().clone(), refused.object()));
            continue;
        };

        // Each view's order, once the placed member holds its key there.
        let orders = [stored.members(), drawn.members()].map(|view| {
            let others = view.iter().filter(|member| *member.id() != placed);
            let mut members: Vec<ListMember> = others.cloned().collect();
            members.push(ListMember::new(placed.clone(), key.clone()));
            members.sort();
            Json::Array(members.iter().map(|member| member.id().to_json()).collect())
        });
        let [stored_order, drawn_order] = orders;

        let answer = ObjectBuilder::new()
            .str("key", key.as_str())
            .json("stored", stored_order)
            .json("drawn", drawn_order);
        answers.push((vector.name().clone(), answer.object()));
    }

    Ok(answers)
}
