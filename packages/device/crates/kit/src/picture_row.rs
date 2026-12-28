use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use sync_core::json::{Json, ObjectBuilder};

// A picture a person sent to a Coach, as a row of the phone's keeps it: the original, and beside it the smaller copy a model reads.
pub struct PictureRow {
    model: Arc<[u8]>,
}

// A picture that was just chosen, and beside it the smaller copy a model reads. Megabytes, which every copy of an act that carries them shares.
#[derive(Clone)]
pub struct PictureFiles {
    media_type: Arc<str>,
    original: Arc<Vec<u8>>,
    model: Arc<Vec<u8>>,
}

impl PictureFiles {
    pub fn new(media_type: &str, original: Vec<u8>, model: Vec<u8>) -> PictureFiles {
        PictureFiles {
            media_type: media_type.into(),
            original: Arc::new(original),
            model: Arc::new(model),
        }
    }

    // None of it may be missing: a model could not read it, or nobody could see it.
    pub fn is_whole(&self) -> bool {
        !self.media_type.is_empty() && !self.original.is_empty() && !self.model.is_empty()
    }

    // As the phone keeps it, written out as the store is about to take it.
    pub fn row(&self) -> Json {
        ObjectBuilder::new()
            .str("mediaType", &self.media_type)
            .str("original", &STANDARD.encode(self.original.as_slice()))
            .str("model", &STANDARD.encode(self.model.as_slice()))
            .object()
    }
}

// A picture's bytes for a screen. It is the person's, so it is never printed.
#[derive(Clone, PartialEq, Eq)]
pub struct PictureBytes(Arc<[u8]>);

impl PictureBytes {
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
}

impl PictureRow {
    pub const KIND: &'static str = "picture";

    pub fn key(picture: &str) -> String {
        format!("{}:{picture}", PictureRow::KIND)
    }

    // The picture a row of this kind is of.
    pub fn picture(key: &str) -> Option<&str> {
        key.strip_prefix(PictureRow::KIND)?.strip_prefix(':')
    }

    // None of a row that holds no copy that can be read, which is a picture that is missing.
    pub fn from_row(row: &Json) -> Option<PictureRow> {
        let model = PictureRow::copy(row, "model")?;

        Some(PictureRow { model })
    }

    // The picture as the person chose it, for a screen.
    pub fn original(row: &Json) -> Option<PictureBytes> {
        PictureRow::copy(row, "original").map(PictureBytes)
    }

    pub fn into_model(self) -> Arc<[u8]> {
        self.model
    }

    fn copy(row: &Json, member: &str) -> Option<Arc<[u8]>> {
        let copy = row.get(member).and_then(Json::as_str)?;
        let copy = STANDARD.decode(copy).ok().filter(|copy| !copy.is_empty())?;

        Some(copy.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chosen_picture_is_kept_whole_beside_the_copy_a_model_reads() {
        let row = PictureFiles::new("image/png", vec![1, 2, 3], vec![255, 216, 255]).row();

        let expected = br#"{"mediaType":"image/png","original":"AQID","model":"/9j/"}"#;
        assert_eq!(row, Json::parse(expected).unwrap());
    }

    #[test]
    fn a_picture_is_read_from_its_row_only_where_its_copy_is_whole() {
        let model = |row: &str| {
            let row = Json::parse(row.as_bytes()).unwrap();
            PictureRow::from_row(&row).map(|row| row.into_model().to_vec())
        };

        assert_eq!(
            model(r#"{"model":"/9j/4AAQ"}"#),
            Some(vec![255, 216, 255, 224, 0, 16])
        );
        assert_eq!(
            model(r#"{"model":"/9j/4A=="}"#),
            Some(vec![255, 216, 255, 224])
        );

        let unreadable = [
            r#"{"original":"/9j/4AAQ"}"#,
            r#"{"model":""}"#,
            r#"{"model":"/9j/4AA"}"#,
            r#"{"model":"/9j/4AAQ\n"}"#,
            r#"{"model":"_9j_4AAQ"}"#,
            r#"{"model":7}"#,
            r#""/9j/4AAQ""#,
        ];
        assert_eq!(unreadable.map(model), [const { None::<Vec<u8>> }; 7]);
    }
}
