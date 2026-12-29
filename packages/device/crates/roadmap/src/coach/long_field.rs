use std::collections::VecDeque;

use sync_core::jcs::Canonical;
use sync_core::json::Json;

use crate::coach::pages::Members;

// What a long field is cut into: the characters of a text, or the elements of a list, each with its bytes as every device writes it.
enum Pieces {
    Text(VecDeque<(char, usize)>),
    List(VecDeque<(Json, usize)>),
}

// What is still to be sent of a field that may be longer than a page.
pub struct LongField {
    name: &'static str,
    pieces: Pieces,
    // The bytes of all the pieces that are left.
    left: usize,
}

impl LongField {
    const NAMES: [&'static str; 6] = [
        "description",
        "frontier",
        "links",
        "prerequisites",
        "subtasks",
        "text",
    ];

    pub fn all(object: &Members) -> Vec<LongField> {
        let fields = LongField::NAMES.iter();
        let fields = fields.filter_map(|name| LongField::new(name, object.get(name)?));

        fields.collect()
    }

    // None of a field that is neither a text nor a list.
    pub fn new(name: &'static str, value: &Json) -> Option<LongField> {
        let bytes = |value: &Json| Canonical::new(value).as_str().len();
        let (pieces, left) = match value {
            Json::String(text) => {
                let quotes = bytes(&Json::String("".into()));
                let written = |piece: char| bytes(&Json::String(piece.to_string().into()));
                let pieces = text.chars().map(|piece| (piece, written(piece) - quotes));
                (Pieces::Text(pieces.collect()), bytes(value) - quotes)
            }
            Json::Array(elements) => {
                let pieces = elements.iter().map(|piece| (piece.clone(), bytes(piece)));
                let pieces: VecDeque<(Json, usize)> = pieces.collect();
                let left = pieces.iter().map(|(_, bytes)| bytes).sum();
                (Pieces::List(pieces), left)
            }
            Json::Null | Json::Bool(_) | Json::Number(_) | Json::Object(_) => return None,
        };

        Some(LongField { name, pieces, left })
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    pub fn is_sent(&self) -> bool {
        match &self.pieces {
            Pieces::Text(characters) => characters.is_empty(),
            Pieces::List(elements) => elements.is_empty(),
        }
    }

    // The field as it stands where nothing of it is carried.
    pub fn empty(&self) -> Json {
        match self.pieces {
            Pieces::Text(_) => Json::String("".into()),
            Pieces::List(_) => Json::Array(Box::default()),
        }
    }

    // How much longer the field is with all that is left than without any of it: a list has a comma between two.
    pub fn bytes(&self) -> usize {
        match &self.pieces {
            Pieces::Text(_) => self.left,
            Pieces::List(elements) => self.left + elements.len().saturating_sub(1),
        }
    }

    // Takes from the front as many whole pieces as so many bytes hold, and tells how many bytes they took.
    pub fn take(&mut self, room: usize) -> (Json, usize) {
        let mut used = 0;
        match &mut self.pieces {
            Pieces::Text(characters) => {
                let mut taken = String::new();
                while let Some((piece, bytes)) =
                    characters.pop_front_if(|(_, bytes)| used + *bytes <= room)
                {
                    taken.push(piece);
                    used += bytes;
                    self.left -= bytes;
                }
                (Json::String(taken.into()), used)
            }
            Pieces::List(elements) => {
                let mut taken = Vec::new();
                loop {
                    let comma = usize::from(!taken.is_empty());
                    let fits = |(_, bytes): &mut (Json, usize)| used + comma + *bytes <= room;
                    let Some((piece, bytes)) = elements.pop_front_if(fits) else {
                        return (Json::Array(taken.into()), used);
                    };
                    taken.push(piece);
                    used += comma + bytes;
                    self.left -= bytes;
                }
            }
        }
    }
}
