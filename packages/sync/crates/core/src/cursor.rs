use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;

use crate::errors::CursorError;
use crate::id::RecordId;
use crate::jcs::ObjectWriter;
use crate::json::Json;
use crate::seq::Seq;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorMode {
    Boot { as_of: Seq },
    Live,
}

impl CursorMode {
    // The mode `m`, with the asOf `a` that a boot cursor carries and a live one does not.
    pub fn decode(mode: &Json, as_of: Option<&Json>) -> Result<Self, CursorError> {
        match (mode.as_str(), as_of) {
            (Some("live"), None) => Ok(Self::Live),
            (Some("live"), Some(_)) => Err(CursorError::LiveWithAsOf),
            (Some("boot"), None) => Err(CursorError::BootWithoutAsOf),
            (Some("boot"), Some(as_of)) => {
                let Some(seq) = Seq::parse(as_of) else {
                    let found = as_of.clone();
                    return Err(CursorError::NotASeq { member: "a", found });
                };
                Ok(Self::Boot { as_of: seq })
            }
            (Some(_) | None, _) => Err(CursorError::NotAMode(mode.clone())),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Boot { .. } => "boot",
            Self::Live => "live",
        }
    }
}

// The `[type, id]` of the last row a page sent, its id any record id: nested where a tuple key names a keyed type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CursorKey {
    type_name: Box<str>,
    id: RecordId,
}

impl CursorKey {
    pub fn new(type_name: &str, id: RecordId) -> Self {
        Self {
            type_name: type_name.into(),
            id,
        }
    }

    pub fn decode(key: &Json) -> Result<Self, CursorError> {
        let Some([type_name, id]) = key.as_array() else {
            return Err(CursorError::NotAKeyPair(key.clone()));
        };
        let Some(type_name) = type_name.as_str() else {
            return Err(CursorError::NotAKeyType(type_name.clone()));
        };

        let Ok(record_id) = RecordId::new(id) else {
            return Err(CursorError::NotAKeyId(id.clone()));
        };

        Ok(Self::new(type_name, record_id))
    }

    pub fn type_name(&self) -> &str {
        &self.type_name
    }

    pub fn id(&self) -> &RecordId {
        &self.id
    }
}

// The unpadded base64url of jcs({e, m, s, k?, a?}).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cursor {
    epoch: Box<str>,
    mode: CursorMode,
    seq: Seq,
    key: Option<CursorKey>,
}

impl Cursor {
    const MEMBERS: [&str; 5] = ["a", "e", "k", "m", "s"];

    pub fn new(
        epoch: &str,
        mode: CursorMode,
        seq: Seq,
        key: Option<CursorKey>,
    ) -> Result<Self, CursorError> {
        match mode {
            CursorMode::Boot { as_of } if as_of < seq => {
                return Err(CursorError::AsOfBelowSeq {
                    as_of: as_of.get(),
                    seq: seq.get(),
                });
            }
            CursorMode::Boot { .. } | CursorMode::Live => {}
        }

        Ok(Self {
            epoch: epoch.into(),
            mode,
            seq,
            key,
        })
    }

    // A live cursor, which has no asOf to fall below its seq.
    pub fn live(epoch: &str, seq: Seq, key: Option<CursorKey>) -> Self {
        Self {
            epoch: epoch.into(),
            mode: CursorMode::Live,
            seq,
            key,
        }
    }

    pub fn decode(text: &str) -> Result<Self, CursorError> {
        let bytes = URL_SAFE_NO_PAD.decode(text).map_err(CursorError::NotBase64Url)?;
        let value = Json::parse(&bytes).map_err(CursorError::NotJson)?;
        let Some(members) = value.as_object() else {
            return Err(CursorError::NotAnObject(value.kind()));
        };

        let unknown = members.members().iter().find(|(name, _)| !Self::MEMBERS.contains(&&**name));
        if let Some((name, _)) = unknown {
            return Err(CursorError::UnknownMember(name.clone()));
        }

        let member = |name: &'static str| members.get(name).ok_or(CursorError::MissingMember(name));

        let epoch = member("e")?;
        let Some(epoch) = epoch.as_str() else {
            return Err(CursorError::NotAnEpoch(epoch.clone()));
        };

        let seq = member("s")?;
        let Some(seq) = Seq::parse(seq) else {
            let found = seq.clone();
            return Err(CursorError::NotASeq { member: "s", found });
        };

        let mode = CursorMode::decode(member("m")?, members.get("a"))?;
        let key = members.get("k").map(CursorKey::decode).transpose()?;
        let cursor = Self::new(epoch, mode, seq, key)?;

        let encoded = cursor.encode();
        if encoded != text {
            let at = encoded
                .bytes()
                .zip(text.bytes())
                .take_while(|(ours, theirs)| ours == theirs)
                .count();
            return Err(CursorError::NotCanonical { at });
        }

        Ok(cursor)
    }

    pub fn epoch(&self) -> &str {
        &self.epoch
    }

    pub fn mode(&self) -> CursorMode {
        self.mode
    }

    pub fn seq(&self) -> Seq {
        self.seq
    }

    pub fn key(&self) -> Option<&CursorKey> {
        self.key.as_ref()
    }

    // The members in jcs order: a, e, k, m, s.
    pub fn encode(&self) -> String {
        let mut cursor = ObjectWriter::new();
        match self.mode {
            CursorMode::Boot { as_of } => cursor.count("a", as_of.get()),
            CursorMode::Live => {}
        }

        cursor.str("e", &self.epoch);

        if let Some(key) = &self.key {
            let mut pair = cursor.array("k");
            pair.str(&key.type_name);
            pair.canonical(key.id.canonical());
        }

        cursor.str("m", self.mode.name());
        cursor.count("s", self.seq.get());
        let canonical = cursor.finish();

        URL_SAFE_NO_PAD.encode(canonical.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cursor_encodes_as_the_reference_does_and_decodes_to_itself() {
        let card = Json::String("card0001".into());
        let link = Json::parse(br#"["learn-rust","ship-it"]"#).unwrap();
        let nested = Json::parse(br#"[["learn-rust","ship-it"],"today"]"#).unwrap();
        let boot = Cursor::new(
            "Epoch one",
            CursorMode::Boot {
                as_of: Seq::new(20).unwrap(),
            },
            Seq::new(10).unwrap(),
            Some(CursorKey::new("card", RecordId::new(&card).unwrap())),
        )
        .unwrap();
        let live = Cursor::new(
            "Epoch one",
            CursorMode::Live,
            Seq::new(30).unwrap(),
            Some(CursorKey::new("link", RecordId::new(&link).unwrap())),
        )
        .unwrap();
        let review = Cursor::new(
            "Epoch one",
            CursorMode::Live,
            Seq::new(40).unwrap(),
            Some(CursorKey::new("review", RecordId::new(&nested).unwrap())),
        )
        .unwrap();
        let bare = Cursor::new("é", CursorMode::Live, Seq::ZERO, None).unwrap();
        let caught_up = Cursor::new(
            "Epoch one",
            CursorMode::Boot {
                as_of: Seq::new(10).unwrap(),
            },
            Seq::new(10).unwrap(),
            None,
        )
        .unwrap();

        let encoded = [
            boot.encode(),
            live.encode(),
            review.encode(),
            bare.encode(),
            caught_up.encode(),
        ];
        let decoded = encoded.clone().map(|text| Cursor::decode(&text).unwrap());

        assert_eq!(
            encoded,
            [
                "eyJhIjoyMCwiZSI6IkVwb2NoIG9uZSIsImsiOlsiY2FyZCIsImNhcmQwMDAxIl0sIm0iOiJib290IiwicyI6MTB9",
                "eyJlIjoiRXBvY2ggb25lIiwiayI6WyJsaW5rIixbImxlYXJuLXJ1c3QiLCJzaGlwLWl0Il1dLCJtIjoibGl2ZSIsInMiOjMwfQ",
                "eyJlIjoiRXBvY2ggb25lIiwiayI6WyJyZXZpZXciLFtbImxlYXJuLXJ1c3QiLCJzaGlwLWl0Il0sInRvZGF5Il1dLCJtIjoibGl2ZSIsInMiOjQwfQ",
                "eyJlIjoiw6kiLCJtIjoibGl2ZSIsInMiOjB9",
                "eyJhIjoxMCwiZSI6IkVwb2NoIG9uZSIsIm0iOiJib290IiwicyI6MTB9",
            ]
        );
        assert_eq!(decoded, [boot, live, review, bare, caught_up]);
    }

    #[test]
    fn a_cursor_text_that_is_not_one_cursor_in_its_one_encoding_is_undecodable() {
        let texts = [
            "eyJlIjoiw6kiLCJtIjoibGl2ZSIsInMiOjB9==".to_string(),
            URL_SAFE_NO_PAD.encode(r#"{"e":"x","m":"live","s":0} "#),
            URL_SAFE_NO_PAD.encode(r#"{"m":"live","e":"x","s":0}"#),
            URL_SAFE_NO_PAD.encode(r#"{"e":"x","m":"live","s":0,"z":1}"#),
            URL_SAFE_NO_PAD.encode(r#"{"e":"x","m":"rewind","s":0}"#),
            URL_SAFE_NO_PAD.encode(r#"{"a":1,"e":"x","m":"live","s":0}"#),
            URL_SAFE_NO_PAD.encode(r#"{"e":"x","m":"boot","s":0}"#),
            URL_SAFE_NO_PAD.encode(r#"{"a":5,"e":"x","m":"boot","s":6}"#),
            URL_SAFE_NO_PAD.encode(r#"{"e":"x","m":"live","s":1.5}"#),
            URL_SAFE_NO_PAD.encode(r#"{"e":"x","k":"card","m":"live","s":0}"#),
            URL_SAFE_NO_PAD.encode(r#"{"e":"x","k":[7,"card0001"],"m":"live","s":0}"#),
            URL_SAFE_NO_PAD
                .encode(r#"{"e":"x","k":["link",[["learn-rust"],[]]],"m":"live","s":0}"#),
            URL_SAFE_NO_PAD.encode(r#"{"e":"x","k":["card","\ud800"],"m":"live","s":0}"#),
            URL_SAFE_NO_PAD.encode(r#"{"e":"x","e":"x","m":"live","s":0}"#),
            URL_SAFE_NO_PAD.encode(r#"{"e":"x","m":"live","s":1e1}"#),
        ];

        let refusals: Vec<String> =
            texts.iter().map(|text| Cursor::decode(text).unwrap_err().to_string()).collect();

        assert_eq!(
            refusals,
            [
                "not unpadded base64url: Invalid symbol 61, offset 36.",
                "not canonical: the cursor re-encodes differently from byte 35",
                "not canonical: the cursor re-encodes differently from byte 3",
                r#""z" is no member of a cursor"#,
                r#"the mode "rewind" is neither boot nor live"#,
                "a live cursor carries no asOf",
                "a boot cursor carries its asOf",
                "the asOf 5 is below the seq 6",
                "s: 1.5 is not a seq from 0 to 2^53 - 1",
                r#"the key "card" is not [type, id]"#,
                "the key's type 7 is not a string",
                r#"the key's id [["learn-rust"],[]] is not a record id: a string or a nonempty array of record ids"#,
                "not JSON: a lone surrogate at byte 22",
                r#"not JSON: "e" at byte 9 is a key its object already has"#,
                "not canonical: the cursor re-encodes differently from byte 33",
            ]
        );
    }
}
